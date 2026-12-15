use crate::search::indexer::LegalSearchEngine;
use crate::search::citation::CitationResolver;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub struct LegalMCPTools {
    search_engine: LegalSearchEngine,
    resolver: CitationResolver,
    base_dir: PathBuf,
}

impl LegalMCPTools {
    pub fn new<P: AsRef<Path>, B: AsRef<Path>>(db_path: P, base_dir: B) -> Result<Self, String> {
        let search_engine = LegalSearchEngine::new(db_path).map_err(|e| e.to_string())?;
        if let Ok(conn) = search_engine.get_connection() {
            let _ = crate::crawler::ledger::init_sync_board(&conn);
        }
        let mut resolver = CitationResolver::new();
        if let Ok(conn) = search_engine.get_connection() {
            let _ = resolver.load_corpus_aliases(&conn);
        }
        Ok(Self {
            search_engine,
            resolver,
            base_dir: base_dir.as_ref().to_path_buf(),
        })
    }

    pub fn search_statutes(
        &self,
        query: &str,
        act_id: Option<&str>,
        cognizable: Option<bool>,
        bailable: Option<bool>,
        limit: usize,
    ) -> Value {
        let normalized_act = act_id.map(|a| self.resolver.resolve_corpus_act_id(a));
        match self
            .search_engine
            .search(query, normalized_act.as_deref(), cognizable, bailable, limit)
        {
            Ok(results) => json!({
                "query": query,
                "count": results.len(),
                "results": results
            }),
            Err(e) => json!({ "error": format!("Search failed: {}", e) }),
        }
    }

    pub fn get_section(&self, act_id: &str, section_number: &str) -> Value {
        let mut act_slug = self.resolver.resolve_act_slug(act_id);
        let sec_slug = section_number.to_lowercase();
        let candidate = self
            .base_dir
            .join("central-acts")
            .join(&act_slug)
            .join("sections")
            .join(format!("sec-{}.md", sec_slug));

        // Fallback to raw slug or DB act_id lookup if alias mapping didn't match an existing directory
        let file_path = if candidate.exists() {
            candidate
        } else {
            let raw_slug = act_id.to_lowercase().replace('_', "-");
            let raw_candidate = self
                .base_dir
                .join("central-acts")
                .join(&raw_slug)
                .join("sections")
                .join(format!("sec-{}.md", sec_slug));
            if raw_candidate.exists() {
                act_slug = raw_slug;
                raw_candidate
            } else if let Some(db_slug) = self.search_engine.find_act_dir_by_id(act_id) {
                act_slug = db_slug.clone();
                self.base_dir
                    .join("central-acts")
                    .join(&db_slug)
                    .join("sections")
                    .join(format!("sec-{}.md", sec_slug))
            } else {
                raw_candidate
            }
        };

        if !file_path.exists() {
            return json!({
                "error": format!("Section {} of Act {} not found", section_number, act_id),
                "code": "SECTION_NOT_FOUND"
            });
        }

        match std::fs::read_to_string(&file_path) {
            Ok(content) => json!({
                "act_id": act_id,
                "resolved_act_slug": act_slug,
                "section_number": section_number,
                "content": content
            }),
            Err(e) => json!({ "error": format!("Failed to read section file: {}", e) }),
        }
    }

    pub fn resolve_citation(&self, citation: &str) -> Value {
        if let Some(mat) = self.resolver.resolve(citation) {
            // Verify the section actually exists in the indexed corpus (unless struck down / omitted)
            let db_populated = self.search_engine.total_count().unwrap_or(0) > 0;
            if db_populated && !mat.struck_down && mat.status != "omitted" && mat.status != "partially_struck_down" {
                let corpus_act_id = self.resolver.resolve_corpus_act_id(&mat.act_id);
                let exists_in_db = self
                    .search_engine
                    .get_by_id(&mat.canonical_id)
                    .ok()
                    .flatten()
                    .is_some()
                    || self
                        .search_engine
                        .get_by_act_and_section(&corpus_act_id, &mat.section_number)
                        .ok()
                        .flatten()
                        .is_some();
                let exists_on_disk = self.base_dir.join(&mat.relative_path).exists();
                if !exists_in_db && !exists_on_disk {
                    return json!({
                        "error": format!("Section {} of {} does not exist in the statutory corpus.", mat.section_number, mat.act_id),
                        "code": "SECTION_NOT_FOUND",
                        "not_found": true
                    });
                }
            }
            json!(mat)
        } else {
            json!({
                "error": format!("Could not resolve citation '{}'. Try formats like 'S. 420 IPC', 'BNS 318(4)', 'u/s 138 NI Act', 'Art. 21 Constitution'.", citation),
                "code": "INVALID_CITATION"
            })
        }
    }

    pub fn get_act_outline(&self, act_id: &str) -> Value {
        let mut act_slug = self.resolver.resolve_act_slug(act_id);
        let candidate = self.base_dir.join("central-acts").join(&act_slug).join("index.md");
        let index_path = if candidate.exists() {
            candidate
        } else {
            let raw_slug = act_id.to_lowercase().replace('_', "-");
            let raw_candidate = self.base_dir.join("central-acts").join(&raw_slug).join("index.md");
            if raw_candidate.exists() {
                act_slug = raw_slug;
                raw_candidate
            } else if let Some(db_slug) = self.search_engine.find_act_dir_by_id(act_id) {
                act_slug = db_slug.clone();
                self.base_dir.join("central-acts").join(&db_slug).join("index.md")
            } else {
                raw_candidate
            }
        };

        if !index_path.exists() {
            return json!({
                "error": format!("Act outline for {} not found", act_id),
                "code": "ACT_NOT_FOUND"
            });
        }

        match std::fs::read_to_string(&index_path) {
            Ok(content) => json!({
                "act_id": act_id,
                "resolved_act_slug": act_slug,
                "outline": content
            }),
            Err(e) => json!({ "error": format!("Failed to read act index: {}", e) }),
        }
    }

    pub fn list_acts(&self, query: Option<&str>, limit: usize) -> Value {
        match self.search_engine.list_acts(query, limit) {
            Ok(acts) => json!({
                "count": acts.len(),
                "acts": acts
            }),
            Err(e) => json!({ "error": format!("Failed to list acts: {}", e) }),
        }
    }

    pub fn get_sync_status(&self) -> Value {
        match self.search_engine.get_connection() {
            Ok(conn) => match crate::crawler::ledger::get_board_summary(&conn) {
                Ok(summary) => json!(summary),
                Err(e) => json!({ "error": format!("Failed to read sync board: {}", e) }),
            },
            Err(e) => json!({ "error": format!("Database connection error: {}", e) }),
        }
    }

    pub fn get_recent_statutory_updates(&self, limit: usize) -> Value {
        match self.search_engine.get_connection() {
            Ok(conn) => match crate::crawler::ledger::get_recent_statutory_updates(&conn, limit) {
                Ok(updates) => json!({
                    "count": updates.len(),
                    "updates": updates
                }),
                Err(e) => json!({ "error": format!("Failed to fetch updates: {}", e) }),
            },
            Err(e) => json!({ "error": format!("Database connection error: {}", e) }),
        }
    }

    pub fn query_sync_board(
        &self,
        search: Option<&str>,
        status: Option<&str>,
        page: usize,
        limit: usize,
    ) -> Result<(Vec<crate::crawler::ledger::ActSyncRecord>, usize), String> {
        let conn = self.search_engine.get_connection().map_err(|e| e.to_string())?;
        crate::crawler::ledger::query_sync_board(&conn, search, status, page, limit)
            .map_err(|e| e.to_string())
    }

    pub fn get_act(&self, uuid: &str) -> Result<Option<crate::crawler::ledger::ActSyncRecord>, String> {
        let conn = self.search_engine.get_connection().map_err(|e| e.to_string())?;
        crate::crawler::ledger::get_act_by_uuid(&conn, uuid).map_err(|e| e.to_string())
    }

    pub fn get_connection(&self) -> rusqlite::Result<rusqlite::Connection> {
        self.search_engine.get_connection()
    }
}
