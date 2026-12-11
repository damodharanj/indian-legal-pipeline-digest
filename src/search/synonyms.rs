use rusqlite::Connection;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

const DEFAULT_CRIMINAL_YAML: &str = include_str!("../../knowledge-base/synonyms/criminal.yaml");
const DEFAULT_CORPORATE_YAML: &str = include_str!("../../knowledge-base/synonyms/corporate.yaml");
const DEFAULT_CIVIL_YAML: &str = include_str!("../../knowledge-base/synonyms/civil.yaml");
const DEFAULT_HINDI_YAML: &str = include_str!("../../knowledge-base/synonyms/hindi.yaml");

#[derive(Debug, Deserialize)]
struct SynonymPack {
    clusters: Vec<SynonymCluster>,
}

#[derive(Debug, Deserialize)]
struct SynonymCluster {
    #[allow(dead_code)]
    id: String,
    terms: Vec<String>,
}

pub struct LegalSynonymExpander {
    synonym_map: HashMap<String, Vec<String>>,
}

impl Default for LegalSynonymExpander {
    fn default() -> Self {
        Self::new()
    }
}

impl LegalSynonymExpander {
    pub fn new() -> Self {
        let kb_syn_dir = Path::new("knowledge-base/synonyms");
        if kb_syn_dir.is_dir() {
            Self::from_dir(kb_syn_dir)
        } else {
            Self::from_embedded_defaults()
        }
    }

    pub fn from_embedded_defaults() -> Self {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for yaml in [
            DEFAULT_CRIMINAL_YAML,
            DEFAULT_CORPORATE_YAML,
            DEFAULT_CIVIL_YAML,
            DEFAULT_HINDI_YAML,
        ] {
            Self::ingest_yaml_str(yaml, &mut map);
        }
        Self { synonym_map: map }
    }

    pub fn from_dir(dir: &Path) -> Self {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let mut loaded_any = false;
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut paths: Vec<_> = entries
                .filter_map(|e| e.ok().map(|x| x.path()))
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .map_or(false, |ext| ext == "yaml" || ext == "yml")
                })
                .collect();
            paths.sort();
            for path in paths {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    Self::ingest_yaml_str(&content, &mut map);
                    loaded_any = true;
                }
            }
        }
        if !loaded_any {
            return Self::from_embedded_defaults();
        }
        Self { synonym_map: map }
    }

    fn ingest_yaml_str(yaml: &str, map: &mut HashMap<String, Vec<String>>) {
        let Ok(pack) = serde_yaml::from_str::<SynonymPack>(yaml) else {
            return;
        };
        for cluster in pack.clusters {
            let normalized: Vec<String> = cluster
                .terms
                .into_iter()
                .map(|t| normalize_phrase(&t))
                .filter(|t| !t.is_empty())
                .collect();
            for (i, term) in normalized.iter().enumerate() {
                let entry = map.entry(term.clone()).or_default();
                for (j, other) in normalized.iter().enumerate() {
                    if i != j && is_ascii_fts_target(other) && !entry.contains(other) {
                        entry.push(other.clone());
                    }
                }
            }
        }
    }

    /// Persist all concept-cluster mappings into `legal_synonyms` for O(1) SQLite lookups.
    pub fn sync_to_db(&self, conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS legal_synonyms (
                term TEXT PRIMARY KEY,
                expansions TEXT NOT NULL
            );
            DELETE FROM legal_synonyms;
            "#,
        )?;
        let mut stmt = conn.prepare(
            "INSERT OR REPLACE INTO legal_synonyms (term, expansions) VALUES (?1, ?2)",
        )?;
        for (term, expansions) in &self.synonym_map {
            if !expansions.is_empty() {
                if let Ok(json_str) = serde_json::to_string(expansions) {
                    stmt.execute(rusqlite::params![term, json_str])?;
                }
            }
        }
        Ok(())
    }

    /// Returns all dictionary keys (used to seed SymSpell vocabulary).
    pub fn all_terms(&self) -> impl Iterator<Item = &str> {
        self.synonym_map.keys().map(|s| s.as_str())
    }

    /// Expand using O(1) n-gram lookups against SQLite `legal_synonyms` (fallback to in-memory map).
    /// Uses longest-match-first suppression: when a multi-word n-gram matches, its constituent
    /// shorter sub-n-grams are suppressed so generic 1-gram synonyms do not dilute specific phrases.
    pub fn expand_terms_with_db(&self, conn: Option<&Connection>, query: &str) -> Vec<String> {
        let norm = normalize_phrase(query);
        let words: Vec<&str> = norm.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }

        let max_n = 4usize.min(words.len());
        let mut covered = vec![false; words.len()];
        let mut added_terms = Vec::new();
        let mut seen = HashSet::new();

        let mut stmt = conn.and_then(|c| c.prepare("SELECT expansions FROM legal_synonyms WHERE term = ?1").ok());

        for n in (1..=max_n).rev() {
            for start in 0..=(words.len() - n) {
                let end = start + n;
                if (start..end).any(|i| covered[i]) {
                    continue;
                }
                let ng = words[start..end].join(" ");
                let matched_list: Option<Vec<String>> = if let Some(ref mut s) = stmt {
                    s.query_row(rusqlite::params![&ng], |r| r.get::<_, String>(0))
                        .ok()
                        .and_then(|json_str| serde_json::from_str::<Vec<String>>(&json_str).ok())
                } else {
                    self.synonym_map.get(&ng).cloned()
                };

                if let Some(list) = matched_list {
                    if !list.is_empty() {
                        for i in start..end {
                            covered[i] = true;
                        }
                        for term in list {
                            let quoted = format!("\"{}\"", term);
                            if seen.insert(quoted.clone()) {
                                added_terms.push(quoted);
                            }
                        }
                    }
                }
            }
        }
        added_terms
    }

    /// Returns quoted FTS5 phrases for matching 1–4 word n-grams in `query`.
    pub fn expand_terms(&self, query: &str) -> Vec<String> {
        self.expand_terms_with_db(None, query)
    }

    pub fn expand_query(&self, query: &str) -> String {
        let added_terms = self.expand_terms(query);
        if added_terms.is_empty() {
            query.to_string()
        } else {
            format!("({}) OR ({})", query, added_terms.join(" OR "))
        }
    }
}

/// Normalizes a phrase by lowercasing and collapsing whitespace while preserving Unicode letters/digits and `-`.
pub fn normalize_phrase(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch.is_alphanumeric() || ch == '-' || is_devanagari_combining(ch) {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

fn is_devanagari_combining(ch: char) -> bool {
    ('\u{0900}'..='\u{097F}').contains(&ch)
}

/// Only expand into English/ASCII corpus terms (Hindi terms map *to* English corpus terms).
fn is_ascii_fts_target(term: &str) -> bool {
    term.is_ascii()
}

/// Extracts sliding 1..=max_n word n-grams on token boundaries (no substring false positives).
pub fn extract_ngrams(query: &str, max_n: usize) -> Vec<String> {
    let norm = normalize_phrase(query);
    let words: Vec<&str> = norm.split_whitespace().collect();
    let mut ngrams = Vec::new();
    let mut seen = HashSet::new();
    for n in (1..=max_n.min(words.len())).rev() {
        for window in words.windows(n) {
            let ng = window.join(" ");
            if seen.insert(ng.clone()) {
                ngrams.push(ng);
            }
        }
    }
    ngrams
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_colloquial_and_hindi_synonyms() {
        let exp = LegalSynonymExpander::from_embedded_defaults();
        let q1 = exp.expand_query("cheque bounce");
        assert!(q1.contains("\"dishonour of cheque\""));

        let q2 = exp.expand_query("498a");
        assert!(q2.contains("\"husband or relative of husband\""));

        let q3 = exp.expand_query("mob lynching");
        assert!(q3.contains("\"five or more persons acting in concert\""));

        let q4 = exp.expand_query("हत्या की सजा");
        assert!(q4.contains("\"punishment for murder\""));
    }

    #[test]
    fn test_no_substring_false_positives() {
        let exp = LegalSynonymExpander::from_embedded_defaults();
        // "first" must NOT trigger the "fir" synonym cluster
        let terms = exp.expand_terms("first appeal");
        assert!(terms.is_empty(), "unexpected expansion: {:?}", terms);
    }
}
