use crate::economy::models::{
    ApiKey, ApiKeyWithUsage, BillingTransaction, DailyUsagePoint, Tier, UsageSummary,
};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub struct EconomyLedger;

impl EconomyLedger {
    pub fn init_schema(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS api_keys (
                id TEXT PRIMARY KEY,
                key_hash TEXT NOT NULL UNIQUE,
                key_prefix TEXT NOT NULL,
                clerk_user_id TEXT,
                customer_email TEXT NOT NULL,
                label TEXT NOT NULL DEFAULT 'default',
                tier TEXT NOT NULL DEFAULT 'free',
                monthly_quota INTEGER NOT NULL DEFAULT 500,
                rate_limit_rps INTEGER NOT NULL DEFAULT 3,
                status TEXT NOT NULL DEFAULT 'active',
                created_at TEXT NOT NULL DEFAULT (datetime('now')),
                expires_at TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_api_keys_hash ON api_keys(key_hash);
            CREATE INDEX IF NOT EXISTS idx_api_keys_clerk_user ON api_keys(clerk_user_id);

            CREATE TABLE IF NOT EXISTS api_usage_daily (
                key_id TEXT NOT NULL,
                usage_date TEXT NOT NULL,
                request_count INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (key_id, usage_date),
                FOREIGN KEY (key_id) REFERENCES api_keys(id)
            );

            CREATE TABLE IF NOT EXISTS billing_transactions (
                id TEXT PRIMARY KEY,
                key_id TEXT NOT NULL,
                clerk_user_id TEXT,
                provider TEXT NOT NULL,
                tier TEXT NOT NULL,
                amount_cents INTEGER NOT NULL,
                currency TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT (datetime('now')),
                FOREIGN KEY (key_id) REFERENCES api_keys(id)
            );
            "#,
        )?;
        Ok(())
    }

    pub fn hash_key(raw_key: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(raw_key.as_bytes());
        hex::encode(hasher.finalize())
    }

    pub fn generate_key(
        conn: &Connection,
        clerk_user_id: Option<&str>,
        email: &str,
        tier: Tier,
        label: Option<&str>,
    ) -> rusqlite::Result<(String, ApiKey)> {
        Self::init_schema(conn)?;

        let id = format!("key_{}", hex::encode(&Uuid::new_v4().as_bytes()[..8]));
        let raw_secret = format!(
            "{}{}",
            hex::encode(Uuid::new_v4().as_bytes()),
            hex::encode(Uuid::new_v4().as_bytes())
        );
        let raw_key = format!("ile_live_{}", raw_secret);
        let key_hash = Self::hash_key(&raw_key);
        let key_prefix = format!("{}...", &raw_key[..16]);
        let label_str = label
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("default")
            .to_string();

        conn.execute(
            "INSERT INTO api_keys (id, key_hash, key_prefix, clerk_user_id, customer_email, label, tier, monthly_quota, rate_limit_rps, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'active')",
            params![
                id,
                key_hash,
                key_prefix,
                clerk_user_id,
                email,
                label_str,
                tier.as_str(),
                tier.monthly_quota(),
                tier.rate_limit_rps() as i64,
            ],
        )?;

        let created = Self::get_key_by_id(conn, &id)?
            .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows)?;
        Ok((raw_key, created))
    }

    pub fn get_key_by_id(conn: &Connection, key_id: &str) -> rusqlite::Result<Option<ApiKey>> {
        conn.query_row(
            "SELECT id, key_prefix, clerk_user_id, customer_email, label, tier, monthly_quota, rate_limit_rps, status, created_at
             FROM api_keys WHERE id = ?1",
            params![key_id],
            Self::row_to_api_key,
        )
        .optional()
    }

    pub fn find_active_key_by_raw(
        conn: &Connection,
        raw_key: &str,
    ) -> rusqlite::Result<Option<ApiKey>> {
        let key_hash = Self::hash_key(raw_key.trim());
        conn.query_row(
            "SELECT id, key_prefix, clerk_user_id, customer_email, label, tier, monthly_quota, rate_limit_rps, status, created_at
             FROM api_keys WHERE key_hash = ?1 AND status = 'active'",
            params![key_hash],
            Self::row_to_api_key,
        )
        .optional()
    }

    pub fn get_usage(conn: &Connection, key: &ApiKey) -> rusqlite::Result<UsageSummary> {
        let billing_month: String =
            conn.query_row("SELECT strftime('%Y-%m', 'now')", [], |r| r.get(0))?;
        let today: String = conn.query_row("SELECT date('now')", [], |r| r.get(0))?;

        let monthly_used: i64 = conn.query_row(
            "SELECT COALESCE(SUM(request_count), 0) FROM api_usage_daily
             WHERE key_id = ?1 AND usage_date LIKE ?2",
            params![key.id, format!("{}%", billing_month)],
            |r| r.get(0),
        )?;

        let today_used: i64 = conn
            .query_row(
                "SELECT COALESCE(request_count, 0) FROM api_usage_daily
                 WHERE key_id = ?1 AND usage_date = ?2",
                params![key.id, today],
                |r| r.get(0),
            )
            .unwrap_or(0);

        let monthly_remaining = (key.monthly_quota - monthly_used).max(0);

        Ok(UsageSummary {
            key_id: key.id.clone(),
            tier: key.tier.clone(),
            monthly_quota: key.monthly_quota,
            monthly_used,
            monthly_remaining,
            today_used,
            rate_limit_rps: key.rate_limit_rps,
            billing_month,
        })
    }

    pub fn record_usage_if_within_quota(
        conn: &Connection,
        key: &ApiKey,
    ) -> rusqlite::Result<(bool, UsageSummary)> {
        let current = Self::get_usage(conn, key)?;
        if current.monthly_used >= key.monthly_quota {
            return Ok((false, current));
        }

        let today: String = conn.query_row("SELECT date('now')", [], |r| r.get(0))?;
        conn.execute(
            "INSERT INTO api_usage_daily (key_id, usage_date, request_count)
             VALUES (?1, ?2, 1)
             ON CONFLICT(key_id, usage_date) DO UPDATE SET request_count = request_count + 1",
            params![key.id, today],
        )?;

        let updated = Self::get_usage(conn, key)?;
        Ok((true, updated))
    }

    pub fn upgrade_tier(
        conn: &Connection,
        key_id: &str,
        new_tier: Tier,
    ) -> rusqlite::Result<Option<ApiKey>> {
        let changed = conn.execute(
            "UPDATE api_keys SET tier = ?1, monthly_quota = ?2, rate_limit_rps = ?3
             WHERE id = ?4",
            params![
                new_tier.as_str(),
                new_tier.monthly_quota(),
                new_tier.rate_limit_rps() as i64,
                key_id
            ],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        Self::get_key_by_id(conn, key_id)
    }

    pub fn list_keys_with_usage(
        conn: &Connection,
        clerk_user_id: Option<&str>,
        email: Option<&str>,
    ) -> rusqlite::Result<Vec<ApiKeyWithUsage>> {
        Self::init_schema(conn)?;
        let mut keys = Vec::new();

        if let Some(uid) = clerk_user_id {
            let mut stmt = conn.prepare(
                "SELECT id, key_prefix, clerk_user_id, customer_email, label, tier, monthly_quota, rate_limit_rps, status, created_at
                 FROM api_keys WHERE clerk_user_id = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(params![uid], Self::row_to_api_key)?;
            for r in rows {
                keys.push(r?);
            }
        } else if let Some(em) = email {
            let mut stmt = conn.prepare(
                "SELECT id, key_prefix, clerk_user_id, customer_email, label, tier, monthly_quota, rate_limit_rps, status, created_at
                 FROM api_keys WHERE customer_email = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(params![em], Self::row_to_api_key)?;
            for r in rows {
                keys.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, key_prefix, clerk_user_id, customer_email, label, tier, monthly_quota, rate_limit_rps, status, created_at
                 FROM api_keys ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map([], Self::row_to_api_key)?;
            for r in rows {
                keys.push(r?);
            }
        }

        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            let usage = Self::get_usage(conn, &key)?;
            out.push(ApiKeyWithUsage { key, usage });
        }
        Ok(out)
    }

    pub fn revoke_key(
        conn: &Connection,
        key_id: &str,
        clerk_user_id: Option<&str>,
    ) -> rusqlite::Result<bool> {
        let changed = match clerk_user_id {
            Some(uid) => conn.execute(
                "UPDATE api_keys SET status = 'revoked' WHERE id = ?1 AND clerk_user_id = ?2",
                params![key_id, uid],
            )?,
            None => conn.execute(
                "UPDATE api_keys SET status = 'revoked' WHERE id = ?1",
                params![key_id],
            )?,
        };
        Ok(changed > 0)
    }

    pub fn record_transaction(
        conn: &Connection,
        key_id: &str,
        clerk_user_id: Option<&str>,
        provider: &str,
        tier: Tier,
        amount_cents: i64,
        currency: &str,
        status: &str,
    ) -> rusqlite::Result<BillingTransaction> {
        Self::init_schema(conn)?;
        let tx_id = format!("tx_{}", hex::encode(&Uuid::new_v4().as_bytes()[..8]));
        conn.execute(
            "INSERT INTO billing_transactions (id, key_id, clerk_user_id, provider, tier, amount_cents, currency, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                tx_id,
                key_id,
                clerk_user_id,
                provider,
                tier.as_str(),
                amount_cents,
                currency,
                status
            ],
        )?;

        conn.query_row(
            "SELECT id, key_id, clerk_user_id, provider, tier, amount_cents, currency, status, created_at
             FROM billing_transactions WHERE id = ?1",
            params![tx_id],
            |r| {
                Ok(BillingTransaction {
                    id: r.get(0)?,
                    key_id: r.get(1)?,
                    clerk_user_id: r.get(2)?,
                    provider: r.get(3)?,
                    tier: r.get(4)?,
                    amount_cents: r.get(5)?,
                    currency: r.get(6)?,
                    status: r.get(7)?,
                    created_at: r.get(8)?,
                })
            },
        )
    }

    pub fn list_transactions(
        conn: &Connection,
        clerk_user_id: Option<&str>,
    ) -> rusqlite::Result<Vec<BillingTransaction>> {
        Self::init_schema(conn)?;
        let mut out = Vec::new();
        if let Some(uid) = clerk_user_id {
            let mut stmt = conn.prepare(
                "SELECT id, key_id, clerk_user_id, provider, tier, amount_cents, currency, status, created_at
                 FROM billing_transactions WHERE clerk_user_id = ?1 ORDER BY created_at DESC LIMIT 25",
            )?;
            let rows = stmt.query_map(params![uid], |r| {
                Ok(BillingTransaction {
                    id: r.get(0)?,
                    key_id: r.get(1)?,
                    clerk_user_id: r.get(2)?,
                    provider: r.get(3)?,
                    tier: r.get(4)?,
                    amount_cents: r.get(5)?,
                    currency: r.get(6)?,
                    status: r.get(7)?,
                    created_at: r.get(8)?,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn list_daily_usage(
        conn: &Connection,
        clerk_user_id: Option<&str>,
    ) -> rusqlite::Result<Vec<DailyUsagePoint>> {
        Self::init_schema(conn)?;
        let mut out = Vec::new();
        if let Some(uid) = clerk_user_id {
            let mut stmt = conn.prepare(
                "SELECT u.usage_date, COALESCE(SUM(u.request_count), 0) as total
                 FROM api_usage_daily u
                 INNER JOIN api_keys k ON k.id = u.key_id
                 WHERE k.clerk_user_id = ?1
                 GROUP BY u.usage_date
                 ORDER BY u.usage_date DESC
                 LIMIT 14",
            )?;
            let rows = stmt.query_map(params![uid], |r| {
                Ok(DailyUsagePoint {
                    usage_date: r.get(0)?,
                    request_count: r.get(1)?,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT usage_date, COALESCE(SUM(request_count), 0) as total
                 FROM api_usage_daily
                 GROUP BY usage_date
                 ORDER BY usage_date DESC
                 LIMIT 14",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(DailyUsagePoint {
                    usage_date: r.get(0)?,
                    request_count: r.get(1)?,
                })
            })?;
            for r in rows {
                out.push(r?);
            }
        }
        out.reverse();
        Ok(out)
    }

    fn row_to_api_key(r: &rusqlite::Row<'_>) -> rusqlite::Result<ApiKey> {
        let rps: i64 = r.get(7)?;
        Ok(ApiKey {
            id: r.get(0)?,
            key_prefix: r.get(1)?,
            clerk_user_id: r.get(2)?,
            customer_email: r.get(3)?,
            label: r.get(4)?,
            tier: r.get(5)?,
            monthly_quota: r.get(6)?,
            rate_limit_rps: rps.max(1) as u32,
            status: r.get(8)?,
            created_at: r.get(9)?,
        })
    }
}
