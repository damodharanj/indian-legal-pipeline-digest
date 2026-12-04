use crate::economy::ledger::EconomyLedger;
use crate::economy::models::{ApiKey, UsageSummary};
use crate::mcp::tools::LegalMCPTools;
use axum::http::HeaderMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
struct RateWindow {
    window_start: Instant,
    count: u32,
}

#[derive(Debug, Clone)]
pub enum MeterDecision {
    Allowed {
        key: Option<ApiKey>,
        usage: Option<UsageSummary>,
        rps_limit: u32,
        rps_remaining: u32,
        anonymous: bool,
    },
    Unauthorized(String),
    RateLimited {
        rps_limit: u32,
        retry_after_secs: u64,
    },
    QuotaExceeded {
        usage: UsageSummary,
    },
}

#[derive(Clone)]
pub struct ApiMeterEngine {
    buckets: Arc<Mutex<HashMap<String, RateWindow>>>,
    require_api_key: bool,
}

impl ApiMeterEngine {
    pub fn from_env() -> Self {
        let require_api_key = std::env::var("REQUIRE_API_KEY")
            .map(|v| !matches!(v.trim().to_lowercase().as_str(), "0" | "false" | "no"))
            .unwrap_or(true);

        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
            require_api_key,
        }
    }

    pub fn with_require_api_key(require_api_key: bool) -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
            require_api_key,
        }
    }

    pub fn extract_raw_api_key(headers: &HeaderMap) -> Option<String> {
        if let Some(x_api_key) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
            let trimmed = x_api_key.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }

        if let Some(auth) = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(token) = auth
                .strip_prefix("Bearer ")
                .or_else(|| auth.strip_prefix("bearer "))
            {
                let trimmed = token.trim();
                if trimmed.starts_with("ile_") {
                    return Some(trimmed.to_string());
                }
            }
        }

        None
    }

    async fn check_rps(&self, bucket_key: &str, rps_limit: u32) -> Result<u32, u64> {
        let mut guard = self.buckets.lock().await;
        let now = Instant::now();
        let entry = guard.entry(bucket_key.to_string()).or_insert(RateWindow {
            window_start: now,
            count: 0,
        });

        if now.duration_since(entry.window_start) >= Duration::from_secs(1) {
            entry.window_start = now;
            entry.count = 0;
        }

        if entry.count >= rps_limit {
            return Err(1);
        }

        entry.count += 1;
        Ok(rps_limit.saturating_sub(entry.count))
    }

    pub async fn evaluate_request(
        &self,
        tools: &LegalMCPTools,
        headers: &HeaderMap,
    ) -> MeterDecision {
        let raw_key = Self::extract_raw_api_key(headers);

        match raw_key {
            Some(raw) => {
                let key = {
                    let conn = match tools.get_connection() {
                        Ok(c) => c,
                        Err(e) => return MeterDecision::Unauthorized(format!("DB error: {}", e)),
                    };
                    match EconomyLedger::find_active_key_by_raw(&conn, &raw) {
                        Ok(Some(k)) => k,
                        Ok(None) => {
                            return MeterDecision::Unauthorized(
                                "Invalid or revoked API key".to_string(),
                            );
                        }
                        Err(e) => {
                            return MeterDecision::Unauthorized(format!(
                                "API key lookup failed: {}",
                                e
                            ));
                        }
                    }
                };

                let rps_remaining = match self.check_rps(&key.id, key.rate_limit_rps).await {
                    Ok(rem) => rem,
                    Err(retry) => {
                        return MeterDecision::RateLimited {
                            rps_limit: key.rate_limit_rps,
                            retry_after_secs: retry,
                        };
                    }
                };

                let conn = match tools.get_connection() {
                    Ok(c) => c,
                    Err(e) => return MeterDecision::Unauthorized(format!("DB error: {}", e)),
                };
                match EconomyLedger::record_usage_if_within_quota(&conn, &key) {
                    Ok((true, usage)) => MeterDecision::Allowed {
                        key: Some(key.clone()),
                        usage: Some(usage),
                        rps_limit: key.rate_limit_rps,
                        rps_remaining,
                        anonymous: false,
                    },
                    Ok((false, usage)) => MeterDecision::QuotaExceeded { usage },
                    Err(e) => MeterDecision::Unauthorized(format!("Metering error: {}", e)),
                }
            }
            None => {
                if self.require_api_key {
                    return MeterDecision::Unauthorized(
                        "API key required. Pass Authorization: Bearer ile_live_... or X-API-Key header."
                            .to_string(),
                    );
                }

                // Anonymous sandbox fallback (10 req/sec) so existing tests and dashboard browsing work seamlessly
                let anon_rps = 10;
                match self.check_rps("__anonymous__", anon_rps).await {
                    Ok(rem) => MeterDecision::Allowed {
                        key: None,
                        usage: None,
                        rps_limit: anon_rps,
                        rps_remaining: rem,
                        anonymous: true,
                    },
                    Err(retry) => MeterDecision::RateLimited {
                        rps_limit: anon_rps,
                        retry_after_secs: retry,
                    },
                }
            }
        }
    }
}
