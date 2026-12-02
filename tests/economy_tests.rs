use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use indian_legal_engine::api::create_router_with_economy;
use indian_legal_engine::api::economy_routes::EconomyState;
use indian_legal_engine::economy::{
    ApiMeterEngine, ClerkAuthVerifier, EconomyLedger, PaymentSlotRegistry, Tier,
};
use indian_legal_engine::mcp::tools::LegalMCPTools;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tower::ServiceExt;

#[test]
fn test_key_generation_and_hash_lookup() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    EconomyLedger::init_schema(&conn).unwrap();

    let (raw_key, key) = EconomyLedger::generate_key(
        &conn,
        Some("user_test_123"),
        "dev@legaltech.in",
        Tier::Free,
        Some("ci-test"),
    )
    .unwrap();

    assert!(raw_key.starts_with("ile_live_"));
    assert_eq!(key.tier, "free");
    assert_eq!(key.monthly_quota, 500);
    assert_eq!(key.clerk_user_id.as_deref(), Some("user_test_123"));

    // Valid raw key resolves
    let found = EconomyLedger::find_active_key_by_raw(&conn, &raw_key)
        .unwrap()
        .expect("Should find active key");
    assert_eq!(found.id, key.id);

    // Mutated key does not resolve
    let missing = EconomyLedger::find_active_key_by_raw(&conn, "ile_live_invalid").unwrap();
    assert!(missing.is_none());
}

#[test]
fn test_clerk_publishable_key_domain_decode() {
    // "example.clerk.accounts.dev$" in base64 is "ZXhhbXBsZS5jbGVyay5hY2NvdW50cy5kZXYk"
    let domain =
        ClerkAuthVerifier::decode_frontend_domain("pk_test_ZXhhbXBsZS5jbGVyay5hY2NvdW50cy5kZXYk")
            .unwrap();
    assert_eq!(domain, "example.clerk.accounts.dev");
}

#[tokio::test]
async fn test_metering_quota_and_payment_slot_upgrade() {
    let temp_db = std::env::temp_dir().join(format!("statutes_eco_test_{}.db", std::process::id()));
    let _ = std::fs::remove_file(&temp_db);
    std::fs::copy("data/statutes.db", &temp_db).expect("copy statutes.db");

    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&temp_db, &kb_dir).expect("tools init"));
    let conn = tools.get_connection().unwrap();
    EconomyLedger::init_schema(&conn).unwrap();

    // Create a key and set a tiny quota of 2 for testing
    let (raw_key, key) = EconomyLedger::generate_key(
        &conn,
        Some("user_quota_test"),
        "quota@legaltech.in",
        Tier::Free,
        Some("quota-test"),
    )
    .unwrap();
    conn.execute(
        "UPDATE api_keys SET monthly_quota = 2, rate_limit_rps = 50 WHERE id = ?1",
        rusqlite::params![key.id],
    )
    .unwrap();
    drop(conn);

    let state = EconomyState {
        tools,
        clerk: Arc::new(ClerkAuthVerifier::from_env()),
        slots: Arc::new(PaymentSlotRegistry::from_env()),
        meter: Arc::new(ApiMeterEngine::with_require_api_key(true)),
    };
    let app = create_router_with_economy(state);

    // 1. Unauthenticated request under strict mode -> 401
    let unauth_req = Request::builder()
        .uri("/api/v1/search?q=cheating")
        .body(Body::empty())
        .unwrap();
    let unauth_resp = app.clone().oneshot(unauth_req).await.unwrap();
    assert_eq!(unauth_resp.status(), StatusCode::UNAUTHORIZED);

    // 2. First 2 authenticated requests -> 200 OK with decrementing X-Quota-Remaining
    for expected_rem in ["1", "0"] {
        let req = Request::builder()
            .uri("/api/v1/search?q=cheating")
            .header("Authorization", format!("Bearer {}", raw_key))
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers().get("X-Quota-Remaining").unwrap(), expected_rem);
    }

    // 3. 3rd request -> 429 Quota Exceeded
    let over_req = Request::builder()
        .uri("/api/v1/search?q=cheating")
        .header("Authorization", format!("Bearer {}", raw_key))
        .body(Body::empty())
        .unwrap();
    let over_resp = app.clone().oneshot(over_req).await.unwrap();
    assert_eq!(over_resp.status(), StatusCode::TOO_MANY_REQUESTS);

    // 4. Trigger mock payment webhook to upgrade key from Free -> Builder (50,000 quota)
    let webhook_body = json!({
        "key_id": key.id,
        "tier": "builder"
    });
    let webhook_req = Request::builder()
        .method("POST")
        .uri("/api/v1/economy/billing/webhook/mock")
        .header("Content-Type", "application/json")
        .body(Body::from(webhook_body.to_string()))
        .unwrap();
    let webhook_resp = app.clone().oneshot(webhook_req).await.unwrap();
    assert_eq!(webhook_resp.status(), StatusCode::OK);
    let body_bytes = webhook_resp.into_body().collect().await.unwrap().to_bytes();
    let webhook_json: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(webhook_json["key"]["tier"], "builder");
    assert_eq!(webhook_json["key"]["monthly_quota"], 50000);

    // 5. Subsequent request now succeeds under Builder tier
    let post_upgrade_req = Request::builder()
        .uri("/api/v1/search?q=cheating")
        .header("Authorization", format!("Bearer {}", raw_key))
        .body(Body::empty())
        .unwrap();
    let post_upgrade_resp = app.clone().oneshot(post_upgrade_req).await.unwrap();
    assert_eq!(post_upgrade_resp.status(), StatusCode::OK);
    assert_eq!(post_upgrade_resp.headers().get("X-Key-Tier").unwrap(), "builder");

    let _ = std::fs::remove_file(&temp_db);
}
