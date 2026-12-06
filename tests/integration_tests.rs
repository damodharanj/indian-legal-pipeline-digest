use indian_legal_engine::mcp::server::MCPServer;
use indian_legal_engine::mcp::tools::LegalMCPTools;
use indian_legal_engine::search::citation::CitationResolver;
use indian_legal_engine::search::synonyms::LegalSynonymExpander;
use serde_json::json;
use std::path::PathBuf;

#[test]
fn test_citation_resolver_variations() {
    let resolver = CitationResolver::new();

    // Pattern 1: Section first
    let res1 = resolver.resolve("Section 420 IPC").expect("Resolved Sec 420");
    assert_eq!(res1.canonical_id, "IN-ACT-1860-45-SEC-420");
    assert_eq!(res1.section_number, "420");

    let res2 = resolver.resolve("S. 318(4) of BNS").expect("Resolved S. 318(4)");
    assert_eq!(res2.canonical_id, "IN-ACT-2023-45-SEC-318");
    assert_eq!(res2.subsection, Some("4".to_string()));

    // Pattern 2: Statute first
    let res3 = resolver.resolve("BNS 318(4)").expect("Resolved BNS 318(4)");
    assert_eq!(res3.canonical_id, "IN-ACT-2023-45-SEC-318");
    assert_eq!(res3.subsection, Some("4".to_string()));

    let res4 = resolver.resolve("DPDP 8").expect("Resolved DPDP 8");
    assert_eq!(res4.canonical_id, "IN-ACT-2023-22-SEC-8");

    let res5 = resolver.resolve("IT Act 43A").expect("Resolved IT Act 43A");
    assert_eq!(res5.canonical_id, "IN-ACT-2000-21-SEC-43A");
}

#[test]
fn test_synonym_expansion() {
    let expander = LegalSynonymExpander::new();

    let q1 = expander.expand_query("cheating property");
    assert!(q1.contains("dishonestly induces delivery of property"));

    let q2 = expander.expand_query("data breach");
    assert!(q2.contains("personal data breach intimation"));
}

#[test]
fn test_mcp_json_rpc_tools_call() {
    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");

    let tools = LegalMCPTools::new(&db_path, &kb_dir).expect("MCP tools initialized");
    let server = MCPServer::new(tools);

    // 1. Test initialize
    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {}
    });
    let init_resp = server.handle_message(&init_req).expect("Handled initialize");
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "mcp-indian-law");

    // 2. Test tools/list
    let list_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": {}
    });
    let list_resp = server.handle_message(&list_req).expect("Handled tools/list");
    let tools_list = list_resp["result"]["tools"].as_array().expect("Tools array");
    assert!(tools_list.len() >= 4);

    // 3. Test tools/call search_statutes
    let call_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "search_statutes",
            "arguments": {
                "query": "cheating property"
            }
        }
    });
    let call_resp = server.handle_message(&call_req).expect("Handled tools/call");
    println!("CALL RESP: {:#?}", call_resp);
    let content_text = call_resp["result"]["content"][0]["text"].as_str().expect("Text content");
    assert!(content_text.contains("318") || content_text.contains("420"));
    assert!(content_text.contains("Cheating"));
}

#[tokio::test]
async fn test_pdf_endpoint_and_fallback() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use indian_legal_engine::api::create_router_with_economy;
    use indian_legal_engine::api::economy_routes::EconomyState;
    use indian_legal_engine::economy::{ApiMeterEngine, ClerkAuthVerifier, EconomyLedger, PaymentSlotRegistry};
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));
    if let Ok(conn) = tools.get_connection() {
        let _ = EconomyLedger::init_schema(&conn);
    }
    let state = EconomyState {
        tools,
        clerk: Arc::new(ClerkAuthVerifier::from_env()),
        slots: Arc::new(PaymentSlotRegistry::from_env()),
        meter: Arc::new(ApiMeterEngine::with_require_api_key(false)),
    };
    let app = create_router_with_economy(state);

    // 1. Direct local PDF filename
    let req = Request::builder()
        .uri("/api/v1/pdfs/bankers-books-evidence-act-2026.pdf")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers().get("content-type").unwrap(), "application/pdf");

    // 2. Upstream DSpace bitstream filename fallback (A2026-15.pdf)
    let req2 = Request::builder()
        .uri("/api/v1/pdfs/A2026-15.pdf")
        .body(Body::empty())
        .unwrap();
    let resp2 = app.clone().oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    assert_eq!(resp2.headers().get("content-type").unwrap(), "application/pdf");

    // 3. Act UUID lookup fallback
    let req3 = Request::builder()
        .uri("/api/v1/pdfs/3dbdd310-11a1-44e3-861e-84e3487a4385")
        .body(Body::empty())
        .unwrap();
    let resp3 = app.clone().oneshot(req3).await.unwrap();
    assert_eq!(resp3.status(), StatusCode::OK);
    assert_eq!(resp3.headers().get("content-type").unwrap(), "application/pdf");
}

#[tokio::test]
async fn test_okf_sections_slug_and_uuid_resolution() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use indian_legal_engine::api::create_router_with_economy;
    use indian_legal_engine::api::economy_routes::EconomyState;
    use indian_legal_engine::economy::{ApiMeterEngine, ClerkAuthVerifier, EconomyLedger, PaymentSlotRegistry};
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));
    if let Ok(conn) = tools.get_connection() {
        let _ = EconomyLedger::init_schema(&conn);
    }
    let state = EconomyState {
        tools,
        clerk: Arc::new(ClerkAuthVerifier::from_env()),
        slots: Arc::new(PaymentSlotRegistry::from_env()),
        meter: Arc::new(ApiMeterEngine::with_require_api_key(false)),
    };
    let app = create_router_with_economy(state);

    // 1. Canonical in-act-* slug
    let req = Request::builder()
        .uri("/api/v1/okf/sections/in-act-2026-bankers-books-evidence-act-2026")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert!(json["sections_count"].as_u64().unwrap() > 0);
    assert!(json["pdf_url"].as_str().is_some());
    assert!(json["index_markdown"].as_str().is_some());

    // 2. Short slug (without 'in-act-2026-')
    let req2 = Request::builder()
        .uri("/api/v1/okf/sections/bankers-books-evidence-act-2026")
        .body(Body::empty())
        .unwrap();
    let resp2 = app.clone().oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    let body_bytes2 = resp2.into_body().collect().await.unwrap().to_bytes();
    let json2: serde_json::Value = serde_json::from_slice(&body_bytes2).unwrap();
    assert!(json2["sections_count"].as_u64().unwrap() > 0);

    // 3. Act UUID resolution
    let req3 = Request::builder()
        .uri("/api/v1/okf/sections/3dbdd310-11a1-44e3-861e-84e3487a4385")
        .body(Body::empty())
        .unwrap();
    let resp3 = app.clone().oneshot(req3).await.unwrap();
    assert_eq!(resp3.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_okf_graph_endpoints() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use indian_legal_engine::api::create_router_with_economy;
    use indian_legal_engine::api::economy_routes::EconomyState;
    use indian_legal_engine::economy::{ApiMeterEngine, ClerkAuthVerifier, EconomyLedger, PaymentSlotRegistry};
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));
    if let Ok(conn) = tools.get_connection() {
        let _ = EconomyLedger::init_schema(&conn);
    }
    let state = EconomyState {
        tools,
        clerk: Arc::new(ClerkAuthVerifier::from_env()),
        slots: Arc::new(PaymentSlotRegistry::from_env()),
        meter: Arc::new(ApiMeterEngine::with_require_api_key(false)),
    };
    let app = create_router_with_economy(state);

    // 1. Single-act graph
    let req = Request::builder()
        .uri("/api/v1/okf/graph/in-act-2026-bankers-books-evidence-act-2026")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["status"], "success");
    let nodes = json["nodes"].as_array().expect("nodes array");
    let links = json["links"].as_array().expect("links array");
    assert!(!nodes.is_empty());
    assert!(!links.is_empty());
    // Root Act node present
    assert!(nodes.iter().any(|n| n["type"] == "act"));
    // Section node present
    assert!(nodes.iter().any(|n| n["type"] == "section"));

    // 2. Macro corpus graph
    let req_corpus = Request::builder()
        .uri("/api/v1/okf/corpus-graph")
        .body(Body::empty())
        .unwrap();
    let resp_corpus = app.clone().oneshot(req_corpus).await.unwrap();
    assert_eq!(resp_corpus.status(), StatusCode::OK);
    let corpus_bytes = resp_corpus.into_body().collect().await.unwrap().to_bytes();
    let corpus_json: serde_json::Value = serde_json::from_slice(&corpus_bytes).unwrap();
    assert_eq!(corpus_json["status"], "success");
    assert!(corpus_json["total_acts"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn test_system_verification_suite_and_api_endpoint() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use indian_legal_engine::api::create_router;
    use indian_legal_engine::verify::run_system_verification;
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));

    // 1. Direct verify execution
    let report = run_system_verification(&tools, &kb_dir, &db_path);
    assert_eq!(report.status, "healthy");
    assert_eq!(report.failed_tests, 0);
    assert!(report.passed_tests >= 10);

    // 2. HTTP GET /api/v1/verify
    let app = create_router(tools);
    let req = Request::builder()
        .uri("/api/v1/verify")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(json["status"], "healthy");
    assert_eq!(json["failed_tests"], 0);
    assert!(json["total_tests"].as_u64().unwrap() >= 10);
}

#[tokio::test]
async fn test_mcp_http_api_endpoints() {
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use http_body_util::BodyExt;
    use indian_legal_engine::api::create_router_with_economy;
    use indian_legal_engine::api::economy_routes::EconomyState;
    use indian_legal_engine::economy::{ApiMeterEngine, ClerkAuthVerifier, EconomyLedger, PaymentSlotRegistry};
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));
    if let Ok(conn) = tools.get_connection() {
        let _ = EconomyLedger::init_schema(&conn);
    }
    let state = EconomyState {
        tools,
        clerk: Arc::new(ClerkAuthVerifier::from_env()),
        slots: Arc::new(PaymentSlotRegistry::from_env()),
        meter: Arc::new(ApiMeterEngine::with_require_api_key(false)),
    };
    let app = create_router_with_economy(state);

    // 1. GET /mcp discovery JSON
    let req = Request::builder()
        .method(Method::GET)
        .uri("/mcp")
        .body(Body::empty())
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let meta: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(meta["name"], "mcp-indian-law");
    assert_eq!(meta["transport"], "streamable-http");
    assert!(meta["tools"].as_array().unwrap().len() >= 6);

    // 2. POST /mcp initialize
    let init_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {}
    });
    let req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(init_payload.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let init_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(init_json["result"]["serverInfo"]["name"], "mcp-indian-law");

    // 3. POST /mcp notifications/initialized -> 202 Accepted
    let notif_payload = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    });
    let req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(notif_payload.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::ACCEPTED);

    // 4. POST /api/v1/mcp tools/call -> search_statutes
    let call_payload = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "search_statutes",
            "arguments": { "query": "cheating property" }
        }
    });
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(call_payload.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let call_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let content_text = call_json["result"]["content"][0]["text"].as_str().unwrap();
    assert!(content_text.contains("318") || content_text.contains("420"));
    assert!(content_text.contains("Cheating"));

    // 5. POST /mcp batch JSON-RPC
    let batch_payload = json!([
        { "jsonrpc": "2.0", "id": 10, "method": "ping" },
        { "jsonrpc": "2.0", "id": 11, "method": "tools/list" }
    ]);
    let req = Request::builder()
        .method(Method::POST)
        .uri("/mcp")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(batch_payload.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    let batch_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let arr = batch_json.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["id"], 10);
    assert!(arr[1]["result"]["tools"].as_array().unwrap().len() >= 6);

    // 6. DELETE /mcp -> 204 No Content
    let req = Request::builder()
        .method(Method::DELETE)
        .uri("/mcp")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn test_unauthenticated_requests_rejected_by_default() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use indian_legal_engine::api::create_router;
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));
    let app = create_router(tools);

    let req = Request::builder()
        .uri("/api/v1/search?q=murder")
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[test]
fn test_lawyer_feedback_regressions() {
    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = LegalMCPTools::new(&db_path, &kb_dir).expect("tools init");

    // 1. Resolve IPC 420 -> repealed + BNS 318(4)
    let res_420 = tools.resolve_citation("IPC 420");
    assert_eq!(res_420["repealed"], true);
    assert_eq!(res_420["successor_citations"][0]["section_number"], "318");
    assert_eq!(res_420["successor_citations"][0]["subsection"], "4");

    // 2. IPC, CrPC, Evidence Act, and Constitution are present and readable
    let ipc_420 = tools.get_section("ipc", "420");
    assert!(ipc_420["content"].as_str().unwrap().contains("Cheating"));

    let crpc_438 = tools.get_section("crpc", "438");
    assert!(crpc_438["content"].as_str().unwrap().contains("apprehending arrest"));

    let iea_65b = tools.get_section("iea", "65B");
    assert!(iea_65b["content"].as_str().unwrap().contains("electronic records"));

    let coi_idx = tools.get_act_outline("constitution");
    assert!(coi_idx["outline"].as_str().unwrap().contains("Constitution of India"));

    // 3. Synonym & FTS5 search: "cheque bounce", "498a", "anticipatory bail"
    let s_cheque = tools.search_statutes("cheque bounce", None, None, None, 5);
    let cheque_hits = s_cheque["results"].as_array().unwrap();
    assert!(cheque_hits.iter().any(|r| r["section_number"] == "138"));

    let s_498a = tools.search_statutes("498a", None, None, None, 5);
    let hits_498a = s_498a["results"].as_array().unwrap();
    assert!(hits_498a.iter().any(|r| r["section_number"] == "85" || r["section_number"] == "498A"));

    let s_bail = tools.search_statutes("anticipatory bail", None, None, None, 5);
    let bail_hits = s_bail["results"].as_array().unwrap();
    assert!(bail_hits.iter().any(|r| r["section_number"] == "482" || r["section_number"] == "438"));

    // 4. Arbitration s.11, IBC s.7, and full multi-line provisos in NI Act s.138
    let arb_11 = tools.get_section("IN-ACT-1996-arbitration-and-conciliation-act-1996", "11");
    assert!(arb_11["content"].as_str().unwrap().contains("Appointment of arbitrators"));

    let ibc_7 = tools.get_section("IN-ACT-2016-insolvency-and-bankruptcy-code-2016", "7");
    assert!(ibc_7["content"].as_str().unwrap().contains("financial creditor"));

    let ni_138 = tools.get_section("ni act", "138");
    let ni_text = ni_138["content"].as_str().unwrap();
    assert!(ni_text.contains("## Provisos"));
    assert!(ni_text.contains("within fifteen days"));

    // 5. Cognizable / bailable flags on Murder (BNS 103)
    let s_murder = tools.search_statutes("Punishment for murder", Some("bns"), None, None, 5);
    let murder_hits = s_murder["results"].as_array().unwrap();
    let bns_103 = murder_hits.iter().find(|r| r["section_number"] == "103").expect("BNS 103 in results");
    assert_eq!(bns_103["cognizable"], true);
    assert_eq!(bns_103["bailable"], false);
}

#[test]
fn test_dec_2026_report_accuracy_regressions() {
    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = LegalMCPTools::new(&db_path, &kb_dir).expect("MCP tools initialized");

    // Issue #1: Repealed law must not outrank in_force law
    for query in ["cheating", "sedition", "robbery"] {
        let res = tools.search_statutes(query, None, None, None, 5);
        let hits = res["results"].as_array().unwrap();
        assert!(!hits.is_empty(), "Expected results for '{}'", query);
        assert_eq!(
            hits[0]["status"], "in_force",
            "Top hit for '{}' should be in_force, got {:?}",
            query, hits[0]
        );
    }

    // Issue #2: Fuzzy (SymSpell), legal synonyms, and Hindi matching
    let murdr = tools.search_statutes("murdr", None, None, None, 5);
    assert!(!murdr["results"].as_array().unwrap().is_empty(), "murdr should match via SymSpell");

    let lynch = tools.search_statutes("mob lynching", None, None, None, 5);
    assert!(
        lynch["results"].as_array().unwrap().iter().any(|r| r["section_number"] == "103"),
        "mob lynching should surface BNS 103"
    );

    let quash = tools.search_statutes("quashing of FIR", None, None, None, 5);
    assert!(
        quash["results"].as_array().unwrap().iter().any(|r| r["section_number"] == "528"),
        "quashing of FIR should surface BNSS 528"
    );

    let dying = tools.search_statutes("dying declaration", None, None, None, 5);
    assert!(!dying["results"].as_array().unwrap().is_empty(), "dying declaration should return results");

    let hit_run = tools.search_statutes("hit and run", None, None, None, 5);
    assert!(
        hit_run["results"].as_array().unwrap().iter().any(|r| r["section_number"] == "106"),
        "hit and run should surface BNS 106"
    );

    let hindi = tools.search_statutes("हत्या की सजा", None, None, None, 5);
    assert!(!hindi["results"].as_array().unwrap().is_empty(), "Hindi murder query should return results");

    // Issue #3: Junk & missing sections fixed
    let rti_7 = tools.get_section("rti", "7");
    let rti_7_text = rti_7["content"].as_str().unwrap();
    assert!(rti_7_text.contains("Disposal of request"));
    assert!(rti_7_text.contains("thirty days"));

    let rti_8 = tools.get_section("rti", "8");
    assert!(rti_8["content"].as_str().unwrap().contains("Exemption from disclosure"));

    let bnss_528 = tools.get_section("bnss", "528");
    assert!(!bnss_528["content"].as_str().unwrap().contains("javascript:fnOpenLinkPopUp"));

    let arb_29a = tools.get_section("arbitration act", "29A");
    assert!(arb_29a["content"].as_str().unwrap().to_lowercase().contains("twelve months"));

    let it_66a = tools.get_section("it act", "66A");
    assert!(it_66a["content"].as_str().unwrap().contains("struck_down"));

    // Issue #4: Companies Act, 2013 present (241, 135, search)
    let comp_241 = tools.get_section("companies act", "241");
    assert!(comp_241["error"].is_null(), "Companies Act 241 should exist");
    let comp_135 = tools.get_section("companies act", "135");
    assert!(comp_135["error"].is_null(), "Companies Act 135 should exist");
    let opp = tools.search_statutes("oppression and mismanagement", None, None, None, 5);
    assert!(
        opp["results"].as_array().unwrap().iter().any(|r| r["section_number"] == "241"),
        "oppression and mismanagement should return Companies Act 241"
    );

    // Issue #5: Cognizable / bailable flags (BNS 72, BNS 74, IPC 385)
    let bns_72 = tools.search_statutes("S. 72 BNS", None, None, None, 1);
    let bns_72_hit = &bns_72["results"].as_array().unwrap()[0];
    assert_eq!(bns_72_hit["cognizable"], true);
    assert_eq!(bns_72_hit["bailable"], true);
    // Issue #10: Exact-citation result must have non-empty snippet
    assert!(!bns_72_hit["snippet"].as_str().unwrap().is_empty());

    let bns_74 = tools.search_statutes("BNS 74", None, None, None, 1);
    let bns_74_hit = &bns_74["results"].as_array().unwrap()[0];
    assert_eq!(bns_74_hit["cognizable"], true);
    assert_eq!(bns_74_hit["bailable"], false);

    let ipc_385 = tools.search_statutes("IPC 385", None, None, None, 1);
    let ipc_385_hit = &ipc_385["results"].as_array().unwrap()[0];
    assert_eq!(ipc_385_hit["cognizable"], true);
    assert_eq!(ipc_385_hit["bailable"], true);

    // Issue #6: Converter edge cases
    let dotted = tools.resolve_citation("302 I.P.C.");
    assert_eq!(dotted["canonical_id"], "IN-ACT-1860-45-SEC-302");
    assert_eq!(dotted["successor_citations"][0]["section_number"], "103");

    let missing_ipc = tools.resolve_citation("IPC 9999");
    assert_eq!(missing_ipc["not_found"], true);

    // Issue #7: Metadata enacted_date & commenced_date (not YYYY-01-01)
    let bns_103 = tools.get_section("bns", "103");
    let bns_103_text = bns_103["content"].as_str().unwrap();
    assert!(bns_103_text.contains("enacted_date: 2023-12-25"));
    assert!(bns_103_text.contains("commenced_date: 2024-07-01"));

    // Issue #9: Act ID consistency (POSH IN-ACT-2013-14 works on both resolve and sections)
    let posh_res = tools.resolve_citation("POSH 4");
    assert_eq!(posh_res["act_id"], "IN-ACT-2013-14");
    let posh_sec = tools.get_section("IN-ACT-2013-14", "4");
    assert!(posh_sec["error"].is_null(), "IN-ACT-2013-14 should work on get_section");
}

#[tokio::test]
async fn test_dec_2026_report_http_robustness() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use indian_legal_engine::api::create_router_with_economy;
    use indian_legal_engine::api::economy_routes::EconomyState;
    use indian_legal_engine::economy::{ApiMeterEngine, ClerkAuthVerifier, EconomyLedger, PaymentSlotRegistry};
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));
    if let Ok(conn) = tools.get_connection() {
        let _ = EconomyLedger::init_schema(&conn);
    }
    let state = EconomyState {
        tools,
        clerk: Arc::new(ClerkAuthVerifier::from_env()),
        slots: Arc::new(PaymentSlotRegistry::from_env()),
        meter: Arc::new(ApiMeterEngine::with_require_api_key(false)),
    };
    let app = create_router_with_economy(state);

    // 1. Empty query -> 400 JSON
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/api/v1/search?q=").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body: serde_json::Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["code"], "EMPTY_QUERY");

    // 2. limit=-1 -> 400 JSON (not raw text)
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/api/v1/search?q=murder&limit=-1").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body: serde_json::Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["code"], "INVALID_LIMIT");

    // 3. limit=1000 -> capped at <= 50
    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/api/v1/search?q=murder&limit=1000").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(body["count"].as_u64().unwrap() <= 50);

    // 4. Malformed FTS operators -> sanitized 200 (no SQLite engine error) or 400 JSON
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/search?q=theft%20OR%20(bail%20NEAR*")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let body: serde_json::Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(status == StatusCode::OK || status == StatusCode::BAD_REQUEST);
    assert!(!body.to_string().contains("fts5: syntax error"));

    // 5. Missing section 404 must NOT expose expected_path
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/statutes/IN-ACT-2023-45/sections/9999")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let body: serde_json::Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(body.get("expected_path").is_none());

    // 6. Non-existent resolve -> 404 JSON
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/resolve?citation=IPC%209999")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}
