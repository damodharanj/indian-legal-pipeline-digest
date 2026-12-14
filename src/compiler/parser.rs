use crate::schema::{NormativeType, TemporalValidity, OKFSectionDocument, OKFSectionMetadata};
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
        // Constitution of India: skip Table of Contents and start at Part I Article 1
        let re_const_art1 = Regex::new(r"(?m)^\s*1\.\s+Name\s+and\s+territory\s+of\s+the\s+Union[^\n]*[—\-–]").unwrap();
        let const_matches: Vec<_> = re_const_art1.find_iter(text).collect();
        if !const_matches.is_empty() {
            let start = const_matches.last().unwrap().start();
            let (pre, sub) = text.split_at(start);
            return (pre.trim().to_string(), sub.trim().to_string());
        }

        // Look for canonical Indian enacting formula:
        // "BE it enacted by Parliament ... as follows:—"
        // or "It is hereby enacted as follows:—"
        let re_enacted = Regex::new(r"(?is)\benacted\b.{0,160}?\bas\s+follows[:\s]*[—\-–\n]").unwrap();
        if let Some(mat) = re_enacted.find(text) {
            if mat.end() < text.len() / 2 {
                let (pre, sub) = text.split_at(mat.end());
                return (pre.trim().to_string(), sub.trim().to_string());
            }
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
        // Pre-split inline section headers (e.g., when pdf-extract joins "...OF BAILMENT 148.“Bailment”... defined.—...")
        let re_inline_sec = Regex::new(
            r#"(\s+)((?:\d*\*?\s*\[)?\d+[A-Z]?\.\s*(?:\d*\*?\s*\[)?[“"']?[A-Z][^—–\n]{2,160}?(?:\.\s*[—–]+|\]\s*[—–]+))"#
        ).unwrap();
        let text_split1 = re_inline_sec.replace_all(text, "$1\n$2");
        // Also split inline inserted/substituted section headers like "] 2[37. Offences..." even if title wraps
        let re_inline_bracket_sec = Regex::new(
            r#"(\s+|\]\s*)(\d+\*?\s*\[\d+[A-Z]?\.\s*[“"']?[A-Z])"#
        ).unwrap();
        let text_split = re_inline_bracket_sec.replace_all(&text_split1, "$1\n$2");

        let re_sec_header = Regex::new(
            r#"(?m)^\s*(?:\d*\*?\s*\[)?(\d+[A-Z]?)\.\s*(?:\d*\*?\s*\[)?([“"']?[A-Z][^—–\n]+?)(?:\.\s*\]|\](?:[—–]+|\.\s*[—\-–]+|\.\-|\.)|(?:[—–]+|\.\s*[—\-–]+|\.\-|\.))(?:\s*)(.*)$"#
        ).unwrap();
        let re_sec_start = Regex::new(
            r#"(?m)^\s*(?:\d*\*?\s*\[)?(\d+[A-Z]?)\.\s*(?:(?:\d*\*?\s*\[)?[“"']?[A-Z][^\n]*)?$"#
        ).unwrap();
        let re_chapter = Regex::new(r"(?im)^\s*((?:CHAPTER|PART)\s+[IVXLCDM\d]+[A-Z]?[^\n]*)").unwrap();
        let re_schedule = Regex::new(
            r"(?m)^\s*(?:THE\s+)?(?:(?:FIRST|SECOND|THIRD|FOURTH|FIFTH|SIXTH|SEVENTH|EIGHTH|NINTH|TENTH|ELEVENTH|TWELFTH)\s+)?SCHEDULE(?:\s+[IVXLCDM\d]+)?\s*$"
        ).unwrap();

        let mut sections = Vec::new();
        let mut seen_sections = std::collections::HashSet::new();
        let lines: Vec<&str> = text_split.lines().collect();
        let mut current_chapter = "General Provisions".to_string();

        let mut current_sec_num: Option<String> = None;
        let mut current_sec_title: Option<String> = None;
        let mut current_body_lines: Vec<String> = Vec::new();
        let mut schedule_start_idx: Option<usize> = None;

        let mut idx = 0;
        while idx < lines.len() {
            let trimmed = lines[idx].trim();
            idx += 1;
            if trimmed.is_empty() {
                continue;
            }

            // Stop parsing main sections once we enter an end-of-Act Schedule (only after substantive sections
            // and only if no further substantive section headers appear afterward).
            // For CPC, the First Schedule contains Orders whose Rules (e.g. "1. ...") match re_sec_header,
            // so transition directly to extract_cpc_orders() once we've parsed the main body.
            let is_cpc_first_sched = act_title.to_ascii_lowercase().contains("code of civil procedure")
                && sections.len() >= 100
                && trimmed.eq_ignore_ascii_case("THE FIRST SCHEDULE");
            if is_cpc_first_sched {
                schedule_start_idx = Some(idx);
                break;
            }
            if sections.len() >= 3 && re_schedule.is_match(trimmed) {
                let has_more_sections = lines[idx..]
                    .iter()
                    .take(400)
                    .any(|l| re_sec_header.is_match(l.trim()));
                if !has_more_sections {
                    schedule_start_idx = Some(idx);
                    break;
                }
            }

            // Check for chapter header
            if let Some(caps) = re_chapter.captures(trimmed) {
                if let Some(ch) = caps.get(1) {
                    current_chapter = ch.as_str().trim().to_string();
                }
                continue;
            }

            // Try single-line header first; if a line starts like "69A. Power to..." without a dash
            // delimiter, join up to 3 continuation lines to handle wrapped titles (e.g. IT Act 69A).
            let mut candidate_line = trimmed.to_string();
            let mut matched_caps = re_sec_header.captures(&candidate_line).map(|c| {
                (
                    c.get(1).unwrap().as_str().trim().to_string(),
                    c.get(2).unwrap().as_str().to_string(),
                    c.get(3).map(|m| m.as_str().trim().to_string()).unwrap_or_default(),
                )
            });

            if matched_caps.is_none() && re_sec_start.is_match(trimmed) && !Self::is_footnote_header(trimmed) {
                let mut joined = trimmed.to_string();
                let mut lookahead = 0;
                while lookahead < 3 && (idx + lookahead) < lines.len() {
                    let next_l = lines[idx + lookahead].trim();
                    if next_l.is_empty() || re_chapter.is_match(next_l) || re_sec_start.is_match(next_l) || Self::is_noise_line(next_l) {
                        break;
                    }
                    joined.push(' ');
                    joined.push_str(next_l);
                    lookahead += 1;
                    if let Some(c) = re_sec_header.captures(&joined) {
                        matched_caps = Some((
                            c.get(1).unwrap().as_str().trim().to_string(),
                            c.get(2).unwrap().as_str().to_string(),
                            c.get(3).map(|m| m.as_str().trim().to_string()).unwrap_or_default(),
                        ));
                        candidate_line = joined;
                        idx += lookahead;
                        break;
                    }
                }
            }

            // Check if this line starts a new section
            if let Some((next_num, raw_title, remaining)) = matched_caps {
                let next_title = raw_title
                    .trim_end_matches(']')
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                // Reject footnote lines (e.g. "7. Omitted by G.S.R...", "1. Subs.", "2. Ins."),
                // invalid/garbage titles (e.g. "(1)", single letters), and implausible section numbers
                // (e.g. years like 2023, 1883, or tariff codes like 8542).
                if Self::is_footnote_header(&next_title)
                    || !Self::is_valid_section_title(&next_title)
                    || !Self::is_plausible_section_number(&next_num)
                {
                    if current_sec_num.is_some() && !Self::is_noise_line(&candidate_line) {
                        current_body_lines.push(Self::clean_line_artifacts(&candidate_line));
                    }
                    continue;
                }
                // Skip if a Schedule/footnote duplicate tries to reuse an already-parsed section number
                if seen_sections.contains(&next_num) {
                    if current_sec_num.is_some() && !Self::is_noise_line(&candidate_line) {
                        current_body_lines.push(Self::clean_line_artifacts(&candidate_line));
                    }
                    continue;
                }

                // If we already had a section in progress, finalize it
                if let (Some(num), Some(title)) = (current_sec_num.take(), current_sec_title.take()) {
                    seen_sections.insert(num.clone());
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

                current_sec_num = Some(next_num);
                current_sec_title = Some(next_title);
                if !remaining.is_empty() && !Self::is_noise_line(&remaining) {
                    current_body_lines.push(Self::clean_line_artifacts(&remaining));
                }
            } else if current_sec_num.is_some() {
                // Ignore standalone footnote markers or page header noise
                if !Self::is_noise_line(trimmed) {
                    let cleaned = Self::clean_line_artifacts(trimmed);
                    if !cleaned.is_empty() {
                        current_body_lines.push(cleaned);
                    }
                }
            }
        }

        // Finalize last section
        if let (Some(num), Some(title)) = (current_sec_num, current_sec_title) {
            if !seen_sections.contains(&num) {
                let sec = Self::build_section(
                    num,
                    title,
                    &current_chapter,
                    &current_body_lines.join("\n"),
                    act_title,
                );
                sections.push(sec);
            }
        }

        // Fallback: If strict regex found 0 sections (e.g. rare non-standard header),
        // try relaxed matching on "Section N" or "N."
        if sections.is_empty() {
            sections = Self::extract_sections_relaxed(act_title, text);
        }

        if let Some(s_idx) = schedule_start_idx {
            let act_lower = act_title.to_ascii_lowercase();
            if act_lower.contains("code of civil procedure") {
                sections.extend(Self::extract_cpc_orders(act_title, &lines[s_idx..]));
            } else if act_lower.contains("limitation act") {
                sections.extend(Self::extract_limitation_schedule(act_title, &lines[s_idx..]));
            }
        }

        sections
    }

    fn extract_cpc_orders(act_title: &str, lines: &[&str]) -> Vec<ParsedSection> {
        let re_order = Regex::new(r"^(?:\d*\*?\s*\[)?ORDER\s+([IVXLCDM]+(?:-[A-Z])?)\b").unwrap();
        let re_rule_header = Regex::new(
            r#"^\s*(?:\d*\*?\s*\[)?(\d+[A-Z]?)\.\s*(?:\d*\*?\s*\[)?([“"']?[A-Z][^—–\n]+?)(?:\.\s*\]|\](?:[—–]+|\.\s*[—\-–]+|\.\-|\.)|(?:[—–]+|\.\s*[—\-–]+|\.\-))(?:\s*)(.*)$"#,
        )
        .unwrap();
        let re_rule_1 = Regex::new(r"^\s*(?:\d*\*?\s*\[)?1\.\s*([^\n]+?)(?:[—–]+|\.\s*[—–]+)").unwrap();
        let re_rule_3 = Regex::new(r"^\s*(?:\d*\*?\s*\[)?3\.\s*").unwrap();

        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut cur_roman: Option<String> = None;
        let mut cur_title: Option<String> = None;
        let mut cur_lines: Vec<String> = Vec::new();

        let flush_order = |roman: String,
                           title: String,
                           body_lines: Vec<String>,
                           out: &mut Vec<ParsedSection>,
                           seen: &mut std::collections::HashSet<String>| {
            let sec_num = format!("Order {}", roman);
            let order_chapter = format!("ORDER {}", roman);
            let body_joined = body_lines.join("\n");
            if seen.insert(sec_num.clone()) {
                out.push(Self::build_section(
                    sec_num,
                    title,
                    "THE FIRST SCHEDULE",
                    &body_joined,
                    act_title,
                ));
            }

            // Generically extract every individual Rule inside this Order as its own unit
            // (e.g. "Order VI Rule 17", "Order VII Rule 11", "Order VIII Rule 6A").
            let mut r_num: Option<String> = None;
            let mut r_title: Option<String> = None;
            let mut r_lines: Vec<String> = Vec::new();
            let flush_rule = |rn: String,
                              rt: String,
                              rl: Vec<String>,
                              out: &mut Vec<ParsedSection>,
                              seen: &mut std::collections::HashSet<String>| {
                let unit_id = format!("Order {} Rule {}", roman, rn);
                if seen.insert(unit_id.clone()) {
                    out.push(Self::build_section(
                        unit_id,
                        rt,
                        &order_chapter,
                        &rl.join("\n"),
                        act_title,
                    ));
                }
            };

            for l in &body_lines {
                if let Some(caps) = re_rule_header.captures(l) {
                    let cand_num = caps[1].trim().to_string();
                    let cand_title = caps[2]
                        .trim_end_matches(']')
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let cand_rem = caps.get(3).map(|m| m.as_str().trim()).unwrap_or("");
                    if !Self::is_footnote_header(&cand_title)
                        && Self::is_valid_section_title(&cand_title)
                    {
                        if let (Some(rn), Some(rt)) = (r_num.take(), r_title.take()) {
                            flush_rule(rn, rt, std::mem::take(&mut r_lines), out, seen);
                        }
                        r_num = Some(cand_num);
                        r_title = Some(cand_title);
                        if !cand_rem.is_empty() {
                            r_lines.push(cand_rem.to_string());
                        }
                        continue;
                    }
                }
                if r_num.is_some() {
                    r_lines.push(l.clone());
                }
            }
            if let (Some(rn), Some(rt)) = (r_num, r_title) {
                flush_rule(rn, rt, r_lines, out, seen);
            }

            // Preserve composite "Order XXXIX Rules 1-2" for backward compatibility with glossary G337.
            if roman == "XXXIX" {
                let mut r12_lines = Vec::new();
                let mut in_r12 = false;
                for l in &body_lines {
                    if !in_r12 && re_rule_1.is_match(l) {
                        in_r12 = true;
                        r12_lines.push(l.clone());
                    } else if in_r12 {
                        if re_rule_3.is_match(l) {
                            break;
                        }
                        r12_lines.push(l.clone());
                    }
                }
                if !r12_lines.is_empty() && seen.insert("Order XXXIX Rules 1-2".to_string()) {
                    out.push(Self::build_section(
                        "Order XXXIX Rules 1-2".to_string(),
                        "Temporary injunctions".to_string(),
                        "ORDER XXXIX",
                        &r12_lines.join("\n"),
                        act_title,
                    ));
                }
            }
        };

        for &raw_line in lines {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || Self::is_noise_line(trimmed) {
                continue;
            }
            if let Some(caps) = re_order.captures(trimmed) {
                if let (Some(r), Some(t)) = (cur_roman.take(), cur_title.take()) {
                    flush_order(r, t, std::mem::take(&mut cur_lines), &mut out, &mut seen);
                }
                cur_roman = Some(caps[1].to_string());
                cur_title = None;
                continue;
            }
            if cur_roman.is_some() {
                if cur_title.is_none() && Self::is_valid_section_title(trimmed) {
                    cur_title = Some(trimmed.trim_end_matches(']').to_string());
                }
                cur_lines.push(Self::clean_line_artifacts(trimmed));
            }
        }
        if let (Some(r), Some(t)) = (cur_roman, cur_title) {
            flush_order(r, t, cur_lines, &mut out, &mut seen);
        }
        out
    }

    fn extract_limitation_schedule(act_title: &str, lines: &[&str]) -> Vec<ParsedSection> {
        let re_art = Regex::new(r"^(\d+[A-Z]?)\.\s+([A-Z].*)$").unwrap();
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut cur_art: Option<String> = None;
        let mut cur_title: Option<String> = None;
        let mut cur_lines: Vec<String> = Vec::new();

        for &raw_line in lines {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || Self::is_noise_line(trimmed) {
                continue;
            }
            if let Some(caps) = re_art.captures(trimmed) {
                if let (Some(num), Some(title)) = (cur_art.take(), cur_title.take()) {
                    let sec_num = format!("Schedule Art. {}", num);
                    if seen.insert(sec_num.clone()) {
                        out.push(Self::build_section(
                            sec_num,
                            title,
                            "THE SCHEDULE",
                            &cur_lines.join("\n"),
                            act_title,
                        ));
                    }
                    cur_lines.clear();
                }
                cur_art = Some(caps[1].to_string());
                cur_title = Some(caps[2].trim_end_matches('.').to_string());
                cur_lines.push(Self::clean_line_artifacts(trimmed));
            } else if cur_art.is_some() {
                cur_lines.push(Self::clean_line_artifacts(trimmed));
            }
        }
        if let (Some(num), Some(title)) = (cur_art, cur_title) {
            let sec_num = format!("Schedule Art. {}", num);
            if seen.insert(sec_num.clone()) {
                out.push(Self::build_section(
                    sec_num,
                    title,
                    "THE SCHEDULE",
                    &cur_lines.join("\n"),
                    act_title,
                ));
            }
        }
        out
    }

    /// Relaxed section extraction fallback
    fn extract_sections_relaxed(act_title: &str, text: &str) -> Vec<ParsedSection> {
        let re_relaxed = Regex::new(r"(?m)^\s*(?:Section\s+)?(\d+[A-Z]?)\.\s+([^\n]+)").unwrap();
        let mut sections = Vec::new();
        let mut seen_sections = std::collections::HashSet::new();
        let mut current_sec_num: Option<String> = None;
        let mut current_sec_title: Option<String> = None;
        let mut body_lines = Vec::new();

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            if let Some(caps) = re_relaxed.captures(trimmed) {
                let num = caps.get(1).unwrap().as_str().to_string();
                let title = caps.get(2).unwrap().as_str().trim().to_string();
                if Self::is_footnote_header(&title)
                    || !Self::is_valid_section_title(&title)
                    || !Self::is_plausible_section_number(&num)
                    || seen_sections.contains(&num)
                {
                    if current_sec_num.is_some() && !Self::is_noise_line(trimmed) {
                        body_lines.push(Self::clean_line_artifacts(trimmed));
                    }
                    continue;
                }
                if let (Some(prev_num), Some(prev_title)) = (current_sec_num.take(), current_sec_title.take()) {
                    seen_sections.insert(prev_num.clone());
                    sections.push(Self::build_section(prev_num, prev_title, "General Provisions", &body_lines.join("\n"), act_title));
                    body_lines.clear();
                }
                current_sec_num = Some(num);
                current_sec_title = Some(title);
            } else if current_sec_num.is_some() && !Self::is_noise_line(trimmed) {
                body_lines.push(Self::clean_line_artifacts(trimmed));
            }
        }

        if let (Some(num), Some(title)) = (current_sec_num, current_sec_title) {
            if !seen_sections.contains(&num) {
                sections.push(Self::build_section(num, title, "General Provisions", &body_lines.join("\n"), act_title));
            }
        }

        sections
    }

    /// Validates that a parsed section title is a real heading, not "(1)", footnote, or punctuation noise.
    pub fn is_valid_section_title(title: &str) -> bool {
        let t = title.trim();
        if t.len() < 3 || t.starts_with('(') || Self::is_footnote_header(t) {
            return false;
        }
        let alpha_count = t.chars().filter(|c| c.is_ascii_alphabetic()).count();
        alpha_count >= 3
    }

    /// Rejects implausible section numbers parsed from years (e.g. 1883, 2023), tariff codes (8542),
    /// or OCR/footnote artifacts. Largest Indian central codes are BNSS (531), IPC (511), CrPC (484),
    /// Companies Act (470), and Constitution (395).
    fn is_plausible_section_number(sec_num: &str) -> bool {
        let digits: String = sec_num.chars().take_while(|c| c.is_ascii_digit()).collect();
        match digits.parse::<u32>() {
            Ok(n) => (1..=600).contains(&n),
            Err(_) => false,
        }
    }

    fn is_footnote_header(title: &str) -> bool {
        let lower = title.trim().to_lowercase();
        let exact_abbrevs = ["subs", "ins", "rep", "omitted", "added", "ibid"];
        if exact_abbrevs.iter().any(|a| lower == *a) {
            return true;
        }
        let prefixes = [
            "omitted by",
            "subs.",
            "subs ",
            "substituted by",
            "ins.",
            "ins ",
            "inserted by",
            "added by",
            "rep.",
            "repealed by",
            "re-numbered",
            "renumbered",
            "amended by",
            "the word ",
            "the word\u{201c}",
            "the words",
            "the letter ",
            "the letters ",
            "the figure ",
            "the figures ",
            "the brackets ",
            "the proviso omitted",
            "cl. (",
            "sub-s.",
            "see s.",
            "see section",
            "vide notification",
            "s.r.",
            "g.s.r.",
            "s.o.",
            "w.e.f.",
            "prior to",
            "for \"",
            "for \u{201c}",
            "certain words",
            "section ",
            "clause (",
            "sub-section (",
        ];
        if prefixes.iter().any(|p| lower.starts_with(p)) {
            return true;
        }
        let body_markers = [
            " omitted by ",
            " subs. by ",
            " ins. by ",
            " rep. by ",
            " substituted by ",
            " inserted by ",
            " repealed by ",
            " (w.e.f.",
        ];
        body_markers.iter().any(|m| lower.contains(m))
    }

    fn clean_line_artifacts(line: &str) -> String {
        let re_js = Regex::new(r"(?i)javascript:fnOpenLinkPopUp\([^)]*\);?").unwrap();
        re_js.replace_all(line, "").trim().to_string()
    }

    fn is_noise_line(line: &str) -> bool {
        // e.g. standalone numbers "12", "India Code", "[As on..."
        if line.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
        if line.starts_with("---") || line.starts_with("===") {
            return true;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("javascript:fnopenlinkpopup") {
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
        #[derive(PartialEq)]
        enum ClauseMode {
            Body,
            Proviso,
            Explanation,
            Illustration,
        }

        let re_subsec = Regex::new(r"^(?:—)?\(\d+\)\s+[A-Z]").unwrap();
        let mut provisos = Vec::new();
        let mut explanations = Vec::new();
        let mut illustrations = Vec::new();
        let mut clean_body_lines = Vec::new();

        let mut mode = ClauseMode::Body;
        let mut current_buf: Vec<String> = Vec::new();

        let flush = |m: &ClauseMode,
                     buf: &mut Vec<String>,
                     provisos: &mut Vec<String>,
                     explanations: &mut Vec<String>,
                     illustrations: &mut Vec<String>| {
            if buf.is_empty() {
                return;
            }
            let joined = buf.join(" ");
            buf.clear();
            match m {
                ClauseMode::Proviso => provisos.push(joined),
                ClauseMode::Explanation => explanations.push(joined),
                ClauseMode::Illustration => illustrations.push(joined),
                ClauseMode::Body => {}
            }
        };

        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            if trimmed.starts_with("Provided that")
                || trimmed.starts_with("Provided further that")
                || trimmed.starts_with("Provided also that")
            {
                flush(&mode, &mut current_buf, &mut provisos, &mut explanations, &mut illustrations);
                mode = ClauseMode::Proviso;
                current_buf.push(trimmed.to_string());
            } else if trimmed.starts_with("Explanation") {
                flush(&mode, &mut current_buf, &mut provisos, &mut explanations, &mut illustrations);
                mode = ClauseMode::Explanation;
                current_buf.push(trimmed.to_string());
            } else if trimmed.starts_with("Illustration") || trimmed.starts_with("(a) A ") {
                flush(&mode, &mut current_buf, &mut provisos, &mut explanations, &mut illustrations);
                mode = ClauseMode::Illustration;
                current_buf.push(trimmed.to_string());
            } else if mode != ClauseMode::Body && re_subsec.is_match(trimmed) {
                flush(&mode, &mut current_buf, &mut provisos, &mut explanations, &mut illustrations);
                mode = ClauseMode::Body;
                clean_body_lines.push(line.to_string());
            } else if mode != ClauseMode::Body {
                current_buf.push(trimmed.to_string());
            } else {
                clean_body_lines.push(line.to_string());
            }
        }

        flush(&mode, &mut current_buf, &mut provisos, &mut explanations, &mut illustrations);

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

pub fn act_temporal_dates(act_id: &str, enacted_year: u32, preamble: &str) -> (Option<String>, Option<String>) {
    let lower = act_id.to_lowercase();
    let known = if lower.contains("bharatiya-nyaya-sanhita") || lower == "in-act-2023-45" {
        Some(("2023-12-25", Some("2024-07-01")))
    } else if lower.contains("bharatiya-nagarik-suraksha-sanhita") || lower == "in-act-2023-46" {
        Some(("2023-12-25", Some("2024-07-01")))
    } else if lower.contains("bharatiya-sakshya-adhiniyam") || lower == "in-act-2023-47" {
        Some(("2023-12-25", Some("2024-07-01")))
    } else if lower.contains("indian-penal-code") || lower == "in-act-1860-45" {
        Some(("1860-10-06", Some("1862-01-01")))
    } else if lower.contains("code-of-criminal-procedure") || lower == "in-act-1974-02" {
        Some(("1974-01-25", Some("1974-04-01")))
    } else if lower.contains("indian-evidence-act") || lower == "in-act-1872-01" {
        Some(("1872-03-15", Some("1872-09-01")))
    } else if lower.contains("constitution-of-india") || lower == "in-constitution-1950" {
        Some(("1949-11-26", Some("1950-01-26")))
    } else if lower.contains("companies-act-2013") || lower == "in-act-2013-18" {
        Some(("2013-08-29", Some("2013-09-12")))
    } else if lower.contains("right-to-information") || lower == "in-act-2005-22" {
        Some(("2005-06-15", Some("2005-10-12")))
    } else if lower.contains("information-technology") || lower == "in-act-2000-21" {
        Some(("2000-06-09", Some("2000-10-17")))
    } else if lower.contains("arbitration-and-conciliation") || lower == "in-act-1996-26" {
        Some(("1996-08-16", Some("1996-08-22")))
    } else if lower.contains("negotiable-instruments") || lower == "in-act-1881-26" {
        Some(("1881-12-09", Some("1882-03-01")))
    } else if lower.contains("insolvency-and-bankruptcy") || lower == "in-act-2016-31" {
        Some(("2016-05-28", Some("2016-08-05")))
    } else if lower.contains("digital-personal-data-protection") || lower == "in-act-2023-22" {
        Some(("2023-08-11", None))
    } else if lower.contains("sexual-harassment-of-women") || lower == "in-act-2013-14" {
        Some(("2013-04-22", Some("2013-12-09")))
    } else if lower.contains("domestic-violence") || lower == "in-act-2005-43" {
        Some(("2005-09-13", Some("2006-10-26")))
    } else if lower.contains("protection-of-children") || lower == "in-act-2012-32" {
        Some(("2012-06-19", Some("2012-11-14")))
    } else if lower.contains("consumer-protection") || lower == "in-act-2019-35" {
        Some(("2019-08-09", Some("2020-07-20")))
    } else if lower.contains("central-goods-and-services") || lower == "in-act-2017-12" {
        Some(("2017-04-12", Some("2017-07-01")))
    } else if lower.contains("specific-relief") || lower == "in-act-1963-47" {
        Some(("1963-12-13", Some("1964-03-01")))
    } else {
        None
    };

    if let Some((enacted, commenced)) = known {
        return (Some(enacted.to_string()), commenced.map(|s| s.to_string()));
    }

    // Try parsing bracketed assent date from Indian bare act preamble: e.g. "[25th December, 2023.]"
    if let Some(parsed) = parse_preamble_assent_date(preamble) {
        return (Some(parsed), None);
    }

    (Some(format!("{}-01-01", enacted_year)), None)
}

fn parse_preamble_assent_date(preamble: &str) -> Option<String> {
    let re = Regex::new(
        r"\[(\d{1,2})(?:st|nd|rd|th)?\s+(January|February|March|April|May|June|July|August|September|October|November|December),?\s+(\d{4})\.?\]"
    ).ok()?;
    let caps = re.captures(preamble)?;
    let day: u32 = caps.get(1)?.as_str().parse().ok()?;
    let month = match caps.get(2)?.as_str() {
        "January" => 1,
        "February" => 2,
        "March" => 3,
        "April" => 4,
        "May" => 5,
        "June" => 6,
        "July" => 7,
        "August" => 8,
        "September" => 9,
        "October" => 10,
        "November" => 11,
        "December" => 12,
        _ => return None,
    };
    let year: u32 = caps.get(3)?.as_str().parse().ok()?;
    Some(format!("{:04}-{:02}-{:02}", year, month, day))
}

pub fn convert_parsed_section_to_okf(
    act: &ParsedAct,
    sec: &ParsedSection,
    act_slug: &str,
) -> OKFSectionDocument {
    let sec_id = format!("{}-sec-{}", act_slug, sec.section_number.to_lowercase());
    let (enacted_date, commenced_date) = act_temporal_dates(&act.act_id, act.enacted_year, &act.preamble);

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
                enacted_date,
                commenced_date,
                repealed_date: None,
                status: "in_force".to_string(),
                repealed_predecessor: None,
                successor_provision: None,
            },
            jurisdiction: "IN".to_string(),
            normative_type: sec.normative_type.clone(),
            classification: Some(crate::compiler::classification::classify_section(
                &act.act_id,
                &sec.section_number,
                &sec.body_text,
            )),
            cross_references: sec.cross_references.clone(),
            formal_specs: HashMap::new(),
            tags: Vec::new(),
            doctrinal_names: Vec::new(),
            colloquial_queries: Vec::new(),
            subsection_doctrines: HashMap::new(),
            summary: None,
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

    #[test]
    fn test_schedule_boundary_multiline_clauses_and_brackets() {
        let sample = r#"
BE it enacted by Parliament as follows:—

11. Appointment of arbitrators.—(1) A person of any nationality may be an arbitrator.
Provided that where the parties fail to agree on a procedure
for appointing the arbitrator within thirty days, the appointment shall be made by the Court.
Explanation.—For the purposes of this sub-section, the expression
"Court" means the Supreme Court or the High Court.

1[143A. Power to direct interim compensation.—(1) Notwithstanding anything contained in the Code, the Court may order interim compensation.

THE FIFTH SCHEDULE
11. The arbitrator is a legal representative of an entity that is a party in the arbitration.
"#;
        let parsed = StatuteParser::parse("The Arbitration and Conciliation Act, 1996", Some(1996), sample);
        assert_eq!(parsed.sections.len(), 2);
        assert_eq!(parsed.sections[0].section_number, "11");
        assert_eq!(parsed.sections[0].title, "Appointment of arbitrators");
        assert!(parsed.sections[0].provisos[0].contains("within thirty days"));
        assert!(parsed.sections[0].explanations[0].contains("Supreme Court or the High Court"));
        assert_eq!(parsed.sections[1].section_number, "143A");

        let bns_cls = crate::compiler::classification::classify_section(
            "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
            "103",
            "Whoever commits murder shall be punished with death",
        );
        assert_eq!(bns_cls.cognizable, Some(true));
        assert_eq!(bns_cls.bailable, Some(false));
    }

    #[test]
    fn test_multiline_title_and_footnote_rejection() {
        let sample = r#"
BE it enacted by Parliament as follows:—

10. General power to issue statutory directions across electronic
communication networks.—(1) Where the competent authority is satisfied.
3. Subs. by s. 12, ibid., for section 10 (w.e.f. 01-01-2020).

10A. Special power for time-bound compliance within
twenty-four hours.—(1) Every designated officer shall comply.
1. Ins. by Act 10 of 2020, s. 4 (w.e.f. 01-01-2020).
2. Subs. by Act 7 of 2022, s. 9.
"#;
        let parsed = StatuteParser::parse("The Synthetic Regulation Act, 2020", Some(2020), sample);
        assert_eq!(parsed.sections.len(), 2);
        assert_eq!(parsed.sections[0].section_number, "10");
        assert_eq!(
            parsed.sections[0].title,
            "General power to issue statutory directions across electronic communication networks"
        );
        assert_eq!(parsed.sections[1].section_number, "10A");
        assert_eq!(
            parsed.sections[1].title,
            "Special power for time-bound compliance within twenty-four hours"
        );
    }

    #[test]
    fn test_rejects_garbage_titles_in_relaxed_and_strict_mode() {
        let corrupted_text = r#"
12. (1)
, , , ; (i) , , ,
1. Subs.
2. Ins.
"#;
        let parsed = StatuteParser::parse("The Synthetic Corrupted Act, 2023", Some(2023), corrupted_text);
        assert!(parsed.sections.is_empty(), "Garbage titles should not be parsed as sections: {:?}", parsed.sections);
        assert!(!StatuteParser::is_valid_section_title("(1)"));
        assert!(!StatuteParser::is_valid_section_title("Subs"));
        assert!(StatuteParser::is_valid_section_title("Power to make rules"));
        assert!(!crate::compiler::is_extracted_text_healthy(", , , (1) ; , , ,"));
    }

    #[test]
    fn test_footnote_markers_quoted_and_omitted_headers() {
        let sample = r#"
BE it enacted by Parliament as follows:—

1 [53A. Part performance.—Where any person contracts to transfer for consideration.
17. 2[Application against measures to recover secured debts].—(1) Any person aggrieved.
58. “Mortgage”, “mortgagor”, “mortgagee”
defined.—(a) A mortgage is the transfer of an interest.
213. [Right as executor or legatee when established.] Omitted by the Repealing and Amending Act, 2025.
"#;
        let parsed = StatuteParser::parse("The Synthetic Property Act, 1882", Some(1882), sample);
        let nums: Vec<&str> = parsed.sections.iter().map(|s| s.section_number.as_str()).collect();
        assert_eq!(nums, vec!["53A", "17", "58", "213"]);
    }

    #[test]
    fn test_inline_schedule_does_not_truncate_subsequent_sections() {
        let sample = "\
1. Short title.—This Act may be called the Test Act.
2. Definitions.—In this Act, terms are defined.
3. Powers.—The authority may act as specified in the
THE FIRST SCHEDULE
and nothing shall limit it.
62. Prohibition of strikes.—No person shall go on strike.
70. Retrenchment.—Conditions precedent to retrenchment.
THE FIRST SCHEDULE
[See section 3]
1. Item one.
";
        let parsed = StatuteParser::parse("Test Labour Code, 2020", Some(2020), sample);
        let nums: Vec<&str> = parsed.sections.iter().map(|s| s.section_number.as_str()).collect();
        assert!(nums.contains(&"62"), "Section 62 after inline Schedule mention should be parsed, got {:?}", nums);
        assert!(nums.contains(&"70"), "Section 70 after inline Schedule mention should be parsed, got {:?}", nums);
    }

    #[test]
    fn test_wrapped_bare_number_and_inline_bracketed_section() {
        let sample = "\
1. Short title.—This Act may be called the Test Act.
2. Application.—Applies everywhere.] 2[37. Offences to be cognizable and non-bailable.—(1) Notwithstanding anything contained in the Code, no bail.
368.
1[Power of Parliament to amend the Constitution and procedure therefor].—(1) Parliament may amend.
";
        let parsed = StatuteParser::parse("Test Special Act, 1985", Some(1985), sample);
        let nums: Vec<&str> = parsed.sections.iter().map(|s| s.section_number.as_str()).collect();
        assert!(nums.contains(&"37"), "Inline 2[37. should be parsed, got {:?}", nums);
        assert!(nums.contains(&"368"), "Wrapped 368.\\n1[Power... should be parsed, got {:?}", nums);
    }

    #[test]
    fn test_cpc_orders_extract_individual_rules() {
        let sample = "\
ORDER VI
Pleadings generally
1. Pleading.—“Pleading” shall mean plaint or written statement.
16. Striking out pleadings.—The Court may at any stage strike out.
3[17. Amendment of pleadings.—The Court may at any stage allow either party to alter or amend his pleadings.
ORDER VII
Plaint
10. Return of plaint.—Subject to the provisions of rule 10A, the plaint shall be returned.
11. Rejection of plaint.—The plaint shall be rejected in the following cases:—
(a) where it does not disclose a cause of action;
ORDER XIII-A
Summary Judgment
1. Scope of and classes of suits to which this Order applies.—This Order sets out the procedure.
";
        let lines: Vec<&str> = sample.lines().collect();
        let parsed = StatuteParser::extract_cpc_orders("The Code of Civil Procedure, 1908", &lines);
        let nums: Vec<&str> = parsed.iter().map(|s| s.section_number.as_str()).collect();
        for expected in [
            "Order VI",
            "Order VI Rule 16",
            "Order VI Rule 17",
            "Order VII",
            "Order VII Rule 10",
            "Order VII Rule 11",
            "Order XIII-A",
        ] {
            assert!(
                nums.contains(&expected),
                "expected '{}' in CPC extracted units, got {:?}",
                expected,
                nums
            );
        }
    }

    #[test]
    fn test_generic_footnote_and_section_number_guards() {
        assert!(!StatuteParser::is_valid_section_title("The word “and” omitted by 44 of 1991, s"));
        assert!(!StatuteParser::is_valid_section_title("The figures and words substituted by Act 10 of 2001"));
        assert!(!StatuteParser::is_valid_section_title("Prohibition of foo (w.e.f. 1-4-2023)"));
        assert!(StatuteParser::is_valid_section_title("Prohibition of hunting"));
        assert!(StatuteParser::is_plausible_section_number("9"));
        assert!(StatuteParser::is_plausible_section_number("531"));
        assert!(!StatuteParser::is_plausible_section_number("0"));
        assert!(!StatuteParser::is_plausible_section_number("1161"));
        assert!(!StatuteParser::is_plausible_section_number("2023"));
        assert!(!StatuteParser::is_plausible_section_number("8542"));
    }
}
