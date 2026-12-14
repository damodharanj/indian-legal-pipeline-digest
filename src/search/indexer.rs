use crate::schema::OKFSectionDocument;
use crate::search::citation::CitationResolver;
use crate::search::glossary::{GlossaryStore, LawStatus, RelatedProvision};
use crate::search::synonyms::LegalSynonymExpander;
use crate::search::tantivy_engine::TantivySearchEngine;
use crate::search::vector_engine::{reciprocal_rank_fusion, VectorSearchEngine};
use regex::Regex;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct StageTimings {
    pub glossary_ms: f64,
    pub lexical_ms: f64,
    pub vector_ms: f64,
    pub cross_encoder_ms: f64,
    pub total_ms: f64,
    pub ce_candidates: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RetrievalSignals {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lexical_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glossary_hit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glossary_boost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temporal_rule: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchResult {
    pub id: String,
    pub act_id: String,
    pub act_title: String,
    pub chapter: String,
    pub section_number: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subsection: Option<String>,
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
    #[serde(skip)]
    pub lexical_field_tier: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub law_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_law_equivalent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legal_note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related_provisions: Vec<RelatedProvision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special_law_override: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retrieval_signals: Option<RetrievalSignals>,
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
    glossary: GlossaryStore,
    tantivy: Option<TantivySearchEngine>,
    vectors: VectorSearchEngine,
}

impl LegalSearchEngine {
    pub fn new<P: AsRef<Path>>(db_path: P) -> rusqlite::Result<Self> {
        let path_buf = db_path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let tantivy_dir = TantivySearchEngine::index_dir_for_db(&path_buf);
        let tantivy = TantivySearchEngine::open_or_create(&tantivy_dir).ok();
        let vec_dir = VectorSearchEngine::index_dir_for_db(&path_buf);
        let vectors = VectorSearchEngine::open_or_empty(&vec_dir);
        let glossary = GlossaryStore::load_default();

        let engine = Self {
            db_path: path_buf,
            resolver: CitationResolver::new(),
            expander: LegalSynonymExpander::new(),
            glossary,
            tantivy,
            vectors,
        };
        engine.init_db()?;
        Ok(engine)
    }

    pub fn glossary(&self) -> &GlossaryStore {
        &self.glossary
    }

    fn glossary_extra_text(&self, doc: &OKFSectionDocument) -> Option<String> {
        let entries = self
            .glossary
            .lookup_by_act_section(&doc.metadata.act_id, &doc.metadata.section_number);
        if entries.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        for e in entries {
            if !e.term.trim().is_empty() {
                parts.push(e.term.trim().to_string());
            }
            for a in &e.aliases {
                if !a.trim().is_empty() {
                    parts.push(a.trim().to_string());
                }
            }
            if !e.old_law.trim().is_empty() && !e.old_law.to_ascii_lowercase().starts_with("none") {
                parts.push(e.old_law.trim().to_string());
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(", "))
        }
    }

    fn enrich_doc_with_glossary(&self, doc: &OKFSectionDocument) -> OKFSectionDocument {
        let Some(extra) = self.glossary_extra_text(doc) else {
            return doc.clone();
        };
        let mut cloned = doc.clone();
        for item in extra.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if !cloned.metadata.tags.iter().any(|t| t.eq_ignore_ascii_case(item)) {
                cloned.metadata.tags.push(item.to_string());
            }
        }
        cloned
    }

    pub fn rebuild_vectors_from_docs(
        &mut self,
        items: &[(OKFSectionDocument, String)],
    ) -> Result<usize, Box<dyn std::error::Error>> {
        let with_status: Vec<(OKFSectionDocument, String, Option<String>)> = items
            .iter()
            .map(|(doc, _)| {
                let (status, _) = self.resolve_status_and_successor(doc);
                let extra = self.glossary_extra_text(doc);
                (doc.clone(), status, extra)
            })
            .collect();
        self.vectors.rebuild_from_docs_with_glossary(&with_status)
    }

    pub fn upsert_vectors_for_docs(
        &mut self,
        items: &[(OKFSectionDocument, String)],
    ) -> Result<usize, Box<dyn std::error::Error>> {
        let with_status: Vec<(OKFSectionDocument, String, Option<String>)> = items
            .iter()
            .map(|(doc, _)| {
                let (status, _) = self.resolve_status_and_successor(doc);
                let extra = self.glossary_extra_text(doc);
                (doc.clone(), status, extra)
            })
            .collect();
        self.vectors.upsert_docs(&with_status)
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
                file_path TEXT NOT NULL,
                subsection_doctrines TEXT
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS statutes_fts USING fts5(
                id UNINDEXED,
                act_title,
                section_number,
                title,
                tags,
                summary,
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

            CREATE TABLE IF NOT EXISTS symspell_vocab (
                orig_term TEXT PRIMARY KEY,
                doc_freq INTEGER NOT NULL DEFAULT 1
            );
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
        let _ = conn.execute(
            "ALTER TABLE statutes ADD COLUMN subsection_doctrines TEXT",
            [],
        );
        Ok(())
    }

    /// Batch-index multiple OKF documents in a single SQLite transaction (orders of magnitude faster for `index`).
    pub fn index_sections_batch(&self, items: &[(OKFSectionDocument, String)]) -> rusqlite::Result<usize> {
        let mut conn = self.get_connection()?;
        // Ensure statutes_fts has the latest schema (including tags + summary) before batch insert
        conn.execute_batch(
            r#"
            DROP TABLE IF EXISTS statutes_fts;
            CREATE VIRTUAL TABLE statutes_fts USING fts5(
                id UNINDEXED,
                act_title,
                section_number,
                title,
                tags,
                summary,
                body,
                provisos,
                explanations,
                illustrations,
                tokenize = 'porter unicode61'
            );
            "#,
        )?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM statutes", [])?;
        {
            let mut ins_stat = tx.prepare(
                r#"
                INSERT INTO statutes (
                    id, act_id, act_title, chapter, section_number, title,
                    normative_type, status, successor_citation, cognizable, bailable, file_path, subsection_doctrines
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                "#,
            )?;
            let mut ins_fts = tx.prepare(
                r#"
                INSERT INTO statutes_fts (
                    id, act_title, section_number, title, tags, summary, body, provisos, explanations, illustrations
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                "#,
            )?;

            let mut tantivy_items: Vec<(OKFSectionDocument, String, String, Option<String>)> =
                Vec::with_capacity(items.len());

            for (raw_doc, file_path) in items {
                let doc = self.enrich_doc_with_glossary(raw_doc);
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
                let (status, successor_citation) = self.resolve_status_and_successor(&doc);

                let sub_doc_json: Option<String> = if doc.metadata.subsection_doctrines.is_empty() {
                    None
                } else {
                    serde_json::to_string(&doc.metadata.subsection_doctrines).ok()
                };
                let combined_tags = combined_tags_and_doctrines(&doc.metadata);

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
                    sub_doc_json,
                ])?;

                ins_fts.execute(params![
                    doc.metadata.id,
                    doc.metadata.act_title,
                    doc.metadata.section_number,
                    doc.metadata.title,
                    combined_tags,
                    doc.metadata.summary.as_deref().unwrap_or(""),
                    doc.body_text,
                    doc.provisos.join(" "),
                    doc.explanations.join(" "),
                    doc.illustrations.join(" "),
                ])?;

                tantivy_items.push((
                    doc,
                    file_path.clone(),
                    status,
                    successor_citation,
                ));
            }
            if let Some(ref tv) = self.tantivy {
                let _ = tv.rebuild_batch(&tantivy_items);
            }
        }
        tx.commit()?;
        Ok(items.len())
    }

    pub fn index_section(&self, raw_doc: &OKFSectionDocument, file_path: &str) -> rusqlite::Result<()> {
        let doc = &self.enrich_doc_with_glossary(raw_doc);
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

        let sub_doc_json: Option<String> = if doc.metadata.subsection_doctrines.is_empty() {
            None
        } else {
            serde_json::to_string(&doc.metadata.subsection_doctrines).ok()
        };
        let combined_tags = combined_tags_and_doctrines(&doc.metadata);

        tx.execute(
            r#"
            INSERT OR REPLACE INTO statutes (
                id, act_id, act_title, chapter, section_number, title,
                normative_type, status, successor_citation, cognizable, bailable, file_path, subsection_doctrines
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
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
                sub_doc_json,
            ],
        )?;

        // Delete from FTS first to avoid duplicate entries on reindex
        tx.execute("DELETE FROM statutes_fts WHERE id = ?1", params![doc.metadata.id])?;

        tx.execute(
            r#"
            INSERT INTO statutes_fts (
                id, act_title, section_number, title, tags, summary, body, provisos, explanations, illustrations
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            "#,
            params![
                doc.metadata.id,
                doc.metadata.act_title,
                doc.metadata.section_number,
                doc.metadata.title,
                combined_tags,
                doc.metadata.summary.as_deref().unwrap_or(""),
                doc.body_text,
                doc.provisos.join(" "),
                doc.explanations.join(" "),
                doc.illustrations.join(" "),
            ],
        )?;

        tx.commit()?;
        if let Some(ref tv) = self.tantivy {
            let _ = tv.upsert_section(doc, file_path, &status, successor_citation.as_deref());
        }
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

        let mut doc_freq: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for term in self.expander.all_terms() {
            for w in term.split_whitespace() {
                if w.len() >= 4 && w.len() <= 24 && w.chars().all(|c| c.is_ascii_alphabetic()) {
                    *doc_freq.entry(w.to_lowercase()).or_insert(0) += 1;
                }
            }
        }

        {
            let mut stmt = conn.prepare("SELECT title, tags, summary, body FROM statutes_fts")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let mut row_words: HashSet<String> = HashSet::new();
                for col in 0..4 {
                    let text: String = row.get::<_, Option<String>>(col)?.unwrap_or_default();
                    for raw_word in text.split(|c: char| !c.is_ascii_alphabetic()) {
                        if raw_word.len() >= 4 && raw_word.len() <= 24 {
                            row_words.insert(raw_word.to_ascii_lowercase());
                        }
                    }
                }
                for w in row_words {
                    *doc_freq.entry(w).or_insert(0) += 1;
                }
            }
        }

        let tx = conn.transaction()?;
        tx.execute("DELETE FROM symspell_deletes", [])?;
        tx.execute("DELETE FROM symspell_vocab", [])?;
        {
            let mut ins_vocab = tx.prepare(
                "INSERT INTO symspell_vocab (orig_term, doc_freq) VALUES (?1, ?2)",
            )?;
            let mut ins = tx.prepare(
                "INSERT INTO symspell_deletes (del_term, orig_term) VALUES (?1, ?2)",
            )?;
            for (word, freq) in &doc_freq {
                ins_vocab.execute(params![word, *freq as i64])?;
                let max_ed = if word.len() <= 14 { 2 } else { 1 };
                let dels = generate_deletes(word, max_ed);
                for d in dels {
                    ins.execute(params![d, word])?;
                }
            }
        }
        tx.commit()?;
        Ok(doc_freq.len())
    }

    pub fn search(
        &self,
        query: &str,
        act_id_filter: Option<&str>,
        cognizable_filter: Option<bool>,
        bailable_filter: Option<bool>,
        limit: usize,
    ) -> rusqlite::Result<Vec<SearchResult>> {
        self.search_with_timings(query, act_id_filter, cognizable_filter, bailable_filter, limit)
            .map(|(res, _)| res)
    }

    pub fn search_with_timings(
        &self,
        query: &str,
        act_id_filter: Option<&str>,
        cognizable_filter: Option<bool>,
        bailable_filter: Option<bool>,
        limit: usize,
    ) -> rusqlite::Result<(Vec<SearchResult>, StageTimings)> {
        let t_total = std::time::Instant::now();
        let mut timings = StageTimings::default();
        let legacy_intent = detect_legacy_intent(query);

        // 1. Direct Citation Routing (Exact O(1) match + concordance fallback)
        let embedded_legacy_cit = if legacy_intent {
            extract_embedded_legacy_citation(query)
        } else {
            None
        };
        let resolved_primary = self.resolver.resolve(query);
        let resolved_embedded = embedded_legacy_cit
            .as_deref()
            .and_then(|c| self.resolver.resolve(c));
        for citation in resolved_primary.into_iter().chain(resolved_embedded.into_iter()) {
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
                self.hydrate_glossary_metadata(&mut direct_hits, &HashMap::new(), legacy_intent);
                timings.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
                return Ok((direct_hits, timings));
            }
        }

        let conn = self.get_connection()?;

        // 1b. Per-token OOV spell correction *before* synonym expansion, Tantivy, Vector, and FTS5
        let effective_query_owned = self.correct_oov_query(&conn, query);
        let effective_query = effective_query_owned.as_deref().unwrap_or(query);

        // 1c. Glossary candidate matching (supports clean aliases, typos, special-status, and lex specialis overrides)
        let t_gl = std::time::Instant::now();
        let gc = self.collect_glossary_candidates(
            query,
            effective_query,
            act_id_filter,
            cognizable_filter,
            bailable_filter,
            legacy_intent,
        );
        timings.glossary_ms = t_gl.elapsed().as_secs_f64() * 1000.0;
        let glossary_docs = gc.glossary_docs;
        let special_status_docs = gc.special_status_docs;
        let glossary_boosts = gc.boosts;
        let special_override_ids = gc.special_override_ids;
        let superseded_doc_ids = gc.superseded_doc_ids;
        let has_bail_override = gc.has_bail_override;

        // If a query strongly targets a special-status/none-section entry (e.g. IPC 497, IPC 377, IT 66A, IPC 309),
        // return the structured status record first (alongside any live/related hits).
        if !special_status_docs.is_empty() {
            let mut out = special_status_docs;
            for gdoc in glossary_docs {
                if !out.iter().any(|d| d.id == gdoc.id) {
                    out.push(gdoc);
                }
            }
            out.truncate(limit);
            self.hydrate_glossary_metadata(&mut out, &glossary_boosts, legacy_intent);
            timings.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
            return Ok((out, timings));
        }

        // 2. Hybrid Search: Tantivy BM25 + Local Semantic Embeddings (RRF)
        let t_lex = std::time::Instant::now();
        let mut lex_hits: Vec<SearchResult> = Vec::new();
        if let Some(ref tv) = self.tantivy {
            if tv.is_populated() {
                let extra_phrases: Vec<String> = self
                    .expander
                    .expand_terms_with_db(Some(&conn), effective_query)
                    .into_iter()
                    .map(|p| p.trim_matches('"').to_string())
                    .collect();
                let lex_limit = if self.vectors.is_populated() {
                    (limit * 4).max(30)
                } else {
                    limit
                };
                if let Ok(tv_results) = tv.search(
                    effective_query,
                    &extra_phrases,
                    act_id_filter,
                    cognizable_filter,
                    bailable_filter,
                    lex_limit,
                ) {
                    lex_hits = tv_results;
                }
            }
        }

        // Inject glossary-matched candidates into lexical pool (near front so RRF + cross-encoder always evaluate them)
        let mut merged_lex = glossary_docs;
        for h in lex_hits {
            if !merged_lex.iter().any(|d| d.id == h.id) {
                merged_lex.push(h);
            }
        }
        lex_hits = merged_lex;
        timings.lexical_ms = t_lex.elapsed().as_secs_f64() * 1000.0;

        if self.vectors.is_populated() {
            let vec_limit = (limit * 4).max(30);
            let t_vec = std::time::Instant::now();
            if let Ok(vec_hits) = self.vectors.search_ids(effective_query, act_id_filter, vec_limit) {
                timings.vector_ms = t_vec.elapsed().as_secs_f64() * 1000.0;
                let filtered_vec: Vec<(String, f32)> = if cognizable_filter.is_some() || bailable_filter.is_some() {
                    vec_hits
                        .into_iter()
                        .filter(|(id, _)| {
                            if let Ok(Some(doc)) = self.get_by_id(id) {
                                let cog_ok = cognizable_filter.map_or(true, |c| doc.cognizable == Some(c));
                                let bail_ok = bailable_filter.map_or(true, |b| doc.bailable == Some(b));
                                cog_ok && bail_ok
                            } else {
                                false
                            }
                        })
                        .collect()
                } else {
                    vec_hits
                };

                if !lex_hits.is_empty() || !filtered_vec.is_empty() {
                    let rrf_limit = limit.max(12).min(12);
                    let mut fused = reciprocal_rank_fusion(
                        effective_query,
                        lex_hits.clone(),
                        &filtered_vec,
                        |id| self.get_by_id(id).ok().flatten(),
                        rrf_limit,
                    );
                    if !fused.is_empty() {
                        timings.ce_candidates = fused.len();
                        let t_ce = std::time::Instant::now();
                        self.rerank_with_cross_encoder(
                            &conn,
                            effective_query,
                            &mut fused,
                            &glossary_boosts,
                            &special_override_ids,
                            &superseded_doc_ids,
                            has_bail_override,
                            legacy_intent,
                        );
                        timings.cross_encoder_ms = t_ce.elapsed().as_secs_f64() * 1000.0;
                        apply_temporal_precedence(&mut fused, legacy_intent);
                        fused.truncate(limit);
                        attach_matching_subsections(&conn, effective_query, &mut fused);
                        self.hydrate_glossary_metadata(&mut fused, &glossary_boosts, legacy_intent);
                        timings.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
                        return Ok((fused, timings));
                    }
                }
            }
        }

        if !lex_hits.is_empty() {
            apply_temporal_precedence(&mut lex_hits, legacy_intent);
            let mut out: Vec<SearchResult> = lex_hits.into_iter().take(limit).collect();
            attach_matching_subsections(&conn, effective_query, &mut out);
            self.hydrate_glossary_metadata(&mut out, &glossary_boosts, legacy_intent);
            timings.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
            return Ok((out, timings));
        }

        // 3. Fallback: SQLite FTS5 BM25 + SymSpell
        let mut results = self.run_fts_query(
            &conn,
            effective_query,
            act_id_filter,
            cognizable_filter,
            bailable_filter,
            limit,
            if effective_query_owned.is_some() {
                "symspell_fuzzy"
            } else {
                "bm25_lexical"
            },
        )?;

        if !results.is_empty() {
            apply_temporal_precedence(&mut results, legacy_intent);
            attach_matching_subsections(&conn, effective_query, &mut results);
            self.hydrate_glossary_metadata(&mut results, &glossary_boosts, legacy_intent);
            timings.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
            return Ok((results, timings));
        }

        // 4. SymSpell Typo-Tolerance Fallback (when primary FTS5 returns 0 results and OOV pass didn't trigger)
        if effective_query_owned.is_none() {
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
                    timings.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
                    return Ok((fuzzy_results, timings));
                }
            }
        }

        timings.total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
        Ok((Vec::new(), timings))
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
                snippet(statutes_fts, 6, '<mark>', '</mark>', '...', 25) as snip,
                bm25(statutes_fts, 3.0, 5.0, 20.0, 15.0, 8.0, 1.5, 1.0, 1.0, 0.5) as rank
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
            idx += 1;
        }

        let candidate_limit = (limit * 15).clamp(80, 250);
        let norm_query = query.trim().to_lowercase();
        let query_param_idx = idx;
        bind_params.push(Box::new(norm_query.clone()));

        // Stage 1: Retrieve top-N candidates from SQLite FTS5
        sql.push_str(&format!(
            " ORDER BY \
              (CASE WHEN s.status = 'in_force' OR (?{q} != '' AND lower(s.act_title) LIKE '%' || ?{q} || '%') THEN 0 ELSE 1 END) ASC, \
              (CASE WHEN ?{q} != '' AND lower(s.title) = ?{q} THEN 0 WHEN ?{q} != '' AND lower(s.title) LIKE ?{q} || '%' THEN 1 ELSE 2 END) ASC, \
              rank ASC LIMIT {lim}",
            q = query_param_idx,
            lim = candidate_limit
        ));

        let mut stmt = conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::ToSql> = bind_params.iter().map(|b| b.as_ref()).collect();
        let mut rows = stmt.query(param_refs.as_slice())?;

        let extra_phrases: Vec<String> = self
            .expander
            .expand_terms_with_db(Some(conn), query)
            .into_iter()
            .map(|p| p.trim_matches('"').to_lowercase())
            .collect();

        let mut scored: Vec<(f64, SearchResult)> = Vec::new();
        while let Some(row) = rows.next()? {
            let rank: f64 = row.get(13)?;
            let res = SearchResult {
                id: row.get(0)?,
                act_id: row.get(1)?,
                act_title: row.get(2)?,
                chapter: row.get(3)?,
                section_number: row.get(4)?,
                subsection: None,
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
                lexical_field_tier: 0,
                ..Default::default()
            };
            let rerank_score = compute_rerank_score(&norm_query, &extra_phrases, &res, rank);
            scored.push((rerank_score, res));
        }

        // Stage 2: Deterministic Rust Reranker
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let results: Vec<SearchResult> = scored
            .into_iter()
            .take(limit)
            .map(|(s, mut r)| {
                r.score = (s * 100.0).round() / 100.0;
                r
            })
            .collect();

        // Soft OR fallback when strict implicit-AND returns 0 hits on multi-token queries
        if results.is_empty() && !query.contains(" OR ") && !query.contains('"') {
            let base_tokens: Vec<&str> = fts_query_tokens_for_or(&norm_query);
            if base_tokens.len() >= 2 {
                let or_query = base_tokens.join(" OR ");
                if let Ok(or_results) = self.run_raw_fts_query(
                    conn,
                    &or_query,
                    &norm_query,
                    &extra_phrases,
                    act_id_filter,
                    cognizable_filter,
                    bailable_filter,
                    limit,
                    match_type,
                ) {
                    return Ok(or_results);
                }
            }
        }

        Ok(results)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_raw_fts_query(
        &self,
        conn: &Connection,
        fts_query: &str,
        norm_query: &str,
        extra_phrases: &[String],
        act_id_filter: Option<&str>,
        cognizable_filter: Option<bool>,
        bailable_filter: Option<bool>,
        limit: usize,
        match_type: &str,
    ) -> rusqlite::Result<Vec<SearchResult>> {
        let mut sql = String::from(
            r#"
            SELECT 
                s.id, s.act_id, s.act_title, s.chapter, s.section_number, s.title,
                s.normative_type, s.status, s.successor_citation,
                s.cognizable, s.bailable, s.file_path,
                snippet(statutes_fts, 6, '<mark>', '</mark>', '...', 25) as snip,
                bm25(statutes_fts, 3.0, 5.0, 20.0, 15.0, 8.0, 1.5, 1.0, 1.0, 0.5) as rank
            FROM statutes_fts f
            JOIN statutes s ON f.id = s.id
            WHERE statutes_fts MATCH ?1
            "#,
        );

        let mut bind_params: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(fts_query.to_string())];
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
            idx += 1;
        }

        let candidate_limit = (limit * 15).clamp(80, 250);
        let query_param_idx = idx;
        bind_params.push(Box::new(norm_query.to_string()));
        sql.push_str(&format!(
            " ORDER BY \
              (CASE WHEN s.status = 'in_force' OR (?{q} != '' AND lower(s.act_title) LIKE '%' || ?{q} || '%') THEN 0 ELSE 1 END) ASC, \
              rank ASC LIMIT {lim}",
            q = query_param_idx,
            lim = candidate_limit
        ));

        let mut stmt = conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::ToSql> = bind_params.iter().map(|b| b.as_ref()).collect();
        let mut rows = stmt.query(param_refs.as_slice())?;
        let mut scored: Vec<(f64, SearchResult)> = Vec::new();
        while let Some(row) = rows.next()? {
            let rank: f64 = row.get(13)?;
            let res = SearchResult {
                id: row.get(0)?,
                act_id: row.get(1)?,
                act_title: row.get(2)?,
                chapter: row.get(3)?,
                section_number: row.get(4)?,
                subsection: None,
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
                lexical_field_tier: 0,
                ..Default::default()
            };
            let rerank_score = compute_rerank_score(norm_query, extra_phrases, &res, rank);
            scored.push((rerank_score, res));
        }
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored
            .into_iter()
            .take(limit)
            .map(|(s, mut r)| {
                r.score = (s * 100.0).round() / 100.0;
                r
            })
            .collect())
    }

    /// Per-token OOV spell correction before synonym expansion and search.
    /// Only tokens with 0 postings in `symspell_vocab` (OOV) are corrected.
    fn correct_oov_query(&self, conn: &Connection, query: &str) -> Option<String> {
        let has_vocab: bool = conn
            .query_row("SELECT 1 FROM symspell_vocab LIMIT 1", [], |_| Ok(true))
            .unwrap_or(false);
        if !has_vocab {
            return None;
        }

        let mut changed = false;
        let mut corrected_tokens = Vec::new();

        for raw in query.split_whitespace() {
            let clean: String = raw
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .collect::<String>()
                .to_ascii_lowercase();
            if clean.len() < 4 || clean == "and" || clean == "near" {
                corrected_tokens.push(raw.to_string());
                continue;
            }
            let in_vocab: bool = conn
                .query_row(
                    "SELECT 1 FROM symspell_vocab WHERE orig_term = ?1 LIMIT 1",
                    params![&clean],
                    |_| Ok(true),
                )
                .unwrap_or(false);
            if in_vocab {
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

    /// Reranks Top-N hybrid RRF candidates using the local ONNX cross-encoder (`JINARerankerV1TurboEn`)
    /// blended with statutory authority, exact/phrase title, and RRF consensus priors.
    /// Falls back silently to RRF ordering if the reranker model is unavailable.
    fn rerank_with_cross_encoder(
        &self,
        conn: &Connection,
        query: &str,
        candidates: &mut Vec<SearchResult>,
        glossary_boosts: &HashMap<String, (String, f64)>,
        special_override_ids: &HashSet<String>,
        superseded_doc_ids: &HashSet<String>,
        has_bail_override: bool,
        legacy_intent: bool,
    ) {
        if candidates.len() <= 1 {
            return;
        }
        let Ok(mut stmt) = conn.prepare(
            "SELECT tags, summary, body FROM statutes_fts WHERE id = ?1 LIMIT 1",
        ) else {
            return;
        };

        let mut doc_texts = Vec::with_capacity(candidates.len());
        let mut exact_doctrine_match = Vec::with_capacity(candidates.len());
        let norm_query = query.trim().to_ascii_lowercase();
        for res in candidates.iter() {
            let (tags, summary, body) = stmt
                .query_row(params![&res.id], |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    ))
                })
                .unwrap_or_default();
            let has_exact_doc = !norm_query.is_empty()
                && tags
                    .split(',')
                    .any(|t| t.trim().eq_ignore_ascii_case(&norm_query));
            exact_doctrine_match.push(has_exact_doc);
            let body_prefix: String = body.chars().take(240).collect();
            let text = format!(
                "{} Section {}: {}. {} | {} {}",
                res.act_title, res.section_number, res.title, tags, summary, body_prefix
            );
            doc_texts.push(text);
        }

        let Ok(reranked) = self.vectors.rerank_indices(query, &doc_texts) else {
            return;
        };

        let multi_word = norm_query.split_whitespace().count() >= 2;
        let mut scored: Vec<(f64, SearchResult)> = Vec::with_capacity(candidates.len());
        let mut logit_by_idx = vec![0.0f32; candidates.len()];
        for (idx, logit) in reranked {
            if idx < logit_by_idx.len() {
                logit_by_idx[idx] = logit;
            }
        }

        for (rrf_rank, mut res) in candidates.drain(..).enumerate() {
            let logit = logit_by_idx[rrf_rank] as f64;
            let ce_prob = 1.0 / (1.0 + (-logit).exp());
            let rrf_prior = 0.22 / (1.0 + (rrf_rank as f64));
            let title_lower = res.title.trim().to_ascii_lowercase();
            let title_prior = if !norm_query.is_empty() && title_lower == norm_query {
                0.50
            } else if exact_doctrine_match[rrf_rank] {
                0.45
            } else if multi_word && title_lower.contains(&norm_query) {
                0.14
            } else if res.lexical_field_tier >= 30 {
                0.10
            } else {
                0.0
            };
            let glossary_prior = glossary_boosts
                .get(&res.id)
                .map(|(_, s)| if *s >= 1.25 { 0.55 * s } else { 0.16 * s })
                .unwrap_or(0.0);
            let is_repealed = res.status == "repealed" || res.status == "repealed_replaced";
            let temporal_prior = if !legacy_intent && is_repealed {
                -0.65
            } else if res.status == "in_force" || res.status == "period_limited" {
                0.05
            } else {
                0.0
            };
            let auth_prior = act_authority_tier(&res.act_id) * 0.0015;
            let lex_specialis_prior = if special_override_ids.contains(&res.id) {
                0.45
            } else if superseded_doc_ids.contains(&res.id) {
                -0.45
            } else if has_bail_override
                && res.act_id.contains("bharatiya-nagarik-suraksha-sanhita")
                && matches!(
                    res.section_number.as_str(),
                    "2" | "478" | "479" | "480" | "481" | "482" | "483" | "484" | "485" | "490"
                )
            {
                -0.35
            } else {
                0.0
            };
            let total = ce_prob
                + rrf_prior
                + title_prior
                + glossary_prior
                + temporal_prior
                + auth_prior
                + lex_specialis_prior;
            res.score = (total * 100.0).round() / 100.0;
            res.match_type = "hybrid_cross_encoder".to_string();
            res.retrieval_signals = Some(RetrievalSignals {
                semantic_score: Some((ce_prob * 1000.0).round() / 1000.0),
                lexical_score: None,
                glossary_hit: glossary_boosts.get(&res.id).map(|(p, _)| p.clone()),
                glossary_boost: glossary_boosts.get(&res.id).map(|(_, s)| {
                    let w = if *s >= 1.25 { 0.55 } else { 0.16 };
                    (w * s * 1000.0).round() / 1000.0
                }),
                temporal_rule: if !legacy_intent && is_repealed {
                    Some("demoted_repealed_default_live".to_string())
                } else if legacy_intent {
                    Some("legacy_intent_preserved".to_string())
                } else {
                    Some("live_law_default".to_string())
                },
            });
            scored.push((total, res));
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        *candidates = scored.into_iter().map(|(_, r)| r).collect();
    }

    fn collect_glossary_candidates(
        &self,
        raw_query: &str,
        effective_query: &str,
        act_id_filter: Option<&str>,
        cognizable_filter: Option<bool>,
        bailable_filter: Option<bool>,
        legacy_intent: bool,
    ) -> GlossaryCandidateResult {
        let mut hits = self.glossary.match_query(raw_query);
        if effective_query != raw_query {
            for h in self.glossary.match_query(effective_query) {
                if !hits.iter().any(|existing| existing.entry_idx == h.entry_idx) {
                    hits.push(h);
                }
            }
        }

        // Lex specialis: detect special-law domains from query + matched glossary entries
        let active_domains = detect_special_law_domains(raw_query, effective_query, &hits, &self.glossary.entries);
        if !active_domains.is_empty() {
            let q_lower = format!("{} {}", raw_query, effective_query).to_ascii_lowercase();
            let bail_intent = q_lower.contains("bail")
                || q_lower.contains("pre-arrest")
                || q_lower.contains("anticipatory")
                || q_lower.contains("jamanat")
                || q_lower.contains("zamanat")
                || q_lower.contains("jamyam");
            let enquiry_intent = q_lower.contains("preliminary enquiry")
                || q_lower.contains("preliminary inquiry")
                || crate::search::glossary::contains_word_boundary(&q_lower, "fir", false);
            let detention_intent = q_lower.contains("detention")
                || q_lower.contains("180 days")
                || q_lower.contains("remand");
            let search_intent = q_lower.contains("personal search")
                || q_lower.contains("gazetted officer")
                || q_lower.contains("search without warrant");

            for (eidx, entry) in self.glossary.entries.iter().enumerate() {
                if !entry.overrides_general_law {
                    continue;
                }
                let Some(dom) = entry_special_domain(&entry.act) else {
                    continue;
                };
                if !active_domains.contains(dom) {
                    continue;
                }
                let matches_intent = (bail_intent
                    && entry
                        .superseded_general_provisions
                        .iter()
                        .any(|p| p.starts_with("BNSS 48")))
                    || (enquiry_intent && entry.id == "G536")
                    || (detention_intent && entry.id == "G544")
                    || (search_intent && entry.id == "G528");
                if matches_intent && !hits.iter().any(|h| h.entry_idx == eidx) {
                    hits.push(crate::search::glossary::GlossaryQueryHit {
                        entry_idx: eidx,
                        matched_phrase: entry.term.clone(),
                        match_source: "term",
                        match_strength: 1.40,
                    });
                }
            }
        }

        // Collect superseded general provisions from active special-law override hits
        let mut superseded_keys: HashSet<(String, String)> = HashSet::new();
        let mut has_bail_override = false;
        for hit in &hits {
            let entry = &self.glossary.entries[hit.entry_idx];
            if entry.overrides_general_law {
                for sup in &entry.superseded_general_provisions {
                    if sup.starts_with("BNSS 48") {
                        has_bail_override = true;
                    }
                    if let Some((act_name, sec_num)) = resolve_superseded_ref(sup) {
                        superseded_keys.insert((act_name.to_string(), sec_num.to_string()));
                    }
                }
            }
        }

        let mut glossary_docs = Vec::new();
        let mut special_status_docs = Vec::new();
        let mut boosts: HashMap<String, (String, f64)> = HashMap::new();
        let mut special_override_ids: HashSet<String> = HashSet::new();
        let mut superseded_doc_ids: HashSet<String> = HashSet::new();

        for (act_name, sec_num) in &superseded_keys {
            if let Some(Some(aid)) = self.glossary.act_canonical_map.get(act_name) {
                let base = sec_num.split('(').next().unwrap_or(sec_num);
                if let Ok(Some(doc)) = self.get_by_act_and_section(aid, base) {
                    superseded_doc_ids.insert(doc.id);
                }
            }
        }

        for hit in hits.iter().take(16) {
            let entry = &self.glossary.entries[hit.entry_idx];
            let Some(ref corpus_act_id) = entry.corpus_act_id else {
                continue;
            };
            if let Some(filter_act) = act_id_filter {
                if corpus_act_id != filter_act {
                    continue;
                }
            }

            // Suppress generic BNSS/BNS glossary boosts when a special-law override supersedes them
            let entry_base = entry.parsed_section.base_section.as_str();
            let is_superseded = superseded_keys.contains(&(entry.act.clone(), entry.section.clone()))
                || (!entry_base.is_empty()
                    && superseded_keys.contains(&(entry.act.clone(), entry_base.to_string())));
            if is_superseded && !entry.overrides_general_law {
                continue;
            }

            // Handle section == "none" or struck_down / omitted special-status provisions
            let is_special_none = entry.parsed_section.kind == "none"
                || entry.law_status == LawStatus::StruckDown
                || (entry.parsed_old_law.omitted && legacy_intent);
            if is_special_none && hit.match_strength >= 1.15 {
                let (act_id_out, act_title_out, sec_out, status_out) =
                    if entry.parsed_section.kind == "none" && !entry.parsed_old_law.entries.is_empty() {
                        let old_ref = &entry.parsed_old_law.entries[0];
                        let old_aid = self
                            .glossary
                            .act_canonical_map
                            .get(&old_ref.act)
                            .and_then(|o| o.clone())
                            .unwrap_or_else(|| corpus_act_id.clone());
                        (old_aid, old_ref.act.clone(), old_ref.section.clone(), entry.law_status.as_str().to_string())
                    } else {
                        (
                            corpus_act_id.clone(),
                            entry.act.clone(),
                            entry.section.clone(),
                            entry.law_status.as_str().to_string(),
                        )
                    };

                // Try fetching actual DB record if it exists (e.g. IPC 497, IPC 377, IT 66A)
                let base_sec = entry.parsed_section.base_section.as_str();
                let maybe_db = if entry.parsed_section.kind == "none" {
                    self.get_by_act_and_section(&act_id_out, &sec_out).ok().flatten()
                } else {
                    self.get_by_act_and_section(&act_id_out, base_sec)
                        .ok()
                        .flatten()
                        .or_else(|| self.get_by_act_and_section(&act_id_out, &entry.section).ok().flatten())
                };

                let mut res = maybe_db.unwrap_or_else(|| SearchResult {
                    id: format!("glossary-{}-{}", entry.id, sec_out),
                    act_id: act_id_out.clone(),
                    act_title: act_title_out.clone(),
                    chapter: String::new(),
                    section_number: sec_out.clone(),
                    title: entry.term.clone(),
                    normative_type: "Prohibition".to_string(),
                    status: status_out.clone(),
                    snippet: entry.note.clone(),
                    score: 1.5,
                    match_type: "glossary_special_status".to_string(),
                    ..Default::default()
                });
                res.status = status_out.clone();
                res.law_status = Some(status_out);
                res.legal_note = if entry.note.is_empty() { None } else { Some(entry.note.clone()) };
                res.old_law_equivalent = if entry.old_law.is_empty() { None } else { Some(entry.old_law.clone()) };
                res.related_provisions = entry.related_provisions.clone();
                res.score = (hit.match_strength * 100.0).round() / 100.0;
                special_status_docs.push(res);
                continue;
            }

            let base_sec = entry.parsed_section.base_section.as_str();
            let found = self
                .get_by_act_and_section(corpus_act_id, &entry.section)
                .ok()
                .flatten()
                .or_else(|| {
                    if !base_sec.is_empty() {
                        self.get_by_act_and_section(corpus_act_id, base_sec).ok().flatten()
                    } else {
                        None
                    }
                });

            if let Some(mut doc) = found {
                let cog_ok = cognizable_filter.map_or(true, |c| doc.cognizable == Some(c));
                let bail_ok = bailable_filter.map_or(true, |b| doc.bailable == Some(b));
                if cog_ok && bail_ok {
                    doc.lexical_field_tier = 30;
                    doc.match_type = "glossary_candidate".to_string();
                    if entry.overrides_general_law {
                        special_override_ids.insert(doc.id.clone());
                        doc.special_law_override = Some(true);
                    }
                    let effective_strength = if entry.overrides_general_law {
                        hit.match_strength.max(1.40)
                    } else {
                        hit.match_strength
                    };
                    boosts
                        .entry(doc.id.clone())
                        .and_modify(|e| {
                            if effective_strength > e.1 {
                                *e = (hit.matched_phrase.clone(), effective_strength);
                            }
                        })
                        .or_insert((hit.matched_phrase.clone(), effective_strength));
                    if !glossary_docs.iter().any(|d: &SearchResult| d.id == doc.id) {
                        glossary_docs.push(doc);
                    }
                    // Also surface directly linked related_provisions (e.g. Limitation Act 27 for G482)
                    // into the candidate pool without overriding the primary glossary hit.
                    if effective_strength >= 1.25 {
                        for rel in &entry.related_provisions {
                            if let Some(Some(rel_aid)) = self.glossary.act_canonical_map.get(&rel.act) {
                                let rel_base = rel.section.split('(').next().unwrap_or(&rel.section);
                                if let Some(mut rel_doc) = self
                                    .get_by_act_and_section(rel_aid, &rel.section)
                                    .ok()
                                    .flatten()
                                    .or_else(|| {
                                        self.get_by_act_and_section(rel_aid, rel_base).ok().flatten()
                                    })
                                {
                                    if !glossary_docs.iter().any(|d: &SearchResult| d.id == rel_doc.id) {
                                        rel_doc.match_type = "glossary_related".to_string();
                                        boosts
                                            .entry(rel_doc.id.clone())
                                            .or_insert((hit.matched_phrase.clone(), 1.0));
                                        glossary_docs.push(rel_doc);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        GlossaryCandidateResult {
            glossary_docs,
            special_status_docs,
            boosts,
            special_override_ids,
            superseded_doc_ids,
            has_bail_override,
        }
    }

    fn hydrate_glossary_metadata(
        &self,
        results: &mut [SearchResult],
        glossary_boosts: &HashMap<String, (String, f64)>,
        legacy_intent: bool,
    ) {
        for res in results.iter_mut() {
            if let Some(leg) = self.glossary.lookup_legacy_special(&res.act_id, &res.section_number) {
                res.law_status = Some(leg.law_status.as_str().to_string());
                res.legal_note = Some(leg.note.clone());
                if let (Some(sa), Some(ss)) = (&leg.successor_act, &leg.successor_section) {
                    res.successor_citation = Some(format!("{} {}", sa, ss));
                }
            } else {
                let entries = self.glossary.lookup_by_act_section(&res.act_id, &res.section_number);
                if let Some(entry) = entries.first() {
                    if res.law_status.is_none() {
                        res.law_status = Some(entry.law_status.as_str().to_string());
                    }
                    if res.old_law_equivalent.is_none()
                        && !entry.old_law.trim().is_empty()
                        && !entry.old_law.to_ascii_lowercase().starts_with("none (new")
                    {
                        res.old_law_equivalent = Some(entry.old_law.clone());
                    }
                    if res.legal_note.is_none() {
                        if let Some(ref warn) = entry.special_law_warning {
                            res.legal_note = Some(warn.clone());
                        } else if !entry.note.trim().is_empty() {
                            res.legal_note = Some(entry.note.clone());
                        }
                    }
                    if entry.overrides_general_law {
                        res.special_law_override = Some(true);
                    }
                    if res.related_provisions.is_empty() {
                        res.related_provisions = entry.related_provisions.clone();
                    }
                } else if res.law_status.is_none() {
                    res.law_status = Some(LawStatus::from_status_str(&res.status).as_str().to_string());
                }
            }

            // Backfill successor_citation and repealed status on legacy-code hits
            // (e.g. results originating from vector_engine.rs where successor_citation is None).
            let act_lower = res.act_id.to_lowercase();
            let legacy_prefix = if act_lower.contains("indian-penal-code") || act_lower == "in-act-1860-45" {
                Some("IPC")
            } else if act_lower.contains("code-of-criminal-procedure") || act_lower == "in-act-1974-02" {
                Some("CrPC")
            } else if act_lower.contains("indian-evidence-act") || act_lower == "in-act-1872-01" {
                Some("Evidence Act")
            } else {
                None
            };
            if let Some(prefix) = legacy_prefix {
                if res.status == "in_force" {
                    res.status = "repealed".to_string();
                }
                if res.successor_citation.is_none() {
                    let q = format!("{} {}", prefix, res.section_number);
                    if let Some(m) = self.resolver.resolve(&q) {
                        if let Some(first_succ) = m.successor_citations.first() {
                            let sub = first_succ
                                .subsection
                                .as_ref()
                                .map(|s| format!("({})", s))
                                .unwrap_or_default();
                            res.successor_citation = Some(format!(
                                "{} {}{}",
                                first_succ.act_name, first_succ.section_number, sub
                            ));
                        }
                    }
                }
            }

            if res.retrieval_signals.is_none() {
                res.retrieval_signals = Some(RetrievalSignals {
                    semantic_score: None,
                    lexical_score: Some(res.score),
                    glossary_hit: glossary_boosts.get(&res.id).map(|(p, _)| p.clone()),
                    glossary_boost: glossary_boosts.get(&res.id).map(|(_, s)| *s),
                    temporal_rule: Some(if legacy_intent {
                        "legacy_intent_preserved".to_string()
                    } else {
                        "live_law_default".to_string()
                    }),
                });
            }
        }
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
                subsection: None,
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
                lexical_field_tier: 0,
                ..Default::default()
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
                subsection: None,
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
                lexical_field_tier: 0,
                ..Default::default()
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
        "SELECT DISTINCT d.orig_term, COALESCE(v.doc_freq, 1) as df \
         FROM symspell_deletes d \
         LEFT JOIN symspell_vocab v ON d.orig_term = v.orig_term \
         WHERE d.del_term IN ({})",
        placeholders.join(",")
    );
    let mut stmt = conn.prepare(&sql).ok()?;
    let param_refs: Vec<&dyn rusqlite::ToSql> = dels.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
    let mut rows = stmt.query(param_refs.as_slice()).ok()?;

    // Rank by (edit_distance ASC, doc_freq DESC, orig_term ASC)
    let mut best: Option<(usize, usize, String)> = None;
    while let Some(row) = rows.next().ok()? {
        let cand: String = row.get(0).ok()?;
        let df: usize = row.get::<_, i64>(1).unwrap_or(1).max(0) as usize;
        let dist = levenshtein(query_word, &cand);
        if dist <= 2 {
            let is_better = match &best {
                None => true,
                Some((bd, bdf, bw)) => {
                    (dist, std::cmp::Reverse(df), &cand) < (*bd, std::cmp::Reverse(*bdf), bw)
                }
            };
            if is_better {
                best = Some((dist, df, cand));
            }
        }
    }
    best.map(|(_, _, w)| w)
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

fn is_search_stopword(w: &str) -> bool {
    matches!(
        w,
        "of" | "for"
            | "from"
            | "and"
            | "or"
            | "the"
            | "in"
            | "on"
            | "by"
            | "to"
            | "a"
            | "an"
            | "with"
            | "under"
            | "into"
            | "act"
            | "section"
            | "sec"
            | "case"
    )
}

fn tokenize_for_rerank(s: &str, drop_stopwords: bool) -> Vec<String> {
    let mut all = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            all.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        all.push(cur);
    }
    if !drop_stopwords {
        return all;
    }
    let filtered: Vec<String> = all
        .iter()
        .filter(|w| !is_search_stopword(w))
        .cloned()
        .collect();
    if filtered.is_empty() {
        all
    } else {
        filtered
    }
}

fn token_matches(q: &str, t: &str) -> bool {
    if q == t {
        return true;
    }
    if q.len() >= 5 && t.len() >= 5 {
        let shared_prefix = q
            .chars()
            .zip(t.chars())
            .take_while(|(a, b)| a == b)
            .count();
        if shared_prefix >= 5 {
            return true;
        }
    }
    false
}

pub fn act_authority_tier(act_id: &str) -> f64 {
    const PRIMARY_CODES: &[&str] = &[
        "IN-ACT-2023-bharatiya-nyaya-sanhita",
        "IN-ACT-2023-bharatiya-nagarik-suraksha",
        "IN-ACT-2023-bharatiya-sakshya",
        "IN-ACT-1950-constitution-of-india",
        "IN-ACT-1908-code-of-civil-procedure",
    ];
    const CORE_ACTS: &[&str] = &[
        "IN-ACT-2023-digital-personal-data-protection",
        "IN-ACT-2000-information-technology-act",
        "IN-ACT-1881-negotiable-instruments-act",
        "IN-ACT-1996-arbitration-and-conciliation-act",
        "IN-ACT-1963-specific-relief-act",
        "IN-ACT-2016-insolvency-and-bankruptcy-code",
        "IN-ACT-2013-companies-act-2013",
        "IN-ACT-2019-consumer-protection-act",
        "IN-ACT-2013-sexual-harassment-of-women",
        "IN-ACT-2005-right-to-information-act",
        "IN-ACT-2017-central-goods-and-services-tax",
        "IN-ACT-2005-protection-of-women-from-domestic-violence",
        "IN-ACT-2012-protection-of-children-from-sexual-offences",
        "IN-ACT-1872-indian-contract-act",
        "IN-ACT-1882-transfer-of-property-act",
        "IN-ACT-1963-limitation-act",
        "IN-ACT-1955-hindu-marriage-act",
    ];
    let lower = act_id.to_ascii_lowercase();
    if PRIMARY_CODES.iter().any(|p| lower.starts_with(&p.to_ascii_lowercase())) {
        50.0
    } else if CORE_ACTS.iter().any(|p| lower.starts_with(&p.to_ascii_lowercase())) {
        25.0
    } else {
        0.0
    }
}

fn compute_rerank_score(
    norm_query: &str,
    extra_phrases: &[String],
    res: &SearchResult,
    raw_bm25: f64,
) -> f64 {
    let title_lower = res.title.trim().to_lowercase();
    let act_lower = res.act_title.trim().to_lowercase();

    // 1. Status & direct act-title tier
    let act_matches_query = !norm_query.is_empty() && act_lower.contains(norm_query);
    let mut score = if res.status == "in_force" || act_matches_query {
        1000.0
    } else {
        0.0
    };

    if act_matches_query {
        score += 200.0;
    }

    // 2. Exact / prefix section title match
    if !norm_query.is_empty() {
        if title_lower == norm_query {
            score += 500.0;
        } else if title_lower.starts_with(norm_query) {
            score += 250.0;
        }
    }

    // 3. Title term coverage & precision (excluding query tokens that specify the Act's name)
    let q_tokens = tokenize_for_rerank(norm_query, true);
    let act_tokens = tokenize_for_rerank(&act_lower, true);
    let sec_q_tokens: Vec<String> = q_tokens
        .iter()
        .filter(|qt| !act_tokens.iter().any(|at| token_matches(qt, at)))
        .cloned()
        .collect();
    let eff_q_tokens = if sec_q_tokens.is_empty() {
        &q_tokens
    } else {
        &sec_q_tokens
    };
    let title_tokens = tokenize_for_rerank(&title_lower, true);
    let mut title_hits = 0usize;
    if !eff_q_tokens.is_empty() && !title_tokens.is_empty() {
        for qt in eff_q_tokens {
            if title_tokens.iter().any(|tt| token_matches(qt, tt)) {
                title_hits += 1;
            }
        }
        let coverage = title_hits as f64 / eff_q_tokens.len() as f64;
        let precision = title_hits as f64 / title_tokens.len() as f64;
        score += coverage * 180.0 + precision * 35.0;
    }

    // 4. Synonym-phrase title match (helps Hindi & colloquial queries hit exact canonical titles;
    //    require >=2 tokens for full phrase bonus so 1-word synonyms don't hijack multi-word queries)
    let mut best_syn_bonus = 0.0f64;
    for phrase in extra_phrases {
        let p_tokens = tokenize_for_rerank(phrase, true);
        if p_tokens.is_empty() || title_tokens.is_empty() {
            continue;
        }
        let p_hits = p_tokens
            .iter()
            .filter(|pt| title_tokens.iter().any(|tt| token_matches(pt, tt)))
            .count();
        if p_tokens.len() >= 2 && p_hits == p_tokens.len() {
            let p_prec = p_hits as f64 / title_tokens.len() as f64;
            let len_boost = (p_tokens.len().min(5) as f64) * 15.0;
            best_syn_bonus = best_syn_bonus.max(70.0 + len_boost + p_prec * 25.0);
        } else if p_hits > 0 && p_tokens.len() >= 2 {
            let p_cov = p_hits as f64 / p_tokens.len() as f64;
            best_syn_bonus = best_syn_bonus.max(p_cov * 45.0);
        }
    }
    score += best_syn_bonus;

    // 5. Direct query overlap in title + snippet + act_title (ranks direct hits above synonym-only hits)
    if !q_tokens.is_empty() {
        let hay = format!("{} {} {}", title_lower, res.snippet.to_lowercase(), act_lower);
        let hay_tokens = tokenize_for_rerank(&hay, true);
        let direct_hits = q_tokens
            .iter()
            .filter(|qt| hay_tokens.iter().any(|ht| token_matches(qt, ht)))
            .count();
        score += (direct_hits as f64 / q_tokens.len() as f64) * 60.0;
    }

    // 6. Statutory code authority prior (Primary Codes > Core Acts > Specialized Acts)
    score += act_authority_tier(&res.act_id);

    // 7. Logarithmically dampened BM25 (prevents short 2-line sections from crushing long foundational ones)
    let pos_bm25 = (-raw_bm25).max(0.0);
    score += (1.0 + pos_bm25).ln() * 12.0;

    score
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
            } else if is_english_stopword(&word) {
                continue;
            } else if word.len() >= 4 && word.is_ascii() {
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

fn is_english_stopword(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "a" | "an"
            | "the"
            | "of"
            | "in"
            | "to"
            | "for"
            | "by"
            | "under"
            | "on"
            | "at"
            | "is"
            | "are"
            | "was"
            | "were"
            | "be"
            | "as"
            | "from"
            | "with"
            | "into"
    )
}

fn fts_query_tokens_for_or(norm_query: &str) -> Vec<&str> {
    norm_query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !is_english_stopword(w) && w.len() >= 2)
        .collect()
}

fn detect_legacy_intent(query: &str) -> bool {
    let lower = query.to_ascii_lowercase();
    let re_legacy = Regex::new(
        r"\b(ipc|crpc|iea|indian penal code|code of criminal procedure|indian evidence act|old law|old code|pre-2024|pre 2024|repealed)\b"
    ).unwrap();
    if re_legacy.is_match(&lower) {
        return true;
    }
    let re_pre2024_fir = Regex::new(
        r"\b(19\d\d|20[01]\d|202[0-3])\s+(fir|case|offence|complaint|act|charge|trial)\b"
    ).unwrap();
    re_pre2024_fir.is_match(&lower)
}

fn extract_embedded_legacy_citation(query: &str) -> Option<String> {
    let re = Regex::new(r"(?i)\b(IPC|CrPC|IEA)\s+(\d+[A-Z]?(?:\(\d+\))?)\b").ok()?;
    re.captures(query)
        .map(|c| format!("{} {}", &c[1], &c[2]))
}

fn apply_temporal_precedence(results: &mut Vec<SearchResult>, legacy_intent: bool) {
    if legacy_intent || results.len() <= 1 {
        return;
    }
    // Stable partition: non-repealed (in_force, period_limited, stayed, etc.) strictly before repealed/repealed_replaced
    results.sort_by(|a, b| {
        let a_rep = a.status == "repealed" || a.status == "repealed_replaced";
        let b_rep = b.status == "repealed" || b.status == "repealed_replaced";
        a_rep.cmp(&b_rep)
    });
}

fn combined_tags_and_doctrines(meta: &crate::schema::OKFSectionMetadata) -> String {
    let mut all = meta.tags.clone();
    all.extend(meta.doctrinal_names.iter().cloned());
    all.extend(meta.colloquial_queries.iter().cloned());
    for vals in meta.subsection_doctrines.values() {
        all.extend(vals.iter().cloned());
    }
    all.join(", ")
}

fn attach_matching_subsections(conn: &Connection, query: &str, results: &mut [SearchResult]) {
    let q_lower = query.trim().to_ascii_lowercase();
    if q_lower.is_empty() {
        return;
    }
    let Ok(mut stmt) = conn.prepare("SELECT subsection_doctrines FROM statutes WHERE id = ?1") else {
        return;
    };
    for res in results.iter_mut() {
        if res.subsection.is_some() {
            continue;
        }
        if let Ok(Some(json_str)) = stmt.query_row(params![&res.id], |r| r.get::<_, Option<String>>(0)) {
            if let Ok(map) = serde_json::from_str::<std::collections::HashMap<String, Vec<String>>>(&json_str) {
                for (sub, doctrines) in map {
                    if doctrines.iter().any(|d| {
                        let dl = d.to_ascii_lowercase();
                        q_lower.contains(&dl) || dl.contains(&q_lower)
                    }) {
                        res.subsection = Some(sub);
                        break;
                    }
                }
            }
        }
    }
}

struct GlossaryCandidateResult {
    glossary_docs: Vec<SearchResult>,
    special_status_docs: Vec<SearchResult>,
    boosts: HashMap<String, (String, f64)>,
    special_override_ids: HashSet<String>,
    superseded_doc_ids: HashSet<String>,
    has_bail_override: bool,
}

fn entry_special_domain(act: &str) -> Option<&'static str> {
    let al = act.to_ascii_lowercase();
    if al.contains("narcotic drugs") {
        Some("ndps")
    } else if al.contains("atrocities") {
        Some("sc_st")
    } else if al.contains("unlawful activities") {
        Some("uapa")
    } else if al.contains("money-laundering") {
        Some("pmla")
    } else {
        None
    }
}

fn detect_special_law_domains(
    raw_query: &str,
    effective_query: &str,
    hits: &[crate::search::glossary::GlossaryQueryHit],
    entries: &[crate::search::glossary::GlossaryEntry],
) -> HashSet<&'static str> {
    let mut domains = HashSet::new();
    let combined = format!("{} {}", raw_query, effective_query).to_ascii_lowercase();

    let ndps_triggers = [
        "ndps", "narcotic", "psychotropic", "ganja", "charas", "heroin",
        "smack", "mdma", "lsd", "cannabis", "commercial quantity",
    ];
    if ndps_triggers.iter().any(|t| crate::search::glossary::contains_word_boundary(&combined, t, false)) {
        domains.insert("ndps");
    }

    let scst_triggers = [
        "sc/st", "sc st", "atrocity", "atrocities", "scheduled caste",
        "scheduled tribe", "caste atrocity",
    ];
    if scst_triggers.iter().any(|t| combined.contains(t)) {
        domains.insert("sc_st");
    }

    let uapa_triggers = [
        "uapa", "unlawful activities", "prima facie true", "terror funding",
        "terrorist organisation", "terrorist organization",
    ];
    if uapa_triggers.iter().any(|t| combined.contains(t)) {
        domains.insert("uapa");
    }

    let pmla_triggers = [
        "pmla", "money laundering", "money-laundering", "proceeds of crime",
        "enforcement directorate",
    ];
    if pmla_triggers.iter().any(|t| combined.contains(t))
        || (crate::search::glossary::contains_word_boundary(&combined, "ed", false)
            && (combined.contains("laundering") || combined.contains("bail") || combined.contains("money")))
    {
        domains.insert("pmla");
    }

    for h in hits {
        if let Some(entry) = entries.get(h.entry_idx) {
            if let Some(dom) = entry_special_domain(&entry.act) {
                domains.insert(dom);
            }
        }
    }

    domains
}

fn resolve_superseded_ref(spec: &str) -> Option<(&'static str, &str)> {
    let mut parts = spec.splitn(2, ' ');
    let code = parts.next()?.trim();
    let sec = parts.next()?.trim();
    let act = match code {
        "BNSS" => "Bharatiya Nagarik Suraksha Sanhita, 2023",
        "BNS" => "Bharatiya Nyaya Sanhita, 2023",
        "BSA" => "Bharatiya Sakshya Adhiniyam, 2023",
        _ => return None,
    };
    Some((act, sec))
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

    #[test]
    fn test_tags_and_summary_are_indexed_and_searchable() {
        use crate::schema::{NormativeType, OKFSectionMetadata, TemporalValidity};
        use std::collections::HashMap;

        let dir = std::env::temp_dir().join(format!("idx_enrich_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.db");

        let engine = LegalSearchEngine::new(&db_path).unwrap();
        let doc = OKFSectionDocument {
            metadata: OKFSectionMetadata {
                r#type: "section".to_string(),
                id: "synthetic-act-sec-42".to_string(),
                act_id: "IN-ACT-2026-synthetic-act".to_string(),
                act_title: "The Synthetic Act, 2026".to_string(),
                chapter: "Chapter II".to_string(),
                section_number: "42".to_string(),
                title: "Agreement to perform impossible obligation".to_string(),
                temporal: TemporalValidity {
                    status: "in_force".to_string(),
                    ..Default::default()
                },
                jurisdiction: "IN".to_string(),
                normative_type: NormativeType::Obligation,
                classification: None,
                cross_references: vec![],
                formal_specs: HashMap::new(),
                tags: vec!["doctrine of supervening impossibility".to_string()],
                doctrinal_names: vec![],
                colloquial_queries: vec![],
                subsection_doctrines: std::collections::HashMap::new(),
                summary: Some("Renders a contract void when subsequent events make performance unlawful.".to_string()),
                last_verified: "2026-12-08".to_string(),
            },
            body_text: "A contract to do an act which, after the contract is made, becomes impossible is void.".to_string(),
            provisos: vec![],
            explanations: vec![],
            illustrations: vec![],
        };

        engine.index_sections_batch(&[(doc, "synthetic/sec-42.md".to_string())]).unwrap();

        let tag_hits = engine.search("supervening impossibility", None, None, None, 5).unwrap();
        assert_eq!(tag_hits.len(), 1);
        assert_eq!(tag_hits[0].section_number, "42");

        let sum_hits = engine.search("subsequent events unlawful", None, None, None, 5).unwrap();
        assert_eq!(sum_hits.len(), 1);
        assert_eq!(sum_hits[0].section_number, "42");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
