use crate::schema::OKFSectionDocument;
use crate::search::citation::CitationResolver;
use crate::search::synonyms::LegalSynonymExpander;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub id: String,
    pub act_id: String,
    pub act_title: String,
    pub chapter: String,
    pub section_number: String,
    pub title: String,
    pub normative_type: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub successor_citation: Option<String>,
    pub cognizable: Option<bool>,
    pub bailable: Option<bool>,
    pub file_path: String,
    pub snippet: String,
    pub score: f64,
    pub match_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActSummary {
    pub act_id: String,
    pub act_title: String,
    pub section_count: usize,
}

pub struct LegalSearchEngine {
    db_path: PathBuf,
    resolver: CitationResolver,
    expander: LegalSynonymExpander,
}

impl LegalSearchEngine {
    pub fn new<P: AsRef<Path>>(db_path: P) -> rusqlite::Result<Self> {
        let path_buf = db_path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let engine = Self {
            db_path: path_buf,
            resolver: CitationResolver::new(),
            expander: LegalSynonymExpander::new(),
        };
        engine.init_db()?;
        Ok(engine)
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn get_connection(&self) -> rusqlite::Result<Connection> {
        let conn = Connection::open(&self.db_path)?;
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        conn.busy_timeout(std::time::Duration::from_millis(10000))?;
        conn.execute_batch("PRAGMA synchronous = NORMAL;")?;
        Ok(conn)
    }

    pub fn init_db(&self) -> rusqlite::Result<()> {
        let conn = self.get_connection()?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS statutes (
                id TEXT PRIMARY KEY,
                act_id TEXT NOT NULL,
                act_title TEXT NOT NULL,
                chapter TEXT NOT NULL,
                section_number TEXT NOT NULL,
                title TEXT NOT NULL,
                normative_type TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'in_force',
                successor_citation TEXT,
                cognizable INTEGER,
                bailable INTEGER,
                file_path TEXT NOT NULL
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS statutes_fts USING fts5(
                id UNINDEXED,
                act_title,
                section_number,
                title,
                body,
                provisos,
                explanations,
                illustrations,
                tokenize = 'porter unicode61'
            );

            CREATE TABLE IF NOT EXISTS legal_synonyms (
                term TEXT PRIMARY KEY,
                expansions TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS symspell_deletes (
                del_term TEXT NOT NULL,
                orig_term TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_symspell_del ON symspell_deletes(del_term);
            "#,
        )?;

        // Safe schema migration for existing DBs
        let _ = conn.execute(
            "ALTER TABLE statutes ADD COLUMN status TEXT NOT NULL DEFAULT 'in_force'",
            [],
        );
        let _ = conn.execute(
            "ALTER TABLE statutes ADD COLUMN successor_citation TEXT",
            [],
        );
        Ok(())
    }

    /// Batch-index multiple OKF documents in a single SQLite transaction (orders of magnitude faster for `index`).
    pub fn index_sections_batch(&self, items: &[(OKFSectionDocument, String)]) -> rusqlite::Result<usize> {
        let mut conn = self.get_connection()?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM statutes", [])?;
        tx.execute("DELETE FROM statutes_fts", [])?;
        {
            let mut ins_stat = tx.prepare(
                r#"
                INSERT INTO statutes (
                    id, act_id, act_title, chapter, section_number, title,
                    normative_type, status, successor_citation, cognizable, bailable, file_path
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                "#,
            )?;
            let mut ins_fts = tx.prepare(
                r#"
                INSERT INTO statutes_fts (
                    id, act_title, section_number, title, body, provisos, explanations, illustrations
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                "#,
            )?;

            for (doc, file_path) in items {
                let cognizable: Option<i32> = doc
                    .metadata
                    .classification
                    .as_ref()
                    .and_then(|c| c.cognizable)
                    .map(|b| if b { 1 } else { 0 });
                let bailable: Option<i32> = doc
                    .metadata
                    .classification
                    .as_ref()
                    .and_then(|c| c.bailable)
                    .map(|b| if b { 1 } else { 0 });
                let normative_type = format!("{:?}", doc.metadata.normative_type);
                let (status, successor_citation) = self.resolve_status_and_successor(doc);

                ins_stat.execute(params![
                    doc.metadata.id,
                    doc.metadata.act_id,
                    doc.metadata.act_title,
                    doc.metadata.chapter,
                    doc.metadata.section_number,
                    doc.metadata.title,
                    normative_type,
                    status,
                    successor_citation,
                    cognizable,
                    bailable,
                    file_path,
                ])?;

                ins_fts.execute(params![
                    doc.metadata.id,
                    doc.metadata.act_title,
                    doc.metadata.section_number,
                    doc.metadata.title,
                    doc.body_text,
                    doc.provisos.join(" "),
                    doc.explanations.join(" "),
                    doc.illustrations.join(" "),
                ])?;
            }
        }
        tx.commit()?;
        Ok(items.len())
    }

    pub fn index_section(&self, doc: &OKFSectionDocument, file_path: &str) -> rusqlite::Result<()> {
        let mut conn = self.get_connection()?;
        let tx = conn.transaction()?;

        let cognizable: Option<i32> = doc
            .metadata
            .classification
            .as_ref()
            .and_then(|c| c.cognizable)
            .map(|b| if b { 1 } else { 0 });
        let bailable: Option<i32> = doc
            .metadata
            .classification
            .as_ref()
            .and_then(|c| c.bailable)
            .map(|b| if b { 1 } else { 0 });
        let normative_type = format!("{:?}", doc.metadata.normative_type);

        let (status, successor_citation) = self.resolve_status_and_successor(doc);

        tx.execute(
            r#"
            INSERT OR REPLACE INTO statutes (
                id, act_id, act_title, chapter, section_number, title,
                normative_type, status, successor_citation, cognizable, bailable, file_path
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            "#,
            params![
                doc.metadata.id,
                doc.metadata.act_id,
                doc.metadata.act_title,
                doc.metadata.chapter,
                doc.metadata.section_number,
                doc.metadata.title,
                normative_type,
                status,
                successor_citation,
                cognizable,
                bailable,
                file_path,
            ],
        )?;

        // Delete from FTS first to avoid duplicate entries on reindex
        tx.execute("DELETE FROM statutes_fts WHERE id = ?1", params![doc.metadata.id])?;

        tx.execute(
            r#"
            INSERT INTO statutes_fts (
                id, act_title, section_number, title, body, provisos, explanations, illustrations
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            "#,
            params![
                doc.metadata.id,
                doc.metadata.act_title,
                doc.metadata.section_number,
                doc.metadata.title,
                doc.body_text,
                doc.provisos.join(" "),
                doc.explanations.join(" "),
                doc.illustrations.join(" "),
            ],
        )?;

        tx.commit()?;
        Ok(())
    }

    fn resolve_status_and_successor(&self, doc: &OKFSectionDocument) -> (String, Option<String>) {
        let mut status = doc.metadata.temporal.status.clone();
        let mut successor = doc.metadata.temporal.successor_provision.clone();

        let act_lower = doc.metadata.act_id.to_lowercase();
        let is_old_code = act_lower.contains("indian-penal-code")
            || act_lower.contains("code-of-criminal-procedure")
            || act_lower.contains("indian-evidence-act")
            || act_lower == "in-act-1860-45"
            || act_lower == "in-act-1974-02"
            || act_lower == "in-act-1872-01";

        if is_old_code && status == "in_force" {
            status = "repealed".to_string();
        }

        if successor.is_none() && is_old_code {
            let short_prefix = if act_lower.contains("indian-penal-code") || act_lower == "in-act-1860-45" {
                Some("IPC")
            } else if act_lower.contains("code-of-criminal-procedure") || act_lower == "in-act-1974-02" {
                Some("CrPC")
            } else if act_lower.contains("indian-evidence-act") || act_lower == "in-act-1872-01" {
                Some("Evidence Act")
            } else {
                None
            };
            if let Some(prefix) = short_prefix {
                let q = format!("{} {}", prefix, doc.metadata.section_number);
                if let Some(m) = self.resolver.resolve(&q) {
                    status = m.status;
                    if let Some(first_succ) = m.successor_citations.first() {
                        let sub = first_succ
                            .subsection
                            .as_ref()
                            .map(|s| format!("({})", s))
                            .unwrap_or_default();
                        successor = Some(format!(
                            "{} {}{}",
                            first_succ.act_name, first_succ.section_number, sub
                        ));
                    }
                }
            }
        }

        (status, successor)
    }

    /// Rebuilds the SQLite `legal_synonyms` and `symspell_deletes` tables for 1GB-friendly O(1) lookups.
    pub fn rebuild_dictionaries(&self) -> rusqlite::Result<usize> {
        let mut conn = self.get_connection()?;
        self.expander.sync_to_db(&conn)?;

        let mut vocab: HashSet<String> = HashSet::new();
        for term in self.expander.all_terms() {
            for w in term.split_whitespace() {
                if w.len() >= 4 && w.len() <= 24 && w.chars().all(|c| c.is_ascii_alphabetic()) {
                    vocab.insert(w.to_lowercase());
                }
            }
        }

        {
            let mut stmt = conn.prepare("SELECT title FROM statutes")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let text: String = row.get::<_, Option<String>>(0)?.unwrap_or_default();
                for raw_word in text.split(|c: char| !c.is_ascii_alphabetic()) {
                    if raw_word.len() >= 4 && raw_word.len() <= 24 {
                        vocab.insert(raw_word.to_ascii_lowercase());
                    }
                }
            }
        }

        let tx = conn.transaction()?;
        tx.execute("DELETE FROM symspell_deletes", [])?;
        {
            let mut ins = tx.prepare(
                "INSERT INTO symspell_deletes (del_term, orig_term) VALUES (?1, ?2)",
            )?;
            for word in &vocab {
                let max_ed = if word.len() <= 14 { 2 } else { 1 };
                let dels = generate_deletes(word, max_ed);
                for d in dels {
                    ins.execute(params![d, word])?;
                }
            }
        }
        tx.commit()?;
        Ok(vocab.len())
    }

    pub fn search(
        &self,
        query: &str,
        act_id_filter: Option<&str>,
        cognizable_filter: Option<bool>,
        bailable_filter: Option<bool>,
        limit: usize,
    ) -> rusqlite::Result<Vec<SearchResult>> {
        // 1. Direct Citation Routing (Exact O(1) match + concordance fallback)
        if let Some(citation) = self.resolver.resolve(query) {
            let mut direct_hits = Vec::new();
            if let Ok(Some(res)) = self.get_by_id(&citation.canonical_id) {
                direct_hits.push(res);
            } else {
                let corpus_act_id = self.resolver.resolve_corpus_act_id(&citation.act_id);
                if let Ok(Some(res)) =
                    self.get_by_act_and_section(&corpus_act_id, &citation.section_number)
                {
                    direct_hits.push(res);
                }
            }
            for succ in &citation.successor_citations {
                let succ_corpus_act = self.resolver.resolve_corpus_act_id(&succ.act_id);
                if let Ok(Some(res)) =
                    self.get_by_act_and_section(&succ_corpus_act, &succ.section_number)
                {
                    if !direct_hits.iter().any(|h| h.id == res.id) {
                        direct_hits.push(res);
                    }
                }
            }
            if !direct_hits.is_empty() {
                return Ok(direct_hits);
            }
        }

        let conn = self.get_connection()?;
        let results = self.run_fts_query(
            &conn,
            query,
            act_id_filter,
            cognizable_filter,
            bailable_filter,
            limit,
            "bm25_lexical",
        )?;

        if !results.is_empty() {
            return Ok(results);
        }

        // 2. SymSpell Typo-Tolerance Fallback (only when primary FTS5 returns 0 results)
        if let Some(corrected) = self.correct_query_symspell(&conn, query) {
            let fuzzy_results = self.run_fts_query(
                &conn,
                &corrected,
                act_id_filter,
                cognizable_filter,
                bailable_filter,
                limit,
                "symspell_fuzzy",
            )?;
            if !fuzzy_results.is_empty() {
                return Ok(fuzzy_results);
            }
        }

        Ok(Vec::new())
    }

    #[allow(clippy::too_many_arguments)]
    fn run_fts_query(
        &self,
        conn: &Connection,
        query: &str,
        act_id_filter: Option<&str>,
        cognizable_filter: Option<bool>,
        bailable_filter: Option<bool>,
        limit: usize,
        match_type: &str,
    ) -> rusqlite::Result<Vec<SearchResult>> {
        let base_fts = sanitize_fts5_query(query);
        let extra_terms = self.expander.expand_terms_with_db(Some(conn), query);
        let fts_query = if extra_terms.is_empty() {
            base_fts
        } else {
            format!("({}) OR ({})", base_fts, extra_terms.join(" OR "))
        };

        let mut sql = String::from(
            r#"
            SELECT 
                s.id, s.act_id, s.act_title, s.chapter, s.section_number, s.title,
                s.normative_type, s.status, s.successor_citation,
                s.cognizable, s.bailable, s.file_path,
                snippet(statutes_fts, 4, '<mark>', '</mark>', '...', 25) as snip,
                bm25(statutes_fts, 3.0, 5.0, 20.0, 1.5, 1.0, 1.0, 0.5) as rank
            FROM statutes_fts f
            JOIN statutes s ON f.id = s.id
            WHERE statutes_fts MATCH ?1
            "#,
        );

        let mut bind_params: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(fts_query)];
        let mut idx = 2;

        if let Some(act) = act_id_filter {
            sql.push_str(&format!(" AND s.act_id = ?{}", idx));
            bind_params.push(Box::new(act.to_string()));
            idx += 1;
        }
        if let Some(cog) = cognizable_filter {
            sql.push_str(&format!(" AND s.cognizable = ?{}", idx));
            bind_params.push(Box::new(if cog { 1i32 } else { 0i32 }));
            idx += 1;
        }
        if let Some(bail) = bailable_filter {
            sql.push_str(&format!(" AND s.bailable = ?{}", idx));
            bind_params.push(Box::new(if bail { 1i32 } else { 0i32 }));
        }

        // Boost in_force provisions above repealed/struck_down/omitted laws
        sql.push_str(
            " ORDER BY (CASE WHEN s.status = 'in_force' THEN 0 ELSE 1 END) ASC, rank ASC LIMIT ",
        );
        sql.push_str(&limit.to_string());

        let mut stmt = conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::ToSql> = bind_params.iter().map(|b| b.as_ref()).collect();
        let mut rows = stmt.query(param_refs.as_slice())?;

        let mut results = Vec::new();
        while let Some(row) = rows.next()? {
            let rank: f64 = row.get(13)?;
            results.push(SearchResult {
                id: row.get(0)?,
                act_id: row.get(1)?,
                act_title: row.get(2)?,
                chapter: row.get(3)?,
                section_number: row.get(4)?,
                title: row.get(5)?,
                normative_type: row.get(6)?,
                status: row.get(7)?,
                successor_citation: row.get(8)?,
                cognizable: row.get::<_, Option<i32>>(9)?.map(|v| v == 1),
                bailable: row.get::<_, Option<i32>>(10)?.map(|v| v == 1),
                file_path: row.get(11)?,
                snippet: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
                score: (-(rank * 100.0).round()) / 100.0,
                match_type: match_type.to_string(),
            });
        }

        Ok(results)
    }

    fn correct_query_symspell(&self, conn: &Connection, query: &str) -> Option<String> {
        let mut changed = false;
        let mut corrected_tokens = Vec::new();

        for raw in query.split_whitespace() {
            let clean: String = raw
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .collect::<String>()
                .to_ascii_lowercase();
            if clean.len() < 4 {
                corrected_tokens.push(raw.to_string());
                continue;
            }
            if let Some(best) = lookup_symspell(conn, &clean) {
                if best != clean {
                    changed = true;
                    corrected_tokens.push(best);
                    continue;
                }
            }
            corrected_tokens.push(raw.to_string());
        }

        if changed {
            Some(corrected_tokens.join(" "))
        } else {
            None
        }
    }

    pub fn get_by_id(&self, canonical_id: &str) -> rusqlite::Result<Option<SearchResult>> {
        let conn = self.get_connection()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT 
                s.id, s.act_id, s.act_title, s.chapter, s.section_number, s.title,
                s.normative_type, s.status, s.successor_citation,
                s.cognizable, s.bailable, s.file_path, f.body
            FROM statutes s
            LEFT JOIN statutes_fts f ON s.id = f.id
            WHERE s.id = ?1
            "#,
        )?;

        let mut rows = stmt.query(params![canonical_id])?;
        if let Some(row) = rows.next()? {
            let body: String = row.get::<_, Option<String>>(12)?.unwrap_or_default();
            Ok(Some(SearchResult {
                id: row.get(0)?,
                act_id: row.get(1)?,
                act_title: row.get(2)?,
                chapter: row.get(3)?,
                section_number: row.get(4)?,
                title: row.get(5)?,
                normative_type: row.get(6)?,
                status: row.get(7)?,
                successor_citation: row.get(8)?,
                cognizable: row.get::<_, Option<i32>>(9)?.map(|v| v == 1),
                bailable: row.get::<_, Option<i32>>(10)?.map(|v| v == 1),
                file_path: row.get(11)?,
                snippet: make_opening_snippet(&body, 300),
                score: 100.0,
                match_type: "exact_citation".to_string(),
            }))
        } else {
            Ok(None)
        }
    }

    pub fn get_by_act_and_section(
        &self,
        act_id: &str,
        section_number: &str,
    ) -> rusqlite::Result<Option<SearchResult>> {
        let conn = self.get_connection()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT 
                s.id, s.act_id, s.act_title, s.chapter, s.section_number, s.title,
                s.normative_type, s.status, s.successor_citation,
                s.cognizable, s.bailable, s.file_path, f.body
            FROM statutes s
            LEFT JOIN statutes_fts f ON s.id = f.id
            WHERE LOWER(s.act_id) = LOWER(?1) AND LOWER(s.section_number) = LOWER(?2)
            LIMIT 1
            "#,
        )?;

        let mut rows = stmt.query(params![act_id, section_number])?;
        if let Some(row) = rows.next()? {
            let body: String = row.get::<_, Option<String>>(12)?.unwrap_or_default();
            Ok(Some(SearchResult {
                id: row.get(0)?,
                act_id: row.get(1)?,
                act_title: row.get(2)?,
                chapter: row.get(3)?,
                section_number: row.get(4)?,
                title: row.get(5)?,
                normative_type: row.get(6)?,
                status: row.get(7)?,
                successor_citation: row.get(8)?,
                cognizable: row.get::<_, Option<i32>>(10 - 1)?.map(|v| v == 1),
                bailable: row.get::<_, Option<i32>>(10)?.map(|v| v == 1),
                file_path: row.get(11)?,
                snippet: make_opening_snippet(&body, 300),
                score: 100.0,
                match_type: "exact_citation".to_string(),
            }))
        } else {
            Ok(None)
        }
    }

    /// Resolves any Act ID (short or long) to a canonical file path prefix in `statutes`.
    pub fn find_act_dir_by_id(&self, act_id: &str) -> Option<String> {
        let conn = self.get_connection().ok()?;
        let pattern = format!("%{}%", act_id.to_lowercase());
        let file_path: String = conn
            .query_row(
                "SELECT file_path FROM statutes WHERE LOWER(act_id) = LOWER(?1) OR LOWER(file_path) LIKE ?2 LIMIT 1",
                params![act_id, pattern],
                |r| r.get(0),
            )
            .ok()?;
        // file_path looks like "central-acts/<slug>/sections/sec-1.md"
        file_path
            .split('/')
            .nth(1)
            .map(|s| s.to_string())
    }

    pub fn list_acts(&self, query: Option<&str>, limit: usize) -> rusqlite::Result<Vec<ActSummary>> {
        let conn = self.get_connection()?;
        let mut acts = Vec::new();
        if let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) {
            let pattern = format!("%{}%", q);
            let mut stmt = conn.prepare(
                "SELECT act_id, act_title, COUNT(*) as cnt FROM statutes WHERE act_title LIKE ?1 OR act_id LIKE ?1 GROUP BY act_id, act_title ORDER BY cnt DESC LIMIT ?2"
            )?;
            let mut rows = stmt.query(params![pattern, limit as i64])?;
            while let Some(row) = rows.next()? {
                acts.push(ActSummary {
                    act_id: row.get(0)?,
                    act_title: row.get(1)?,
                    section_count: row.get::<_, i64>(2)? as usize,
                });
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT act_id, act_title, COUNT(*) as cnt FROM statutes GROUP BY act_id, act_title ORDER BY act_title ASC LIMIT ?1"
            )?;
            let mut rows = stmt.query(params![limit as i64])?;
            while let Some(row) = rows.next()? {
                acts.push(ActSummary {
                    act_id: row.get(0)?,
                    act_title: row.get(1)?,
                    section_count: row.get::<_, i64>(2)? as usize,
                });
            }
        }
        Ok(acts)
    }

    pub fn total_count(&self) -> rusqlite::Result<i64> {
        let conn = self.get_connection()?;
        conn.query_row("SELECT count(*) FROM statutes", [], |r| r.get(0))
    }
}

fn make_opening_snippet(body: &str, max_chars: usize) -> String {
    let cleaned = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    let truncated: String = cleaned.chars().take(max_chars).collect();
    if let Some(pos) = truncated.rfind(' ') {
        format!("{}...", &truncated[..pos])
    } else {
        format!("{}...", truncated)
    }
}

fn generate_deletes(word: &str, max_edit: usize) -> Vec<String> {
    let mut deletes = HashSet::new();
    deletes.insert(word.to_string());
    let mut frontier = vec![word.to_string()];
    for _ in 0..max_edit {
        let mut next = Vec::new();
        for item in frontier {
            if item.len() <= 2 {
                continue;
            }
            for i in 0..item.len() {
                let mut d = String::with_capacity(item.len() - 1);
                d.push_str(&item[..i]);
                d.push_str(&item[i + 1..]);
                if deletes.insert(d.clone()) {
                    next.push(d);
                }
            }
        }
        frontier = next;
    }
    deletes.into_iter().collect()
}

fn lookup_symspell(conn: &Connection, query_word: &str) -> Option<String> {
    let dels = generate_deletes(query_word, 2);
    if dels.is_empty() {
        return None;
    }
    let placeholders: Vec<String> = (1..=dels.len()).map(|i| format!("?{}", i)).collect();
    let sql = format!(
        "SELECT DISTINCT orig_term FROM symspell_deletes WHERE del_term IN ({}) LIMIT 200",
        placeholders.join(",")
    );
    let mut stmt = conn.prepare(&sql).ok()?;
    let param_refs: Vec<&dyn rusqlite::ToSql> = dels.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
    let mut rows = stmt.query(param_refs.as_slice()).ok()?;

    let mut best: Option<(usize, String)> = None;
    while let Some(row) = rows.next().ok()? {
        let cand: String = row.get(0).ok()?;
        let dist = levenshtein(query_word, &cand);
        if dist <= 2 {
            if best.as_ref().map_or(true, |(bd, _)| dist < *bd) {
                best = Some((dist, cand));
                if dist == 0 {
                    break;
                }
            }
        }
    }
    best.map(|(_, w)| w)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b_bytes = b.as_bytes();
    let mut prev: Vec<usize> = (0..=b_bytes.len()).collect();
    let mut curr = vec![0; b_bytes.len() + 1];
    for (i, ca) in a.as_bytes().iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b_bytes.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            curr[j + 1] = (curr[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_bytes.len()]
}

pub fn sanitize_fts5_query(raw: &str) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut chars = raw.chars().peekable();

    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            // Consume quoted phrase intact
            chars.next();
            let mut phrase = String::new();
            while let Some(&ch) = chars.peek() {
                chars.next();
                if ch == '"' {
                    break;
                }
                if ch.is_alphanumeric() || ch == ' ' {
                    phrase.push(ch);
                }
            }
            let trimmed = phrase.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                tokens.push(format!("\"{}\"", trimmed));
            }
        } else if c == '(' || c == ')' {
            tokens.push(c.to_string());
            chars.next();
        } else if c.is_alphanumeric() {
            let mut word = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_alphanumeric() {
                    word.push(ch);
                    chars.next();
                } else {
                    break;
                }
            }
            if word.eq_ignore_ascii_case("OR") || word.eq_ignore_ascii_case("AND") {
                tokens.push(word.to_uppercase());
            } else if word.eq_ignore_ascii_case("NEAR") || word.eq_ignore_ascii_case("NOT") {
                // Quote FTS5 reserved keywords so malformed operator queries cannot error
                tokens.push(format!("\"{}\"", word));
            } else if word.len() >= 2 && word.is_ascii() {
                tokens.push(format!("{}*", word));
            } else {
                tokens.push(word);
            }
        } else {
            chars.next();
        }
    }

    // Balance parentheses: drop unmatched ')' and close/drop unmatched '('
    let mut balanced: Vec<String> = Vec::with_capacity(tokens.len());
    let mut open_indices: Vec<usize> = Vec::new();
    for tok in tokens {
        if tok == "(" {
            open_indices.push(balanced.len());
            balanced.push(tok);
        } else if tok == ")" {
            if open_indices.pop().is_some() {
                balanced.push(tok);
            }
        } else {
            balanced.push(tok);
        }
    }
    for idx in open_indices.into_iter().rev() {
        balanced.remove(idx);
    }

    // Strip leading/trailing or consecutive boolean operators
    let mut cleaned: Vec<String> = Vec::with_capacity(balanced.len());
    for tok in balanced {
        let is_op = tok == "OR" || tok == "AND";
        if is_op && (cleaned.is_empty() || cleaned.last().map_or(false, |p| p == "OR" || p == "AND" || p == "(")) {
            continue;
        }
        if tok == ")" && cleaned.last().map_or(false, |p| p == "(") {
            cleaned.pop();
            continue;
        }
        cleaned.push(tok);
    }
    while cleaned.last().map_or(false, |t| t == "OR" || t == "AND") {
        cleaned.pop();
    }

    if cleaned.is_empty() {
        "\"\"".to_string()
    } else {
        cleaned.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_fts5_preserves_phrases_and_parens() {
        let q = "(\"dishonour of cheque\" OR \"insufficiency of funds\")";
        let sanitized = sanitize_fts5_query(q);
        assert_eq!(sanitized, "( \"dishonour of cheque\" OR \"insufficiency of funds\" )");
    }

    #[test]
    fn test_sanitize_fts5_handles_malformed_operators() {
        let q = "(theft OR (bail NEAR*)";
        let sanitized = sanitize_fts5_query(q);
        assert!(!sanitized.is_empty());
        // Should have balanced parens and quoted NEAR
        assert_eq!(sanitized.matches('(').count(), sanitized.matches(')').count());
        assert!(sanitized.contains("\"NEAR\""));
    }
}
