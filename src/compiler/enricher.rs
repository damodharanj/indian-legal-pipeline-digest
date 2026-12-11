use crate::compiler::parser::StatuteParser;
use crate::schema::OKFSectionMetadata;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Default, Clone)]
pub struct EnrichReport {
    pub files_scanned: usize,
    pub files_updated: usize,
    pub tags_added: usize,
    pub summaries_added: usize,
}

#[derive(Debug, Deserialize)]
pub struct EnrichmentRecord {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub act_id: Option<String>,
    #[serde(default)]
    pub section_number: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub doctrinal_names: Vec<String>,
    #[serde(default)]
    pub colloquial_queries: Vec<String>,
    #[serde(default)]
    pub subsection_doctrines: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub summary: Option<String>,
}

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

/// Enriches OKF Markdown files in `kb_dir` with deterministic structural tags,
/// section-scoped synonym cluster tags, plain-English summaries, and optional
/// offline JSONL manifest entries. Idempotent across repeated runs.
pub fn enrich_knowledge_base(
    kb_dir: &Path,
    manifest_path: Option<&Path>,
    act_filter: Option<&str>,
) -> Result<EnrichReport, Box<dyn std::error::Error>> {
    let clusters = load_synonym_clusters(&kb_dir.join("synonyms"));
    let manifest = if let Some(p) = manifest_path {
        load_manifest(p)?
    } else {
        HashMap::new()
    };

    let mut report = EnrichReport::default();
    let filter_lower = act_filter.map(|s| s.to_lowercase());

    for entry in WalkDir::new(kb_dir.join("central-acts"))
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map_or(false, |ext| ext == "md"))
    {
        let path = entry.path();
        if path.file_name().map_or(false, |n| n == "index.md" || n == "log.md") {
            continue;
        }
        if let Some(ref flt) = filter_lower {
            if !path.to_string_lossy().to_lowercase().contains(flt) {
                continue;
            }
        }

        report.files_scanned += 1;
        let content = match fs::read_to_string(path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let Some((mut meta, rest)) = split_frontmatter(&content) else {
            continue;
        };

        // Skip sections with corrupted/invalid titles
        if !StatuteParser::is_valid_section_title(&meta.title) {
            continue;
        }

        let before_tags = meta.tags.len();
        let before_doctrines = meta.doctrinal_names.len();
        let before_queries = meta.colloquial_queries.len();
        let before_sub_doctrines = meta.subsection_doctrines.len();
        let had_summary = meta.summary.is_some();

        // 1. Apply manifest entry if present (by id or act_id:section_number)
        let composite_key = format!("{}:{}", meta.act_id.to_lowercase(), meta.section_number.to_lowercase());
        if let Some(rec) = manifest.get(&meta.id.to_lowercase()).or_else(|| manifest.get(&composite_key)) {
            for t in &rec.tags {
                push_unique_tag(&mut meta.tags, t);
            }
            for d in &rec.doctrinal_names {
                push_unique_tag(&mut meta.doctrinal_names, d);
            }
            for q in &rec.colloquial_queries {
                push_unique_tag(&mut meta.colloquial_queries, q);
            }
            for (sub, docs) in &rec.subsection_doctrines {
                let entry = meta.subsection_doctrines.entry(sub.clone()).or_default();
                for d in docs {
                    push_unique_tag(entry, d);
                }
            }
            if let Some(ref s) = rec.summary {
                if !s.trim().is_empty() {
                    meta.summary = Some(s.trim().to_string());
                }
            }
        }

        // 2. Deterministic enrichment from metadata + body + synonym clusters
        enrich_metadata_deterministically(&mut meta, rest, &clusters);

        let tags_delta = meta.tags.len().saturating_sub(before_tags);
        let docs_delta = meta.doctrinal_names.len().saturating_sub(before_doctrines)
            + meta.colloquial_queries.len().saturating_sub(before_queries)
            + meta.subsection_doctrines.len().saturating_sub(before_sub_doctrines);
        let summary_added = !had_summary && meta.summary.is_some();

        if tags_delta > 0 || docs_delta > 0 || summary_added || (meta.summary.is_some() && !had_summary) {
            let yaml = serde_yaml::to_string(&meta)?;
            let updated = format!("---\n{}---\n{}", yaml, rest);
            if updated != content {
                fs::write(path, updated)?;
                report.files_updated += 1;
                report.tags_added += tags_delta;
                if summary_added {
                    report.summaries_added += 1;
                }
            }
        }
    }

    Ok(report)
}

pub fn enrich_metadata_deterministically(
    meta: &mut OKFSectionMetadata,
    markdown_body: &str,
    clusters: &[Vec<String>],
) {
    // a. Classification tags (cognizable / bailable)
    if let Some(ref cls) = meta.classification {
        match cls.cognizable {
            Some(true) => push_unique_tag(&mut meta.tags, "cognizable offence"),
            Some(false) => push_unique_tag(&mut meta.tags, "non-cognizable offence"),
            None => {}
        }
        match cls.bailable {
            Some(true) => push_unique_tag(&mut meta.tags, "bailable offence"),
            Some(false) => push_unique_tag(&mut meta.tags, "non-bailable offence"),
            None => {}
        }
    }

    // b. Act short-alias + section tag (e.g. "bns 103", "ica 56")
    if let Some(short) = short_act_alias(&meta.act_id) {
        push_unique_tag(&mut meta.tags, &format!("{} {}", short, meta.section_number));
    }

    // c. Section-scoped concept-cluster matching against title + body
    let title_lower = meta.title.to_lowercase();
    let body_lower = markdown_body.to_lowercase();
    for cluster in clusters {
        // Match if any multi-word cluster term (len >= 6) appears in the section title or body
        let matched = cluster.iter().any(|term| {
            let t = term.trim().to_lowercase();
            t.len() >= 6 && t.contains(' ') && (title_lower.contains(&t) || body_lower.contains(&t))
        });
        if matched {
            for term in cluster {
                if term.is_ascii() && term.trim().len() >= 3 {
                    push_unique_tag(&mut meta.tags, term);
                }
            }
        }
    }

    // d. Plain-English summary if missing
    if meta.summary.as_ref().map_or(true, |s| s.trim().is_empty()) {
        if let Some(summary) = build_summary(meta, markdown_body) {
            meta.summary = Some(summary);
        }
    }
}

fn build_summary(meta: &OKFSectionMetadata, markdown_body: &str) -> Option<String> {
    let first_prose = markdown_body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('>'))
        .collect::<Vec<_>>()
        .join(" ");

    let clean_prose: String = first_prose.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean_prose.is_empty() {
        return Some(format!(
            "Section {} of {}: {}.",
            meta.section_number, meta.act_title, meta.title
        ));
    }

    let snippet = clean_prose
        .split('.')
        .next()
        .unwrap_or(&clean_prose)
        .trim();
    let truncated: String = snippet.chars().take(180).collect();
    Some(format!(
        "Section {} ({}): {} — {}.",
        meta.section_number,
        meta.act_title,
        meta.title,
        truncated.trim_end_matches('.')
    ))
}

fn short_act_alias(act_id: &str) -> Option<&'static str> {
    let lower = act_id.to_lowercase();
    if lower.contains("bharatiya-nyaya-sanhita") {
        Some("bns")
    } else if lower.contains("bharatiya-nagarik-suraksha-sanhita") {
        Some("bnss")
    } else if lower.contains("bharatiya-sakshya-adhiniyam") {
        Some("bsa")
    } else if lower.contains("indian-penal-code") {
        Some("ipc")
    } else if lower.contains("code-of-criminal-procedure") {
        Some("crpc")
    } else if lower.contains("indian-evidence-act") {
        Some("iea")
    } else if lower.contains("indian-contract-act") {
        Some("ica")
    } else if lower.contains("information-technology-act") {
        Some("it act")
    } else if lower.contains("negotiable-instruments-act") {
        Some("ni act")
    } else if lower.contains("code-of-civil-procedure") {
        Some("cpc")
    } else if lower.contains("constitution-of-india") {
        Some("constitution")
    } else {
        None
    }
}

fn push_unique_tag(tags: &mut Vec<String>, candidate: &str) {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return;
    }
    let lower = trimmed.to_lowercase();
    if !tags.iter().any(|t| t.to_lowercase() == lower) {
        tags.push(trimmed.to_string());
    }
}

fn split_frontmatter(content: &str) -> Option<(OKFSectionMetadata, &str)> {
    let after_open = content.strip_prefix("---\n")?;
    let end_idx = after_open.find("\n---\n")?;
    let yaml_str = &after_open[..end_idx];
    let rest = &after_open[end_idx + "\n---\n".len()..];
    let meta = serde_yaml::from_str::<OKFSectionMetadata>(yaml_str).ok()?;
    Some((meta, rest))
}

fn load_synonym_clusters(dir: &Path) -> Vec<Vec<String>> {
    let mut clusters = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()).map_or(false, |ext| ext == "yaml" || ext == "yml") {
                if let Ok(raw) = fs::read_to_string(&p) {
                    if let Ok(pack) = serde_yaml::from_str::<SynonymPack>(&raw) {
                        for c in pack.clusters {
                            clusters.push(c.terms);
                        }
                    }
                }
            }
        }
    }
    clusters
}

fn load_manifest(path: &Path) -> Result<HashMap<String, EnrichmentRecord>, Box<dyn std::error::Error>> {
    let mut map = HashMap::new();
    let raw = fs::read_to_string(path)?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let rec: EnrichmentRecord = serde_json::from_str(trimmed)?;
        if let Some(ref id) = rec.id {
            map.insert(id.to_lowercase(), rec);
        } else if let (Some(ref act), Some(ref sec)) = (&rec.act_id, &rec.section_number) {
            let key = format!("{}:{}", act.to_lowercase(), sec.to_lowercase());
            map.insert(key, rec);
        }
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{NormativeType, SectionClassification, TemporalValidity};

    #[test]
    fn test_deterministic_and_manifest_enrichment_idempotent() {
        let dir = std::env::temp_dir().join(format!("enrich_test_{}", uuid::Uuid::new_v4()));
        let sec_dir = dir.join("central-acts/test-act/sections");
        fs::create_dir_all(&sec_dir).unwrap();

        let meta = OKFSectionMetadata {
            r#type: "section".to_string(),
            id: "test-act-sec-10".to_string(),
            act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023".to_string(),
            act_title: "The Bharatiya Nyaya Sanhita, 2023".to_string(),
            chapter: "Chapter I".to_string(),
            section_number: "10".to_string(),
            title: "Synthetic offence".to_string(),
            temporal: TemporalValidity {
                status: "in_force".to_string(),
                ..Default::default()
            },
            jurisdiction: "IN".to_string(),
            normative_type: NormativeType::Prohibition,
            classification: Some(SectionClassification {
                cognizable: Some(true),
                bailable: Some(false),
                ..Default::default()
            }),
            cross_references: vec![],
            formal_specs: HashMap::new(),
            tags: vec![],
            doctrinal_names: vec![],
            colloquial_queries: vec![],
            subsection_doctrines: HashMap::new(),
            summary: None,
            last_verified: "2026-12-08".to_string(),
        };

        let yaml = serde_yaml::to_string(&meta).unwrap();
        let md_path = sec_dir.join("sec-10.md");
        fs::write(
            &md_path,
            format!("---\n{}---\n\n# Section 10: Synthetic offence\n\nWhoever commits this act shall be punished.\n", yaml),
        )
        .unwrap();

        let manifest_path = dir.join("manifest.jsonl");
        fs::write(
            &manifest_path,
            "{\"id\":\"test-act-sec-10\",\"tags\":[\"doctrinal alias\"]}\n",
        )
        .unwrap();

        let r1 = enrich_knowledge_base(&dir, Some(&manifest_path), None).unwrap();
        assert_eq!(r1.files_scanned, 1);
        assert_eq!(r1.files_updated, 1);
        assert_eq!(r1.summaries_added, 1);

        // Second run must be completely idempotent
        let r2 = enrich_knowledge_base(&dir, Some(&manifest_path), None).unwrap();
        assert_eq!(r2.files_updated, 0);

        let updated_content = fs::read_to_string(&md_path).unwrap();
        let (parsed_meta, _) = split_frontmatter(&updated_content).unwrap();
        assert!(parsed_meta.tags.contains(&"doctrinal alias".to_string()));
        assert!(parsed_meta.tags.contains(&"cognizable offence".to_string()));
        assert!(parsed_meta.tags.contains(&"bns 10".to_string()));
        assert!(parsed_meta.summary.is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}
