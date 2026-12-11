use crate::schema::OKFSectionDocument;
use crate::search::indexer::{act_authority_tier, SearchResult};
use std::path::{Path, PathBuf};
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, BoostQuery, FuzzyTermQuery, Occur, PhraseQuery, Query, TermQuery};
use tantivy::schema::{
    Field, IndexRecordOption, Schema, TextFieldIndexing, TextOptions, Value, STORED, STRING,
};
use tantivy::snippet::SnippetGenerator;
use tantivy::tokenizer::{
    Language, LowerCaser, RemoveLongFilter, SimpleTokenizer, StopWordFilter, TextAnalyzer,
};
use tantivy::{doc, DocAddress, Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term};

const LEGAL_EN_TOKENIZER: &str = "legal_en";

pub struct TantivySearchEngine {
    index_dir: PathBuf,
    index: Index,
    reader: IndexReader,
    f_id: Field,
    f_act_id: Field,
    f_act_title: Field,
    f_chapter: Field,
    f_section_number: Field,
    f_title: Field,
    f_tags: Field,
    f_summary: Field,
    f_body: Field,
    f_normative_type: Field,
    f_status: Field,
    f_successor: Field,
    f_cognizable: Field,
    f_bailable: Field,
    f_file_path: Field,
}

impl TantivySearchEngine {
    pub fn index_dir_for_db(db_path: &Path) -> PathBuf {
        db_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("tantivy_index")
    }

    pub fn open_or_create(index_dir: &Path) -> tantivy::Result<Self> {
        std::fs::create_dir_all(index_dir)?;
        let (schema, fields) = build_schema();

        let index = if index_dir.join("meta.json").exists() {
            match Index::open_in_dir(index_dir) {
                Ok(idx) if idx.schema() == schema => idx,
                _ => {
                    let _ = std::fs::remove_dir_all(index_dir);
                    std::fs::create_dir_all(index_dir)?;
                    Index::create_in_dir(index_dir, schema)?
                }
            }
        } else {
            Index::create_in_dir(index_dir, schema)?
        };

        register_tokenizers(&index);
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::OnCommitWithDelay)
            .try_into()?;

        Ok(Self {
            index_dir: index_dir.to_path_buf(),
            index,
            reader,
            f_id: fields.id,
            f_act_id: fields.act_id,
            f_act_title: fields.act_title,
            f_chapter: fields.chapter,
            f_section_number: fields.section_number,
            f_title: fields.title,
            f_tags: fields.tags,
            f_summary: fields.summary,
            f_body: fields.body,
            f_normative_type: fields.normative_type,
            f_status: fields.status,
            f_successor: fields.successor,
            f_cognizable: fields.cognizable,
            f_bailable: fields.bailable,
            f_file_path: fields.file_path,
        })
    }

    pub fn is_populated(&self) -> bool {
        self.reader.searcher().num_docs() > 0
    }

    pub fn index_dir(&self) -> &Path {
        &self.index_dir
    }

    pub fn rebuild_batch(
        &self,
        items: &[(OKFSectionDocument, String, String, Option<String>)], // (doc, file_path, status, successor)
    ) -> tantivy::Result<usize> {
        let mut writer: IndexWriter = self.index.writer(50_000_000)?;
        writer.delete_all_documents()?;

        for (doc, file_path, status, successor) in items {
            writer.add_document(self.to_tantivy_doc(doc, file_path, status, successor.as_deref()))?;
        }
        writer.commit()?;
        self.reader.reload()?;
        Ok(items.len())
    }

    pub fn upsert_section(
        &self,
        doc: &OKFSectionDocument,
        file_path: &str,
        status: &str,
        successor: Option<&str>,
    ) -> tantivy::Result<()> {
        let mut writer: IndexWriter = self.index.writer(15_000_000)?;
        writer.delete_term(Term::from_field_text(self.f_id, &doc.metadata.id));
        writer.add_document(self.to_tantivy_doc(doc, file_path, status, successor))?;
        writer.commit()?;
        self.reader.reload()?;
        Ok(())
    }

    fn to_tantivy_doc(
        &self,
        doc: &OKFSectionDocument,
        file_path: &str,
        status: &str,
        successor: Option<&str>,
    ) -> TantivyDocument {
        let mut full_body = doc.body_text.clone();
        if !doc.provisos.is_empty() {
            full_body.push(' ');
            full_body.push_str(&doc.provisos.join(" "));
        }
        if !doc.explanations.is_empty() {
            full_body.push(' ');
            full_body.push_str(&doc.explanations.join(" "));
        }
        if !doc.illustrations.is_empty() {
            full_body.push(' ');
            full_body.push_str(&doc.illustrations.join(" "));
        }

        let cog_str = doc
            .metadata
            .classification
            .as_ref()
            .and_then(|c| c.cognizable)
            .map_or("", |b| if b { "1" } else { "0" });
        let bail_str = doc
            .metadata
            .classification
            .as_ref()
            .and_then(|c| c.bailable)
            .map_or("", |b| if b { "1" } else { "0" });
        let normative = format!("{:?}", doc.metadata.normative_type);

        let mut combined_tags = doc.metadata.tags.clone();
        combined_tags.extend(doc.metadata.doctrinal_names.iter().cloned());
        combined_tags.extend(doc.metadata.colloquial_queries.iter().cloned());
        for vals in doc.metadata.subsection_doctrines.values() {
            combined_tags.extend(vals.iter().cloned());
        }

        doc!(
            self.f_id => doc.metadata.id.as_str(),
            self.f_act_id => doc.metadata.act_id.as_str(),
            self.f_act_title => doc.metadata.act_title.as_str(),
            self.f_chapter => doc.metadata.chapter.as_str(),
            self.f_section_number => doc.metadata.section_number.as_str(),
            self.f_title => doc.metadata.title.as_str(),
            self.f_tags => combined_tags.join(", "),
            self.f_summary => doc.metadata.summary.as_deref().unwrap_or(""),
            self.f_body => full_body,
            self.f_normative_type => normative,
            self.f_status => status,
            self.f_successor => successor.unwrap_or(""),
            self.f_cognizable => cog_str,
            self.f_bailable => bail_str,
            self.f_file_path => file_path,
        )
    }

    pub fn search(
        &self,
        query: &str,
        extra_phrases: &[String],
        act_id_filter: Option<&str>,
        cognizable_filter: Option<bool>,
        bailable_filter: Option<bool>,
        limit: usize,
    ) -> tantivy::Result<Vec<SearchResult>> {
        let tokens = self.tokenize_legal_en(query);
        let stemmed_tokens = self.tokenize_en_stem(query);
        if tokens.is_empty() && extra_phrases.is_empty() {
            return Ok(Vec::new());
        }

        let mut should_clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();

        for tok in &tokens {
            // Exact term matches across weighted fields
            should_clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_title, tok),
                        IndexRecordOption::WithFreqs,
                    )),
                    8.0,
                )),
            ));
            should_clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_tags, tok),
                        IndexRecordOption::WithFreqs,
                    )),
                    6.5,
                )),
            ));
            should_clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_summary, tok),
                        IndexRecordOption::WithFreqs,
                    )),
                    3.0,
                )),
            ));
            should_clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_act_title, tok),
                        IndexRecordOption::WithFreqs,
                    )),
                    2.0,
                )),
            ));

            // Per-token fuzzy tolerance upfront (works even when other tokens match)
            if tok.len() >= 4 && tok.chars().all(|c| c.is_ascii_alphabetic()) {
                let dist = if tok.len() >= 7 { 2 } else { 1 };
                should_clauses.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(
                        Box::new(FuzzyTermQuery::new(
                            Term::from_field_text(self.f_title, tok),
                            dist,
                            true,
                        )),
                        3.5,
                    )),
                ));
                should_clauses.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(
                        Box::new(FuzzyTermQuery::new(
                            Term::from_field_text(self.f_tags, tok),
                            dist,
                            true,
                        )),
                        2.8,
                    )),
                ));
                should_clauses.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(
                        Box::new(FuzzyTermQuery::new(
                            Term::from_field_text(self.f_summary, tok),
                            dist,
                            true,
                        )),
                        1.2,
                    )),
                ));
            }
        }

        // Stemmed body matches
        for stok in &stemmed_tokens {
            should_clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(
                    Box::new(TermQuery::new(
                        Term::from_field_text(self.f_body, stok),
                        IndexRecordOption::WithFreqs,
                    )),
                    1.2,
                )),
            ));
        }

        // Phrase proximity boost for multi-word queries
        if tokens.len() >= 2 {
            let title_terms: Vec<Term> = tokens
                .iter()
                .map(|t| Term::from_field_text(self.f_title, t))
                .collect();
            let tags_terms: Vec<Term> = tokens
                .iter()
                .map(|t| Term::from_field_text(self.f_tags, t))
                .collect();
            should_clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(
                    Box::new(phrase_with_slop(title_terms, 2)),
                    6.0,
                )),
            ));
            should_clauses.push((
                Occur::Should,
                Box::new(BoostQuery::new(
                    Box::new(phrase_with_slop(tags_terms, 2)),
                    5.0,
                )),
            ));
        }

        // Optional synonym cluster phrases
        for phrase in extra_phrases {
            let p_toks = self.tokenize_legal_en(phrase);
            if p_toks.len() >= 2 {
                let p_title: Vec<Term> = p_toks
                    .iter()
                    .map(|t| Term::from_field_text(self.f_title, t))
                    .collect();
                let p_tags: Vec<Term> = p_toks
                    .iter()
                    .map(|t| Term::from_field_text(self.f_tags, t))
                    .collect();
                should_clauses.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(Box::new(phrase_with_slop(p_title, 2)), 4.0)),
                ));
                should_clauses.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(Box::new(phrase_with_slop(p_tags, 2)), 3.5)),
                ));
            } else if let Some(single) = p_toks.first() {
                should_clauses.push((
                    Occur::Should,
                    Box::new(BoostQuery::new(
                        Box::new(TermQuery::new(
                            Term::from_field_text(self.f_tags, single),
                            IndexRecordOption::WithFreqs,
                        )),
                        2.5,
                    )),
                ));
            }
        }

        let text_query = BooleanQuery::new(should_clauses);
        let mut root_clauses: Vec<(Occur, Box<dyn Query>)> = vec![(Occur::Must, Box::new(text_query))];

        if let Some(act) = act_id_filter {
            root_clauses.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(self.f_act_id, act),
                    IndexRecordOption::Basic,
                )),
            ));
        }
        if let Some(cog) = cognizable_filter {
            root_clauses.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(self.f_cognizable, if cog { "1" } else { "0" }),
                    IndexRecordOption::Basic,
                )),
            ));
        }
        if let Some(bail) = bailable_filter {
            root_clauses.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(self.f_bailable, if bail { "1" } else { "0" }),
                    IndexRecordOption::Basic,
                )),
            ));
        }

        let final_query = BooleanQuery::new(root_clauses);
        let searcher = self.reader.searcher();
        let candidate_limit = (limit * 15).clamp(80, 250);
        let top_docs = searcher.search(&final_query, &TopDocs::with_limit(candidate_limit))?;

        let snippet_gen = SnippetGenerator::create(&searcher, &final_query, self.f_body).ok();
        let query_lower = query.trim().to_lowercase();

        let mut ranked: Vec<(BucketRankKey, SearchResult)> = Vec::with_capacity(top_docs.len());
        for (bm25_score, addr) in top_docs {
            if let Ok(doc) = searcher.doc::<TantivyDocument>(addr) {
                let res = self.doc_to_search_result(&doc, addr, bm25_score, snippet_gen.as_ref());
                let tags_str = get_str(&doc, self.f_tags);
                let summary_str = get_str(&doc, self.f_summary);
                let key = compute_bucket_rank(
                    &tokens,
                    &query_lower,
                    &res,
                    &tags_str,
                    &summary_str,
                    bm25_score,
                );
                ranked.push((key, res));
            }
        }

        ranked.sort_by(|a, b| b.0.cmp(&a.0));
        let results = ranked
            .into_iter()
            .take(limit)
            .map(|(k, mut r)| {
                r.score = ((k.field_tier as f64 + k.bm25_scaled as f64) * 100.0).round() / 100.0;
                r.lexical_field_tier = k.field_tier;
                r
            })
            .collect();

        Ok(results)
    }

    fn doc_to_search_result(
        &self,
        doc: &TantivyDocument,
        _addr: DocAddress,
        bm25_score: f32,
        snippet_gen: Option<&SnippetGenerator>,
    ) -> SearchResult {
        let mut snippet = snippet_gen
            .map(|g| g.snippet_from_doc(doc).to_html())
            .unwrap_or_default();
        if snippet.trim().is_empty() {
            let sum = get_str(doc, self.f_summary);
            snippet = if !sum.is_empty() {
                sum
            } else {
                get_str(doc, self.f_body).chars().take(200).collect()
            };
        }

        let succ = get_str(doc, self.f_successor);
        let cog = match get_str(doc, self.f_cognizable).as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        let bail = match get_str(doc, self.f_bailable).as_str() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };

        SearchResult {
            id: get_str(doc, self.f_id),
            act_id: get_str(doc, self.f_act_id),
            act_title: get_str(doc, self.f_act_title),
            chapter: get_str(doc, self.f_chapter),
            section_number: get_str(doc, self.f_section_number),
            subsection: None,
            title: get_str(doc, self.f_title),
            normative_type: get_str(doc, self.f_normative_type),
            status: get_str(doc, self.f_status),
            successor_citation: if succ.is_empty() { None } else { Some(succ) },
            cognizable: cog,
            bailable: bail,
            file_path: get_str(doc, self.f_file_path),
            snippet,
            score: (bm25_score as f64 * 100.0).round() / 100.0,
            match_type: "tantivy_bm25".to_string(),
            lexical_field_tier: 0,
            ..Default::default()
        }
    }

    fn tokenize_legal_en(&self, text: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        if let Ok(mut analyzer) = self.index.tokenizers().get(LEGAL_EN_TOKENIZER).ok_or(()) {
            let mut stream = analyzer.token_stream(text);
            while stream.advance() {
                let t = stream.token().text.clone();
                if !t.is_empty() {
                    tokens.push(t);
                }
            }
        }
        tokens
    }

    fn tokenize_en_stem(&self, text: &str) -> Vec<String> {
        let mut tokens = Vec::new();
        if let Ok(mut analyzer) = self.index.tokenizers().get("en_stem").ok_or(()) {
            let mut stream = analyzer.token_stream(text);
            while stream.advance() {
                let t = stream.token().text.clone();
                if !t.is_empty() {
                    tokens.push(t);
                }
            }
        }
        tokens
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct BucketRankKey {
    /// 1. Number of distinct query tokens matched (exact or fuzzy) across title/tags/summary/body
    matched_tokens: usize,
    /// 2. Number of exact token-boundary matches (prevents fuzzy/substring hits outranking exact)
    exact_tokens: usize,
    /// 3. Active in_force law > repealed (unless query explicitly names the repealed act)
    in_force_bucket: u8,
    /// 4. Field tier: exact title (40) > phrase in title (35) > all tokens in title/tags (30) > partial title/tags (15) > summary/body (0)
    field_tier: i32,
    /// 5. Statutory code authority tier (BNS/BNSS/BSA/ICA/IT Act/Constitution > Core > Specialized)
    authority_tier: i32,
    /// 6. Shorter title tiebreaker (negative char length, so shorter exact-matching titles win)
    neg_title_len: i32,
    /// 7. Tantivy BM25 score scaled to integer for deterministic total order
    bm25_scaled: i64,
}

fn tokenize_words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .collect()
}

fn has_token(words: &[String], qt: &str) -> bool {
    words
        .iter()
        .any(|w| w == qt || (qt.len() >= 5 && w.starts_with(qt) && w.len() <= qt.len() + 3))
}

fn compute_bucket_rank(
    query_tokens: &[String],
    query_lower: &str,
    res: &SearchResult,
    tags_str: &str,
    summary_str: &str,
    bm25_score: f32,
) -> BucketRankKey {
    let title_lower = res.title.to_lowercase();
    let tags_lower = tags_str.to_lowercase();
    let summary_lower = summary_str.to_lowercase();
    let snippet_lower = res.snippet.to_lowercase();
    let act_lower = res.act_title.to_lowercase();

    let title_words = tokenize_words(&title_lower);
    let tags_words = tokenize_words(&tags_lower);
    let combined_words = tokenize_words(&format!(
        "{} {} {} {}",
        title_lower, tags_lower, summary_lower, snippet_lower
    ));

    let exact_tokens = query_tokens
        .iter()
        .filter(|qt| has_token(&combined_words, qt))
        .count();
    let matched_tokens = query_tokens
        .iter()
        .filter(|qt| has_token(&combined_words, qt) || fuzzy_words_present(&combined_words, qt))
        .count();

    let explicitly_named_act = !query_lower.is_empty() && act_lower.contains(query_lower);
    let in_force_bucket = if res.status == "in_force" || explicitly_named_act { 1 } else { 0 };

    let title_hits = query_tokens.iter().filter(|qt| has_token(&title_words, qt)).count();
    let tags_hits = query_tokens.iter().filter(|qt| has_token(&tags_words, qt)).count();

    let field_tier = if !query_lower.is_empty() && title_lower == query_lower {
        40
    } else if !query_lower.is_empty() && query_tokens.len() >= 2 && title_lower.contains(query_lower) {
        35
    } else if !query_tokens.is_empty() && (title_hits == query_tokens.len() || tags_hits == query_tokens.len()) {
        30
    } else if title_hits > 0 || tags_hits > 0 {
        15 + (title_hits.max(tags_hits) as i32)
    } else {
        0
    };

    let authority_tier = act_authority_tier(&res.act_id).round() as i32;
    let neg_title_len = -(res.title.len() as i32);
    let bm25_scaled = (bm25_score * 1000.0).round() as i64;

    BucketRankKey {
        matched_tokens,
        exact_tokens,
        in_force_bucket,
        field_tier,
        authority_tier,
        neg_title_len,
        bm25_scaled,
    }
}

fn fuzzy_words_present(words: &[String], qt: &str) -> bool {
    if qt.len() < 4 {
        return false;
    }
    let max_d = if qt.len() >= 7 { 2 } else { 1 };
    words
        .iter()
        .filter(|w| w.len() >= 4 && w.len().abs_diff(qt.len()) <= max_d)
        .any(|w| str_edit_dist(w, qt) <= max_d)
}

fn str_edit_dist(a: &str, b: &str) -> usize {
    let b_bytes = b.as_bytes();
    let mut prev: Vec<usize> = (0..=b_bytes.len()).collect();
    let mut curr = vec![0; b_bytes.len() + 1];
    for (i, ca) in a.as_bytes().iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b_bytes.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_bytes.len()]
}

fn phrase_with_slop(terms: Vec<Term>, slop: u32) -> PhraseQuery {
    PhraseQuery::new_with_offset_and_slop(terms.into_iter().enumerate().collect(), slop)
}

fn get_str(doc: &TantivyDocument, field: Field) -> String {
    doc.get_first(field)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

struct SchemaFields {
    id: Field,
    act_id: Field,
    act_title: Field,
    chapter: Field,
    section_number: Field,
    title: Field,
    tags: Field,
    summary: Field,
    body: Field,
    normative_type: Field,
    status: Field,
    successor: Field,
    cognizable: Field,
    bailable: Field,
    file_path: Field,
}

fn build_schema() -> (Schema, SchemaFields) {
    let mut sb = Schema::builder();
    let legal_text = TextOptions::default()
        .set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer(LEGAL_EN_TOKENIZER)
                .set_index_option(IndexRecordOption::WithFreqsAndPositions),
        )
        .set_stored();
    let stemmed_text = TextOptions::default()
        .set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer("en_stem")
                .set_index_option(IndexRecordOption::WithFreqsAndPositions),
        )
        .set_stored();

    let fields = SchemaFields {
        id: sb.add_text_field("id", STRING | STORED),
        act_id: sb.add_text_field("act_id", STRING | STORED),
        act_title: sb.add_text_field("act_title", legal_text.clone()),
        chapter: sb.add_text_field("chapter", STORED),
        section_number: sb.add_text_field("section_number", STRING | STORED),
        title: sb.add_text_field("title", legal_text.clone()),
        tags: sb.add_text_field("tags", legal_text.clone()),
        summary: sb.add_text_field("summary", legal_text),
        body: sb.add_text_field("body", stemmed_text),
        normative_type: sb.add_text_field("normative_type", STORED),
        status: sb.add_text_field("status", STRING | STORED),
        successor: sb.add_text_field("successor_citation", STORED),
        cognizable: sb.add_text_field("cognizable", STRING | STORED),
        bailable: sb.add_text_field("bailable", STRING | STORED),
        file_path: sb.add_text_field("file_path", STORED),
    };
    (sb.build(), fields)
}

fn register_tokenizers(index: &Index) {
    let stop_filter = StopWordFilter::new(Language::English).expect("english stopwords");
    let legal_en = TextAnalyzer::builder(SimpleTokenizer::default())
        .filter(RemoveLongFilter::limit(40))
        .filter(LowerCaser)
        .filter(stop_filter)
        .build();
    index.tokenizers().register(LEGAL_EN_TOKENIZER, legal_en);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{NormativeType, OKFSectionMetadata, TemporalValidity};
    use std::collections::HashMap;

    fn sample_doc(id: &str, sec: &str, title: &str, tags: Vec<&str>, body: &str, status: &str) -> OKFSectionDocument {
        OKFSectionDocument {
            metadata: OKFSectionMetadata {
                r#type: "section".to_string(),
                id: id.to_string(),
                act_id: "IN-ACT-2026-synthetic-code".to_string(),
                act_title: "The Synthetic Code, 2026".to_string(),
                chapter: "Chapter I".to_string(),
                section_number: sec.to_string(),
                title: title.to_string(),
                temporal: TemporalValidity {
                    status: status.to_string(),
                    ..Default::default()
                },
                jurisdiction: "IN".to_string(),
                normative_type: NormativeType::Prohibition,
                classification: None,
                cross_references: vec![],
                formal_specs: HashMap::new(),
                tags: tags.into_iter().map(String::from).collect(),
                doctrinal_names: vec![],
                colloquial_queries: vec![],
                subsection_doctrines: HashMap::new(),
                summary: None,
                last_verified: "2026-12-08".to_string(),
            },
            body_text: body.to_string(),
            provisos: vec![],
            explanations: vec![],
            illustrations: vec![],
        }
    }

    #[test]
    fn test_tantivy_fuzzy_disjunctive_and_bucket_ranking() {
        let dir = std::env::temp_dir().join(format!("tantivy_test_{}", uuid::Uuid::new_v4()));
        let engine = TantivySearchEngine::open_or_create(&dir).unwrap();

        let d1 = sample_doc(
            "syn-1",
            "10",
            "Direction for grant of bail to person apprehending arrest",
            vec!["anticipatory bail", "pre-arrest bail"],
            "When any person has reason to believe that he may be arrested on an accusation.",
            "in_force",
        );
        let d2 = sample_doc(
            "syn-2",
            "20",
            "General provisions as to bail and bonds",
            vec!["bail"],
            "A person accused of a bailable offence shall be released on bail.",
            "in_force",
        );
        let d3 = sample_doc(
            "syn-3",
            "30",
            "Voluntarily causing hurt by dangerous substance",
            vec!["corrosive attack"],
            "Whoever causes grievous hurt by throwing corrosive substance.",
            "in_force",
        );

        engine
            .rebuild_batch(&[
                (d1, "s/10.md".into(), "in_force".into(), None),
                (d2, "s/20.md".into(), "in_force".into(), None),
                (d3, "s/30.md".into(), "in_force".into(), None),
            ])
            .unwrap();

        // 1. Typo on one word while another word ("bail") is valid:
        //    must still surface sec 10 ("anticipatory bail") above generic sec 20 ("bail")!
        let hits = engine.search("anticipatry bail", &[], None, None, None, 5).unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].section_number, "10");

        // 2. Disjunctive OR: "corrosive litigation" has "corrosive" in d3 tags even though "litigation" is absent
        let or_hits = engine.search("corrosive litigation", &[], None, None, None, 5).unwrap();
        assert!(!or_hits.is_empty());
        assert_eq!(or_hits[0].section_number, "30");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
