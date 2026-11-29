pub mod client;
pub mod downloader;
pub mod ledger;

use client::IndiaCodeClient;
use downloader::{DownloadReport, PdfDownloader};
use ledger::{
    get_pending_downloads, init_sync_board, upsert_discovered_act, ActSyncRecord,
};
use rusqlite::Connection;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::info;

/// Crawls the India Code DSpace discovery API and populates the SQLite sync board
pub async fn sync_catalog(
    conn: Arc<Mutex<Connection>>,
    client: &IndiaCodeClient,
    max_pages: Option<usize>,
) -> Result<usize, Box<dyn std::error::Error>> {
    {
        let db = conn.lock().await;
        init_sync_board(&db)?;
    }

    let mut current_page = 0;
    let page_size = 20;
    let mut total_discovered = 0;

    info!("Starting India Code Central Acts catalog synchronization...");

    loop {
        info!("Fetching catalog page {}...", current_page);
        let resp = client.fetch_catalog_page(current_page, page_size, true).await?;
        let objects = resp.embedded.search_result.embedded.objects;

        if objects.is_empty() {
            break;
        }

        {
            let db = conn.lock().await;
            for obj in objects {
                let item = obj.embedded.indexable_object;
                let act_year = item.get_act_year();
                let accessioned_date = item.get_accessioned_date();
                let title = item.name.clone().unwrap_or_else(|| "Unknown Act".to_string());
                let handle = item.handle.clone().unwrap_or_default();

                let record = ActSyncRecord {
                    act_uuid: item.uuid,
                    handle,
                    title,
                    act_year,
                    accessioned_date,
                    pdf_bitstream_uuid: None,
                    pdf_filename: None,
                    pdf_checksum_md5: None,
                    pdf_size_bytes: None,
                    pdf_local_path: None,
                    text_bitstream_uuid: None,
                    text_checksum_md5: None,
                    status: "discovered".to_string(),
                    last_error: None,
                    sections_count: None,
                    okf_dir: None,
                    updated_at: String::new(),
                };

                upsert_discovered_act(&db, &record)?;
                total_discovered += 1;
            }
        }

        current_page += 1;
        if let Some(max) = max_pages {
            if current_page >= max {
                break;
            }
        }

        if current_page >= resp.embedded.search_result.page.total_pages {
            break;
        }

        // Polite delay between catalog pages
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }

    info!(
        "Catalog sync complete. Tracked {} Central Acts on the sync board.",
        total_discovered
    );

    Ok(total_discovered)
}

/// Downloads pending PDFs concurrently from India Code using the SQLite message board
pub async fn download_pending_pdfs(
    conn: Arc<Mutex<Connection>>,
    client: &IndiaCodeClient,
    out_dir: &Path,
    limit: usize,
    concurrency: usize,
) -> Result<DownloadReport, Box<dyn std::error::Error>> {
    let pending_tasks = {
        let db = conn.lock().await;
        get_pending_downloads(&db, limit)?
    };

    if pending_tasks.is_empty() {
        info!("No pending PDF downloads on the message board.");
        return Ok(DownloadReport::default());
    }

    info!(
        "Processing {} pending downloads with concurrency {}...",
        pending_tasks.len(),
        concurrency
    );

    let downloader = PdfDownloader::with_client(client.clone(), out_dir, concurrency);
    let report = downloader.process_pending(conn, pending_tasks).await;

    info!(
        "PDF download run complete: {} attempted, {} successful, {} failed, {} bytes transferred.",
        report.total_attempted, report.successful, report.failed, report.bytes_downloaded
    );

    Ok(report)
}

/// Identifies acts with Hindi PDFs, re-resolves official English bitstreams, and replaces them on disk
pub async fn fix_hindi_pdf_downloads(
    conn: Arc<Mutex<Connection>>,
    client: &IndiaCodeClient,
    out_dir: &Path,
    limit: usize,
    concurrency: usize,
) -> Result<DownloadReport, Box<dyn std::error::Error>> {
    let tasks = {
        let db = conn.lock().await;
        ledger::get_acts_with_hindi_pdfs(&db, limit)?
    };

    if tasks.is_empty() {
        info!("No acts with Hindi PDFs found on the sync board.");
        return Ok(DownloadReport::default());
    }

    info!(
        "Found {} acts with Hindi PDFs to replace with official English editions (concurrency={})...",
        tasks.len(),
        concurrency
    );

    let downloader = PdfDownloader::with_client(client.clone(), out_dir, concurrency);
    let report = downloader.process_pending(conn, tasks).await;

    info!(
        "Hindi PDF remediation complete: {} attempted, {} successful, {} failed, {} bytes transferred.",
        report.total_attempted, report.successful, report.failed, report.bytes_downloaded
    );

    Ok(report)
}

/// Downloads a single PDF for a specific Act UUID on demand
pub async fn download_single_act(
    conn: Arc<Mutex<Connection>>,
    client: &IndiaCodeClient,
    out_dir: &Path,
    act_uuid: &str,
) -> Result<ActSyncRecord, Box<dyn std::error::Error>> {
    PdfDownloader::download_single(conn, client, out_dir, act_uuid)
        .await
        .map_err(|e| -> Box<dyn std::error::Error> { e.to_string().into() })
}
