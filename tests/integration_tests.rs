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
    assert!(content_text.contains("Section 318") || content_text.contains("318"));
    assert!(content_text.contains("Cheating"));
}

#[tokio::test]
async fn test_pdf_endpoint_and_fallback() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use indian_legal_engine::api::create_router;
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));

    let app = create_router(tools);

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
    use indian_legal_engine::api::create_router;
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));
    let app = create_router(tools);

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
    use indian_legal_engine::api::create_router;
    use std::sync::Arc;
    use tower::ServiceExt;

    let db_path = PathBuf::from("data/statutes.db");
    let kb_dir = PathBuf::from("knowledge-base");
    let tools = Arc::new(LegalMCPTools::new(&db_path, &kb_dir).expect("tools init"));
    let app = create_router(tools);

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
