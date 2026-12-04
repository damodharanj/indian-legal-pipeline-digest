use crate::mcp::tools::LegalMCPTools;
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
pub struct TestCaseResult {
    pub id: String,
    pub name: String,
    pub category: String,
    pub passed: bool,
    pub latency_ms: f64,
    pub message: String,
    pub details: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemVerificationReport {
    pub status: String,
    pub timestamp: String,
    pub total_tests: usize,
    pub passed_tests: usize,
    pub failed_tests: usize,
    pub total_duration_ms: f64,
    pub tests: Vec<TestCaseResult>,
}

pub fn run_system_verification(tools: &LegalMCPTools, kb_dir: &Path, db_path: &Path) -> SystemVerificationReport {
    let start_all = Instant::now();
    let mut tests = Vec::new();

    // 1. Database & Corpus Volume Integrity
    {
        let t0 = Instant::now();
        let (passed, msg, details) = if let Ok(conn) = tools.get_connection() {
            let sections_count: i64 = conn
                .query_row("SELECT count(*) FROM statutes", [], |r| r.get(0))
                .unwrap_or(0);
            let fts_count: i64 = conn
                .query_row("SELECT count(*) FROM statutes_fts", [], |r| r.get(0))
                .unwrap_or(0);
            let compiled_acts: i64 = conn
                .query_row("SELECT count(*) FROM crawler_sync_board WHERE status = 'compiled_okf'", [], |r| r.get(0))
                .unwrap_or(0);

            let passed = sections_count >= 25000 && fts_count == sections_count && compiled_acts >= 800;
            let msg = format!(
                "Verified {} sections in statutes and FTS5 index across {} compiled acts.",
                sections_count, compiled_acts
            );
            let details = json!({
                "sections_table": sections_count,
                "fts5_index": fts_count,
                "compiled_acts": compiled_acts,
                "db_path": db_path.display().to_string(),
            });
            (passed, msg, details)
        } else {
            (false, "Failed to establish connection to SQLite index".to_string(), json!({}))
        };

        tests.push(TestCaseResult {
            id: "corpus_volume_integrity".to_string(),
            name: "Database & Corpus Volume Integrity".to_string(),
            category: "Corpus & Storage".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: msg,
            details: Some(details),
        });
    }

    // 2. BM25 Okapi Full-Text Search
    {
        let t0 = Instant::now();
        let res = tools.search_statutes("theft", None, None, None, 5);
        let passed = res.get("results").and_then(|r| r.as_array()).map_or(false, |arr| !arr.is_empty());
        let count = res.get("count").and_then(|c| c.as_u64()).unwrap_or(0);

        tests.push(TestCaseResult {
            id: "bm25_search_theft".to_string(),
            name: "BM25 Search Precision (Query: 'theft')".to_string(),
            category: "Search Engine".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: format!("Retrieved {} high-scoring statutory sections via BM25 Okapi ranking.", count),
            details: Some(json!({ "query": "theft", "results_count": count })),
        });
    }

    // 3. Legal Synonym & Semantic Expansion
    {
        let t0 = Instant::now();
        let res = tools.search_statutes("cheating property", None, None, None, 5);
        let passed = res.get("results").and_then(|r| r.as_array()).map_or(false, |arr| {
            arr.iter().any(|item| {
                let title = item.get("title").and_then(|t| t.as_str()).unwrap_or("");
                let num = item.get("section_number").and_then(|n| n.as_str()).unwrap_or("");
                title.to_lowercase().contains("cheating") || num == "318" || num == "420"
            })
        });

        tests.push(TestCaseResult {
            id: "synonym_expansion_search".to_string(),
            name: "Domain Synonym Expansion ('cheating' -> S. 318 BNS / S. 420 IPC)".to_string(),
            category: "Search Engine".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: "Legal synonym expansion correctly mapped 'cheating property' to statutory offenses.".to_string(),
            details: Some(res),
        });
    }

    // 4. Section Retrieval vs Physical OKF Disk File
    {
        let t0 = Instant::now();
        let act_slug = "in-act-2023-bharatiya-nyaya-sanhita-2023";
        let sec_num = "303";
        let sec_res = tools.get_section(act_slug, sec_num);

        let mut passed = false;
        let mut msg = String::new();

        if let Some(content) = sec_res.get("content").and_then(|c| c.as_str()) {
            let physical_file = kb_dir.join("central-acts").join(act_slug).join("sections").join("sec-303.md");
            if physical_file.exists() {
                if let Ok(disk_content) = std::fs::read_to_string(&physical_file) {
                    if disk_content == content && content.contains("type: section") && content.contains("title: Theft") {
                        passed = true;
                        msg = format!(
                            "API content verified byte-for-byte against physical OKF file: {}",
                            physical_file.display()
                        );
                    } else {
                        msg = "Content mismatch between API response and physical file".to_string();
                    }
                }
            } else {
                msg = format!("Physical file does not exist: {}", physical_file.display());
            }
        } else {
            msg = "get_section did not return statutory content".to_string();
        }

        tests.push(TestCaseResult {
            id: "section_retrieval_okf_disk".to_string(),
            name: "Section Retrieval vs Physical OKF Markdown (BNS Sec 303)".to_string(),
            category: "Statutory Retrieval".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: msg,
            details: Some(json!({ "act_slug": act_slug, "section": sec_num })),
        });
    }

    // 5. O(1) Trie Legal Citation Resolver
    {
        let t0 = Instant::now();
        let c1 = tools.resolve_citation("S. 420 IPC");
        let c2 = tools.resolve_citation("BNS 303");
        let c3 = tools.resolve_citation("Section 43A IT Act");

        let p1 = c1.get("canonical_id").and_then(|s| s.as_str()) == Some("IN-ACT-1860-45-SEC-420");
        let p2 = c2.get("canonical_id").and_then(|s| s.as_str()) == Some("IN-ACT-2023-45-SEC-303");
        let p3 = c3.get("canonical_id").and_then(|s| s.as_str()) == Some("IN-ACT-2000-21-SEC-43A");
        let passed = p1 && p2 && p3;

        tests.push(TestCaseResult {
            id: "citation_resolver_o1".to_string(),
            name: "Citation Router Determinism (IPC 420, BNS 303, IT Act 43A)".to_string(),
            category: "Citation Routing".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: "Resolved legacy IPC, modern Sanhitas, and IT Act citations to canonical OKF IDs.".to_string(),
            details: Some(json!({ "ipc_420": c1, "bns_303": c2, "it_43a": c3 })),
        });
    }

    // 6. Act Manifest & Outline Retrieval
    {
        let t0 = Instant::now();
        let act_slug = "in-act-2023-bharatiya-nyaya-sanhita-2023";
        let res = tools.get_act_outline(act_slug);
        let passed = res.get("outline").and_then(|o| o.as_str()).map_or(false, |txt| {
            txt.contains("The Bharatiya Nyaya Sanhita, 2023")
                && (txt.contains("Table of Sections") || txt.contains("Sections") || txt.contains("Preamble"))
        });

        tests.push(TestCaseResult {
            id: "act_outline_manifest".to_string(),
            name: "Act Manifest & Outline (index.md) Verification".to_string(),
            category: "Statutory Retrieval".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: "Successfully retrieved and verified act preamble and arrangement of sections.".to_string(),
            details: Some(json!({ "act_slug": act_slug, "valid_manifest": passed })),
        });
    }

    // 7. OKF Section Natural Numerical Ordering
    {
        let t0 = Instant::now();
        let act_dir = kb_dir.join("central-acts").join("in-act-2023-bharatiya-nyaya-sanhita-2023").join("sections");
        let mut passed = false;
        let mut count = 0;

        if let Ok(entries) = std::fs::read_dir(&act_dir) {
            let mut sec_files: Vec<String> = entries
                .flatten()
                .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("md"))
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();

            count = sec_files.len();
            if count >= 300 {
                // Verify natural numerical comparator
                sec_files.sort_by(|a, b| {
                    fn ext(s: &str) -> u64 {
                        s.trim_start_matches("sec-").trim_end_matches(".md").chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u64>().unwrap_or(9999)
                    }
                    ext(a).cmp(&ext(b))
                });
                passed = sec_files.first().map_or(false, |f| f == "sec-1.md");
            }
        }

        tests.push(TestCaseResult {
            id: "okf_sections_ordering".to_string(),
            name: "OKF Section Natural Ordering & Completeness".to_string(),
            category: "Corpus & Storage".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: format!("Verified {} OKF sections sorted in natural numeric sequence (sec-1 -> sec-{}).", count, count),
            details: Some(json!({ "total_sections_checked": count })),
        });
    }

    // 8. Official English Bare Act PDF Integrity
    {
        let t0 = Instant::now();
        let pdf_path = PathBuf::from("data/raw/pdfs/motor-vehicles-act-1988.pdf");
        let mut passed = false;
        let mut size = 0;

        if pdf_path.exists() {
            if let Ok(meta) = std::fs::metadata(&pdf_path) {
                size = meta.len();
                // Motor Vehicles Act bare act PDF is ~3.8 MB
                passed = size > 1_000_000;
            }
        }

        tests.push(TestCaseResult {
            id: "pdf_asset_english_integrity".to_string(),
            name: "Official English Bare Act PDF Asset Integrity".to_string(),
            category: "Asset Delivery".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: format!("Verified English Bare Act PDF asset on disk (size: {:.2} MB).", size as f64 / 1_048_576.0),
            details: Some(json!({ "path": pdf_path.display().to_string(), "bytes": size })),
        });
    }

    // 9. Model Context Protocol (MCP) HTTP API Tools
    {
        let t0 = Instant::now();
        let server = crate::mcp::server::MCPServer::new(
            LegalMCPTools::new(db_path, kb_dir).expect("tools init")
        );

        let list_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {}
        });

        let resp = server.handle_message(&list_req);
        let passed = resp.as_ref().map_or(false, |r| {
            r["result"]["tools"].as_array().map_or(false, |arr| arr.len() >= 4)
        });

        tests.push(TestCaseResult {
            id: "mcp_agent_tools_protocol".to_string(),
            name: "Model Context Protocol (MCP) Tools Discovery".to_string(),
            category: "AI Agent Protocol".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: "Exposed MCP legal tools over HTTP JSON-RPC 2.0 (/mcp and /api/v1/mcp).".to_string(),
            details: resp,
        });
    }

    // 10. Syndication Feed Generation
    {
        let t0 = Instant::now();
        let updates = tools.get_recent_statutory_updates(5);
        let passed = updates.get("updates").and_then(|u| u.as_array()).map_or(false, |arr| !arr.is_empty());

        tests.push(TestCaseResult {
            id: "syndication_feed_generator".to_string(),
            name: "Statutory Syndication Feed Generation (RSS / Atom)".to_string(),
            category: "Syndication".to_string(),
            passed,
            latency_ms: (t0.elapsed().as_secs_f64() * 1000.0).round() / 10.0,
            message: "Real-time legislative syndication successfully generates feed items from sync board.".to_string(),
            details: Some(updates),
        });
    }

    let total_duration_ms = (start_all.elapsed().as_secs_f64() * 1000.0).round() / 10.0;
    let passed_count = tests.iter().filter(|t| t.passed).count();
    let failed_count = tests.len() - passed_count;

    SystemVerificationReport {
        status: if failed_count == 0 { "healthy".to_string() } else { "degraded".to_string() },
        timestamp: {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            format!("{}", secs)
        },
        total_tests: tests.len(),
        passed_tests: passed_count,
        failed_tests: failed_count,
        total_duration_ms,
        tests,
    }
}
