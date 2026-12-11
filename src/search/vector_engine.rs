use crate::schema::OKFSectionDocument;
use crate::search::indexer::{act_authority_tier, SearchResult};
use fastembed::{
    EmbeddingModel, InitOptions, RerankInitOptions, RerankerModel, TextEmbedding, TextRerank,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const EMBEDDING_DIM: usize = 384;
const VECTOR_MAGIC: &[u8; 4] = b"VEC1";

static EMBEDDER: OnceLock<Mutex<TextEmbedding>> = OnceLock::new();
static RERANKER: OnceLock<Mutex<TextRerank>> = OnceLock::new();

fn get_or_init_embedder(cache_dir: &Path) -> Result<&'static Mutex<TextEmbedding>, String> {
    if let Some(m) = EMBEDDER.get() {
        return Ok(m);
    }
    let _ = fs::create_dir_all(cache_dir);
    let opts = InitOptions::new(EmbeddingModel::MultilingualE5Small)
        .with_cache_dir(cache_dir.to_path_buf())
        .with_show_download_progress(true);
    let model = TextEmbedding::try_new(opts).map_err(|e| format!("fastembed init failed: {}", e))?;
    let _ = EMBEDDER.set(Mutex::new(model));
    Ok(EMBEDDER.get().expect("embedder initialized"))
}

fn get_or_init_reranker(cache_dir: &Path) -> Result<&'static Mutex<TextRerank>, String> {
    if let Some(m) = RERANKER.get() {
        return Ok(m);
    }
    let _ = fs::create_dir_all(cache_dir);
    let opts = RerankInitOptions::new(RerankerModel::JINARerankerV1TurboEn)
        .with_cache_dir(cache_dir.to_path_buf())
        .with_max_length(256)
        .with_show_download_progress(true);
    let model = TextRerank::try_new(opts).map_err(|e| format!("fastembed reranker init failed: {}", e))?;
    let _ = RERANKER.set(Mutex::new(model));
    Ok(RERANKER.get().expect("reranker initialized"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorDocMeta {
    pub id: String,
    pub act_id: String,
    pub status: String,
}

pub struct VectorSearchEngine {
    dir: PathBuf,
    cache_dir: PathBuf,
    metas: Vec<VectorDocMeta>,
    /// Contiguous L2-normalized f32 vectors: len == metas.len() * EMBEDDING_DIM
    vectors: Vec<f32>,
}

impl VectorSearchEngine {
    pub fn index_dir_for_db(db_path: &Path) -> PathBuf {
        db_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("vector_index")
    }

    pub fn open_or_empty(dir: &Path) -> Self {
        let cache_dir = dir
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("fastembed_cache");
        let mut engine = Self {
            dir: dir.to_path_buf(),
            cache_dir,
            metas: Vec::new(),
            vectors: Vec::new(),
        };
        let _ = engine.load_from_disk();
        engine
    }

    pub fn is_populated(&self) -> bool {
        !self.metas.is_empty() && self.vectors.len() == self.metas.len() * EMBEDDING_DIM
    }

    pub fn doc_count(&self) -> usize {
        self.metas.len()
    }

    fn meta_path(&self) -> PathBuf {
        self.dir.join("meta.json")
    }

    fn bin_path(&self) -> PathBuf {
        self.dir.join("vectors.bin")
    }

    fn load_from_disk(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if !self.meta_path().exists() || !self.bin_path().exists() {
            return Ok(());
        }
        let meta_file = File::open(self.meta_path())?;
        let metas: Vec<VectorDocMeta> = serde_json::from_reader(BufReader::new(meta_file))?;

        let mut bin_file = BufReader::new(File::open(self.bin_path())?);
        let mut magic = [0u8; 4];
        bin_file.read_exact(&mut magic)?;
        if &magic != VECTOR_MAGIC {
            return Err("Invalid vector index magic".into());
        }
        let mut dim_bytes = [0u8; 4];
        bin_file.read_exact(&mut dim_bytes)?;
        let dim = u32::from_le_bytes(dim_bytes) as usize;
        if dim != EMBEDDING_DIM {
            return Err(format!("Unexpected vector dim {}", dim).into());
        }

        let total_floats = metas.len() * EMBEDDING_DIM;
        let mut raw = vec![0u8; total_floats * 4];
        bin_file.read_exact(&mut raw)?;
        let vectors: Vec<f32> = raw
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();

        self.metas = metas;
        self.vectors = vectors;
        Ok(())
    }

    pub fn save_to_disk(&self) -> Result<(), Box<dyn std::error::Error>> {
        fs::create_dir_all(&self.dir)?;
        let meta_file = File::create(self.meta_path())?;
        serde_json::to_writer(BufWriter::new(meta_file), &self.metas)?;

        let mut bin = BufWriter::new(File::create(self.bin_path())?);
        bin.write_all(VECTOR_MAGIC)?;
        bin.write_all(&(EMBEDDING_DIM as u32).to_le_bytes())?;
        for &val in &self.vectors {
            bin.write_all(&val.to_le_bytes())?;
        }
        bin.flush()?;
        Ok(())
    }

    /// Build vector index from OKF documents using Multilingual-E5-Small.
    pub fn rebuild_from_docs(
        &mut self,
        items: &[(OKFSectionDocument, String)], // (doc, status)
    ) -> Result<usize, Box<dyn std::error::Error>> {
        let with_glossary: Vec<(OKFSectionDocument, String, Option<String>)> = items
            .iter()
            .map(|(doc, status)| (doc.clone(), status.clone(), None))
            .collect();
        self.rebuild_from_docs_with_glossary(&with_glossary)
    }

    pub fn rebuild_from_docs_with_glossary(
        &mut self,
        items: &[(OKFSectionDocument, String, Option<String>)], // (doc, status, glossary_extra)
    ) -> Result<usize, Box<dyn std::error::Error>> {
        let embedder_mutex = get_or_init_embedder(&self.cache_dir)?;
        let mut metas = Vec::with_capacity(items.len());
        let mut vectors = Vec::with_capacity(items.len() * EMBEDDING_DIM);

        const BATCH_SIZE: usize = 64;
        for chunk in items.chunks(BATCH_SIZE) {
            let texts: Vec<String> = chunk
                .iter()
                .map(|(doc, _, gloss)| format_passage_text(doc, gloss.as_deref()))
                .collect();
            let embeddings = {
                let guard = embedder_mutex.lock().map_err(|e| format!("embedder lock: {}", e))?;
                guard.embed(texts, Some(BATCH_SIZE))?
            };
            for ((doc, status, _), emb) in chunk.iter().zip(embeddings.into_iter()) {
                let norm = l2_normalize(&emb);
                metas.push(VectorDocMeta {
                    id: doc.metadata.id.clone(),
                    act_id: doc.metadata.act_id.clone(),
                    status: status.clone(),
                });
                vectors.extend_from_slice(&norm);
            }
        }

        self.metas = metas;
        self.vectors = vectors;
        self.save_to_disk()?;
        Ok(self.metas.len())
    }

    /// Incrementally embed and upsert a subset of documents into the existing vector index.
    pub fn upsert_docs(
        &mut self,
        items: &[(OKFSectionDocument, String, Option<String>)],
    ) -> Result<usize, Box<dyn std::error::Error>> {
        if items.is_empty() {
            return Ok(0);
        }
        let embedder_mutex = get_or_init_embedder(&self.cache_dir)?;
        let mut idx_by_id: HashMap<String, usize> = self
            .metas
            .iter()
            .enumerate()
            .map(|(i, m)| (m.id.clone(), i))
            .collect();

        let mut updated = 0usize;
        const BATCH_SIZE: usize = 64;
        for chunk in items.chunks(BATCH_SIZE) {
            let texts: Vec<String> = chunk
                .iter()
                .map(|(doc, _, gloss)| format_passage_text(doc, gloss.as_deref()))
                .collect();
            let embeddings = {
                let guard = embedder_mutex.lock().map_err(|e| format!("embedder lock: {}", e))?;
                guard.embed(texts, Some(BATCH_SIZE))?
            };
            for ((doc, status, _), emb) in chunk.iter().zip(embeddings.into_iter()) {
                let norm = l2_normalize(&emb);
                let meta = VectorDocMeta {
                    id: doc.metadata.id.clone(),
                    act_id: doc.metadata.act_id.clone(),
                    status: status.clone(),
                };
                if let Some(&pos) = idx_by_id.get(&doc.metadata.id) {
                    self.metas[pos] = meta;
                    let offset = pos * EMBEDDING_DIM;
                    self.vectors[offset..offset + EMBEDDING_DIM].copy_from_slice(&norm);
                } else {
                    let new_pos = self.metas.len();
                    idx_by_id.insert(doc.metadata.id.clone(), new_pos);
                    self.metas.push(meta);
                    self.vectors.extend_from_slice(&norm);
                }
                updated += 1;
            }
        }

        self.save_to_disk()?;
        Ok(updated)
    }

    /// Directly store precomputed vectors (used in unit tests without model download).
    pub fn load_precomputed(&mut self, items: Vec<(VectorDocMeta, Vec<f32>)>) {
        self.metas.clear();
        self.vectors.clear();
        for (meta, vec) in items {
            let norm = l2_normalize(&vec);
            self.metas.push(meta);
            self.vectors.extend_from_slice(&norm);
        }
    }

    /// Embed a query and return top-K `(doc_id, cosine_similarity)` hits.
    pub fn search_ids(
        &self,
        query: &str,
        act_id_filter: Option<&str>,
        top_k: usize,
    ) -> Result<Vec<(String, f32)>, String> {
        if !self.is_populated() {
            return Ok(Vec::new());
        }
        let embedder_mutex = get_or_init_embedder(&self.cache_dir)?;
        let q_text = format!("query: {}", query.trim());
        let q_emb = {
            let guard = embedder_mutex.lock().map_err(|e| format!("embedder lock: {}", e))?;
            let mut out = guard
                .embed(vec![q_text], None)
                .map_err(|e| format!("query embed error: {}", e))?;
            out.pop().ok_or_else(|| "empty embedding".to_string())?
        };
        Ok(self.search_ids_with_vector(&q_emb, act_id_filter, top_k))
    }

    /// Cosine similarity scan over pre-normalized vectors using a raw query vector.
    pub fn search_ids_with_vector(
        &self,
        query_vec: &[f32],
        act_id_filter: Option<&str>,
        top_k: usize,
    ) -> Vec<(String, f32)> {
        if !self.is_populated() || query_vec.len() != EMBEDDING_DIM {
            return Vec::new();
        }
        let q_norm = l2_normalize(query_vec);
        let mut scored: Vec<(f32, usize)> = Vec::with_capacity(self.metas.len());

        for (idx, meta) in self.metas.iter().enumerate() {
            if let Some(act) = act_id_filter {
                if meta.act_id != act {
                    continue;
                }
            }
            let offset = idx * EMBEDDING_DIM;
            let doc_vec = &self.vectors[offset..offset + EMBEDDING_DIM];
            let sim = dot_product(&q_norm, doc_vec);
            // Small prior for in_force + primary statutory codes so repealed acts don't tie-break ahead
            let status_bonus = if meta.status == "in_force" { 0.03 } else { 0.0 };
            let auth_bonus = (act_authority_tier(&meta.act_id) as f32) * 0.0008;
            scored.push((sim + status_bonus + auth_bonus, idx));
        }

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        scored
            .into_iter()
            .take(top_k)
            .map(|(s, idx)| (self.metas[idx].id.clone(), s))
            .collect()
    }

    /// Reranks candidate documents using the local quantized ONNX cross-encoder (`JINARerankerV1TurboEn`).
    /// Returns `(original_index, raw_logit)` sorted descending by score.
    pub fn rerank_indices(
        &self,
        query: &str,
        documents: &[String],
    ) -> Result<Vec<(usize, f32)>, String> {
        if documents.is_empty() {
            return Ok(Vec::new());
        }
        let reranker_mutex = get_or_init_reranker(&self.cache_dir)?;
        let reranker = reranker_mutex
            .lock()
            .map_err(|_| "Reranker lock poisoned".to_string())?;
        let doc_refs: Vec<&str> = documents.iter().map(|s| s.as_str()).collect();
        let results = reranker
            .rerank(query, doc_refs, false, Some(documents.len().min(24)))
            .map_err(|e| format!("Rerank error: {}", e))?;
        Ok(results.into_iter().map(|r| (r.index, r.score)).collect())
    }
}

/// Reciprocal Rank Fusion (RRF) combining lexical (Tantivy) ranked results and semantic (Vector) IDs.
/// Downweights single-word partial lexical hits on multi-word queries so they don't pollute semantic results.
pub fn reciprocal_rank_fusion(
    query: &str,
    lexical_hits: Vec<SearchResult>,
    vector_hits: &[(String, f32)],
    hydrate_fn: impl Fn(&str) -> Option<SearchResult>,
    limit: usize,
) -> Vec<SearchResult> {
    const K: f64 = 60.0;
    let norm_query = query.trim().to_ascii_lowercase();
    let q_tokens: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| {
            w.len() >= 3
                && !matches!(
                    w.as_str(),
                    "the" | "and" | "for" | "with" | "from" | "without" | "under" | "into" | "are" | "was" | "were"
                )
        })
        .collect();

    let mut rrf_scores: HashMap<String, f64> = HashMap::new();
    let mut docs: HashMap<String, SearchResult> = HashMap::new();

    for (rank, res) in lexical_hits.into_iter().enumerate() {
        let lex_weight = if res.lexical_field_tier >= 30 {
            1.8
        } else if q_tokens.len() >= 2 {
            let hay = format!("{} {} {}", res.title, res.act_title, res.snippet).to_ascii_lowercase();
            let hits = q_tokens
                .iter()
                .filter(|t| hay.split(|c: char| !c.is_alphanumeric()).any(|w| w == t.as_str()))
                .count();
            if hits >= 2 {
                1.25
            } else if rank < 5 {
                // Top Tantivy BucketRankKey hits may match via doctrinal_names/tags not shown in body snippet
                1.10
            } else {
                0.45
            }
        } else {
            1.0
        };
        let contribution = lex_weight / (K + (rank as f64) + 1.0);
        *rrf_scores.entry(res.id.clone()).or_insert(0.0) += contribution;
        docs.insert(res.id.clone(), res);
    }

    for (rank, (id, _sim)) in vector_hits.iter().enumerate() {
        let contribution = 1.2 / (K + (rank as f64) + 1.0);
        *rrf_scores.entry(id.clone()).or_insert(0.0) += contribution;
        if !docs.contains_key(id) {
            if let Some(mut hydrated) = hydrate_fn(id) {
                hydrated.match_type = "hybrid_semantic".to_string();
                docs.insert(id.clone(), hydrated);
            }
        } else if let Some(existing) = docs.get_mut(id) {
            existing.match_type = "hybrid_rrf".to_string();
        }
    }

    let mut combined: Vec<(f64, SearchResult)> = docs
        .into_iter()
        .map(|(id, mut res)| {
            let base_rrf = rrf_scores.get(&id).copied().unwrap_or(0.0);
            let title_lower = res.title.trim().to_ascii_lowercase();
            // Boost exact or contiguous-phrase title matches so statutory titles aren't drowned by noisy vector hits
            let title_bonus = if !norm_query.is_empty() && title_lower == norm_query {
                0.025
            } else if q_tokens.len() >= 2 && title_lower.contains(&norm_query) {
                0.018
            } else if res.lexical_field_tier >= 30 {
                0.015
            } else {
                0.0
            };
            // Preserve in_force and statutory authority ordering among close RRF candidates
            let in_force_bonus = if res.status == "in_force" { 0.002 } else { 0.0 };
            let auth_bonus = act_authority_tier(&res.act_id) * 0.00012;
            let total = base_rrf + title_bonus + in_force_bonus + auth_bonus;
            res.score = (total * 1000.0).round() / 100.0;
            (total, res)
        })
        .collect();

    combined.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    combined.into_iter().take(limit).map(|(_, r)| r).collect()
}

fn format_passage_text(doc: &OKFSectionDocument, glossary_extra: Option<&str>) -> String {
    let mut combined_tags = doc.metadata.tags.clone();
    combined_tags.extend(doc.metadata.doctrinal_names.iter().cloned());
    combined_tags.extend(doc.metadata.colloquial_queries.iter().cloned());
    for vals in doc.metadata.subsection_doctrines.values() {
        combined_tags.extend(vals.iter().cloned());
    }
    if let Some(extra) = glossary_extra {
        if !extra.trim().is_empty() {
            combined_tags.push(extra.trim().to_string());
        }
    }
    let tags = if combined_tags.is_empty() {
        String::new()
    } else {
        format!(" | Tags: {}", combined_tags.join(", "))
    };
    let summary = doc
        .metadata
        .summary
        .as_deref()
        .map(|s| format!(" | {}", s))
        .unwrap_or_default();
    let body_prefix: String = doc.body_text.chars().take(450).collect();
    format!(
        "passage: {} Section {}: {}{}{}. {}",
        doc.metadata.act_title,
        doc.metadata.section_number,
        doc.metadata.title,
        tags,
        summary,
        body_prefix
    )
}

fn l2_normalize(v: &[f32]) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm <= 1e-12 {
        v.to_vec()
    } else {
        v.iter().map(|x| x / norm).collect()
    }
}

fn dot_product(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_vec(axis: usize) -> Vec<f32> {
        let mut v = vec![0.0f32; EMBEDDING_DIM];
        v[axis] = 1.0;
        v
    }

    #[test]
    fn test_vector_store_persistence_and_rrf_fusion() {
        let dir = std::env::temp_dir().join(format!("vec_test_{}", uuid::Uuid::new_v4()));
        let mut store = VectorSearchEngine::open_or_empty(&dir);
        store.load_precomputed(vec![
            (
                VectorDocMeta {
                    id: "doc-semantic".into(),
                    act_id: "IN-ACT-1872-indian-contract-act-1872".into(),
                    status: "in_force".into(),
                },
                unit_vec(0),
            ),
            (
                VectorDocMeta {
                    id: "doc-other".into(),
                    act_id: "IN-ACT-2020-other".into(),
                    status: "in_force".into(),
                },
                unit_vec(1),
            ),
        ]);
        store.save_to_disk().unwrap();

        let reloaded = VectorSearchEngine::open_or_empty(&dir);
        assert!(reloaded.is_populated());
        let vec_hits = reloaded.search_ids_with_vector(&unit_vec(0), None, 5);
        assert_eq!(vec_hits[0].0, "doc-semantic");

        let lex_hits = vec![SearchResult {
            id: "doc-lexical-only".into(),
            act_id: "IN-ACT-2020-other".into(),
            act_title: "Other Act".into(),
            chapter: "I".into(),
            section_number: "1".into(),
            subsection: None,
            title: "Unrelated".into(),
            normative_type: "Procedural".into(),
            status: "in_force".into(),
            successor_citation: None,
            cognizable: None,
            bailable: None,
            file_path: "a.md".into(),
            snippet: "test".into(),
            score: 1.0,
            match_type: "tantivy_bm25".into(),
            lexical_field_tier: 0,
            ..Default::default()
        }];

        let fused = reciprocal_rank_fusion(
            "impossible act",
            lex_hits,
            &vec_hits,
            |id| {
                if id == "doc-semantic" {
                    Some(SearchResult {
                        id: "doc-semantic".into(),
                        act_id: "IN-ACT-1872-indian-contract-act-1872".into(),
                        act_title: "Indian Contract Act, 1872".into(),
                        chapter: "IV".into(),
                        section_number: "56".into(),
                        subsection: None,
                        title: "Agreement to do impossible act".into(),
                        normative_type: "Prohibition".into(),
                        status: "in_force".into(),
                        successor_citation: None,
                        cognizable: None,
                        bailable: None,
                        file_path: "ica/56.md".into(),
                        snippet: "impossible act".into(),
                        score: 0.0,
                        match_type: "vector".into(),
                        lexical_field_tier: 0,
                        ..Default::default()
                    })
                } else {
                    None
                }
            },
            5,
        );
        assert_eq!(fused.len(), 2);
        assert!(fused.iter().any(|r| r.id == "doc-semantic"));

        let _ = fs::remove_dir_all(&dir);
    }
}
