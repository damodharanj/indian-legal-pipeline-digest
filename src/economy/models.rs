use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Free,
    Builder,
    Pro,
    Enterprise,
}

impl Tier {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "free" | "sandbox" => Some(Self::Free),
            "builder" | "dev" => Some(Self::Builder),
            "pro" | "scale" => Some(Self::Pro),
            "enterprise" => Some(Self::Enterprise),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Builder => "builder",
            Self::Pro => "pro",
            Self::Enterprise => "enterprise",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Free => "Free Sandbox",
            Self::Builder => "Builder",
            Self::Pro => "Pro / Scale",
            Self::Enterprise => "Enterprise",
        }
    }

    pub fn monthly_quota(&self) -> i64 {
        match self {
            Self::Free => 500,
            Self::Builder => 50_000,
            Self::Pro => 250_000,
            Self::Enterprise => 10_000_000,
        }
    }

    pub fn rate_limit_rps(&self) -> u32 {
        match self {
            Self::Free => 3,
            Self::Builder => 30,
            Self::Pro => 100,
            Self::Enterprise => 500,
        }
    }

    pub fn price_usd_cents(&self) -> i64 {
        match self {
            Self::Free => 0,
            Self::Builder => 2900,
            Self::Pro => 9900,
            Self::Enterprise => 49900,
        }
    }

    pub fn price_inr_paise(&self) -> i64 {
        match self {
            Self::Free => 0,
            Self::Builder => 249900,
            Self::Pro => 799900,
            Self::Enterprise => 3999900,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TierInfo {
    pub id: String,
    pub name: String,
    pub monthly_quota: i64,
    pub rate_limit_rps: u32,
    pub price_usd: String,
    pub price_inr: String,
}

impl Tier {
    pub fn catalog() -> Vec<TierInfo> {
        vec![
            TierInfo {
                id: "free".to_string(),
                name: Self::Free.display_name().to_string(),
                monthly_quota: Self::Free.monthly_quota(),
                rate_limit_rps: Self::Free.rate_limit_rps(),
                price_usd: "$0/mo".to_string(),
                price_inr: "₹0/mo".to_string(),
            },
            TierInfo {
                id: "builder".to_string(),
                name: Self::Builder.display_name().to_string(),
                monthly_quota: Self::Builder.monthly_quota(),
                rate_limit_rps: Self::Builder.rate_limit_rps(),
                price_usd: "$29/mo".to_string(),
                price_inr: "₹2,499/mo".to_string(),
            },
            TierInfo {
                id: "pro".to_string(),
                name: Self::Pro.display_name().to_string(),
                monthly_quota: Self::Pro.monthly_quota(),
                rate_limit_rps: Self::Pro.rate_limit_rps(),
                price_usd: "$99/mo".to_string(),
                price_inr: "₹7,999/mo".to_string(),
            },
            TierInfo {
                id: "enterprise".to_string(),
                name: Self::Enterprise.display_name().to_string(),
                monthly_quota: Self::Enterprise.monthly_quota(),
                rate_limit_rps: Self::Enterprise.rate_limit_rps(),
                price_usd: "$499+/mo".to_string(),
                price_inr: "₹39,999+/mo".to_string(),
            },
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKey {
    pub id: String,
    pub key_prefix: String,
    pub clerk_user_id: Option<String>,
    pub customer_email: String,
    pub label: String,
    pub tier: String,
    pub monthly_quota: i64,
    pub rate_limit_rps: u32,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageSummary {
    pub key_id: String,
    pub tier: String,
    pub monthly_quota: i64,
    pub monthly_used: i64,
    pub monthly_remaining: i64,
    pub today_used: i64,
    pub rate_limit_rps: u32,
    pub billing_month: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyWithUsage {
    #[serde(flatten)]
    pub key: ApiKey,
    pub usage: UsageSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckoutSession {
    pub session_id: String,
    pub provider: String,
    pub checkout_url: String,
    pub tier: String,
    pub amount_cents: i64,
    pub currency: String,
    pub key_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillingTransaction {
    pub id: String,
    pub key_id: String,
    pub clerk_user_id: Option<String>,
    pub provider: String,
    pub tier: String,
    pub amount_cents: i64,
    pub currency: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyUsagePoint {
    pub usage_date: String,
    pub request_count: i64,
}
