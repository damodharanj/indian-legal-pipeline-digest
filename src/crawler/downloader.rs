use crate::crawler::client::IndiaCodeClient;
use crate::crawler::ledger::{
    mark_download_complete, mark_download_failed, update_bitstream_info, ActSyncRecord,
};
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Semaphore};
use tracing::{error, info};

#[derive(Debug, Default)]
pub struct DownloadReport {
    pub total_attempted: usize,
    pub successful: usize,
    pub failed: usize,
    pub bytes_downloaded: u64,
}

pub struct PdfDownloader {
    client: IndiaCodeClient,
    out_dir: PathBuf,
    concurrency: usize,
}

impl PdfDownloader {
    pub fn new<P: AsRef<Path>>(out_dir: P, concurrency: usize) -> Self {
        Self::with_client(IndiaCodeClient::new(), out_dir, concurrency)
    }

    pub fn with_client<P: AsRef<Path>>(client: IndiaCodeClient, out_dir: P, concurrency: usize) -> Self {
        Self {
            client,
            out_dir: out_dir.as_ref().to_path_buf(),
            concurrency: concurrency.clamp(1, 8),
        }
    }

    pub async fn process_pending(
        &self,
        conn: Arc<Mutex<Connection>>,
        tasks: Vec<ActSyncRecord>,
    ) -> DownloadReport {
        let total_tasks = tasks.len();
        let semaphore = Arc::new(Semaphore::new(self.concurrency));
        let report = Arc::new(Mutex::new(DownloadReport::default()));
        let mut join_handles = Vec::new();

        for task in tasks {
            let permit = semaphore.clone().acquire_owned().await.unwrap();
            let client = self.client.clone();
            let out_dir = self.out_dir.clone();
            let conn_clone = conn.clone();
            let report_clone = report.clone();

            let handle = tokio::spawn(async move {
                let _permit = permit;
                let res = Self::download_one(&client, &conn_clone, &out_dir, &task).await;
                let mut rep = report_clone.lock().await;
                rep.total_attempted += 1;
                match res {
                    Ok(bytes) => {
                        rep.successful += 1;
                        rep.bytes_downloaded += bytes;
                        info!(
                            "[{}/{}] Successfully downloaded '{}' ({:.2} KB)",
                            rep.total_attempted,
                            total_tasks,
                            task.title,
                            bytes as f64 / 1024.0
                        );
                    }
                    Err(e) => {
                        rep.failed += 1;
                        error!(
                            "[{}/{}] Failed to download act '{}': {}",
                            rep.total_attempted, total_tasks, task.title, e
                        );
                    }
                }
                // Polite inter-request delay to protect server
                tokio::time::sleep(Duration::from_millis(250)).await;
            });

            join_handles.push(handle);
        }

        for handle in join_handles {
            let _ = handle.await;
        }

        let final_rep = report.lock().await;
        DownloadReport {
            total_attempted: final_rep.total_attempted,
            successful: final_rep.successful,
            failed: final_rep.failed,
            bytes_downloaded: final_rep.bytes_downloaded,
        }
    }

    async fn download_one(
        client: &IndiaCodeClient,
        conn: &Arc<Mutex<Connection>>,
        out_dir: &Path,
        task: &ActSyncRecord,
    ) -> Result<u64, Box<dyn std::error::Error + Send + Sync>> {
        // Step 1: If bitstream info is not yet in the ledger or is currently pointing to a Hindi PDF, fetch bundles from India Code
        let is_current_pdf_hindi = task
            .pdf_filename
            .as_deref()
            .map_or(false, crate::crawler::client::is_hindi_name);

        let (pdf_uuid, expected_md5) = match (&task.pdf_bitstream_uuid, &task.pdf_checksum_md5) {
            (Some(uuid), md5) if !is_current_pdf_hindi => (uuid.clone(), md5.clone()),
            _ => {
                info!("Resolving English bitstreams for '{}' ({})", task.title, task.act_uuid);
                let bundles = client.fetch_item_bundles(&task.act_uuid).await?;

                let pdf_bs = bundles.pdf_bitstream;
                let text_bs = bundles.text_bitstream;

                let (p_uuid, p_name, p_md5, p_size) = match &pdf_bs {
                    Some(bs) => (
                        Some(bs.uuid.as_str()),
                        bs.name.as_deref(),
                        bs.checksum.as_ref().and_then(|c| c.value.as_deref()),
                        bs.size_bytes,
                    ),
                    None => (None, None, None, None),
                };

                let (t_uuid, t_md5) = match &text_bs {
                    Some(bs) => (
                        Some(bs.uuid.as_str()),
                        bs.checksum.as_ref().and_then(|c| c.value.as_deref()),
                    ),
                    None => (None, None),
                };

                let db = conn.lock().await;
                update_bitstream_info(&db, &task.act_uuid, p_uuid, p_name, p_md5, p_size, t_uuid, t_md5)?;

                match p_uuid {
                    Some(u) => (u.to_string(), p_md5.map(|s| s.to_string())),
                    None => {
                        let err_msg = "No ORIGINAL PDF bitstream found for this enactment";
                        mark_download_failed(&db, &task.act_uuid, err_msg)?;
                        return Err(err_msg.into());
                    }
                }
            }
        };

        // Step 2: Generate clean slug and file destination
        let clean_slug = slugify_title(&task.title);
        let filename = format!("{}.pdf", clean_slug);
        let dest_path = out_dir.join(&filename);

        info!("Downloading PDF for '{}' -> {:?}", task.title, dest_path);

        // Step 3: Stream and verify MD5
        let (bytes_downloaded, calculated_md5) = match client
            .download_bitstream(&pdf_uuid, &dest_path, expected_md5.as_deref())
            .await
        {
            Ok(res) => res,
            Err(e) => {
                let err_str = e.to_string();
                let db = conn.lock().await;
                let _ = mark_download_failed(&db, &task.act_uuid, &err_str);
                return Err(e);
            }
        };

        // Step 4: Record success in SQLite ledger
        let db = conn.lock().await;
        mark_download_complete(
            &db,
            &task.act_uuid,
            dest_path.to_string_lossy().as_ref(),
            bytes_downloaded as i64,
            &calculated_md5,
        )?;

        info!(
            "Successfully downloaded '{}' ({} bytes, MD5 verified)",
            task.title, bytes_downloaded
        );

        Ok(bytes_downloaded)
    }

    pub async fn download_single(
        conn: Arc<Mutex<Connection>>,
        client: &IndiaCodeClient,
        out_dir: &Path,
        act_uuid: &str,
    ) -> Result<ActSyncRecord, Box<dyn std::error::Error + Send + Sync>> {
        let task = {
            let db = conn.lock().await;
            crate::crawler::ledger::get_act_by_uuid(&db, act_uuid)?
                .ok_or_else(|| format!("Act {} not found on sync board", act_uuid))?
        };

        Self::download_one(client, &conn, out_dir, &task).await?;

        let updated = {
            let db = conn.lock().await;
            crate::crawler::ledger::get_act_by_uuid(&db, act_uuid)?
                .ok_or_else(|| "Failed to fetch updated record".to_string())?
        };

        Ok(updated)
    }
}

fn slugify_title(title: &str) -> String {
    let mut clean = title.to_lowercase();
    if clean.starts_with("the ") {
        clean = clean[4..].to_string();
    }
    let re = regex::Regex::new(r"[^a-z0-9]+").unwrap();
    let slug = re.replace_all(&clean, "-").trim_matches('-').to_string();
    if slug.is_empty() {
        "act".to_string()
    } else {
        slug
    }
}
