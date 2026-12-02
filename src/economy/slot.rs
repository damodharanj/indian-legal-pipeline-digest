use crate::economy::models::{CheckoutSession, Tier};
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillingWebhookResult {
    pub event_id: String,
    pub provider: String,
    pub key_id: String,
    pub new_tier: Tier,
    pub amount_cents: i64,
    pub currency: String,
}

pub trait PaymentGatewaySlot: Send + Sync {
    fn provider_name(&self) -> &'static str;

    fn is_configured(&self) -> bool;

    fn create_checkout_session(
        &self,
        email: &str,
        tier: Tier,
        key_id: &str,
        success_url: &str,
        cancel_url: &str,
    ) -> Result<CheckoutSession, String>;

    fn verify_and_process_webhook(
        &self,
        headers: &HeaderMap,
        body: &[u8],
    ) -> Result<BillingWebhookResult, String>;
}

/// Built-in zero-credential sandbox payment gateway for local development & testing
pub struct MockPaymentGateway;

impl PaymentGatewaySlot for MockPaymentGateway {
    fn provider_name(&self) -> &'static str {
        "mock"
    }

    fn is_configured(&self) -> bool {
        true
    }

    fn create_checkout_session(
        &self,
        _email: &str,
        tier: Tier,
        key_id: &str,
        success_url: &str,
        _cancel_url: &str,
    ) -> Result<CheckoutSession, String> {
        let session_id = format!("cs_mock_{}", hex::encode(&Uuid::new_v4().as_bytes()[..8]));
        let separator = if success_url.contains('?') { '&' } else { '?' };
        let checkout_url = format!(
            "{}{}mock_checkout=1&session_id={}&key_id={}&tier={}",
            success_url,
            separator,
            session_id,
            key_id,
            tier.as_str()
        );

        Ok(CheckoutSession {
            session_id,
            provider: "mock".to_string(),
            checkout_url,
            tier: tier.as_str().to_string(),
            amount_cents: tier.price_usd_cents(),
            currency: "USD".to_string(),
            key_id: key_id.to_string(),
        })
    }

    fn verify_and_process_webhook(
        &self,
        _headers: &HeaderMap,
        body: &[u8],
    ) -> Result<BillingWebhookResult, String> {
        #[derive(Deserialize)]
        struct MockWebhookPayload {
            event_id: Option<String>,
            key_id: String,
            tier: String,
        }

        let payload: MockWebhookPayload =
            serde_json::from_slice(body).map_err(|e| format!("Invalid mock webhook JSON: {}", e))?;
        let tier = Tier::from_str(&payload.tier)
            .ok_or_else(|| format!("Unknown tier '{}'", payload.tier))?;

        Ok(BillingWebhookResult {
            event_id: payload
                .event_id
                .unwrap_or_else(|| format!("evt_mock_{}", hex::encode(&Uuid::new_v4().as_bytes()[..6]))),
            provider: "mock".to_string(),
            key_id: payload.key_id,
            new_tier: tier,
            amount_cents: tier.price_usd_cents(),
            currency: "USD".to_string(),
        })
    }
}

/// Pluggable Stripe Payment Slot (set STRIPE_SECRET_KEY & STRIPE_WEBHOOK_SECRET)
pub struct StripeSlot {
    secret_key: Option<String>,
    webhook_secret: Option<String>,
}

impl StripeSlot {
    pub fn from_env() -> Self {
        Self {
            secret_key: std::env::var("STRIPE_SECRET_KEY").ok().filter(|s| !s.is_empty()),
            webhook_secret: std::env::var("STRIPE_WEBHOOK_SECRET").ok().filter(|s| !s.is_empty()),
        }
    }
}

impl PaymentGatewaySlot for StripeSlot {
    fn provider_name(&self) -> &'static str {
        "stripe"
    }

    fn is_configured(&self) -> bool {
        self.secret_key.is_some()
    }

    fn create_checkout_session(
        &self,
        _email: &str,
        _tier: Tier,
        _key_id: &str,
        _success_url: &str,
        _cancel_url: &str,
    ) -> Result<CheckoutSession, String> {
        if self.secret_key.is_none() {
            return Err("Stripe slot selected but STRIPE_SECRET_KEY is not set in .env".to_string());
        }
        Err("Live Stripe HTTP Checkout creation ready for price_id mapping".to_string())
    }

    fn verify_and_process_webhook(
        &self,
        headers: &HeaderMap,
        _body: &[u8],
    ) -> Result<BillingWebhookResult, String> {
        if self.webhook_secret.is_none() {
            return Err("STRIPE_WEBHOOK_SECRET is not configured".to_string());
        }
        let _sig = headers
            .get("stripe-signature")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| "Missing stripe-signature header".to_string())?;
        Err("Stripe HMAC verification hook ready for live webhook secret".to_string())
    }
}

/// Pluggable Razorpay Payment Slot for India UPI / NetBanking / GST Invoicing
pub struct RazorpaySlot {
    key_id: Option<String>,
    key_secret: Option<String>,
}

impl RazorpaySlot {
    pub fn from_env() -> Self {
        Self {
            key_id: std::env::var("RAZORPAY_KEY_ID").ok().filter(|s| !s.is_empty()),
            key_secret: std::env::var("RAZORPAY_KEY_SECRET").ok().filter(|s| !s.is_empty()),
        }
    }
}

impl PaymentGatewaySlot for RazorpaySlot {
    fn provider_name(&self) -> &'static str {
        "razorpay"
    }

    fn is_configured(&self) -> bool {
        self.key_id.is_some() && self.key_secret.is_some()
    }

    fn create_checkout_session(
        &self,
        _email: &str,
        _tier: Tier,
        _key_id: &str,
        _success_url: &str,
        _cancel_url: &str,
    ) -> Result<CheckoutSession, String> {
        if !self.is_configured() {
            return Err(
                "Razorpay slot selected but RAZORPAY_KEY_ID / RAZORPAY_KEY_SECRET not set in .env"
                    .to_string(),
            );
        }
        Err("Live Razorpay Payment Link creation ready for plan_id mapping".to_string())
    }

    fn verify_and_process_webhook(
        &self,
        headers: &HeaderMap,
        _body: &[u8],
    ) -> Result<BillingWebhookResult, String> {
        if self.key_secret.is_none() {
            return Err("RAZORPAY_KEY_SECRET is not configured".to_string());
        }
        let _sig = headers
            .get("x-razorpay-signature")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| "Missing x-razorpay-signature header".to_string())?;
        Err("Razorpay HMAC verification hook ready for live webhook secret".to_string())
    }
}

pub struct PaymentSlotRegistry {
    active_provider: String,
    mock: MockPaymentGateway,
    stripe: StripeSlot,
    razorpay: RazorpaySlot,
}

impl PaymentSlotRegistry {
    pub fn from_env() -> Self {
        let active_provider = std::env::var("PAYMENT_GATEWAY")
            .unwrap_or_else(|_| "mock".to_string())
            .trim()
            .to_lowercase();

        Self {
            active_provider,
            mock: MockPaymentGateway,
            stripe: StripeSlot::from_env(),
            razorpay: RazorpaySlot::from_env(),
        }
    }

    pub fn active(&self) -> &dyn PaymentGatewaySlot {
        match self.active_provider.as_str() {
            "stripe" if self.stripe.is_configured() => &self.stripe,
            "razorpay" if self.razorpay.is_configured() => &self.razorpay,
            _ => &self.mock,
        }
    }

    pub fn get(&self, provider: &str) -> Option<&dyn PaymentGatewaySlot> {
        match provider.trim().to_lowercase().as_str() {
            "mock" => Some(&self.mock),
            "stripe" => Some(&self.stripe),
            "razorpay" => Some(&self.razorpay),
            _ => None,
        }
    }
}
