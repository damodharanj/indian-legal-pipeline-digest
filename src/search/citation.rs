use regex::Regex;
use std::collections::HashMap;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CitationMatch {
    pub canonical_id: String,
    pub act_id: String,
    pub section_number: String,
    pub subsection: Option<String>,
    pub relative_path: String,
}

pub struct CitationResolver {
    prefix_regex: Regex,
    statute_first_regex: Regex,
    aliases: HashMap<&'static str, &'static str>,
}

impl Default for CitationResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl CitationResolver {
    pub fn new() -> Self {
        let mut aliases = HashMap::new();
        // Modern & colonial criminal codes
        aliases.insert("ipc", "IN-ACT-1860-45");
        aliases.insert("indian penal code", "IN-ACT-1860-45");
        aliases.insert("bns", "IN-ACT-2023-45");
        aliases.insert("bharatiya nyaya sanhita", "IN-ACT-2023-45");
        aliases.insert("crpc", "IN-ACT-1974-02");
        aliases.insert("code of criminal procedure", "IN-ACT-1974-02");
        aliases.insert("bnss", "IN-ACT-2023-46");
        aliases.insert("bharatiya nagarik suraksha sanhita", "IN-ACT-2023-46");
        aliases.insert("bsa", "IN-ACT-2023-47");
        aliases.insert("bharatiya sakshya adhiniyam", "IN-ACT-2023-47");
        aliases.insert("iea", "IN-ACT-1872-01");
        aliases.insert("indian evidence act", "IN-ACT-1872-01");

        // Commercial & Technology legislation
        aliases.insert("dpdp", "IN-ACT-2023-22");
        aliases.insert("dpdp act", "IN-ACT-2023-22");
        aliases.insert("digital personal data protection", "IN-ACT-2023-22");
        aliases.insert("it act", "IN-ACT-2000-21");
        aliases.insert("information technology act", "IN-ACT-2000-21");
        aliases.insert("companies act", "IN-ACT-2013-18");

        // Common civil statutes
        aliases.insert("specific relief act", "IN-ACT-1963-47");
        aliases.insert("sra", "IN-ACT-1963-47");
        aliases.insert("arbitration act", "IN-ACT-1996-26");

        // Pattern 1: "Section 420 IPC", "S. 318(4) of BNS", "Sec 43A IT Act"
        let prefix_regex = Regex::new(
            r"(?i)^(?:Section|Sec|S)\.?\s*(\d+[A-Z]?)(?:\((\d+)\))?(?:\s*(?:of|under|,)?\s*(?:the)?\s*([a-zA-Z\s]+))?$"
        ).expect("Valid prefix citation regex");

        // Pattern 2: "BNS 318(4)", "IPC 420", "DPDP 8", "IT Act 43A", "BNS Section 318"
        let statute_first_regex = Regex::new(
            r"(?i)^([a-zA-Z\s]+?)\s+(?:Section\s+|Sec\s+|S\.?\s*)?(\d+[A-Z]?)(?:\((\d+)\))?$"
        ).expect("Valid statute-first citation regex");

        Self {
            prefix_regex,
            statute_first_regex,
            aliases,
        }
    }

    pub fn resolve(&self, query: &str) -> Option<CitationMatch> {
        let query_clean = query.trim();

        // Try Pattern 1: Section first ("Sec 420 IPC")
        if let Some(caps) = self.prefix_regex.captures(query_clean) {
            let sec_num = caps.get(1)?.as_str().to_string();
            let subsection = caps.get(2).map(|m| m.as_str().to_string());
            if let Some(statute_match) = caps.get(3) {
                let statute_raw = statute_match.as_str().trim().to_lowercase();
                if let Some(act_id) = self.find_act_id(&statute_raw) {
                    return Some(self.build_match(act_id, sec_num, subsection));
                }
            }
        }

        // Try Pattern 2: Statute first ("BNS 318(4)", "IPC 420")
        if let Some(caps) = self.statute_first_regex.captures(query_clean) {
            let statute_raw = caps.get(1)?.as_str().trim().to_lowercase();
            let sec_num = caps.get(2)?.as_str().to_string();
            let subsection = caps.get(3).map(|m| m.as_str().to_string());

            if let Some(act_id) = self.find_act_id(&statute_raw) {
                return Some(self.build_match(act_id, sec_num, subsection));
            }
        }

        None
    }

    fn find_act_id(&self, raw: &str) -> Option<&'static str> {
        if let Some(id) = self.aliases.get(raw) {
            return Some(id);
        }
        for (alias, act_id) in &self.aliases {
            if raw == *alias || raw.contains(alias) {
                return Some(act_id);
            }
        }
        None
    }

    fn build_match(&self, act_id: &str, sec_num: String, subsection: Option<String>) -> CitationMatch {
        let canonical_id = format!("{}-SEC-{}", act_id, sec_num);
        let act_slug = act_id.to_lowercase().replace('_', "-");
        let relative_path = format!("central-acts/{}/sections/sec-{}.md", act_slug, sec_num.to_lowercase());
        CitationMatch {
            canonical_id,
            act_id: act_id.to_string(),
            section_number: sec_num,
            subsection,
            relative_path,
        }
    }
}
