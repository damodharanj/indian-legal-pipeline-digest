use crate::schema::OKFSectionDocument;
use crate::search::citation::CitationResolver;
use crate::search::synonyms::LegalSynonymExpander;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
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
            "#,
        )?;
        Ok(())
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

        tx.execute(
            r#"
            INSERT OR REPLACE INTO statutes (
                id, act_id, act_title, chapter, section_number, title,
                normative_type, cognizable, bailable, file_path
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            "#,
            params![
                doc.metadata.id,
                doc.metadata.act_id,
                doc.metadata.act_title,
                doc.metadata.chapter,
                doc.metadata.section_number,
                doc.metadata.title,
                normative_type,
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
                if let Ok(Some(res)) = self.get_by_act_and_section(&corpus_act_id, &citation.section_number) {
                    direct_hits.push(res);
                }
            }
            for succ in &citation.successor_citations {
                let succ_corpus_act = self.resolver.resolve_corpus_act_id(&succ.act_id);
                if let Ok(Some(res)) = self.get_by_act_and_section(&succ_corpus_act, &succ.section_number) {
                    if !direct_hits.iter().any(|h| h.id == res.id) {
                        direct_hits.push(res);
                    }
                }
            }
            if !direct_hits.is_empty() {
                return Ok(direct_hits);
            }
        }

        // 2. Legal Synonym Expansion + Safe FTS5 Sanitization
        let base_fts = sanitize_fts5_query(query);
        let extra_terms = self.expander.expand_terms(query);
        let fts_query = if extra_terms.is_empty() {
            base_fts
        } else {
            format!("({}) OR ({})", base_fts, extra_terms.join(" OR "))
        };

        let conn = self.get_connection()?;
        let mut sql = String::from(
            r#"
            SELECT 
                s.id, s.act_id, s.act_title, s.chapter, s.section_number, s.title,
                s.normative_type, s.cognizable, s.bailable, s.file_path,
                snippet(statutes_fts, 4, '<mark>', '</mark>', '...', 25) as snip,
                bm25(statutes_fts, 3.0, 5.0, 5.0, 1.5, 1.0, 1.0, 0.5) as rank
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

        sql.push_str(" ORDER BY rank LIMIT ");
        sql.push_str(&limit.to_string());

        let mut stmt = conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::ToSql> = bind_params.iter().map(|b| b.as_ref()).collect();
        let mut rows = stmt.query(param_refs.as_slice())?;

        let mut results = Vec::new();
        while let Some(row) = rows.next()? {
            let rank: f64 = row.get(11)?;
            results.push(SearchResult {
                id: row.get(0)?,
                act_id: row.get(1)?,
                act_title: row.get(2)?,
                chapter: row.get(3)?,
                section_number: row.get(4)?,
                title: row.get(5)?,
                normative_type: row.get(6)?,
                cognizable: row.get::<_, Option<i32>>(7)?.map(|v| v == 1),
                bailable: row.get::<_, Option<i32>>(8)?.map(|v| v == 1),
                file_path: row.get(9)?,
                snippet: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                score: (-(rank * 100.0).round()) / 100.0,
                match_type: "bm25_lexical".to_string(),
            });
        }

        Ok(results)
    }

    pub fn get_by_id(&self, canonical_id: &str) -> rusqlite::Result<Option<SearchResult>> {
        let conn = self.get_connection()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT 
                id, act_id, act_title, chapter, section_number, title,
                normative_type, cognizable, bailable, file_path
            FROM statutes
            WHERE id = ?1
            "#,
        )?;

        let mut rows = stmt.query(params![canonical_id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(SearchResult {
                id: row.get(0)?,
                act_id: row.get(1)?,
                act_title: row.get(2)?,
                chapter: row.get(3)?,
                section_number: row.get(4)?,
                title: row.get(5)?,
                normative_type: row.get(6)?,
                cognizable: row.get::<_, Option<i32>>(7)?.map(|v| v == 1),
                bailable: row.get::<_, Option<i32>>(8)?.map(|v| v == 1),
                file_path: row.get(9)?,
                snippet: String::new(),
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
                id, act_id, act_title, chapter, section_number, title,
                normative_type, cognizable, bailable, file_path
            FROM statutes
            WHERE LOWER(act_id) = LOWER(?1) AND LOWER(section_number) = LOWER(?2)
            LIMIT 1
            "#,
        )?;

        let mut rows = stmt.query(params![act_id, section_number])?;
        if let Some(row) = rows.next()? {
            Ok(Some(SearchResult {
                id: row.get(0)?,
                act_id: row.get(1)?,
                act_title: row.get(2)?,
                chapter: row.get(3)?,
                section_number: row.get(4)?,
                title: row.get(5)?,
                normative_type: row.get(6)?,
                cognizable: row.get::<_, Option<i32>>(7)?.map(|v| v == 1),
                bailable: row.get::<_, Option<i32>>(8)?.map(|v| v == 1),
                file_path: row.get(9)?,
                snippet: String::new(),
                score: 100.0,
                match_type: "exact_citation".to_string(),
            }))
        } else {
            Ok(None)
        }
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
            } else if word.len() >= 2 {
                tokens.push(format!("{}*", word));
            } else {
                tokens.push(word);
            }
        } else {
            chars.next();
        }
    }

    // Strip leading/trailing boolean operators
    while tokens.first().map_or(false, |t| t == "OR" || t == "AND") {
        tokens.remove(0);
    }
    while tokens.last().map_or(false, |t| t == "OR" || t == "AND") {
        tokens.pop();
    }

    if tokens.is_empty() {
        "\"\"".to_string()
    } else {
        tokens.join(" ")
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

        let q2 = "cheque bounce";
        assert_eq!(sanitize_fts5_query(q2), "cheque* bounce*");
    }
}
