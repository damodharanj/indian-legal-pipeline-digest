use crate::compiler::parser::StatuteParser;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditIssue {
    pub act_id: String,
    pub section_number: String,
    pub issue_kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CorpusAuditReport {
    pub total_acts: usize,
    pub total_sections: usize,
    pub bad_titles: Vec<AuditIssue>,
    pub corrupted_bodies: Vec<AuditIssue>,
    pub truncated_acts: Vec<AuditIssue>,
}

impl CorpusAuditReport {
    pub fn total_issues(&self) -> usize {
        self.bad_titles.len() + self.corrupted_bodies.len() + self.truncated_acts.len()
    }
}

/// Audits the SQLite statute index for structural defects:
/// 1. Invalid/garbage section titles (e.g. "(1)", "Subs", punctuation-only).
/// 2. Corrupted or non-English bodies (low ASCII alphabetic ratio).
/// 3. Truncated/gapped acts (e.g. an act reaching section N but missing >30% of 1..=N).
pub fn audit_database(db_path: &Path) -> rusqlite::Result<CorpusAuditReport> {
    let conn = Connection::open(db_path)?;
    let mut report = CorpusAuditReport::default();

    let mut act_numeric_secs: HashMap<String, HashSet<u32>> = HashMap::new();
    let mut act_total_secs: HashMap<String, usize> = HashMap::new();

    let mut stmt = conn.prepare(
        "SELECT s.act_id, s.section_number, s.title, f.body \
         FROM statutes s JOIN statutes_fts f ON s.id = f.id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let act_id: String = row.get(0)?;
        let sec_num: String = row.get(1)?;
        let title: String = row.get(2)?;
        let body: String = row.get(3)?;

        report.total_sections += 1;
        *act_total_secs.entry(act_id.clone()).or_insert(0) += 1;

        if let Some(n) = parse_leading_section_number(&sec_num) {
            act_numeric_secs.entry(act_id.clone()).or_default().insert(n);
        }

        if !StatuteParser::is_valid_section_title(&title) {
            report.bad_titles.push(AuditIssue {
                act_id: act_id.clone(),
                section_number: sec_num.clone(),
                issue_kind: "bad_title".to_string(),
                detail: format!("Invalid section title: {:?}", title),
            });
        }

        let trimmed_body = body.trim();
        if trimmed_body.len() > 20 {
            let alpha = trimmed_body.chars().filter(|c| c.is_ascii_alphabetic()).count();
            let ratio = alpha as f64 / trimmed_body.len() as f64;
            if ratio < 0.30 {
                report.corrupted_bodies.push(AuditIssue {
                    act_id,
                    section_number: sec_num,
                    issue_kind: "corrupted_body".to_string(),
                    detail: format!("Low alphabetic ratio ({:.2}) in body", ratio),
                });
            }
        }
    }

    report.total_acts = act_total_secs.len();

    // Generic sequence-continuity check across all multi-section acts:
    // If an act has sections up to max_n (>= 15) but fewer than 70% of 1..=max_n are present,
    // it likely suffered a parser truncation or dropped wrapped headings.
    for (act_id, nums) in &act_numeric_secs {
        let max_n = nums.iter().copied().max().unwrap_or(0);
        if max_n >= 15 {
            let coverage = nums.len() as f64 / max_n as f64;
            if coverage < 0.70 {
                report.truncated_acts.push(AuditIssue {
                    act_id: act_id.clone(),
                    section_number: "*".to_string(),
                    issue_kind: "truncated_or_gapped_act".to_string(),
                    detail: format!(
                        "Found {}/{} base section numbers ({:.0}% coverage up to s.{})",
                        nums.len(),
                        max_n,
                        coverage * 100.0,
                        max_n
                    ),
                });
            }
        }
    }
    report.truncated_acts.sort_by(|a, b| a.act_id.cmp(&b.act_id));

    Ok(report)
}

fn parse_leading_section_number(sec: &str) -> Option<u32> {
    let digits: String = sec.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u32>().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{NormativeType, OKFSectionDocument, OKFSectionMetadata, TemporalValidity};
    use crate::search::indexer::LegalSearchEngine;

    fn make_test_doc(act_id: &str, sec_num: &str, title: &str, body: &str) -> OKFSectionDocument {
        OKFSectionDocument {
            metadata: OKFSectionMetadata {
                r#type: "section".to_string(),
                id: format!("{}-sec-{}", act_id.to_lowercase(), sec_num.to_lowercase()),
                act_id: act_id.to_string(),
                act_title: "Synthetic Test Act".to_string(),
                chapter: "Chapter I".to_string(),
                section_number: sec_num.to_string(),
                title: title.to_string(),
                temporal: TemporalValidity {
                    status: "in_force".to_string(),
                    ..Default::default()
                },
                jurisdiction: "IN".to_string(),
                normative_type: NormativeType::Procedural,
                classification: None,
                cross_references: vec![],
                formal_specs: HashMap::new(),
                tags: vec![],
                doctrinal_names: vec![],
                colloquial_queries: vec![],
                subsection_doctrines: std::collections::HashMap::new(),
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
    fn test_audit_detects_bad_titles_corrupted_bodies_and_gapped_acts() {
        let dir = std::env::temp_dir().join(format!("audit_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.db");

        let engine = LegalSearchEngine::new(&db_path).unwrap();
        // 1. Bad title + corrupted body
        engine
            .index_section(
                &make_test_doc("IN-ACT-TEST-1", "1", "(1)", ", , , ; (i) , , , ; (ii) , , , ; (iii) , , ,"),
                "test/sec-1.md",
            )
            .unwrap();
        // 2. Gapped act (reaches s.50 with only 2 sections)
        engine
            .index_section(
                &make_test_doc("IN-ACT-TEST-1", "50", "Valid section heading", "This is valid English statutory prose."),
                "test/sec-50.md",
            )
            .unwrap();

        let report = audit_database(&db_path).unwrap();
        assert_eq!(report.bad_titles.len(), 1);
        assert_eq!(report.corrupted_bodies.len(), 1);
        assert_eq!(report.truncated_acts.len(), 1);
        assert_eq!(report.total_issues(), 3);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
