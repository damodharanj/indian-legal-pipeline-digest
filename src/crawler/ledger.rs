use rusqlite::{params, Connection, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActSyncRecord {
    pub act_uuid: String,
    pub handle: String,
    pub title: String,
    pub act_year: Option<i32>,
    pub accessioned_date: String,
    pub pdf_bitstream_uuid: Option<String>,
    pub pdf_filename: Option<String>,
    pub pdf_checksum_md5: Option<String>,
    pub pdf_size_bytes: Option<i64>,
    pub pdf_local_path: Option<String>,
    pub text_bitstream_uuid: Option<String>,
    pub text_checksum_md5: Option<String>,
    pub status: String, // discovered, pending_download, downloading, downloaded, failed, compiled_okf
    pub last_error: Option<String>,
    pub sections_count: Option<usize>,
    pub okf_dir: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncBoardSummary {
    pub total_tracked: usize,
    pub discovered: usize,
    pub pending_download: usize,
    pub downloading: usize,
    pub downloaded: usize,
    pub failed: usize,
    pub compiled_okf: usize,
    pub total_sections: usize,
    pub total_downloaded_bytes: i64,
    pub latest_accessioned_date: Option<String>,
}

pub fn init_sync_board(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS crawler_sync_board (
            act_uuid TEXT PRIMARY KEY,
            handle TEXT NOT NULL,
            title TEXT NOT NULL,
            act_year INTEGER,
            accessioned_date TEXT NOT NULL,
            pdf_bitstream_uuid TEXT,
            pdf_filename TEXT,
            pdf_checksum_md5 TEXT,
            pdf_size_bytes INTEGER,
            pdf_local_path TEXT,
            text_bitstream_uuid TEXT,
            text_checksum_md5 TEXT,
            status TEXT NOT NULL DEFAULT 'discovered',
            last_error TEXT,
            sections_count INTEGER DEFAULT 0,
            okf_dir TEXT,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_sync_status ON crawler_sync_board(status);
        CREATE INDEX IF NOT EXISTS idx_sync_accessioned ON crawler_sync_board(accessioned_date DESC);"
    )?;

    // Safe column migrations for existing instances
    let _ = conn.execute("ALTER TABLE crawler_sync_board ADD COLUMN sections_count INTEGER DEFAULT 0;", []);
    let _ = conn.execute("ALTER TABLE crawler_sync_board ADD COLUMN okf_dir TEXT;", []);

    Ok(())
}

pub fn upsert_discovered_act(conn: &Connection, record: &ActSyncRecord) -> Result<()> {
    conn.execute(
        "INSERT INTO crawler_sync_board (
            act_uuid, handle, title, act_year, accessioned_date,
            pdf_bitstream_uuid, pdf_filename, pdf_checksum_md5, pdf_size_bytes,
            pdf_local_path, text_bitstream_uuid, text_checksum_md5,
            status, last_error, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, datetime('now'))
        ON CONFLICT(act_uuid) DO UPDATE SET
            title = excluded.title,
            act_year = excluded.act_year,
            accessioned_date = excluded.accessioned_date,
            handle = excluded.handle,
            updated_at = datetime('now')
        WHERE crawler_sync_board.accessioned_date != excluded.accessioned_date
           OR crawler_sync_board.title != excluded.title",
        params![
            record.act_uuid,
            record.handle,
            record.title,
            record.act_year,
            record.accessioned_date,
            record.pdf_bitstream_uuid,
            record.pdf_filename,
            record.pdf_checksum_md5,
            record.pdf_size_bytes,
            record.pdf_local_path,
            record.text_bitstream_uuid,
            record.text_checksum_md5,
            record.status,
            record.last_error,
        ],
    )?;
    Ok(())
}

pub fn update_bitstream_info(
    conn: &Connection,
    act_uuid: &str,
    pdf_uuid: Option<&str>,
    pdf_filename: Option<&str>,
    pdf_md5: Option<&str>,
    pdf_size: Option<i64>,
    text_uuid: Option<&str>,
    text_md5: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE crawler_sync_board
        SET pdf_bitstream_uuid = ?1,
            pdf_filename = ?2,
            pdf_checksum_md5 = ?3,
            pdf_size_bytes = ?4,
            text_bitstream_uuid = ?5,
            text_checksum_md5 = ?6,
            status = CASE WHEN status = 'compiled_okf' THEN 'compiled_okf' ELSE 'pending_download' END,
            updated_at = datetime('now')
        WHERE act_uuid = ?7",
        params![
            pdf_uuid,
            pdf_filename,
            pdf_md5,
            pdf_size,
            text_uuid,
            text_md5,
            act_uuid
        ],
    )?;
    Ok(())
}

pub fn mark_download_complete(
    conn: &Connection,
    act_uuid: &str,
    local_path: &str,
    size_bytes: i64,
    checksum_md5: &str,
) -> Result<()> {
    conn.execute(
        "UPDATE crawler_sync_board
        SET pdf_local_path = ?1,
            pdf_size_bytes = ?2,
            pdf_checksum_md5 = ?3,
            status = CASE WHEN status = 'compiled_okf' THEN 'compiled_okf' ELSE 'downloaded' END,
            last_error = NULL,
            updated_at = datetime('now')
        WHERE act_uuid = ?4",
        params![local_path, size_bytes, checksum_md5, act_uuid],
    )?;
    Ok(())
}

pub fn mark_download_failed(conn: &Connection, act_uuid: &str, error: &str) -> Result<()> {
    conn.execute(
        "UPDATE crawler_sync_board
        SET status = 'failed',
            last_error = ?1,
            updated_at = datetime('now')
        WHERE act_uuid = ?2",
        params![error, act_uuid],
    )?;
    Ok(())
}

pub fn mark_act_compiled(
    conn: &Connection,
    act_uuid: &str,
    sections_count: usize,
    okf_dir: &str,
) -> Result<()> {
    conn.execute(
        "UPDATE crawler_sync_board
        SET status = 'compiled_okf',
            sections_count = ?1,
            okf_dir = ?2,
            last_error = NULL,
            updated_at = datetime('now')
        WHERE act_uuid = ?3",
        params![sections_count as i64, okf_dir, act_uuid],
    )?;
    Ok(())
}

pub fn get_pending_compilations(conn: &Connection, limit: usize) -> Result<Vec<ActSyncRecord>> {
    let mut stmt = conn.prepare(
        "SELECT act_uuid, handle, title, act_year, accessioned_date,
               pdf_bitstream_uuid, pdf_filename, pdf_checksum_md5, pdf_size_bytes,
               pdf_local_path, text_bitstream_uuid, text_checksum_md5,
               status, last_error, updated_at, sections_count, okf_dir
        FROM crawler_sync_board
        WHERE status = 'downloaded'
        ORDER BY act_year DESC, title ASC
        LIMIT ?1",
    )?;

    let rows = stmt.query_map(params![limit as i64], map_act_row)?;
    let mut records = Vec::new();
    for r in rows {
        records.push(r?);
    }
    Ok(records)
}

fn map_act_row(row: &rusqlite::Row) -> rusqlite::Result<ActSyncRecord> {
    Ok(ActSyncRecord {
        act_uuid: row.get(0)?,
        handle: row.get(1)?,
        title: row.get(2)?,
        act_year: row.get(3)?,
        accessioned_date: row.get(4)?,
        pdf_bitstream_uuid: row.get(5)?,
        pdf_filename: row.get(6)?,
        pdf_checksum_md5: row.get(7)?,
        pdf_size_bytes: row.get(8)?,
        pdf_local_path: row.get(9)?,
        text_bitstream_uuid: row.get(10)?,
        text_checksum_md5: row.get(11)?,
        status: row.get(12)?,
        last_error: row.get(13)?,
        updated_at: row.get(14)?,
        sections_count: row.get(15).ok(),
        okf_dir: row.get(16).ok(),
    })
}

pub fn get_pending_downloads(conn: &Connection, limit: usize) -> Result<Vec<ActSyncRecord>> {
    let mut stmt = conn.prepare(
        "SELECT act_uuid, handle, title, act_year, accessioned_date,
               pdf_bitstream_uuid, pdf_filename, pdf_checksum_md5, pdf_size_bytes,
               pdf_local_path, text_bitstream_uuid, text_checksum_md5,
               status, last_error, updated_at, sections_count, okf_dir
        FROM crawler_sync_board
        WHERE status IN ('discovered', 'pending_download', 'failed')
        ORDER BY accessioned_date DESC
        LIMIT ?1",
    )?;

    let rows = stmt.query_map(params![limit as i64], map_act_row)?;
    let mut records = Vec::new();
    for r in rows {
        records.push(r?);
    }
    Ok(records)
}

pub fn get_acts_with_hindi_pdfs(conn: &Connection, limit: usize) -> Result<Vec<ActSyncRecord>> {
    let mut stmt = conn.prepare(
        "SELECT act_uuid, handle, title, act_year, accessioned_date,
               pdf_bitstream_uuid, pdf_filename, pdf_checksum_md5, pdf_size_bytes,
               pdf_local_path, text_bitstream_uuid, text_checksum_md5,
               status, last_error, updated_at, sections_count, okf_dir
        FROM crawler_sync_board
        WHERE LOWER(pdf_filename) LIKE 'h%' 
           OR LOWER(pdf_filename) LIKE '%hindi%' 
           OR LOWER(pdf_filename) LIKE '%_h.pdf' 
           OR LOWER(pdf_filename) LIKE '%-h.pdf'
        ORDER BY act_year DESC, title ASC
        LIMIT ?1",
    )?;

    let rows = stmt.query_map(params![limit as i64], map_act_row)?;
    let mut records = Vec::new();
    for r in rows {
        records.push(r?);
    }
    Ok(records)
}

pub fn get_recent_statutory_updates(conn: &Connection, limit: usize) -> Result<Vec<ActSyncRecord>> {
    let mut stmt = conn.prepare(
        "SELECT act_uuid, handle, title, act_year, accessioned_date,
               pdf_bitstream_uuid, pdf_filename, pdf_checksum_md5, pdf_size_bytes,
               pdf_local_path, text_bitstream_uuid, text_checksum_md5,
               status, last_error, updated_at, sections_count, okf_dir
        FROM crawler_sync_board
        ORDER BY accessioned_date DESC
        LIMIT ?1",
    )?;

    let rows = stmt.query_map(params![limit as i64], map_act_row)?;
    let mut records = Vec::new();
    for r in rows {
        records.push(r?);
    }
    Ok(records)
}

pub fn get_board_summary(conn: &Connection) -> Result<SyncBoardSummary> {
    let total_tracked: usize = conn.query_row(
        "SELECT COUNT(*) FROM crawler_sync_board",
        [],
        |r| r.get(0),
    )?;

    let count_status = |status: &str| -> Result<usize> {
        conn.query_row(
            "SELECT COUNT(*) FROM crawler_sync_board WHERE status = ?1",
            params![status],
            |r| r.get(0),
        )
    };

    let total_downloaded_bytes: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(pdf_size_bytes), 0) FROM crawler_sync_board WHERE status IN ('downloaded', 'compiled_okf')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let total_sections: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM statutes",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let latest_accessioned_date: Option<String> = conn
        .query_row(
            "SELECT accessioned_date FROM crawler_sync_board ORDER BY accessioned_date DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .ok();

    Ok(SyncBoardSummary {
        total_tracked,
        discovered: count_status("discovered")?,
        pending_download: count_status("pending_download")?,
        downloading: count_status("downloading")?,
        downloaded: count_status("downloaded")?,
        failed: count_status("failed")?,
        compiled_okf: count_status("compiled_okf")?,
        total_sections,
        total_downloaded_bytes,
        latest_accessioned_date,
    })
}

pub fn get_act_by_uuid(conn: &Connection, act_uuid: &str) -> Result<Option<ActSyncRecord>> {
    let mut stmt = conn.prepare(
        "SELECT act_uuid, handle, title, act_year, accessioned_date,
               pdf_bitstream_uuid, pdf_filename, pdf_checksum_md5, pdf_size_bytes,
               pdf_local_path, text_bitstream_uuid, text_checksum_md5,
               status, last_error, updated_at, sections_count, okf_dir
        FROM crawler_sync_board
        WHERE act_uuid = ?1",
    )?;

    let mut rows = stmt.query(params![act_uuid])?;
    if let Some(row) = rows.next()? {
        Ok(Some(map_act_row(row)?))
    } else {
        Ok(None)
    }
}

pub fn query_sync_board(
    conn: &Connection,
    search: Option<&str>,
    status: Option<&str>,
    page: usize,
    limit: usize,
) -> Result<(Vec<ActSyncRecord>, usize)> {
    let mut where_clauses = Vec::new();
    let mut params_vec: Vec<rusqlite::types::Value> = Vec::new();

    if let Some(st) = status {
        if !st.is_empty() && st != "all" {
            where_clauses.push("status = ?");
            params_vec.push(st.to_string().into());
        }
    }

    if let Some(s) = search {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            let pattern = format!("%{}%", trimmed);
            where_clauses.push("(title LIKE ? OR handle LIKE ? OR CAST(act_year AS TEXT) LIKE ?)");
            params_vec.push(pattern.clone().into());
            params_vec.push(pattern.clone().into());
            params_vec.push(pattern.into());
        }
    }

    let where_sql = if where_clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", where_clauses.join(" AND "))
    };

    // 1. Total count matching filters
    let count_sql = format!("SELECT COUNT(*) FROM crawler_sync_board {}", where_sql);
    let mut count_stmt = conn.prepare(&count_sql)?;
    let total: usize = count_stmt.query_row(rusqlite::params_from_iter(params_vec.iter()), |r| r.get(0))?;

    // 2. Paginated rows
    let offset = page * limit;
    let query_sql = format!(
        "SELECT act_uuid, handle, title, act_year, accessioned_date,
               pdf_bitstream_uuid, pdf_filename, pdf_checksum_md5, pdf_size_bytes,
               pdf_local_path, text_bitstream_uuid, text_checksum_md5,
               status, last_error, updated_at
        FROM crawler_sync_board
        {}
        ORDER BY accessioned_date DESC
        LIMIT ? OFFSET ?",
        where_sql
    );

    let mut query_params = params_vec;
    query_params.push((limit as i64).into());
    query_params.push((offset as i64).into());

    let mut query_stmt = conn.prepare(&query_sql)?;
    let rows = query_stmt.query_map(rusqlite::params_from_iter(query_params.iter()), |row| {
        Ok(ActSyncRecord {
            act_uuid: row.get(0)?,
            handle: row.get(1)?,
            title: row.get(2)?,
            act_year: row.get(3)?,
            accessioned_date: row.get(4)?,
            pdf_bitstream_uuid: row.get(5)?,
            pdf_filename: row.get(6)?,
            pdf_checksum_md5: row.get(7)?,
            pdf_size_bytes: row.get(8)?,
            pdf_local_path: row.get(9)?,
            text_bitstream_uuid: row.get(10)?,
            text_checksum_md5: row.get(11)?,
            status: row.get(12)?,
            last_error: row.get(13)?,
            updated_at: row.get(14)?,
            sections_count: None,
            okf_dir: None,
        })
    })?;

    let mut records = Vec::new();
    for r in rows {
        records.push(r?);
    }

    Ok((records, total))
}
