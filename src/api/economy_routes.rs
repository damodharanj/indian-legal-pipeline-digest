use crate::economy::{
    ApiMeterEngine, ClerkAuthVerifier, EconomyLedger, MeterDecision, PaymentSlotRegistry, Tier,
};
use crate::mcp::tools::LegalMCPTools;
use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Clone)]
pub struct EconomyState {
    pub tools: Arc<LegalMCPTools>,
    pub clerk: Arc<ClerkAuthVerifier>,
    pub slots: Arc<PaymentSlotRegistry>,
    pub meter: Arc<ApiMeterEngine>,
}

impl EconomyState {
    pub fn from_env(tools: Arc<LegalMCPTools>) -> Self {
        if let Ok(conn) = tools.get_connection() {
            let _ = EconomyLedger::init_schema(&conn);
        }
        Self {
            tools,
            clerk: Arc::new(ClerkAuthVerifier::from_env()),
            slots: Arc::new(PaymentSlotRegistry::from_env()),
            meter: Arc::new(ApiMeterEngine::from_env()),
        }
    }
}

pub fn economy_router(state: EconomyState) -> Router {
    Router::new()
        .route("/api/v1/economy/config", get(handle_economy_config))
        .route("/api/v1/economy/keys", post(handle_create_key))
        .route("/api/v1/economy/keys/me", get(handle_key_me))
        .route("/api/v1/economy/keys/list", get(handle_list_keys))
        .route("/api/v1/economy/keys/revoke", post(handle_revoke_key))
        .route("/api/v1/economy/billing/checkout", post(handle_checkout))
        .route(
            "/api/v1/economy/billing/webhook/:provider",
            post(handle_billing_webhook),
        )
        .route(
            "/api/v1/economy/billing/simulate-upgrade",
            post(handle_simulate_upgrade),
        )
        .with_state(state)
}

/// Metering & API Key Authentication Middleware for metered API routes
pub async fn meter_middleware(
    State(state): State<EconomyState>,
    req: Request,
    next: Next,
) -> Response {
    let decision = state.meter.evaluate_request(&state.tools, req.headers()).await;

    match decision {
        MeterDecision::Unauthorized(msg) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": msg,
                "code": "UNAUTHORIZED",
                "docs": "/dashboard"
            })),
        )
            .into_response(),
        MeterDecision::RateLimited {
            rps_limit,
            retry_after_secs,
        } => {
            let mut resp = (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "error": format!("Rate limit exceeded ({} req/sec). Please slow down or upgrade your plan.", rps_limit),
                    "code": "RATE_LIMIT_EXCEEDED"
                })),
            )
                .into_response();
            let headers = resp.headers_mut();
            let _ = headers.insert("Retry-After", HeaderValue::from_str(&retry_after_secs.to_string()).unwrap());
            let _ = headers.insert("X-RateLimit-Limit", HeaderValue::from_str(&rps_limit.to_string()).unwrap());
            let _ = headers.insert("X-RateLimit-Remaining", HeaderValue::from_static("0"));
            resp
        }
        MeterDecision::QuotaExceeded { usage } => {
            let mut resp = (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "error": "Monthly quota exceeded. Upgrade your plan at /dashboard.",
                    "code": "QUOTA_EXCEEDED",
                    "usage": usage
                })),
            )
                .into_response();
            let headers = resp.headers_mut();
            let _ = headers.insert("X-Quota-Limit", HeaderValue::from_str(&usage.monthly_quota.to_string()).unwrap());
            let _ = headers.insert("X-Quota-Remaining", HeaderValue::from_static("0"));
            let _ = headers.insert("X-Key-Tier", HeaderValue::from_str(&usage.tier).unwrap());
            resp
        }
        MeterDecision::Allowed {
            key,
            usage,
            rps_limit,
            rps_remaining,
            anonymous,
        } => {
            let mut resp = next.run(req).await;
            let headers = resp.headers_mut();
            let _ = headers.insert("X-RateLimit-Limit", HeaderValue::from_str(&rps_limit.to_string()).unwrap());
            let _ = headers.insert("X-RateLimit-Remaining", HeaderValue::from_str(&rps_remaining.to_string()).unwrap());

            if let (Some(k), Some(u)) = (key, usage) {
                let _ = headers.insert("X-Quota-Limit", HeaderValue::from_str(&u.monthly_quota.to_string()).unwrap());
                let _ = headers.insert("X-Quota-Remaining", HeaderValue::from_str(&u.monthly_remaining.to_string()).unwrap());
                if let Ok(val) = HeaderValue::from_str(&k.tier) {
                    let _ = headers.insert("X-Key-Tier", val);
                }
            } else if anonymous {
                let _ = headers.insert(
                    "X-API-Notice",
                    HeaderValue::from_static("Anonymous demo mode. Get a metered API key at /dashboard"),
                );
            }
            resp
        }
    }
}

async fn handle_economy_config(State(state): State<EconomyState>) -> impl IntoResponse {
    Json(json!({
        "clerk_enabled": state.clerk.is_enabled(),
        "clerk_publishable_key": state.clerk.publishable_key(),
        "clerk_frontend_domain": state.clerk.frontend_domain(),
        "payment_provider": state.slots.active().provider_name(),
        "tiers": Tier::catalog(),
    }))
}

#[derive(Deserialize)]
struct CreateKeyRequest {
    email: Option<String>,
    label: Option<String>,
    tier: Option<String>,
}

async fn handle_create_key(
    State(state): State<EconomyState>,
    headers: HeaderMap,
    Json(body): Json<CreateKeyRequest>,
) -> impl IntoResponse {
    let (clerk_user_id, email) = if state.clerk.is_enabled() {
        match state.clerk.extract_clerk_user(&headers).await {
            Ok(claims) => {
                let em = claims
                    .email
                    .or(body.email)
                    .unwrap_or_else(|| format!("{}@clerk.user", claims.sub));
                (Some(claims.sub), em)
            }
            Err(err_resp) => return err_resp.into_response(),
        }
    } else {
        let em = body
            .email
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "sandbox@example.com".to_string());
        (None, em)
    };

    // Self-serve key creation starts on Free tier (upgrades happen via Checkout / Payment Slot)
    let tier = body
        .tier
        .as_deref()
        .and_then(Tier::from_str)
        .filter(|t| *t == Tier::Free || !state.clerk.is_enabled())
        .unwrap_or(Tier::Free);

    let conn = match state.tools.get_connection() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("DB error: {}", e) })),
            )
                .into_response();
        }
    };

    match EconomyLedger::generate_key(
        &conn,
        clerk_user_id.as_deref(),
        &email,
        tier,
        body.label.as_deref(),
    ) {
        Ok((raw_key, key)) => (
            StatusCode::CREATED,
            Json(json!({
                "raw_key": raw_key,
                "key": key,
                "notice": "Save this API key now. It will not be shown again."
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Failed to create API key: {}", e) })),
        )
            .into_response(),
    }
}

async fn handle_key_me(State(state): State<EconomyState>, headers: HeaderMap) -> impl IntoResponse {
    let raw_key = match ApiMeterEngine::extract_raw_api_key(&headers) {
        Some(k) => k,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Missing API key in Authorization or X-API-Key header" })),
            )
                .into_response();
        }
    };

    let conn = match state.tools.get_connection() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("DB error: {}", e) })),
            )
                .into_response();
        }
    };

    match EconomyLedger::find_active_key_by_raw(&conn, &raw_key) {
        Ok(Some(key)) => match EconomyLedger::get_usage(&conn, &key) {
            Ok(usage) => (StatusCode::OK, Json(json!({ "key": key, "usage": usage }))).into_response(),
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Usage lookup failed: {}", e) })),
            )
                .into_response(),
        },
        Ok(None) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid or revoked API key" })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Lookup error: {}", e) })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct ListKeysQuery {
    email: Option<String>,
}

async fn handle_list_keys(
    State(state): State<EconomyState>,
    headers: HeaderMap,
    Query(query): Query<ListKeysQuery>,
) -> impl IntoResponse {
    let clerk_user_id = if state.clerk.is_enabled() {
        match state.clerk.extract_clerk_user(&headers).await {
            Ok(claims) => Some(claims.sub),
            Err(err_resp) => return err_resp.into_response(),
        }
    } else {
        None
    };

    let conn = match state.tools.get_connection() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("DB error: {}", e) })),
            )
                .into_response();
        }
    };

    let keys = EconomyLedger::list_keys_with_usage(
        &conn,
        clerk_user_id.as_deref(),
        query.email.as_deref(),
    )
    .unwrap_or_default();

    let transactions = EconomyLedger::list_transactions(&conn, clerk_user_id.as_deref())
        .unwrap_or_default();

    let daily_usage = EconomyLedger::list_daily_usage(&conn, clerk_user_id.as_deref())
        .unwrap_or_default();

    Json(json!({
        "keys": keys,
        "transactions": transactions,
        "daily_usage": daily_usage
    }))
    .into_response()
}

#[derive(Deserialize)]
struct RevokeKeyRequest {
    key_id: String,
}

async fn handle_revoke_key(
    State(state): State<EconomyState>,
    headers: HeaderMap,
    Json(body): Json<RevokeKeyRequest>,
) -> impl IntoResponse {
    let clerk_user_id = if state.clerk.is_enabled() {
        match state.clerk.extract_clerk_user(&headers).await {
            Ok(claims) => Some(claims.sub),
            Err(err_resp) => return err_resp.into_response(),
        }
    } else {
        None
    };

    let conn = match state.tools.get_connection() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("DB error: {}", e) })),
            )
                .into_response();
        }
    };

    match EconomyLedger::revoke_key(&conn, &body.key_id, clerk_user_id.as_deref()) {
        Ok(true) => Json(json!({ "status": "revoked", "key_id": body.key_id })).into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "API key not found or unauthorized" })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Revoke error: {}", e) })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct CheckoutRequest {
    key_id: String,
    tier: String,
    email: Option<String>,
    success_url: Option<String>,
    cancel_url: Option<String>,
}

async fn handle_checkout(
    State(state): State<EconomyState>,
    headers: HeaderMap,
    Json(body): Json<CheckoutRequest>,
) -> impl IntoResponse {
    let email = if state.clerk.is_enabled() {
        match state.clerk.extract_clerk_user(&headers).await {
            Ok(claims) => claims
                .email
                .or(body.email)
                .unwrap_or_else(|| format!("{}@clerk.user", claims.sub)),
            Err(err_resp) => return err_resp.into_response(),
        }
    } else {
        body.email.unwrap_or_else(|| "sandbox@example.com".to_string())
    };

    let tier = match Tier::from_str(&body.tier) {
        Some(t) => t,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid tier '{}'", body.tier) })),
            )
                .into_response();
        }
    };

    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("127.0.0.1:8080");
    let default_success = format!("http://{}/dashboard", host);
    let success_url = body.success_url.as_deref().unwrap_or(&default_success);
    let cancel_url = body.cancel_url.as_deref().unwrap_or(&default_success);

    match state
        .slots
        .active()
        .create_checkout_session(&email, tier, &body.key_id, success_url, cancel_url)
    {
        Ok(session) => Json(json!({ "session": session })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_billing_webhook(
    State(state): State<EconomyState>,
    AxumPath(provider): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let slot = match state.slots.get(&provider) {
        Some(s) => s,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": format!("Unknown payment provider '{}'", provider) })),
            )
                .into_response();
        }
    };

    let result = match slot.verify_and_process_webhook(&headers, &body) {
        Ok(r) => r,
        Err(e) => {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
        }
    };

    let conn = match state.tools.get_connection() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("DB error: {}", e) })),
            )
                .into_response();
        }
    };

    let updated = match EconomyLedger::upgrade_tier(&conn, &result.key_id, result.new_tier) {
        Ok(Some(k)) => k,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": format!("API key '{}' not found", result.key_id) })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Upgrade error: {}", e) })),
            )
                .into_response();
        }
    };

    let tx = EconomyLedger::record_transaction(
        &conn,
        &updated.id,
        updated.clerk_user_id.as_deref(),
        &result.provider,
        result.new_tier,
        result.amount_cents,
        &result.currency,
        "completed",
    )
    .ok();

    Json(json!({
        "status": "upgraded",
        "event_id": result.event_id,
        "key": updated,
        "transaction": tx
    }))
    .into_response()
}

#[derive(Deserialize)]
struct SimulateUpgradeRequest {
    key_id: String,
    tier: String,
}

async fn handle_simulate_upgrade(
    State(state): State<EconomyState>,
    headers: HeaderMap,
    Json(body): Json<SimulateUpgradeRequest>,
) -> impl IntoResponse {
    if state.clerk.is_enabled() {
        if let Err(err_resp) = state.clerk.extract_clerk_user(&headers).await {
            return err_resp.into_response();
        }
    }

    let tier = match Tier::from_str(&body.tier) {
        Some(t) => t,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Invalid tier '{}'", body.tier) })),
            )
                .into_response();
        }
    };

    let conn = match state.tools.get_connection() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("DB error: {}", e) })),
            )
                .into_response();
        }
    };

    let updated = match EconomyLedger::upgrade_tier(&conn, &body.key_id, tier) {
        Ok(Some(k)) => k,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "API key not found" })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Upgrade error: {}", e) })),
            )
                .into_response();
        }
    };

    let tx = EconomyLedger::record_transaction(
        &conn,
        &updated.id,
        updated.clerk_user_id.as_deref(),
        state.slots.active().provider_name(),
        tier,
        tier.price_usd_cents(),
        "USD",
        "completed_sandbox",
    )
    .ok();

    let usage = EconomyLedger::get_usage(&conn, &updated).ok();

    Json(json!({
        "status": "upgraded",
        "key": updated,
        "usage": usage,
        "transaction": tx
    }))
    .into_response()
}
