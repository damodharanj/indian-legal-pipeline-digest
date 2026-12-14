use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LawStatus {
    InForce,
    RepealedReplaced,
    Stayed,
    StruckDown,
    Omitted,
    PeriodLimited,
}

impl LawStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            LawStatus::InForce => "in_force",
            LawStatus::RepealedReplaced => "repealed_replaced",
            LawStatus::Stayed => "stayed",
            LawStatus::StruckDown => "struck_down",
            LawStatus::Omitted => "omitted",
            LawStatus::PeriodLimited => "period_limited",
        }
    }

    pub fn from_status_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "in_force" | "in force" => LawStatus::InForce,
            "repealed" | "repealed_replaced" => LawStatus::RepealedReplaced,
            "stayed" => LawStatus::Stayed,
            "struck_down" | "partially_struck_down" => LawStatus::StruckDown,
            "omitted" => LawStatus::Omitted,
            "period_limited" => LawStatus::PeriodLimited,
            _ => LawStatus::InForce,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelatedProvision {
    pub act: String,
    pub section: String,
    pub relation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardedAlias {
    pub text: String,
    pub require_word_boundary: bool,
    pub case_sensitive: bool,
    #[serde(default)]
    pub context_required: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedSection {
    pub raw: String,
    pub base_section: String,
    pub subsection: Option<String>,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OldLawRef {
    pub act: String,
    pub section: String,
    pub range_end: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedOldLaw {
    pub raw: String,
    pub is_new: bool,
    pub omitted: bool,
    pub entries: Vec<OldLawRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlossaryEntry {
    pub id: String,
    pub term: String,
    pub aliases: Vec<String>,
    pub guarded_aliases: Vec<GuardedAlias>,
    pub typos: Vec<String>,
    pub act: String,
    pub corpus_act_id: Option<String>,
    pub section: String,
    pub parsed_section: ParsedSection,
    pub old_law: String,
    pub parsed_old_law: ParsedOldLaw,
    pub note: String,
    pub law_status: LawStatus,
    pub related_provisions: Vec<RelatedProvision>,
    #[serde(default)]
    pub overrides_general_law: bool,
    #[serde(default)]
    pub superseded_general_provisions: Vec<String>,
    #[serde(default)]
    pub special_law_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LegacySpecialStatus {
    pub act: String,
    pub corpus_act_id: Option<String>,
    pub section: String,
    pub term: String,
    pub law_status: LawStatus,
    pub successor_act: Option<String>,
    pub successor_section: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, Deserialize)]
struct NormalizedGlossaryFile {
    #[serde(default)]
    act_canonical_map: HashMap<String, Option<String>>,
    #[serde(default)]
    legacy_special_statuses: Vec<LegacySpecialStatus>,
    #[serde(default)]
    entries: Vec<GlossaryEntry>,
}

#[derive(Debug, Clone)]
pub struct GlossaryQueryHit {
    pub entry_idx: usize,
    pub matched_phrase: String,
    pub match_source: &'static str, // "term" | "alias" | "typo"
    pub match_strength: f64,
}

pub struct GlossaryStore {
    pub entries: Vec<GlossaryEntry>,
    pub act_canonical_map: HashMap<String, Option<String>>,
    pub legacy_special_statuses: Vec<LegacySpecialStatus>,
    /// Multi-target alias index: normalized lowercase phrase -> list of entry indices
    pub alias_index: HashMap<String, Vec<usize>>,
    /// Query-only typo index: normalized lowercase typo -> list of entry indices
    pub typo_index: HashMap<String, Vec<usize>>,
    /// Guarded phrases (requiring word-boundary / optional case-sensitivity)
    guarded_patterns: Vec<(GuardedAlias, usize, &'static str)>,
    /// (corpus_act_id, section_number_lower) -> entry indices
    by_act_section: HashMap<(String, String), Vec<usize>>,
    /// (legacy_act_id, legacy_section_lower) -> legacy special status index
    legacy_special_by_key: HashMap<(String, String), usize>,
    /// Multi-target old_law index: "old_act_lower::section_lower" -> entry indices
    pub old_law_map: HashMap<String, Vec<usize>>,
}

impl Default for GlossaryStore {
    fn default() -> Self {
        Self::load_default()
    }
}

impl GlossaryStore {
    pub fn empty() -> Self {
        Self {
            entries: Vec::new(),
            act_canonical_map: HashMap::new(),
            legacy_special_statuses: Vec::new(),
            alias_index: HashMap::new(),
            typo_index: HashMap::new(),
            guarded_patterns: Vec::new(),
            by_act_section: HashMap::new(),
            legacy_special_by_key: HashMap::new(),
            old_law_map: HashMap::new(),
        }
    }

    pub fn load_default() -> Self {
        let candidates = [
            Path::new("data/ile_legal_glossary_normalized.json"),
            Path::new("../data/ile_legal_glossary_normalized.json"),
        ];
        for p in &candidates {
            if p.exists() {
                if let Ok(store) = Self::from_file(p) {
                    return store;
                }
            }
        }
        Self::empty()
    }

    pub fn from_file(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let raw = std::fs::read_to_string(path)?;
        let parsed: NormalizedGlossaryFile = serde_json::from_str(&raw)?;
        Ok(Self::from_parsed(parsed))
    }

    fn from_parsed(parsed: NormalizedGlossaryFile) -> Self {
        let mut store = Self {
            entries: parsed.entries,
            act_canonical_map: parsed.act_canonical_map,
            legacy_special_statuses: parsed.legacy_special_statuses,
            alias_index: HashMap::new(),
            typo_index: HashMap::new(),
            guarded_patterns: Vec::new(),
            by_act_section: HashMap::new(),
            legacy_special_by_key: HashMap::new(),
            old_law_map: HashMap::new(),
        };

        for (idx, entry) in store.entries.iter().enumerate() {
            let term_norm = normalize_phrase(&entry.term);
            if !term_norm.is_empty() {
                push_unique(&mut store.alias_index, term_norm.clone(), idx);
                store.guarded_patterns.push((
                    GuardedAlias {
                        text: entry.term.clone(),
                        require_word_boundary: true,
                        case_sensitive: false,
                        context_required: Vec::new(),
                    },
                    idx,
                    "term",
                ));
            }

            for ga in &entry.guarded_aliases {
                let anorm = normalize_phrase(&ga.text);
                if !anorm.is_empty() {
                    push_unique(&mut store.alias_index, anorm, idx);
                    store.guarded_patterns.push((
                        GuardedAlias {
                            text: ga.text.clone(),
                            require_word_boundary: true,
                            case_sensitive: ga.case_sensitive,
                            context_required: ga.context_required.clone(),
                        },
                        idx,
                        "alias",
                    ));
                }
            }

            for typo in &entry.typos {
                let tnorm = normalize_phrase(typo);
                if !tnorm.is_empty() {
                    push_unique(&mut store.typo_index, tnorm, idx);
                    store.guarded_patterns.push((
                        GuardedAlias {
                            text: typo.clone(),
                            require_word_boundary: true,
                            case_sensitive: false,
                            context_required: Vec::new(),
                        },
                        idx,
                        "typo",
                    ));
                }
            }

            if let Some(ref aid) = entry.corpus_act_id {
                let raw_sec = entry.section.trim().to_ascii_lowercase();
                if !raw_sec.is_empty() && raw_sec != "none" {
                    push_unique(&mut store.by_act_section, (aid.clone(), raw_sec), idx);
                }
                let base_sec = entry.parsed_section.base_section.trim().to_ascii_lowercase();
                if !base_sec.is_empty() {
                    push_unique(&mut store.by_act_section, (aid.clone(), base_sec), idx);
                }
            }

            for old_ref in &entry.parsed_old_law.entries {
                let key = format!(
                    "{}::{}",
                    old_ref.act.trim().to_ascii_lowercase(),
                    old_ref.section.trim().to_ascii_lowercase()
                );
                push_unique(&mut store.old_law_map, key, idx);
            }
        }

        for (lidx, leg) in store.legacy_special_statuses.iter().enumerate() {
            if let Some(ref aid) = leg.corpus_act_id {
                store
                    .legacy_special_by_key
                    .insert((aid.clone(), leg.section.trim().to_ascii_lowercase()), lidx);
            }
        }

        store
    }

    pub fn lookup_by_act_section(&self, act_id: &str, section_number: &str) -> Vec<&GlossaryEntry> {
        let sec_lower = section_number.trim().to_ascii_lowercase();
        let mut indices: Vec<usize> = self
            .by_act_section
            .get(&(act_id.to_string(), sec_lower.clone()))
            .cloned()
            .unwrap_or_default();

        // Also check base section if section_number has subsection like 103(1)
        if let Some(base) = sec_lower.split('(').next() {
            if base != sec_lower {
                if let Some(more) = self.by_act_section.get(&(act_id.to_string(), base.to_string())) {
                    for i in more {
                        if !indices.contains(i) {
                            indices.push(*i);
                        }
                    }
                }
            }
        }

        indices.into_iter().filter_map(|i| self.entries.get(i)).collect()
    }

    pub fn lookup_legacy_special(&self, act_id: &str, section_number: &str) -> Option<&LegacySpecialStatus> {
        let key = (act_id.to_string(), section_number.trim().to_ascii_lowercase());
        self.legacy_special_by_key
            .get(&key)
            .and_then(|&i| self.legacy_special_statuses.get(i))
    }

    pub fn lookup_by_old_law(&self, old_act: &str, old_section: &str) -> Vec<&GlossaryEntry> {
        let key = format!(
            "{}::{}",
            old_act.trim().to_ascii_lowercase(),
            old_section.trim().to_ascii_lowercase()
        );
        self.old_law_map
            .get(&key)
            .into_iter()
            .flatten()
            .filter_map(|&i| self.entries.get(i))
            .collect()
    }

    /// Match a user query against glossary terms, guarded aliases, and typos.
    /// Enforces word-boundary matching and case-sensitivity on short acronyms.
    pub fn match_query(&self, query: &str) -> Vec<GlossaryQueryHit> {
        let q_trim = query.trim();
        if q_trim.is_empty() {
            return Vec::new();
        }
        let q_norm = normalize_phrase(q_trim);
        let q_tokens: HashSet<String> = q_norm.split_whitespace().map(|s| s.to_string()).collect();

        let mut best_by_entry: HashMap<usize, GlossaryQueryHit> = HashMap::new();

        for (ga, entry_idx, source) in &self.guarded_patterns {
            let pat = ga.text.trim();
            if pat.is_empty() {
                continue;
            }
            let matched = if ga.case_sensitive {
                contains_word_boundary(q_trim, pat, true)
            } else {
                let p_norm = normalize_phrase(pat);
                !p_norm.is_empty() && contains_word_boundary(&q_norm, &p_norm, false)
            };

            if matched && !ga.context_required.is_empty() {
                let has_ctx = ga.context_required.iter().any(|ctx| {
                    let c_norm = normalize_phrase(ctx);
                    !c_norm.is_empty() && contains_word_boundary(&q_norm, &c_norm, false)
                });
                if !has_ctx {
                    continue;
                }
            }

            if matched {
                let p_norm = normalize_phrase(pat);
                let exact_full = q_norm == p_norm;
                let pat_words = p_norm.split_whitespace().count();
                let mut strength = match *source {
                    "term" => 1.0,
                    "alias" => 0.90,
                    "typo" => 0.85,
                    _ => 0.80,
                };
                if exact_full {
                    strength += 0.35;
                } else if pat_words >= 2 {
                    strength += 0.15;
                } else if q_tokens.len() == 1 && pat_words == 1 {
                    strength += 0.25;
                }
                // Downweight bare single-word broad terms (like "fraud") when query has extra context
                if p_norm == "fraud" && q_tokens.len() > 1 {
                    strength *= 0.65;
                }

                let replace = match best_by_entry.get(entry_idx) {
                    Some(prev) => strength > prev.match_strength,
                    None => true,
                };
                if replace {
                    best_by_entry.insert(
                        *entry_idx,
                        GlossaryQueryHit {
                            entry_idx: *entry_idx,
                            matched_phrase: pat.to_string(),
                            match_source: source,
                            match_strength: strength,
                        },
                    );
                }
            }
        }

        let mut hits: Vec<GlossaryQueryHit> = best_by_entry.into_values().collect();
        hits.sort_by(|a, b| {
            b.match_strength
                .partial_cmp(&a.match_strength)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        hits
    }
}

fn push_unique<K: Eq + std::hash::Hash>(map: &mut HashMap<K, Vec<usize>>, key: K, val: usize) {
    let vec = map.entry(key).or_default();
    if !vec.contains(&val) {
        vec.push(val);
    }
}

pub fn normalize_phrase(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Checks whether `needle` appears in `haystack` at strict alphanumeric word boundaries.
pub fn contains_word_boundary(haystack: &str, needle: &str, case_sensitive: bool) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let h_cmp;
    let n_cmp;
    let (h, n) = if case_sensitive {
        (haystack, needle)
    } else {
        h_cmp = haystack.to_ascii_lowercase();
        n_cmp = needle.to_ascii_lowercase();
        (h_cmp.as_str(), n_cmp.as_str())
    };

    let h_bytes = h.as_bytes();
    let mut start = 0;
    while let Some(pos) = h[start..].find(n) {
        let abs_start = start + pos;
        let abs_end = abs_start + n.len();
        let left_ok = abs_start == 0
            || !h[..abs_start]
                .chars()
                .next_back()
                .map_or(false, |c| c.is_alphanumeric());
        let right_ok = abs_end == h_bytes.len()
            || !h[abs_end..]
                .chars()
                .next()
                .map_or(false, |c| c.is_alphanumeric());
        if left_ok && right_ok {
            return true;
        }
        start = abs_start + 1;
        while start < h.len() && !h.is_char_boundary(start) {
            start += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalized_glossary_loads_and_preserves_collisions() {
        let store = GlossaryStore::load_default();
        if store.entries.is_empty() {
            return;
        }
        assert!(
            store.entries.len() >= 633,
            "Expected at least 633 glossary entries, got {}",
            store.entries.len()
        );

        // Multi-target alias collisions preserved
        let duress = store.alias_index.get("duress").expect("duress in alias_index");
        assert!(duress.len() >= 2, "duress should map to both Contract Act 15 and BNS 32");

        let sec9 = store
            .alias_index
            .get("section 9 petition")
            .expect("section 9 petition in alias_index");
        assert!(sec9.len() >= 2, "section 9 petition should map to Arbitration 9 and IBC 9");

        // Typos separated from clean aliases
        assert!(store.typo_index.contains_key("chiting"));
        assert!(store.typo_index.contains_key("anticipatry bail"));
        for e in &store.entries {
            assert!(!e.aliases.iter().any(|a| a.eq_ignore_ascii_case("chiting")));
        }

        // Short acronym guard: "IC" must NOT match "public" or "traffic"
        let neg_hits = store.match_query("public traffic signal");
        assert!(
            !neg_hits.iter().any(|h| store.entries[h.entry_idx].id == "G279"),
            "IC must not false-fire on public/traffic"
        );
        let pos_hits = store.match_query("complaint to IC under POSH");
        assert!(
            pos_hits.iter().any(|h| store.entries[h.entry_idx].id == "G279"),
            "IC should match when standalone uppercase acronym"
        );

        // Multi-target old_law map: CrPC 436A -> G086 (BNSS 479) and G632 (BNSS 479(1))
        let crpc_436a = store.lookup_by_old_law("Code of Criminal Procedure, 1973", "436A");
        assert!(
            crpc_436a.iter().any(|e| e.id == "G086") && crpc_436a.iter().any(|e| e.id == "G632"),
            "CrPC 436A should map to both G086 and G632"
        );

        // 18A context guard: bare "section 18A" must not fire SC/ST 18A (G536)
        let bare_18a = store.match_query("section 18A notice");
        assert!(
            !bare_18a.iter().any(|h| store.entries[h.entry_idx].id == "G536"),
            "bare 18A without SC/ST/atrocity/FIR context must not match G536"
        );
        let ctx_18a = store.match_query("18A SC/ST atrocities FIR");
        assert!(
            ctx_18a.iter().any(|h| store.entries[h.entry_idx].id == "G536"),
            "18A with SC/ST context should match G536"
        );

        // Word boundary guard on "riot" (must not match "patriot")
        let riot_neg = store.match_query("patriot act");
        assert!(
            !riot_neg.iter().any(|h| store.entries[h.entry_idx].id == "G625"),
            "riot must not match inside patriot"
        );

        // Special-law override metadata populated on NDPS 37, SC/ST 18, UAPA 43D(5), PMLA 45
        for gid in ["G518", "G535", "G543", "G358"] {
            let e = store.entries.iter().find(|e| e.id == gid).expect(gid);
            assert!(e.overrides_general_law, "{} should set overrides_general_law", gid);
            assert!(!e.superseded_general_provisions.is_empty(), "{} should list superseded provisions", gid);
        }
    }
}
