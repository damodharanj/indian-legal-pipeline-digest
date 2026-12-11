mod api;
mod compiler;
mod crawler;
mod economy;
mod mcp;
mod schema;
mod search;
mod seed;
mod verify;

use clap::{Parser, Subcommand};
use compiler::OKFWriter;
use mcp::tools::LegalMCPTools;
use search::citation::CitationResolver;
use search::indexer::LegalSearchEngine;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[derive(Parser)]
#[command(name = "indian-legal-engine")]
#[command(about = "High-performance OKF Legal Knowledge Engine, FTS5 Search, and MCP Server for Indian Law", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    #[arg(short, long, default_value = "knowledge-base")]
    kb_dir: PathBuf,

    #[arg(short, long, default_value = "data/statutes.db")]
    db_path: PathBuf,
}

#[derive(Subcommand)]
enum Commands {
    /// Seed foundational Central Acts (BNS 2023, DPDP Act 2023, IT Act 2000) into OKF Markdown and index them
    Seed,

    /// Scan all OKF Markdown files in the knowledge base and re-index into SQLite FTS5 & Tantivy
    Index {
        /// Also build local dense semantic vector index (Multilingual-E5-Small)
        #[arg(long)]
        vectors: bool,

        /// Incrementally upsert vectors only for glossary-matched and new sections
        #[arg(long)]
        vectors_incremental: bool,
    },

    /// Run an instant high-precision legal search query from the CLI
    Search {
        /// Search query or natural language question
        query: String,

        /// Optional Act ID filter (e.g. 'IN-ACT-2023-45')
        #[arg(short, long)]
        act: Option<String>,

        /// Limit number of results
        #[arg(short, long, default_value_t = 5)]
        limit: usize,
    },

    /// Resolve a raw legal citation (e.g. 'S. 420 IPC' or 'BNS 318(4)') to its canonical OKF document path
    Resolve {
        /// Raw citation string
        citation: String,
    },

    /// Start the Axum HTTP REST & MCP API service
    Serve {
        #[arg(short, long, default_value = "127.0.0.1:8080")]
        bind: String,
    },

    /// Synchronize the catalog of Central Acts from India Code into the message board
    Sync {
        /// Limit number of pages to fetch (default all pages)
        #[arg(long)]
        max_pages: Option<usize>,
    },

    /// Display the crawler sync board summary and task status
    SyncStatus,

    /// Concurrently download pending bare act PDFs from India Code with MD5 verification
    DownloadPdfs {
        /// Maximum number of acts to download in this run
        #[arg(short, long, default_value_t = 10)]
        limit: usize,

        /// Number of concurrent downloads (1-8, default 2)
        #[arg(short, long, default_value_t = 2)]
        concurrency: usize,

        /// Output directory for downloaded PDFs
        #[arg(short, long, default_value = "data/raw/pdfs")]
        out_dir: PathBuf,

        /// Automatically detect and replace Hindi PDFs with official English editions
        #[arg(long)]
        fix_hindi: bool,
    },

    /// Compile downloaded act PDFs to OKF Markdown and index into FTS5 BM25
    CompileOkf {
        /// Maximum number of acts to compile in this run
        #[arg(short, long, default_value_t = 850)]
        limit: usize,

        /// Number of concurrent compilation tasks (1-8, default 4)
        #[arg(short, long, default_value_t = 4)]
        concurrency: usize,
    },

    /// Re-compile acts directly from local PDFs on disk (bypassing remote DSpace text bitstreams)
    CompileLocal {
        /// Optional substring filter on act title (e.g. "Companies Act, 2013")
        #[arg(long)]
        filter: Option<String>,
    },

    /// Continuous watcher daemon that monitors India Code and downloads updates
    Watch {
        /// Polling interval in seconds (default 86400 / 24 hours)
        #[arg(short, long, default_value_t = 86400)]
        interval_secs: u64,

        /// Output directory for downloaded PDFs
        #[arg(short, long, default_value = "data/raw/pdfs")]
        out_dir: PathBuf,
    },

    /// Run comprehensive system verification suite testing all APIs vs real OKF data
    Verify,

    /// Audit the indexed corpus for truncated core acts, bad titles, and corrupted bodies
    Audit,

    /// Enrich OKF Markdown files with section-scoped tags and plain-English summaries
    Enrich {
        /// Optional JSONL manifest of curated/LLM-generated tags and summaries
        #[arg(long)]
        manifest: Option<PathBuf>,

        /// Optional substring filter on act directory/path
        #[arg(long)]
        filter: Option<String>,
    },

    /// Manage API economy keys, tiers, and metering
    Key {
        #[command(subcommand)]
        action: KeyCommands,
    },
}

#[derive(Subcommand)]
enum KeyCommands {
    /// Create a new API key
    Create {
        #[arg(long)]
        email: String,
        #[arg(long, default_value = "free")]
        tier: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        clerk_user_id: Option<String>,
    },
    /// List API keys and their usage
    List {
        #[arg(long)]
        email: Option<String>,
    },
    /// Upgrade an API key tier
    Upgrade {
        #[arg(long)]
        key_id: String,
        #[arg(long)]
        tier: String,
    },
    /// Revoke an API key
    Revoke {
        #[arg(long)]
        key_id: String,
    },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let cli = Cli::parse();

    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer())
        .with(tracing_subscriber::EnvFilter::from_default_env().add_directive(tracing::Level::INFO.into()))
        .init();

    match cli.command {
        Commands::Seed => {
            info!("==> Seeding foundational Central Acts into OKF Markdown...");
            let writer = OKFWriter::new(&cli.kb_dir);
            let engine = LegalSearchEngine::new(&cli.db_path)?;

            let seed_docs = seed::get_seed_statutes();
            let mut bns_sections = Vec::new();
            let mut dpdp_sections = Vec::new();
            let mut it_sections = Vec::new();

            for doc in seed_docs {
                let written_path = writer.write_section(&doc)?;
                let rel_path = written_path
                    .strip_prefix(&cli.kb_dir)
                    .unwrap_or(&written_path)
                    .to_string_lossy()
                    .to_string();

                engine.index_section(&doc, &rel_path)?;

                let sec_pair = (doc.metadata.section_number.clone(), doc.metadata.title.clone());
                match doc.metadata.act_id.as_str() {
                    "IN-ACT-2023-45" => bns_sections.push(sec_pair),
                    "IN-ACT-2023-22" => dpdp_sections.push(sec_pair),
                    "IN-ACT-2000-21" => it_sections.push(sec_pair),
                    _ => {}
                }
            }

            // Write act index files
            let bns_sec_refs: Vec<(&str, &str)> = bns_sections.iter().map(|(s, t)| (s.as_str(), t.as_str())).collect();
            writer.write_act_index(
                "IN-ACT-2023-45",
                "Bharatiya Nyaya Sanhita, 2023",
                2023,
                "An Act to consolidate and amend the provisions relating to offences and for matters connected therewith or incidental thereto.",
                &bns_sec_refs,
            )?;

            let dpdp_sec_refs: Vec<(&str, &str)> = dpdp_sections.iter().map(|(s, t)| (s.as_str(), t.as_str())).collect();
            writer.write_act_index(
                "IN-ACT-2023-22",
                "Digital Personal Data Protection Act, 2023",
                2023,
                "An Act to provide for the processing of digital personal data in a manner that recognises both the right of individuals to protect their personal data and the need to process such personal data for lawful purposes.",
                &dpdp_sec_refs,
            )?;

            let it_sec_refs: Vec<(&str, &str)> = it_sections.iter().map(|(s, t)| (s.as_str(), t.as_str())).collect();
            writer.write_act_index(
                "IN-ACT-2000-21",
                "Information Technology Act, 2000",
                2000,
                "An Act to provide legal recognition for transactions carried out by means of electronic data interchange and other means of electronic communication.",
                &it_sec_refs,
            )?;

            let vocab_count = engine.rebuild_dictionaries()?;
            let count = engine.total_count()?;
            info!("✅ Successfully seeded and indexed {} sections ({} dictionary terms) into SQLite FTS5!", count, vocab_count);
            info!("📁 OKF Markdown Knowledge Base: {}", cli.kb_dir.display());
            info!("🗄️  SQLite Search Database: {}", cli.db_path.display());
        }

        Commands::Index { vectors, vectors_incremental } => {
            info!("==> Re-indexing all OKF Markdown files into SQLite FTS5 + Tantivy...");
            let mut engine = LegalSearchEngine::new(&cli.db_path)?;
            let mut batch = Vec::new();

            for entry in walkdir::WalkDir::new(&cli.kb_dir)
                .into_iter()
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().map_or(false, |ext| ext == "md"))
            {
                let path = entry.path();
                if path.file_name().map_or(false, |n| n == "index.md" || n == "log.md") {
                    continue;
                }

                if let Ok(content) = std::fs::read_to_string(path) {
                    if let Some(frontmatter_str) = content.strip_prefix("---\n").and_then(|s| s.split("---\n").next()) {
                        if let Ok(metadata) = serde_yaml::from_str::<schema::OKFSectionMetadata>(frontmatter_str) {
                            let body = content.split("---\n").nth(2).unwrap_or("").to_string();
                            let doc = schema::OKFSectionDocument {
                                metadata,
                                body_text: body,
                                provisos: vec![],
                                explanations: vec![],
                                illustrations: vec![],
                            };
                            let rel_path = path
                                .strip_prefix(&cli.kb_dir)
                                .unwrap_or(path)
                                .to_string_lossy()
                                .to_string();

                            batch.push((doc, rel_path));
                        }
                    }
                }
            }

            let count = engine.index_sections_batch(&batch)?;
            let vocab_count = engine.rebuild_dictionaries()?;
            info!("✅ Re-indexed {} OKF documents ({} SymSpell dictionary terms) in sub-second time!", count, vocab_count);
            if vectors {
                info!("==> Building local Multilingual-E5-Small semantic vector index...");
                let vec_count = engine
                    .rebuild_vectors_from_docs(&batch)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
                info!("✅ Indexed {} semantic vectors!", vec_count);
            } else if vectors_incremental {
                info!("==> Incrementally updating Multilingual-E5-Small vectors for glossary-matched & Contract Act sections...");
                let subset: Vec<_> = batch
                    .iter()
                    .filter(|(doc, _)| {
                        !engine
                            .glossary()
                            .lookup_by_act_section(&doc.metadata.act_id, &doc.metadata.section_number)
                            .is_empty()
                            || doc.metadata.act_id == "IN-ACT-1872-indian-contract-act-1872"
                    })
                    .cloned()
                    .collect();
                let vec_count = engine
                    .upsert_vectors_for_docs(&subset)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
                info!("✅ Incrementally upserted {} semantic vectors!", vec_count);
            }
        }

        Commands::Search { query, act, limit } => {
            let engine = LegalSearchEngine::new(&cli.db_path)?;
            let results = engine.search(&query, act.as_deref(), None, None, limit)?;

            println!("\n🔍 Query: \"{}\" (Found {} results)\n", query, results.len());
            for (idx, r) in results.iter().enumerate() {
                println!("{}. [{}] Section {}: {}", idx + 1, r.act_title, r.section_number, r.title);
                let cog_str = r.cognizable.map_or("N/A".to_string(), |b| b.to_string());
                let bail_str = r.bailable.map_or("N/A".to_string(), |b| b.to_string());
                println!("   Type: {} | Cognizable: {} | Bailable: {} | Match: {}", r.normative_type, cog_str, bail_str, r.match_type);
                println!("   Path: {}", r.file_path);
                if !r.snippet.is_empty() {
                    println!("   Snippet: {}", r.snippet);
                }
                println!();
            }
        }

        Commands::Resolve { citation } => {
            let resolver = CitationResolver::new();
            if let Some(mat) = resolver.resolve(&citation) {
                println!("\n✅ Citation Resolved Successfully:");
                println!("   Canonical ID: {}", mat.canonical_id);
                println!("   Act ID:       {}", mat.act_id);
                println!("   Section:      {}", mat.section_number);
                if let Some(sub) = mat.subsection {
                    println!("   Subsection:   ({})", sub);
                }
                println!("   Status:       {} (repealed={}, struck_down={})", mat.status, mat.repealed, mat.struck_down);
                if let Some(note) = &mat.struck_down_note {
                    println!("   Note:         {}", note);
                }
                for succ in &mat.successor_citations {
                    let sub_fmt = succ.subsection.as_deref().map(|s| format!("({})", s)).unwrap_or_default();
                    println!("   Successor:    {} Section {}{} ({})", succ.act_name, succ.section_number, sub_fmt, succ.relative_path);
                }
                println!("   OKF Path:     {}\n", mat.relative_path);
            } else {
                println!("\n❌ Could not resolve citation: \"{}\"\n", citation);
            }
        }

        Commands::Serve { bind } => {
            info!("==> Initializing Indian Legal Engine HTTP API...");
            let tools = Arc::new(LegalMCPTools::new(&cli.db_path, &cli.kb_dir).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?);
            let router = api::create_router(tools);

            let listener = tokio::net::TcpListener::bind(&bind).await?;
            info!("🚀 Server running on http://{}", bind);
            info!("   - MCP API: POST http://{}/mcp (and /api/v1/mcp)", bind);
            info!("   - Search: GET http://{}/api/v1/search?q=cheating", bind);
            info!("   - Section: GET http://{}/api/v1/statutes/IN-ACT-2023-45/sections/318", bind);
            info!("   - Resolve: GET http://{}/api/v1/resolve?citation=S.+420+IPC", bind);

            axum::serve(listener, router).await?;
        }

        Commands::Sync { max_pages } => {
            let engine = LegalSearchEngine::new(&cli.db_path)?;
            let conn = Arc::new(tokio::sync::Mutex::new(engine.get_connection()?));
            let client = crawler::client::IndiaCodeClient::new();
            let total = crawler::sync_catalog(conn, &client, max_pages).await?;
            println!("\n✅ Successfully synced {} Central Acts to crawler message board!\n", total);
        }

        Commands::SyncStatus => {
            let engine = LegalSearchEngine::new(&cli.db_path)?;
            let conn = engine.get_connection()?;
            crawler::ledger::init_sync_board(&conn)?;
            let summary = crawler::ledger::get_board_summary(&conn)?;
            println!("\n📋 India Code Crawler Message Board");
            println!("═════════════════════════════════════════════════════════════");
            println!(" Total Central Acts Tracked:  {}", summary.total_tracked);
            println!(" Discovered:                 {}", summary.discovered);
            println!(" Pending Download:           {}", summary.pending_download);
            println!(" Downloading:                {}", summary.downloading);
            println!(" Downloaded (PDF):           {}", summary.downloaded);
            println!(" Failed:                     {}", summary.failed);
            println!(" Compiled to OKF:            {}", summary.compiled_okf);
            println!(
                " Latest Accession Date:      {}",
                summary.latest_accessioned_date.unwrap_or_else(|| "None".to_string())
            );
            println!("═════════════════════════════════════════════════════════════\n");
        }

        Commands::DownloadPdfs {
            limit,
            concurrency,
            out_dir,
            fix_hindi,
        } => {
            let engine = LegalSearchEngine::new(&cli.db_path)?;
            let conn = Arc::new(tokio::sync::Mutex::new(engine.get_connection()?));
            let client = crawler::client::IndiaCodeClient::new();
            std::fs::create_dir_all(&out_dir)?;

            let report = if fix_hindi {
                crawler::fix_hindi_pdf_downloads(conn, &client, &out_dir, limit, concurrency).await?
            } else {
                crawler::download_pending_pdfs(conn, &client, &out_dir, limit, concurrency).await?
            };

            println!("\n📥 PDF Download Run Summary");
            println!("═════════════════════════════════════════════════════════════");
            println!(" Attempted:          {}", report.total_attempted);
            println!(" Successfully saved: {}", report.successful);
            println!(" Failed:             {}", report.failed);
            println!(
                " Total size:         {:.2} MB",
                report.bytes_downloaded as f64 / (1024.0 * 1024.0)
            );
            println!(" Target Directory:   {}", out_dir.display());
            println!("═════════════════════════════════════════════════════════════\n");
        }

        Commands::CompileOkf { limit, concurrency } => {
            info!("==> Compiling pending Central Acts to OKF Markdown (limit={}, concurrency={})...", limit, concurrency);
            let engine = LegalSearchEngine::new(&cli.db_path)?;
            let conn = Arc::new(tokio::sync::Mutex::new(engine.get_connection()?));
            {
                let guard = conn.lock().await;
                crawler::ledger::init_sync_board(&guard)?;
            }
            let client = reqwest::Client::builder()
                .user_agent("IndiaCodeOKFEngine/0.1 (+https://github.com/saranyadamo/indian-legal-pipeline-digest)")
                .timeout(std::time::Duration::from_secs(90))
                .build()?;

            let report = compiler::compile_pending_okf(conn, &client, &cli.kb_dir, &engine, limit, concurrency)
                .await
                .map_err(|e| -> Box<dyn std::error::Error> { e })?;

            println!("\n📚 OKF Compilation Run Summary");
            println!("═════════════════════════════════════════════════════════════");
            println!(" Attempted:          {}", report.attempted);
            println!(" Successfully compiled: {}", report.successful);
            println!(" Failed:             {}", report.failed);
            println!(" Total Sections:     {}", report.total_sections);
            println!(" Knowledge Base Dir: {}", cli.kb_dir.display());
            println!("═════════════════════════════════════════════════════════════\n");
        }

        Commands::CompileLocal { filter } => {
            let engine = LegalSearchEngine::new(&cli.db_path)?;
            let conn = engine.get_connection()?;
            let mut stmt = conn.prepare(
                "SELECT title, act_year, pdf_local_path FROM crawler_sync_board WHERE pdf_local_path IS NOT NULL AND pdf_local_path != ''"
            )?;
            let rows: Vec<(String, Option<i32>, String)> = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i32>>(1)?, r.get::<_, String>(2)?)))?
                .filter_map(|r| r.ok())
                .filter(|(title, _, _)| {
                    filter.as_deref().map_or(true, |f| title.to_lowercase().contains(&f.to_lowercase()))
                })
                .collect();

            info!("==> Re-compiling {} local PDFs...", rows.len());
            let writer = compiler::OKFWriter::new(&cli.kb_dir);
            for (title, year, pdf_path) in rows {
                if !std::path::Path::new(&pdf_path).exists() {
                    continue;
                }
                info!("Extracting '{}' from {}...", title, pdf_path);
                match pdf_extract::extract_text(&pdf_path) {
                    Ok(raw_text) => {
                        let parsed = compiler::parser::StatuteParser::parse(&title, year, &raw_text);
                        let act_slug = parsed.act_id.to_lowercase().replace('_', "-");
                        let mut outline = Vec::new();
                        for sec in &parsed.sections {
                            let doc = compiler::parser::convert_parsed_section_to_okf(&parsed, sec, &act_slug);
                            let rel_path = format!("central-acts/{}/sections/sec-{}.md", act_slug, sec.section_number.to_lowercase());
                            writer.write_section(&doc)?;
                            engine.index_section(&doc, &rel_path)?;
                            outline.push((sec.section_number.as_str(), sec.title.as_str()));
                        }
                        writer.write_act_index(&parsed.act_id, &parsed.title, parsed.enacted_year, &parsed.preamble, &outline)?;
                        info!("  ✅ '{}' -> {} sections compiled", title, parsed.sections.len());
                    }
                    Err(e) => {
                        tracing::error!("  ❌ Failed to extract '{}': {}", title, e);
                    }
                }
            }
            engine.rebuild_dictionaries()?;
        }

        Commands::Watch {
            interval_secs,
            out_dir,
        } => {
            let engine = LegalSearchEngine::new(&cli.db_path)?;
            let client = crawler::client::IndiaCodeClient::new();
            std::fs::create_dir_all(&out_dir)?;

            info!(
                "👀 Starting continuous watcher daemon (polling every {} seconds)...",
                interval_secs
            );

            loop {
                info!("Running catalog synchronization check...");
                let conn = Arc::new(tokio::sync::Mutex::new(engine.get_connection()?));
                match crawler::sync_catalog(conn.clone(), &client, Some(2)).await {
                    Ok(count) => info!("Catalog check complete ({} items scanned)", count),
                    Err(e) => tracing::error!("Sync error: {}", e),
                }

                match crawler::download_pending_pdfs(conn, &client, &out_dir, 5, 2).await {
                    Ok(rep) => {
                        if rep.successful > 0 {
                            info!("Downloaded {} new statute PDFs", rep.successful);
                        }
                    }
                    Err(e) => tracing::error!("Download error: {}", e),
                }

                info!("Sleeping for {} seconds until next poll...", interval_secs);
                tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
            }
        }

        Commands::Audit => {
            let report = compiler::audit::audit_database(&cli.db_path)?;
            println!("\n🔍 OKF Corpus Integrity Audit");
            println!("══════════════════════════════════════════════════════════════════════");
            println!(" Total Acts:             {}", report.total_acts);
            println!(" Total Sections:         {}", report.total_sections);
            println!(" Bad Titles:             {}", report.bad_titles.len());
            println!(" Corrupted Bodies:       {}", report.corrupted_bodies.len());
            println!(" Truncated/Gapped Acts:  {}", report.truncated_acts.len());
            println!("══════════════════════════════════════════════════════════════════════");
            for issue in report.truncated_acts.iter().take(15) {
                println!(" [{}] {}: {}", issue.issue_kind, issue.act_id, issue.detail);
            }
            if report.truncated_acts.len() > 15 {
                println!(" ... and {} more truncated/gapped acts", report.truncated_acts.len() - 15);
            }
            for issue in report.bad_titles.iter().take(15) {
                println!(" [{}] {} sec {}: {}", issue.issue_kind, issue.act_id, issue.section_number, issue.detail);
            }
            if report.bad_titles.len() > 15 {
                println!(" ... and {} more bad titles", report.bad_titles.len() - 15);
            }
            println!();
        }

        Commands::Enrich { manifest, filter } => {
            info!("==> Enriching OKF Markdown corpus in {}...", cli.kb_dir.display());
            let report = compiler::enricher::enrich_knowledge_base(
                &cli.kb_dir,
                manifest.as_deref(),
                filter.as_deref(),
            )
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
            println!("\n✨ OKF Build-Time Enrichment Summary");
            println!("══════════════════════════════════════════════════════════════════════");
            println!(" Files Scanned:          {}", report.files_scanned);
            println!(" Files Updated:          {}", report.files_updated);
            println!(" Tags Added:             {}", report.tags_added);
            println!(" Summaries Added:        {}", report.summaries_added);
            println!("══════════════════════════════════════════════════════════════════════\n");
        }

        Commands::Verify => {
            println!("\n🧪 Running OKF Legal Engine System Verification Suite");
            println!("══════════════════════════════════════════════════════════════════════");
            let tools = LegalMCPTools::new(&cli.db_path, &cli.kb_dir)?;
            let report = verify::run_system_verification(&tools, &cli.kb_dir, &cli.db_path);

            for (idx, test) in report.tests.iter().enumerate() {
                let badge = if test.passed { "✅ PASS" } else { "❌ FAIL" };
                println!("{}. [{}] {:<52} ({:.1} ms)", idx + 1, badge, test.name, test.latency_ms);
                println!("   Category: {}", test.category);
                println!("   Message:  {}", test.message);
                println!();
            }

            println!("══════════════════════════════════════════════════════════════════════");
            println!(
                " Verification Summary: {}/{} Passed ({}%) in {:.1} ms",
                report.passed_tests,
                report.total_tests,
                (report.passed_tests * 100) / report.total_tests,
                report.total_duration_ms
            );
            println!(" Status: {}", report.status.to_uppercase());
            println!("══════════════════════════════════════════════════════════════════════\n");

            if report.failed_tests > 0 {
                std::process::exit(1);
            }
        }

        Commands::Key { action } => {
            let engine = LegalSearchEngine::new(&cli.db_path)?;
            let conn = engine.get_connection()?;
            economy::EconomyLedger::init_schema(&conn)?;

            match action {
                KeyCommands::Create {
                    email,
                    tier,
                    label,
                    clerk_user_id,
                } => {
                    let parsed_tier = economy::Tier::from_str(&tier)
                        .ok_or_else(|| format!("Invalid tier '{}'", tier))?;
                    let (raw_key, key) = economy::EconomyLedger::generate_key(
                        &conn,
                        clerk_user_id.as_deref(),
                        &email,
                        parsed_tier,
                        label.as_deref(),
                    )?;
                    println!("\n🔑 Created API Key (Save now — shown once):");
                    println!("   Key ID:  {}", key.id);
                    println!("   Raw Key: {}", raw_key);
                    println!("   Tier:    {} ({} req/mo, {} req/s)\n", key.tier, key.monthly_quota, key.rate_limit_rps);
                }
                KeyCommands::List { email } => {
                    let keys = economy::EconomyLedger::list_keys_with_usage(&conn, None, email.as_deref())?;
                    println!("\n📋 API Keys ({} total)", keys.len());
                    for item in keys {
                        println!(
                            " - {} | {} | {} | {}/{} reqs | {}",
                            item.key.id,
                            item.key.key_prefix,
                            item.key.tier,
                            item.usage.monthly_used,
                            item.usage.monthly_quota,
                            item.key.status
                        );
                    }
                    println!();
                }
                KeyCommands::Upgrade { key_id, tier } => {
                    let parsed_tier = economy::Tier::from_str(&tier)
                        .ok_or_else(|| format!("Invalid tier '{}'", tier))?;
                    match economy::EconomyLedger::upgrade_tier(&conn, &key_id, parsed_tier)? {
                        Some(k) => println!("✅ Upgraded {} to {} ({} req/mo)", k.id, k.tier, k.monthly_quota),
                        None => println!("❌ Key '{}' not found", key_id),
                    }
                }
                KeyCommands::Revoke { key_id } => {
                    if economy::EconomyLedger::revoke_key(&conn, &key_id, None)? {
                        println!("✅ Revoked key {}", key_id);
                    } else {
                        println!("❌ Key '{}' not found", key_id);
                    }
                }
            }
        }
    }

    Ok(())
}
