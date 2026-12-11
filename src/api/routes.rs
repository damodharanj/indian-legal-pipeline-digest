use crate::api::economy_routes::{economy_router, meter_middleware, EconomyState};
use crate::api::feed::handle_rss_feed;
use crate::crawler::client::IndiaCodeClient;
use crate::mcp::tools::LegalMCPTools;
use crate::mcp::MCPServer;
use axum::{
    body::Bytes,
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures_util::stream;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tower_http::cors::CorsLayer;

#[derive(Deserialize)]
pub struct BatchCompileParams {
    pub limit: Option<usize>,
    pub concurrency: Option<usize>,
}

const DASHBOARD_HTML: &str = include_str!("dashboard.html");
const PORTAL_HTML: &str = include_str!("portal.html");

#[derive(Deserialize)]
pub struct SearchQueryParams {
    pub q: String,
    pub act_id: Option<String>,
    pub cognizable: Option<bool>,
    pub bailable: Option<bool>,
    pub limit: Option<i64>,
}

#[derive(Deserialize)]
pub struct ResolveQueryParams {
    pub citation: String,
}

#[derive(Deserialize)]
pub struct ActsQueryParams {
    pub page: Option<usize>,
    pub limit: Option<usize>,
    pub search: Option<String>,
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub struct BatchDownloadParams {
    pub limit: Option<usize>,
    pub concurrency: Option<usize>,
    pub fix_hindi: Option<bool>,
}

#[derive(Deserialize)]
pub struct CatalogSyncParams {
    pub max_pages: Option<usize>,
}

pub fn create_router(tools: Arc<LegalMCPTools>) -> Router {
    let economy_state = EconomyState::from_env(tools);
    create_router_with_economy(economy_state)
}

pub fn create_router_with_economy(economy_state: EconomyState) -> Router {
    let tools = economy_state.tools.clone();

    let metered_routes = Router::new()
        .route("/api/v1/search", get(handle_search))
        .route("/api/v1/pilot/feedback", post(handle_pilot_feedback))
        .route("/api/v1/statutes/:act_id/sections/:sec_id", get(handle_get_section))
        .route("/api/v1/statutes/:act_id/outline", get(handle_get_outline))
        .route("/api/v1/resolve", get(handle_resolve))
        .route("/api/v1/pdfs/:filename", get(handle_get_pdf))
        .route("/api/v1/sync/pdf/:uuid", get(handle_get_pdf_by_uuid))
        .route("/api/v1/okf/sections/:act_slug", get(handle_list_okf_sections))
        .route("/api/v1/okf/graph/:act_slug", get(handle_get_okf_graph))
        .route("/api/v1/okf/corpus-graph", get(handle_get_corpus_graph))
        .route(
            "/mcp",
            post(handle_mcp_post)
                .get(handle_mcp_get)
                .delete(handle_mcp_delete),
        )
        .route(
            "/api/v1/mcp",
            post(handle_mcp_post)
                .get(handle_mcp_get)
                .delete(handle_mcp_delete),
        )
        .layer(axum::middleware::from_fn_with_state(
            economy_state.clone(),
            meter_middleware,
        ))
        .with_state(tools.clone());

    let internal_mutation_routes = Router::new()
        .route("/api/v1/sync/download/:uuid", post(handle_download_single))
        .route("/api/v1/sync/batch", post(handle_download_batch))
        .route("/api/v1/sync/catalog", post(handle_sync_catalog))
        .route("/api/v1/okf/compile/:uuid", post(handle_compile_single_okf))
        .route("/api/v1/okf/compile-batch", post(handle_compile_batch_okf))
        .layer(axum::middleware::from_fn(internal_admin_middleware))
        .with_state(tools.clone());

    let core_routes = Router::new()
        // Public Developer API Portal (End Product)
        .route("/", get(handle_api_portal))
        .route("/portal", get(handle_api_portal))
        .route("/portal/keys", get(handle_api_portal))
        .route("/portal/usage", get(handle_api_portal))
        .route("/portal/plans", get(handle_api_portal))
        .route("/portal/playground", get(handle_api_portal))
        .route("/keys", get(handle_api_portal))
        .route("/usage", get(handle_api_portal))
        .route("/plans", get(handle_api_portal))
        .route("/billing", get(handle_api_portal))
        .route("/playground", get(handle_api_portal))
        .route("/dashboard", get(handle_api_portal))
        .route("/dashboard/keys", get(handle_api_portal))
        .route("/dashboard/usage", get(handle_api_portal))
        .route("/dashboard/plans", get(handle_api_portal))
        .route("/dashboard/playground", get(handle_api_portal))

        // Internal Legislative Sync & Ingestion Board
        .route("/admin", get(handle_sync_board))
        .route("/admin/dashboard", get(handle_sync_board))
        .route("/admin/playground", get(handle_sync_board))
        .route("/sync", get(handle_sync_board))
        .route("/sync/dashboard", get(handle_sync_board))
        .route("/sync/playground", get(handle_sync_board))

        // Health & verification
        .route("/api/v1/health", get(handle_health))
        .route("/api/v1/verify", get(handle_verify_system))
        .route("/api/v1/skill", get(handle_skill_md))
        .route("/api/v1/skill.md", get(handle_skill_md))
        .route("/skill.md", get(handle_skill_md))

        // Internal Sync Board read-only status & acts ledger
        .route("/api/v1/sync/status", get(handle_sync_status))
        .route("/api/v1/sync/acts", get(handle_list_acts))

        // RSS / Atom syndication
        .route("/api/v1/feed.rss", get(handle_rss_feed))
        .route("/api/v1/feed.atom", get(handle_rss_feed))
        .with_state(tools);

    Router::new()
        .merge(metered_routes)
        .merge(internal_mutation_routes)
        .merge(core_routes)
        .merge(economy_router(economy_state))
        .layer(CorsLayer::permissive())
}

async fn handle_api_portal() -> impl IntoResponse {
    Html(PORTAL_HTML)
}

async fn handle_sync_board() -> impl IntoResponse {
    Html(DASHBOARD_HTML.replace(
        "</head>",
        "<script>window.__APP_MODE__ = 'sync';</script></head>",
    ))
}

async fn internal_admin_middleware(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if let Ok(secret) = std::env::var("ADMIN_SECRET") {
        let secret = secret.trim();
        if !secret.is_empty() {
            let provided = req
                .headers()
                .get("x-admin-secret")
                .and_then(|v| v.to_str().ok())
                .or_else(|| {
                    req.headers()
                        .get(header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.strip_prefix("Bearer "))
                });

            if provided != Some(secret) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "error": "Internal sync endpoint requires valid X-Admin-Secret",
                        "code": "INTERNAL_ADMIN_ONLY"
                    })),
                )
                    .into_response();
            }
        }
    }
    next.run(req).await
}

async fn handle_sync_status(State(tools): State<Arc<LegalMCPTools>>) -> impl IntoResponse {
    let mut res = tools.get_sync_status();

    // Enrich with global India Code repository macro counts
    let client = IndiaCodeClient::new();
    let global_stats = client.fetch_global_repository_stats().await.unwrap_or(
        crate::crawler::client::GlobalRepoStats {
            total_elements: 132066,
            central_acts: 848,
            central_rules: 3120,
            central_regulations: 1354,
            central_notifications: 7340,
            central_ordinances: 258,
            repealed_acts: 4633,
            state_and_ut_items: 114513,
        }
    );

    if let Some(obj) = res.as_object_mut() {
        obj.insert("global_repository".to_string(), json!(global_stats));
    }

    Json(res)
}

async fn handle_list_acts(
    State(tools): State<Arc<LegalMCPTools>>,
    Query(params): Query<ActsQueryParams>,
) -> impl IntoResponse {
    let page = params.page.unwrap_or(0);
    let limit = params.limit.unwrap_or(25);
    let search = params.search.as_deref();
    let status = params.status.as_deref();

    match tools.query_sync_board(search, status, page, limit) {
        Ok((acts, total)) => Json(json!({
            "acts": acts,
            "total": total,
            "page": page,
            "limit": limit,
        })),
        Err(e) => Json(json!({ "error": e, "acts": [], "total": 0 })),
    }
}

async fn handle_get_pdf(
    State(tools): State<Arc<LegalMCPTools>>,
    AxumPath(filename): AxumPath<String>,
) -> impl IntoResponse {
    // Sanitize filename against directory traversal
    let safe_filename = std::path::Path::new(&filename)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("")
        .to_string();

    if safe_filename.is_empty() {
        return (StatusCode::BAD_REQUEST, "Invalid PDF filename or identifier").into_response();
    }

    // 1. Direct file lookup in data/raw/pdfs
    let direct_path = PathBuf::from("data/raw/pdfs").join(&safe_filename);
    if direct_path.exists() && direct_path.is_file() {
        return serve_pdf_file(&direct_path, &safe_filename).await.into_response();
    }

    // 1b. Direct file lookup with .pdf appended
    let with_ext = PathBuf::from("data/raw/pdfs").join(format!("{}.pdf", safe_filename));
    if with_ext.exists() && with_ext.is_file() {
        return serve_pdf_file(&with_ext, &safe_filename).await.into_response();
    }

    // 2. Query crawler_sync_board by act_uuid, pdf_filename, or pdf_local_path
    // Note: ensure rusqlite::Connection is NOT held across an .await point
    let db_resolved_path: Option<PathBuf> = if let Ok(conn) = tools.get_connection() {
        let clean_id = safe_filename.strip_suffix(".pdf").unwrap_or(&safe_filename);
        let mut resolved: Option<PathBuf> = None;
        if let Ok(mut stmt) = conn.prepare(
            "SELECT pdf_local_path FROM crawler_sync_board
             WHERE act_uuid = ?1 
                OR act_uuid = ?2
                OR pdf_filename = ?1
                OR pdf_filename = ?2
                OR pdf_local_path LIKE ?3
             LIMIT 1",
        ) {
            let row = stmt
                .query_row(
                    params![
                        &safe_filename,
                        clean_id,
                        &format!("%/{}", safe_filename),
                    ],
                    |r| {
                        let local_path: Option<String> = r.get(0)?;
                        Ok(local_path)
                    },
                )
                .ok()
                .flatten();

            if let Some(local_path) = row {
                let p = PathBuf::from(&local_path);
                if p.exists() && p.is_file() {
                    resolved = Some(p);
                } else if let Some(base) = p.file_name() {
                    let alt = PathBuf::from("data/raw/pdfs").join(base);
                    if alt.exists() && alt.is_file() {
                        resolved = Some(alt);
                    }
                }
            }
        }
        resolved
    } else {
        None
    };

    if let Some(p) = db_resolved_path {
        return serve_pdf_file(&p, &safe_filename).await.into_response();
    }

    // 3. Fallback: fuzzy match in data/raw/pdfs by stem
    let clean_stem = safe_filename.strip_suffix(".pdf").unwrap_or(&safe_filename).to_lowercase();
    let mut fuzzy_matched: Option<PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir("data/raw/pdfs") {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("pdf") {
                if let Some(name) = path.file_stem().and_then(|n| n.to_str()) {
                    let stem_lower = name.to_lowercase();
                    if stem_lower == clean_stem
                        || stem_lower.ends_with(&clean_stem)
                        || clean_stem.ends_with(&stem_lower)
                        || stem_lower.contains(&clean_stem)
                    {
                        fuzzy_matched = Some(path);
                        break;
                    }
                }
            }
        }
    }

    if let Some(p) = fuzzy_matched {
        return serve_pdf_file(&p, &safe_filename).await.into_response();
    }

    (StatusCode::NOT_FOUND, "PDF not found for requested enactment").into_response()
}

async fn handle_get_pdf_by_uuid(
    State(tools): State<Arc<LegalMCPTools>>,
    AxumPath(uuid): AxumPath<String>,
) -> impl IntoResponse {
    handle_get_pdf(State(tools), AxumPath(uuid)).await
}

async fn serve_pdf_file(pdf_path: &Path, display_name: &str) -> Response {
    match tokio::fs::read(pdf_path).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "application/pdf"),
                (
                    header::CONTENT_DISPOSITION,
                    &format!("inline; filename=\"{}\"", display_name),
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Failed to read PDF: {}", e),
        )
            .into_response(),
    }
}

async fn handle_download_single(
    State(tools): State<Arc<LegalMCPTools>>,
    AxumPath(uuid): AxumPath<String>,
) -> impl IntoResponse {
    let conn = match tools.get_connection() {
        Ok(c) => Arc::new(Mutex::new(c)),
        Err(e) => return Json(json!({ "error": format!("DB connection error: {}", e) })),
    };

    let client = IndiaCodeClient::new();
    let out_dir = PathBuf::from("data/raw/pdfs");

    match crate::crawler::downloader::PdfDownloader::download_single(conn, &client, &out_dir, &uuid).await {
        Ok(record) => Json(json!({ "status": "success", "act": record })),
        Err(e) => Json(json!({ "status": "failed", "error": e.to_string() })),
    }
}

async fn handle_download_batch(
    State(tools): State<Arc<LegalMCPTools>>,
    Query(params): Query<BatchDownloadParams>,
) -> impl IntoResponse {
    let limit = params.limit.unwrap_or(10);
    let concurrency = params.concurrency.unwrap_or(2);

    let conn = match tools.get_connection() {
        Ok(c) => Arc::new(Mutex::new(c)),
        Err(e) => return Json(json!({ "error": format!("DB connection error: {}", e) })),
    };

    let client = IndiaCodeClient::new();
    let out_dir = PathBuf::from("data/raw/pdfs");

    let result = if params.fix_hindi.unwrap_or(false) {
        crate::crawler::fix_hindi_pdf_downloads(conn, &client, &out_dir, limit, concurrency).await
    } else {
        crate::crawler::download_pending_pdfs(conn, &client, &out_dir, limit, concurrency).await
    };

    match result {
        Ok(rep) => Json(json!({
            "status": "success",
            "attempted": rep.total_attempted,
            "successful": rep.successful,
            "failed": rep.failed,
            "bytes_downloaded": rep.bytes_downloaded,
        })),
        Err(e) => Json(json!({ "status": "failed", "error": e.to_string() })),
    }
}

async fn handle_sync_catalog(
    State(tools): State<Arc<LegalMCPTools>>,
    Query(params): Query<CatalogSyncParams>,
) -> impl IntoResponse {
    let conn = match tools.get_connection() {
        Ok(c) => Arc::new(Mutex::new(c)),
        Err(e) => return Json(json!({ "error": format!("DB connection error: {}", e) })),
    };

    let client = IndiaCodeClient::new();
    match crate::crawler::sync_catalog(conn, &client, params.max_pages).await {
        Ok(count) => Json(json!({ "status": "success", "synced": count })),
        Err(e) => Json(json!({ "status": "failed", "error": e.to_string() })),
    }
}

async fn handle_search(
    State(tools): State<Arc<LegalMCPTools>>,
    query_res: Result<Query<SearchQueryParams>, axum::extract::rejection::QueryRejection>,
) -> impl IntoResponse {
    let Query(params) = match query_res {
        Ok(q) => q,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "error": format!("Invalid query parameters: {}", e.body_text()),
                    "code": "INVALID_PARAMETER"
                })),
            );
        }
    };

    if params.q.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "Query parameter 'q' must not be empty",
                "code": "EMPTY_QUERY"
            })),
        );
    }

    let raw_limit = params.limit.unwrap_or(10);
    if raw_limit <= 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "Query parameter 'limit' must be a positive integer",
                "code": "INVALID_LIMIT"
            })),
        );
    }
    let limit = (raw_limit as usize).min(50);

    let started = std::time::Instant::now();
    let res = tools.search_statutes(
        &params.q,
        params.act_id.as_deref(),
        params.cognizable,
        params.bailable,
        limit,
    );
    let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
    if res.get("error").is_some() {
        (StatusCode::BAD_REQUEST, Json(res))
    } else {
        if let Some(arr) = res.get("results").and_then(|v| v.as_array()) {
            let parsed: Vec<crate::search::indexer::SearchResult> = arr
                .iter()
                .filter_map(|item| serde_json::from_value(item.clone()).ok())
                .collect();
            crate::search::telemetry::log_pilot_query_if_enabled(&params.q, latency_ms, &parsed);
        }
        (StatusCode::OK, Json(res))
    }
}

async fn handle_pilot_feedback(
    Json(payload): Json<crate::search::telemetry::PilotFeedbackInput>,
) -> impl IntoResponse {
    match crate::search::telemetry::record_pilot_feedback(payload) {
        Ok(rec) => (
            StatusCode::OK,
            Json(json!({ "status": "recorded", "feedback": rec })),
        ),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e, "code": "INVALID_FEEDBACK" })),
        ),
    }
}

async fn handle_get_section(
    State(tools): State<Arc<LegalMCPTools>>,
    AxumPath((act_id, sec_id)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    let res = tools.get_section(&act_id, &sec_id);
    if res.get("error").is_some() {
        (StatusCode::NOT_FOUND, Json(res))
    } else {
        (StatusCode::OK, Json(res))
    }
}

async fn handle_get_outline(
    State(tools): State<Arc<LegalMCPTools>>,
    AxumPath(act_id): AxumPath<String>,
) -> impl IntoResponse {
    let res = tools.get_act_outline(&act_id);
    if res.get("error").is_some() {
        (StatusCode::NOT_FOUND, Json(res))
    } else {
        (StatusCode::OK, Json(res))
    }
}

async fn handle_resolve(
    State(tools): State<Arc<LegalMCPTools>>,
    query_res: Result<Query<ResolveQueryParams>, axum::extract::rejection::QueryRejection>,
) -> impl IntoResponse {
    let Query(params) = match query_res {
        Ok(q) => q,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "error": format!("Invalid query parameters: {}", e.body_text()),
                    "code": "INVALID_PARAMETER"
                })),
            );
        }
    };
    if params.citation.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "Query parameter 'citation' must not be empty",
                "code": "EMPTY_CITATION"
            })),
        );
    }
    let res = tools.resolve_citation(&params.citation);
    if res.get("not_found").and_then(|v| v.as_bool()).unwrap_or(false) {
        (StatusCode::NOT_FOUND, Json(res))
    } else if res.get("error").is_some() {
        (StatusCode::BAD_REQUEST, Json(res))
    } else {
        (StatusCode::OK, Json(res))
    }
}

async fn handle_health() -> impl IntoResponse {
    Json(json!({
        "status": "healthy",
        "service": "indian-legal-engine",
        "version": "0.1.0"
    }))
}

async fn handle_verify_system(
    State(tools): State<Arc<LegalMCPTools>>,
) -> impl IntoResponse {
    let kb_dir = PathBuf::from("knowledge-base");
    let db_path = PathBuf::from("data/statutes.db");
    let report = crate::verify::run_system_verification(&tools, &kb_dir, &db_path);
    Json(report)
}

// ─── OKF Compilation Handlers ─────────────────────────────────────────────────

async fn handle_compile_single_okf(
    State(tools): State<Arc<LegalMCPTools>>,
    AxumPath(uuid): AxumPath<String>,
) -> impl IntoResponse {
    let conn = match tools.get_connection() {
        Ok(c) => Arc::new(Mutex::new(c)),
        Err(e) => return Json(json!({ "error": format!("DB connection error: {}", e) })),
    };

    // Fetch the specific record
    let record = {
        let guard = conn.lock().await;
        crate::crawler::ledger::get_pending_compilations(&guard, 9999)
            .ok()
            .and_then(|records| records.into_iter().find(|r| r.act_uuid == uuid))
    };

    let record = match record {
        Some(r) => r,
        None => return Json(json!({ "error": "Act not found or not in 'downloaded' status" })),
    };

    let client = reqwest::Client::builder()
        .user_agent("IndiaCodeOKFEngine/0.1")
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .unwrap();

    let kb_dir = PathBuf::from("knowledge-base");
    let db_path = PathBuf::from("data/statutes.db");

    match crate::compiler::compile_act_to_okf(&record, &client, &kb_dir, &db_path).await {
        Ok(secs) => Json(json!({
            "status": "success",
            "act_uuid": uuid,
            "title": record.title,
            "sections_compiled": secs,
        })),
        Err(e) => Json(json!({ "status": "failed", "error": e.to_string() })),
    }
}

async fn handle_compile_batch_okf(
    State(tools): State<Arc<LegalMCPTools>>,
    Query(params): Query<BatchCompileParams>,
) -> impl IntoResponse {
    let limit = params.limit.unwrap_or(50);
    let concurrency = params.concurrency.unwrap_or(4).min(8);

    let conn = match tools.get_connection() {
        Ok(c) => Arc::new(Mutex::new(c)),
        Err(e) => return Json(json!({ "error": format!("DB connection error: {}", e) })),
    };

    let engine = match crate::search::indexer::LegalSearchEngine::new("data/statutes.db") {
        Ok(e) => e,
        Err(e) => return Json(json!({ "error": format!("Engine error: {}", e) })),
    };

    let client = reqwest::Client::builder()
        .user_agent("IndiaCodeOKFEngine/0.1")
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .unwrap();

    let kb_dir = PathBuf::from("knowledge-base");

    match crate::compiler::compile_pending_okf(conn, &client, &kb_dir, &engine, limit, concurrency).await {
        Ok(report) => Json(json!({
            "status": "success",
            "attempted": report.attempted,
            "successful": report.successful,
            "failed": report.failed,
            "total_sections": report.total_sections,
        })),
        Err(e) => Json(json!({ "status": "failed", "error": e.to_string() })),
    }
}

fn resolve_act_dir(tools: &LegalMCPTools, act_identifier: &str) -> Option<PathBuf> {
    let safe_slug = act_identifier
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
        .to_lowercase();

    let kb_base = PathBuf::from("knowledge-base").join("central-acts");

    // 1. Direct directory match
    let direct = kb_base.join(&safe_slug);
    if direct.join("sections").exists() || direct.join("index.md").exists() {
        return Some(direct);
    }

    // 2. Database lookup in crawler_sync_board
    if let Ok(conn) = tools.get_connection() {
        let stmt = conn
            .prepare(
                "SELECT okf_dir FROM crawler_sync_board 
                 WHERE act_uuid = ?1 
                    OR okf_dir LIKE ?2 
                    OR title LIKE ?3 
                 LIMIT 1",
            )
            .ok();

        if let Some(mut stmt) = stmt {
            let row = stmt
                .query_row(
                    params![
                        &safe_slug,
                        &format!("%/{}", safe_slug),
                        &format!("%{}%", safe_slug),
                    ],
                    |r| {
                        let okf_dir: Option<String> = r.get(0)?;
                        Ok(okf_dir)
                    },
                )
                .ok();

            if let Some(Some(okf_dir)) = row {
                let p = PathBuf::from(&okf_dir);
                if p.join("sections").exists() || p.exists() {
                    return Some(p);
                }
            }
        }
    }

    // 3. Scan knowledge-base/central-acts/ for matching suffix or substring
    if let Ok(entries) = std::fs::read_dir(&kb_base) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) {
                    let dir_lower = dir_name.to_lowercase();
                    if dir_lower == safe_slug
                        || dir_lower.ends_with(&format!("-{}", safe_slug))
                        || dir_lower.contains(&safe_slug)
                    {
                        if path.join("sections").exists() || path.join("index.md").exists() {
                            return Some(path);
                        }
                    }
                }
            }
        }
    }

    None
}

fn natural_section_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn extract_num_and_suffix(s: &str) -> (u64, String) {
        let clean = s.trim_start_matches("sec-").trim_end_matches(".md");
        let num_part: String = clean.chars().take_while(|c| c.is_ascii_digit()).collect();
        let suffix_part: String = clean.chars().skip_while(|c| c.is_ascii_digit()).collect();
        let num = num_part.parse::<u64>().unwrap_or(u64::MAX);
        (num, suffix_part)
    }

    let (num_a, suff_a) = extract_num_and_suffix(a);
    let (num_b, suff_b) = extract_num_and_suffix(b);

    num_a.cmp(&num_b).then_with(|| suff_a.cmp(&suff_b)).then_with(|| a.cmp(b))
}

async fn handle_list_okf_sections(
    State(tools): State<Arc<LegalMCPTools>>,
    AxumPath(act_slug): AxumPath<String>,
) -> impl IntoResponse {
    let act_dir = match resolve_act_dir(&tools, &act_slug) {
        Some(d) => d,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": format!("No OKF sections found for '{}'", act_slug) })),
            );
        }
    };

    let sections_dir = act_dir.join("sections");
    if !sections_dir.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("No sections directory in '{}'", act_dir.display()) })),
        );
    }

    let mut sections = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&sections_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("md") {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    sections.push(json!({
                        "file": path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                        "content": content,
                    }));
                }
            }
        }
    }

    sections.sort_by(|a, b| {
        let file_a = a["file"].as_str().unwrap_or("");
        let file_b = b["file"].as_str().unwrap_or("");
        natural_section_cmp(file_a, file_b)
    });

    let slug_str = act_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&act_slug);

    let index_file = act_dir.join("index.md");
    let index_markdown = if index_file.exists() {
        std::fs::read_to_string(&index_file).ok()
    } else {
        None
    };

    let mut act_uuid: Option<String> = None;
    let mut title: Option<String> = None;
    let mut pdf_filename: Option<String> = None;
    let mut pdf_url: Option<String> = None;

    if let Ok(conn) = tools.get_connection() {
        let dir_str = act_dir.to_string_lossy().to_string();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT act_uuid, title, pdf_filename, pdf_local_path FROM crawler_sync_board
             WHERE act_uuid = ?1 
                OR okf_dir = ?2 
                OR okf_dir LIKE ?3
                OR okf_dir LIKE ?4
             LIMIT 1",
        ) {
            let row = stmt
                .query_row(
                    params![
                        &act_slug,
                        &dir_str,
                        &format!("%/{}", slug_str),
                        &format!("%{}%", slug_str),
                    ],
                    |r| {
                        let u: String = r.get(0)?;
                        let t: String = r.get(1)?;
                        let pf: Option<String> = r.get(2)?;
                        let pl: Option<String> = r.get(3)?;
                        Ok((u, t, pf, pl))
                    },
                )
                .ok();

            if let Some((u, t, pf, pl)) = row {
                let resolved_pdf = pl
                    .as_ref()
                    .and_then(|p| Path::new(p).file_name().and_then(|f| f.to_str()).map(|s| s.to_string()))
                    .or(pf)
                    .unwrap_or_else(|| format!("{}.pdf", u));
                pdf_url = Some(format!("/api/v1/pdfs/{}", resolved_pdf));
                pdf_filename = Some(resolved_pdf);
                act_uuid = Some(u);
                title = Some(t);
            }
        }
    }

    (
        StatusCode::OK,
        Json(json!({
            "act_slug": slug_str,
            "act_uuid": act_uuid,
            "title": title,
            "pdf_filename": pdf_filename,
            "pdf_url": pdf_url,
            "index_markdown": index_markdown,
            "sections_count": sections.len(),
            "sections": sections,
        })),
    )
}

async fn handle_get_okf_graph(
    State(tools): State<Arc<LegalMCPTools>>,
    AxumPath(act_slug): AxumPath<String>,
) -> impl IntoResponse {
    let act_dir = match resolve_act_dir(&tools, &act_slug) {
        Some(d) => d,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": format!("Act '{}' not found", act_slug) })),
            );
        }
    };

    let slug_str = act_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&act_slug)
        .to_string();

    // Read index.md if present
    let mut act_title = slug_str.clone();
    let mut enacted_year = 2024u32;
    let index_path = act_dir.join("index.md");
    if let Ok(content) = std::fs::read_to_string(&index_path) {
        if let Some(fm) = content.strip_prefix("---\n").and_then(|s| s.split("---\n").next()) {
            for line in fm.lines() {
                if let Some(t) = line.strip_prefix("title: ") {
                    act_title = t.trim().trim_matches('"').to_string();
                } else if let Some(y) = line.strip_prefix("year: ") {
                    if let Ok(yr) = y.trim().parse::<u32>() {
                        enacted_year = yr;
                    }
                }
            }
        }
    }

    let sections_dir = act_dir.join("sections");
    let mut nodes: Vec<serde_json::Value> = Vec::new();
    let mut links: Vec<serde_json::Value> = Vec::new();
    let mut chapters = std::collections::BTreeSet::new();

    let root_id = format!("act:{}", slug_str);
    nodes.push(json!({
        "id": root_id,
        "name": act_title,
        "type": "act",
        "group": "act",
        "val": 35,
        "year": enacted_year,
    }));

    if sections_dir.exists() {
        let mut section_files: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&sections_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("md") {
                    section_files.push(p);
                }
            }
        }

        section_files.sort_by(|a, b| {
            let name_a = a.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let name_b = b.file_name().and_then(|n| n.to_str()).unwrap_or("");
            natural_section_cmp(name_a, name_b)
        });

        for p in &section_files {
            if let Ok(content) = std::fs::read_to_string(p) {
                if let Some(frontmatter_str) = content.strip_prefix("---\n").and_then(|s| s.split("---\n").next()) {
                    if let Ok(metadata) = serde_yaml::from_str::<crate::schema::OKFSectionMetadata>(frontmatter_str) {
                        let sec_node_id = format!("{}:sec:{}", slug_str, metadata.section_number);
                        let chap_name = if metadata.chapter.trim().is_empty() {
                            "General Provisions".to_string()
                        } else {
                            metadata.chapter.clone()
                        };
                        chapters.insert(chap_name.clone());
                        let chap_node_id = format!("{}:chap:{}", slug_str, chap_name);

                        let normative_str = format!("{:?}", metadata.normative_type);
                        let cognizable = metadata.classification.as_ref().and_then(|c| c.cognizable).unwrap_or(false);
                        let bailable = metadata.classification.as_ref().and_then(|c| c.bailable).unwrap_or(false);

                        // Body preview
                        let body_preview = content
                            .split("---\n")
                            .nth(2)
                            .unwrap_or("")
                            .lines()
                            .take(15)
                            .collect::<Vec<_>>()
                            .join("\n");

                        nodes.push(json!({
                            "id": sec_node_id,
                            "name": format!("Sec {}: {}", metadata.section_number, metadata.title),
                            "section_number": metadata.section_number,
                            "title": metadata.title,
                            "chapter": chap_name,
                            "type": "section",
                            "group": normative_str,
                            "normative_type": normative_str,
                            "cognizable": cognizable,
                            "bailable": bailable,
                            "cross_references": metadata.cross_references,
                            "content": body_preview,
                            "val": 12,
                        }));

                        // Edge from Chapter to Section
                        links.push(json!({
                            "source": chap_node_id,
                            "target": sec_node_id,
                            "relation": "contains",
                        }));

                        // Cross-reference links
                        for xref in &metadata.cross_references {
                            let clean_ref = xref.trim();
                            if !clean_ref.is_empty() {
                                let ref_id = format!("ref:{}", clean_ref);
                                if !nodes.iter().any(|n| n["id"] == ref_id) {
                                    nodes.push(json!({
                                        "id": ref_id,
                                        "name": clean_ref,
                                        "type": "reference",
                                        "group": "reference",
                                        "val": 8,
                                    }));
                                }
                                links.push(json!({
                                    "source": sec_node_id,
                                    "target": ref_id,
                                    "relation": "cites",
                                }));
                            }
                        }
                    }
                }
            }
        }
    }

    // Add Chapter nodes and connect from root Act
    for chap in &chapters {
        let chap_node_id = format!("{}:chap:{}", slug_str, chap);
        nodes.push(json!({
            "id": chap_node_id,
            "name": chap,
            "type": "chapter",
            "group": "chapter",
            "val": 20,
        }));
        links.push(json!({
            "source": root_id,
            "target": chap_node_id,
            "relation": "contains",
        }));
    }

    (
        StatusCode::OK,
        Json(json!({
            "status": "success",
            "act_slug": slug_str,
            "title": act_title,
            "year": enacted_year,
            "nodes": nodes,
            "links": links,
            "stats": {
                "nodes_count": nodes.len(),
                "links_count": links.len(),
                "chapters_count": chapters.len(),
            }
        })),
    )
}

async fn handle_get_corpus_graph(
    State(tools): State<Arc<LegalMCPTools>>,
) -> impl IntoResponse {
    let mut nodes = Vec::new();
    let mut links = Vec::new();

    if let Ok(conn) = tools.get_connection() {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT act_uuid, title, act_year, sections_count, okf_dir, status 
             FROM crawler_sync_board 
             WHERE status = 'compiled_okf' OR sections_count > 0 
             ORDER BY act_year DESC LIMIT 150"
        ) {
            let acts: Vec<(String, String, Option<i32>, usize, Option<String>)> = stmt
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3).unwrap_or(0),
                        row.get(4)?,
                    ))
                })
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default();

            for (uuid, title, year, secs, okf_dir) in &acts {
                let y = year.unwrap_or(2024);
                let era = if y >= 2023 {
                    "Modern Sanhitas & Digital (2023-Present)"
                } else if y >= 2000 {
                    "Post-Millennial Governance (2000-2022)"
                } else if y >= 1950 {
                    "Republic of India (1950-1999)"
                } else {
                    "Colonial Era In Force (Pre-1950)"
                };

                let slug = okf_dir
                    .as_deref()
                    .and_then(|d| d.split('/').last())
                    .unwrap_or(uuid);

                nodes.push(json!({
                    "id": format!("act:{}", slug),
                    "act_uuid": uuid,
                    "name": title,
                    "year": y,
                    "sections_count": secs,
                    "era": era,
                    "group": era,
                    "type": "act",
                    "val": (*secs / 5).clamp(12, 40),
                }));
            }

            // Era hub nodes
            let eras = [
                "Modern Sanhitas & Digital (2023-Present)",
                "Post-Millennial Governance (2000-2022)",
                "Republic of India (1950-1999)",
                "Colonial Era In Force (Pre-1950)",
            ];
            for era in eras {
                nodes.push(json!({
                    "id": format!("era:{}", era),
                    "name": era,
                    "type": "era",
                    "group": era,
                    "val": 30,
                }));
            }

            // Link acts to their era hub
            for node in &nodes {
                if node["type"] == "act" {
                    let era = node["era"].as_str().unwrap_or("");
                    links.push(json!({
                        "source": format!("era:{}", era),
                        "target": node["id"].as_str().unwrap(),
                        "relation": "era_contains",
                    }));
                }
            }

            // Landmark replacement connections
            for a in &acts {
                for b in &acts {
                    let t_a = a.1.to_lowercase();
                    let t_b = b.1.to_lowercase();
                    if t_a.contains("nyaya sanhita") && t_b.contains("penal code") {
                        links.push(json!({
                            "source": format!("act:{}", a.4.as_deref().and_then(|d| d.split('/').last()).unwrap_or(&a.0)),
                            "target": format!("act:{}", b.4.as_deref().and_then(|d| d.split('/').last()).unwrap_or(&b.0)),
                            "relation": "replaces",
                        }));
                    }
                    if t_a.contains("nagarik suraksha") && t_b.contains("criminal procedure") {
                        links.push(json!({
                            "source": format!("act:{}", a.4.as_deref().and_then(|d| d.split('/').last()).unwrap_or(&a.0)),
                            "target": format!("act:{}", b.4.as_deref().and_then(|d| d.split('/').last()).unwrap_or(&b.0)),
                            "relation": "replaces",
                        }));
                    }
                    if t_a.contains("sakshya") && t_b.contains("evidence act") {
                        links.push(json!({
                            "source": format!("act:{}", a.4.as_deref().and_then(|d| d.split('/').last()).unwrap_or(&a.0)),
                            "target": format!("act:{}", b.4.as_deref().and_then(|d| d.split('/').last()).unwrap_or(&b.0)),
                            "relation": "replaces",
                        }));
                    }
                }
            }
        }
    }

    Json(json!({
        "status": "success",
        "nodes": nodes,
        "links": links,
        "total_acts": nodes.iter().filter(|n| n["type"] == "act").count(),
    }))
}

/// Streamable HTTP MCP JSON-RPC 2.0 POST handler (`/mcp` and `/api/v1/mcp`).
/// Accepts a single JSON-RPC request/notification or a JSON-RPC batch array.
async fn handle_mcp_post(
    State(tools): State<Arc<LegalMCPTools>>,
    body: Bytes,
) -> Response {
    let payload: Value = match serde_json::from_slice(&body) {
        Ok(val) => val,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {}", e) }
                })),
            )
                .into_response();
        }
    };

    let server = MCPServer::from_arc(tools);

    match payload {
        Value::Object(_) => match server.handle_message(&payload) {
            Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        },
        Value::Array(items) => {
            if items.is_empty() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": { "code": -32600, "message": "Invalid Request: empty batch" }
                    })),
                )
                    .into_response();
            }

            let responses: Vec<Value> = items
                .iter()
                .filter_map(|item| server.handle_message(item))
                .collect();

            if responses.is_empty() {
                StatusCode::ACCEPTED.into_response()
            } else {
                (StatusCode::OK, Json(Value::Array(responses))).into_response()
            }
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32600, "message": "Invalid Request" }
            })),
        )
            .into_response(),
    }
}

/// Streamable HTTP MCP GET handler: opens an SSE stream when `Accept: text/event-stream`
/// is requested, or returns server discovery & tool catalog JSON otherwise.
async fn handle_mcp_get(
    State(tools): State<Arc<LegalMCPTools>>,
    headers: HeaderMap,
) -> Response {
    let wants_sse = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.contains("text/event-stream"))
        .unwrap_or(false);

    if wants_sse {
        let initial = stream::once(async {
            Ok::<Event, Infallible>(Event::default().comment("mcp-indian-law stream ready"))
        });
        return Sse::new(initial)
            .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("keep-alive"))
            .into_response();
    }

    let server = MCPServer::from_arc(tools);
    let tools_resp = server
        .handle_message(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {}
        }))
        .unwrap_or_else(|| json!({}));

    (
        StatusCode::OK,
        Json(json!({
            "name": "mcp-indian-law",
            "version": "0.1.0",
            "protocolVersion": "2024-11-05",
            "transport": "streamable-http",
            "endpoints": ["/mcp", "/api/v1/mcp"],
            "auth": "Authorization: Bearer <API_KEY> or X-API-Key: <API_KEY>",
            "tools": tools_resp.get("result").and_then(|r| r.get("tools")).cloned().unwrap_or_else(|| json!([]))
        })),
    )
        .into_response()
}

/// Streamable HTTP MCP DELETE handler for stateless session termination.
async fn handle_mcp_delete() -> StatusCode {
    StatusCode::NO_CONTENT
}

/// Public Markdown skill/guide for AI agents & developers using the REST & MCP API.
async fn handle_skill_md() -> impl IntoResponse {
    const SKILL_MD: &str = include_str!("../../skills/indian-legal-lookup/SKILL.md");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
        SKILL_MD,
    )
}
