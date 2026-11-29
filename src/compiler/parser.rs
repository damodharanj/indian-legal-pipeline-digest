use crate::schema::{NormativeType, TemporalValidity, SectionClassification, OKFSectionDocument, OKFSectionMetadata};
use regex::Regex;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct ParsedSection {
    pub section_number: String,
    pub title: String,
    pub chapter: String,
    pub body_text: String,
    pub provisos: Vec<String>,
    pub explanations: Vec<String>,
    pub illustrations: Vec<String>,
    pub normative_type: NormativeType,
    pub cross_references: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ParsedAct {
    pub title: String,
    pub act_id: String,
    pub enacted_year: u32,
    pub preamble: String,
    pub sections: Vec<ParsedSection>,
}

pub struct StatuteParser;

impl StatuteParser {
    pub fn parse(act_title: &str, act_year: Option<i32>, raw_text: &str) -> ParsedAct {
        let normalized = raw_text.replace("\r\n", "\n");
        let year = act_year.unwrap_or(2024) as u32;
        let act_slug = Self::slugify(act_title);
        let act_id = format!("IN-ACT-{}-{}", year, act_slug);

        // Find substantive law start
        let (preamble, substantive_text) = Self::split_preamble_and_substance(&normalized);

        // Extract sections
        let sections = Self::extract_sections(act_title, &substantive_text);

        ParsedAct {
            title: act_title.to_string(),
            act_id,
            enacted_year: year,
            preamble,
            sections,
        }
    }

    /// Splits text into (preamble/intro, substantive_body)
    fn split_preamble_and_substance(text: &str) -> (String, String) {
        // Look for canonical Indian enacting formula:
        // "BE it enacted by Parliament ... as follows:—"
        // or "It is hereby enacted as follows:—"
        let re_enacted = Regex::new(r"(?i)\bas\s+follows[:\s]*[—\-–\n]").unwrap();
        if let Some(mat) = re_enacted.find(text) {
            let (pre, sub) = text.split_at(mat.end());
            return (pre.trim().to_string(), sub.trim().to_string());
        }

        // Fallback: look for the substantive Section 1
        // Usually, Section 1 appears once in the Table of Contents, and then later in the body.
        let re_sec1 = Regex::new(r"(?m)^\s*1\.\s+Short\s+title[^\n]*[—\-–]").unwrap();
        let matches: Vec<_> = re_sec1.find_iter(text).collect();
        if matches.len() >= 2 {
            // Second occurrence is substantive Section 1
            let start = matches.last().unwrap().start();
            let (pre, sub) = text.split_at(start);
            return (pre.trim().to_string(), sub.trim().to_string());
        } else if let Some(m) = matches.first() {
            let (pre, sub) = text.split_at(m.start());
            return (pre.trim().to_string(), sub.trim().to_string());
        }

        (String::new(), text.to_string())
    }

    /// Extracts chapters and sections from substantive statutory text
    fn extract_sections(act_title: &str, text: &str) -> Vec<ParsedSection> {
        let re_sec_header = Regex::new(
            r"(?m)^\s*(\d+[A-Z]?)\.\s+([A-Z][^—\-–\n]+?)(?:[—\-–]+|\.)(?:\s*)(.*)$"
        ).unwrap();
        let re_chapter = Regex::new(r"(?im)^\s*(CHAPTER\s+[IVXLCDM\d]+[^\n]*)").unwrap();

        let mut sections = Vec::new();
        let lines: Vec<&str> = text.lines().collect();
        let mut current_chapter = "General Provisions".to_string();

        let mut current_sec_num: Option<String> = None;
        let mut current_sec_title: Option<String> = None;
        let mut current_body_lines: Vec<String> = Vec::new();

        for line in lines {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            // Check for chapter header
            if let Some(caps) = re_chapter.captures(trimmed) {
                if let Some(ch) = caps.get(1) {
                    current_chapter = ch.as_str().trim().to_string();
                }
                continue;
            }

            // Check if this line starts a new section
            if let Some(caps) = re_sec_header.captures(trimmed) {
                // If we already had a section in progress, finalize it
                if let (Some(num), Some(title)) = (current_sec_num.take(), current_sec_title.take()) {
                    let sec = Self::build_section(
                        num,
                        title,
                        &current_chapter,
                        &current_body_lines.join("\n"),
                        act_title,
                    );
                    sections.push(sec);
                    current_body_lines.clear();
                }

                current_sec_num = Some(caps.get(1).unwrap().as_str().trim().to_string());
                current_sec_title = Some(caps.get(2).unwrap().as_str().trim().to_string());
                let remaining = caps.get(3).map(|m| m.as_str().trim()).unwrap_or("");
                if !remaining.is_empty() {
                    current_body_lines.push(remaining.to_string());
                }
            } else if current_sec_num.is_some() {
                // Ignore standalone footnote markers or page header noise
                if !Self::is_noise_line(trimmed) {
                    current_body_lines.push(trimmed.to_string());
                }
            }
        }

        // Finalize last section
        if let (Some(num), Some(title)) = (current_sec_num, current_sec_title) {
            let sec = Self::build_section(
                num,
                title,
                &current_chapter,
                &current_body_lines.join("\n"),
                act_title,
            );
            sections.push(sec);
        }

        // Fallback: If strict regex found 0 sections (e.g. rare non-standard header),
        // try relaxed matching on "Section N" or "N."
        if sections.is_empty() {
            sections = Self::extract_sections_relaxed(act_title, text);
        }

        sections
    }

    /// Relaxed section extraction fallback
    fn extract_sections_relaxed(act_title: &str, text: &str) -> Vec<ParsedSection> {
        let re_relaxed = Regex::new(r"(?m)^\s*(?:Section\s+)?(\d+[A-Z]?)\.\s+([^\n]+)").unwrap();
        let mut sections = Vec::new();
        let mut current_sec_num = None;
        let mut current_sec_title = None;
        let mut body_lines = Vec::new();

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            if let Some(caps) = re_relaxed.captures(trimmed) {
                if let (Some(num), Some(title)) = (current_sec_num.take(), current_sec_title.take()) {
                    sections.push(Self::build_section(num, title, "General Provisions", &body_lines.join("\n"), act_title));
                    body_lines.clear();
                }
                current_sec_num = Some(caps.get(1).unwrap().as_str().to_string());
                current_sec_title = Some(caps.get(2).unwrap().as_str().to_string());
            } else if current_sec_num.is_some() {
                body_lines.push(trimmed.to_string());
            }
        }

        if let (Some(num), Some(title)) = (current_sec_num, current_sec_title) {
            sections.push(Self::build_section(num, title, "General Provisions", &body_lines.join("\n"), act_title));
        }

        sections
    }

    fn is_noise_line(line: &str) -> bool {
        // e.g. standalone numbers "12", "India Code", "[As on..."
        if line.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
        if line.starts_with("---") || line.starts_with("===") {
            return true;
        }
        false
    }

    fn build_section(
        sec_num: String,
        sec_title: String,
        chapter: &str,
        body: &str,
        _act_title: &str,
    ) -> ParsedSection {
        let (provisos, explanations, illustrations, clean_body) = Self::extract_clauses(body);
        let normative_type = Self::infer_normative_type(&sec_title, body);
        let cross_references = Self::extract_cross_references(body);

        ParsedSection {
            section_number: sec_num,
            title: sec_title,
            chapter: chapter.to_string(),
            body_text: clean_body,
            provisos,
            explanations,
            illustrations,
            normative_type,
            cross_references,
        }
    }

    fn extract_clauses(text: &str) -> (Vec<String>, Vec<String>, Vec<String>, String) {
        let mut provisos = Vec::new();
        let mut explanations = Vec::new();
        let mut illustrations = Vec::new();
        let mut clean_body_lines = Vec::new();

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("Provided that") || trimmed.starts_with("Provided further that") {
                provisos.push(trimmed.to_string());
            } else if trimmed.starts_with("Explanation") {
                explanations.push(trimmed.to_string());
            } else if trimmed.starts_with("Illustration") || trimmed.starts_with("(a) A ") {
                illustrations.push(trimmed.to_string());
            } else {
                clean_body_lines.push(line);
            }
        }

        (provisos, explanations, illustrations, clean_body_lines.join("\n"))
    }

    fn infer_normative_type(title: &str, text: &str) -> NormativeType {
        let t_lower = title.to_lowercase();
        let b_lower = text.to_lowercase();

        if t_lower.contains("definition") || t_lower.contains("interpretation") || t_lower.starts_with("definitions") {
            NormativeType::Definition
        } else if b_lower.contains("shall not") || b_lower.contains("no person shall") || b_lower.contains("punished with") || b_lower.contains("punishable") {
            NormativeType::Prohibition
        } else if b_lower.contains("shall") || b_lower.contains("must") || b_lower.contains("duty") || b_lower.contains("required to") {
            NormativeType::Obligation
        } else if b_lower.contains("may") || b_lower.contains("entitled to") || b_lower.contains("at liberty") || b_lower.contains("power to") {
            NormativeType::Permission
        } else {
            NormativeType::Procedural
        }
    }

    fn extract_cross_references(text: &str) -> Vec<String> {
        let re = Regex::new(r"(?i)\bsection\s+(\d+[A-Z]?(?:\s*\(\d+\))?)").unwrap();
        let mut refs = Vec::new();
        for cap in re.captures_iter(text) {
            if let Some(m) = cap.get(1) {
                let citation = format!("Section {}", m.as_str());
                if !refs.contains(&citation) {
                    refs.push(citation);
                }
            }
        }
        refs
    }

    fn slugify(title: &str) -> String {
        let mut clean = title.to_lowercase();
        if clean.starts_with("the ") {
            clean = clean[4..].to_string();
        }
        let re = Regex::new(r"[^a-z0-9]+").unwrap();
        re.replace_all(&clean, "-").trim_matches('-').to_string()
    }
}

pub fn convert_parsed_section_to_okf(
    act: &ParsedAct,
    sec: &ParsedSection,
    act_slug: &str,
) -> OKFSectionDocument {
    let sec_id = format!("{}-sec-{}", act_slug, sec.section_number.to_lowercase());

    OKFSectionDocument {
        metadata: OKFSectionMetadata {
            r#type: "section".to_string(),
            id: sec_id,
            act_id: act.act_id.clone(),
            act_title: act.title.clone(),
            chapter: sec.chapter.clone(),
            section_number: sec.section_number.clone(),
            title: sec.title.clone(),
            temporal: TemporalValidity {
                enacted_date: Some(format!("{}-01-01", act.enacted_year)),
                commenced_date: None,
                repealed_date: None,
                status: "in_force".to_string(),
                repealed_predecessor: None,
                successor_provision: None,
            },
            jurisdiction: "IN".to_string(),
            normative_type: sec.normative_type.clone(),
            classification: Some(SectionClassification::default()),
            cross_references: sec.cross_references.clone(),
            formal_specs: HashMap::new(),
            last_verified: chrono_today(),
        },
        body_text: sec.body_text.clone(),
        provisos: sec.provisos.clone(),
        explanations: sec.explanations.clone(),
        illustrations: sec.illustrations.clone(),
    }
}

fn chrono_today() -> String {
    // Current UTC timestamp approximation
    "2026-11-28".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_sample_act() {
        let sample = r#"
The Bankers’ Books Evidence Act, 2026
(ACT NO. 15 OF 2026)

ARRANGEMENT OF SECTIONS
1. Short title and commencement.
2. Definitions.

BE it enacted by Parliament in the Seventy-seventh Year of the Republic of India as follows:—

1. Short title and commencement.—(1) This Act may be called the Bankers’ Books Evidence Act, 2026.
(2) It shall come into force on such date as the Central Government may appoint.

2. Definitions.—(1) In this Act, unless the context otherwise requires,—
(a) “bank” means any banking company;
Provided that this shall not apply to foreign branches.
Explanation.—For the removal of doubts, it is hereby clarified.
"#;

        let parsed = StatuteParser::parse("The Bankers’ Books Evidence Act, 2026", Some(2026), sample);
        assert_eq!(parsed.sections.len(), 2);
        assert_eq!(parsed.sections[0].section_number, "1");
        assert_eq!(parsed.sections[0].title, "Short title and commencement");
        assert_eq!(parsed.sections[1].section_number, "2");
        assert_eq!(parsed.sections[1].title, "Definitions");
        assert_eq!(parsed.sections[1].provisos.len(), 1);
        assert_eq!(parsed.sections[1].explanations.len(), 1);
        assert!(matches!(parsed.sections[1].normative_type, NormativeType::Definition));
    }
}
