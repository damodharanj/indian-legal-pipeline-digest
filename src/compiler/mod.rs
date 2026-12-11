pub mod audit;
pub mod classification;
pub mod enricher;
pub mod parser;

use crate::crawler::ledger::{self, ActSyncRecord};
use crate::schema::OKFSectionDocument;
use crate::search::indexer::LegalSearchEngine;
use parser::{convert_parsed_section_to_okf, StatuteParser};
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, Semaphore};
use tracing::{error, info, warn};

pub struct OKFWriter {
    base_dir: PathBuf,
}

impl OKFWriter {
    pub fn new<P: AsRef<Path>>(base_dir: P) -> Self {
        Self {
            base_dir: base_dir.as_ref().to_path_buf(),
        }
    }

    pub fn write_section(&self, doc: &OKFSectionDocument) -> std::io::Result<PathBuf> {
        let act_slug = doc.metadata.act_id.to_lowercase().replace('_', "-");
        let act_dir = self
            .base_dir
            .join("central-acts")
            .join(act_slug)
            .join("sections");
        fs::create_dir_all(&act_dir)?;

        let sec_slug = doc.metadata.section_number.to_lowercase();
        let file_path = act_dir.join(format!("sec-{}.md", sec_slug));

        let frontmatter = serde_yaml::to_string(&doc.metadata)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        let mut content = String::new();
        content.push_str("---\n");
        content.push_str(&frontmatter);
        content.push_str("---\n\n");
        content.push_str(&format!(
            "# Section {}: {}\n\n",
            doc.metadata.section_number, doc.metadata.title
        ));
        content.push_str(&doc.body_text);
        content.push_str("\n");

        if !doc.provisos.is_empty() {
            content.push_str("\n## Provisos\n");
            for p in &doc.provisos {
                content.push_str(&format!("> {}\n\n", p));
            }
        }

        if !doc.explanations.is_empty() {
            content.push_str("\n## Explanations\n");
            for e in &doc.explanations {
                content.push_str(&format!("- **{}**\n", e));
            }
        }

        if !doc.illustrations.is_empty() {
            content.push_str("\n## Illustrations\n");
            for i in &doc.illustrations {
                content.push_str(&format!("- *{}*\n", i));
            }
        }

        fs::write(&file_path, content)?;
        Ok(file_path)
    }

    pub fn write_act_index(
        &self,
        act_id: &str,
        act_title: &str,
        enacted_year: u32,
        preamble: &str,
        sections: &[(&str, &str)], // (sec_num, title)
    ) -> std::io::Result<PathBuf> {
        let act_slug = act_id.to_lowercase().replace('_', "-");
        let act_dir = self.base_dir.join("central-acts").join(&act_slug);
        fs::create_dir_all(&act_dir)?;

        let file_path = act_dir.join("index.md");
        let mut content = String::new();
        content.push_str(&format!("---\ntype: act_index\nid: \"{}\"\ntitle: \"{}\"\nyear: {}\n---\n\n", act_id, act_title, enacted_year));
        content.push_str(&format!("# {}\n\n", act_title));
        content.push_str(&format!("## Preamble\n{}\n\n", preamble));
        content.push_str("## Table of Sections\n");
        for (sec_num, title) in sections {
            content.push_str(&format!(
                "- [Section {}: {}](./sections/sec-{}.md)\n",
                sec_num,
                title,
                sec_num.to_lowercase()
            ));
        }

        fs::write(&file_path, content)?;
        Ok(file_path)
    }
}

// ─── OKF Compilation Engine ──────────────────────────────────────────────────

#[derive(Debug, Default)]
pub struct CompileReport {
    pub attempted: usize,
    pub successful: usize,
    pub failed: usize,
    pub total_sections: usize,
}

/// Checks that extracted text actually contains real English prose rather than stripped punctuation
/// (e.g. DSpace TEXT bitstreams from bilingual Gazette PDFs often contain only `, , , (1) ;`).
pub fn is_extracted_text_healthy(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 200 {
        return false;
    }
    let alpha = trimmed.chars().filter(|c| c.is_ascii_alphabetic()).count();
    // Healthy English statutory text is >45% ASCII letters; corrupted bitstreams are <15%.
    (alpha as f64 / trimmed.len() as f64) >= 0.35
}

/// Compile a single act from its DSpace TEXT bitstream (or PDF fallback via pure-Rust `pdf_extract`) → OKF Markdown + FTS5 index.
pub async fn compile_act_to_okf(
    record: &ActSyncRecord,
    client: &reqwest::Client,
    kb_dir: &Path,
    db_path: &Path,
) -> Result<usize, Box<dyn std::error::Error + Send + Sync>> {
    let mut raw_text = String::new();

    if let Some(text_uuid) = record.text_bitstream_uuid.as_deref().filter(|s| !s.is_empty()) {
        // 1a. Fetch plain text from DSpace TEXT bitstream
        let url = format!(
            "https://indiacode.gov.in/server/api/core/bitstreams/{}/content",
            text_uuid
        );
        if let Ok(response) = client
            .get(&url)
            .timeout(std::time::Duration::from_secs(60))
            .send()
            .await
        {
            if response.status().is_success() {
                if let Ok(txt) = response.text().await {
                    if is_extracted_text_healthy(&txt) {
                        raw_text = txt;
                    } else {
                        warn!(
                            "DSpace TEXT bitstream for '{}' appears corrupted/empty; falling back to PDF.",
                            record.title
                        );
                    }
                }
            }
        }
    }

    if raw_text.is_empty() {
        if let Some(local_pdf) = record
            .pdf_local_path
            .as_deref()
            .filter(|p| !p.is_empty() && Path::new(p).exists())
        {
            // 1b. Pure-Rust PDF text extraction from local file
            let pdf_path = local_pdf.to_string();
            raw_text = tokio::task::spawn_blocking(move || pdf_extract::extract_text(&pdf_path))
                .await
                .map_err(|e| format!("PDF task join error: {}", e))?
                .map_err(|e| format!("pdf-extract error on '{}': {}", local_pdf, e))?;
        } else if let Some(pdf_uuid) = record.pdf_bitstream_uuid.as_deref().filter(|s| !s.is_empty()) {
            // 1c. Download PDF from DSpace ORIGINAL bitstream and extract text in pure Rust
            let url = format!(
                "https://indiacode.gov.in/server/api/core/bitstreams/{}/content",
                pdf_uuid
            );
            let response = client
                .get(&url)
                .timeout(std::time::Duration::from_secs(90))
                .send()
                .await?;

            if !response.status().is_success() {
                return Err(format!(
                    "HTTP {} fetching PDF for '{}' (uuid={})",
                    response.status(),
                    record.title,
                    pdf_uuid
                )
                .into());
            }
            let bytes = response.bytes().await?.to_vec();
            raw_text = tokio::task::spawn_blocking(move || pdf_extract::extract_text_from_mem(&bytes))
                .await
                .map_err(|e| format!("PDF task join error: {}", e))?
                .map_err(|e| format!("pdf-extract memory error for '{}': {}", record.title, e))?;
        } else {
            return Err(format!("No text_bitstream_uuid or PDF source for act '{}'", record.title).into());
        }
    }

    if raw_text.trim().is_empty() {
        return Err(format!("Empty text content for act '{}'", record.title).into());
    }

    // 2. Parse into sections
    let parsed = StatuteParser::parse(&record.title, record.act_year, &raw_text);
    let sections_count = parsed.sections.len();

    if sections_count == 0 {
        warn!(
            "⚠ No sections parsed for '{}' (year={:?}). Writing minimal index only.",
            record.title, record.act_year
        );
    }

    // 3. Write OKF Markdown and index each section into SQLite
    let engine = LegalSearchEngine::new(db_path)?;
    let conn = engine.get_connection()?;

    let writer = OKFWriter::new(kb_dir);
    let act_slug_str = parsed.act_id.to_lowercase().replace('_', "-");
    let okf_dir = kb_dir
        .join("central-acts")
        .join(&act_slug_str)
        .to_string_lossy()
        .to_string();

    let mut toc_pairs: Vec<(String, String)> = Vec::with_capacity(sections_count);

    let is_repealed_code = matches!(
        act_slug_str.as_str(),
        "in-act-1860-indian-penal-code-1860"
            | "in-act-1974-code-of-criminal-procedure-1973"
            | "in-act-1973-code-of-criminal-procedure-1973"
            | "in-act-1872-indian-evidence-act-1872"
    );

    for parsed_sec in &parsed.sections {
        let mut doc: OKFSectionDocument = convert_parsed_section_to_okf(&parsed, parsed_sec, &act_slug_str);
        if is_repealed_code {
            doc.metadata.temporal.status = "repealed".to_string();
            doc.metadata.temporal.repealed_date = Some("2024-07-01".to_string());
        }

        let written_path = match writer.write_section(&doc) {
            Ok(p) => p,
            Err(e) => {
                warn!("  ✗ Failed to write sec {} of '{}': {}", parsed_sec.section_number, record.title, e);
                continue;
            }
        };

        let rel_path = written_path
            .strip_prefix(kb_dir)
            .unwrap_or(&written_path)
            .to_string_lossy()
            .to_string();

        if let Err(e) = engine.index_section(&doc, &rel_path) {
            warn!("  ✗ Failed to index sec {} of '{}': {}", parsed_sec.section_number, record.title, e);
        }

        toc_pairs.push((parsed_sec.section_number.clone(), parsed_sec.title.clone()));
    }

    // 4. Write act index
    let toc_refs: Vec<(&str, &str)> = toc_pairs
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();

    if let Err(e) = writer.write_act_index(
        &parsed.act_id,
        &parsed.title,
        parsed.enacted_year,
        &parsed.preamble,
        &toc_refs,
    ) {
        warn!("  ✗ Failed to write act index for '{}': {}", record.title, e);
    }

    // 5. Mark compiled in ledger
    ledger::mark_act_compiled(&conn, &record.act_uuid, toc_pairs.len(), &okf_dir)?;

    Ok(toc_pairs.len())
}

/// Compile pending (downloaded) acts to OKF Markdown concurrently with rate limiting.
pub async fn compile_pending_okf(
    conn: Arc<Mutex<Connection>>,
    client: &reqwest::Client,
    kb_dir: &Path,
    engine: &LegalSearchEngine,
    limit: usize,
    concurrency: usize,
) -> Result<CompileReport, Box<dyn std::error::Error + Send + Sync>> {
    // Fetch pending acts while holding the lock briefly
    let records = {
        let guard = conn.lock().await;
        ledger::get_pending_compilations(&guard, limit)?
    };

    let total = records.len();
    info!("📚 OKF compilation: {} acts pending (limit={}, concurrency={})", total, limit, concurrency);

    if total == 0 {
        info!("✅ No acts pending compilation.");
        return Ok(CompileReport::default());
    }

    let semaphore = Arc::new(Semaphore::new(concurrency));
    let mut handles = Vec::with_capacity(total);
    let db_path_buf = engine.db_path().to_path_buf();

    for (idx, record) in records.into_iter().enumerate() {
        let sem = semaphore.clone();
        let client = client.clone();
        let kb_dir = kb_dir.to_path_buf();
        let conn_clone = conn.clone();
        let db_path = db_path_buf.clone();

        let handle = tokio::spawn(async move {
            let _permit = sem.acquire().await.unwrap();

            info!("[{}/{}] Compiling: '{}'", idx + 1, total, record.title);

            // Polite rate-limit: 250ms between requests
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;

            match compile_act_to_okf(&record, &client, &kb_dir, &db_path).await {
                Ok(secs) => {
                    info!("  ✓ [{}] {} sections compiled", record.title, secs);
                    (record.act_uuid.clone(), Ok(secs))
                }
                Err(e) => {
                    error!("  ✗ [{}] Error: {}", record.title, e);
                    // Mark failed in ledger via shared conn
                    if let Ok(g) = conn_clone.try_lock() {
                        let _ = ledger::mark_download_failed(&g, &record.act_uuid, &e.to_string());
                    }
                    (record.act_uuid.clone(), Err(e.to_string()))
                }
            }
        });

        handles.push(handle);
    }

    let mut report = CompileReport {
        attempted: total,
        ..Default::default()
    };

    for handle in handles {
        match handle.await {
            Ok((_uuid, Ok(secs))) => {
                report.successful += 1;
                report.total_sections += secs;
            }
            Ok((_uuid, Err(_))) => {
                report.failed += 1;
            }
            Err(e) => {
                error!("Task join error: {}", e);
                report.failed += 1;
            }
        }
    }

    info!(
        "✅ OKF compilation complete: {}/{} successful, {} sections, {} failed",
        report.successful, report.attempted, report.total_sections, report.failed
    );

    Ok(report)
}
