use regex::Regex;
use std::collections::HashMap;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ConcordanceTarget {
    pub act_id: String,
    pub act_name: String,
    pub section_number: String,
    pub subsection: Option<String>,
    pub citation: String,
    pub canonical_id: String,
    pub relative_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CitationMatch {
    pub canonical_id: String,
    pub act_id: String,
    pub section_number: String,
    pub subsection: Option<String>,
    pub citation: String,
    pub relative_path: String,
    pub status: String,
    pub repealed: bool,
    pub struck_down: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub struck_down_note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub successor_citations: Vec<ConcordanceTarget>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub predecessor_citations: Vec<ConcordanceTarget>,
}

struct ConcordanceEntry {
    old_act: &'static str,
    old_sec: &'static str,
    new_act: &'static str,
    new_sec: &'static str,
    new_subsec: Option<&'static str>,
    note: Option<&'static str>,
}

pub struct CitationResolver {
    prefix_regex: Regex,
    statute_first_regex: Regex,
    article_regex: Regex,
    order_rule_regex: Regex,
    aliases: HashMap<&'static str, &'static str>,
    act_slugs: HashMap<&'static str, &'static str>,
    act_names: HashMap<&'static str, &'static str>,
    dynamic_aliases: HashMap<String, String>,
    dynamic_slugs: HashMap<String, String>,
}

impl Default for CitationResolver {
    fn default() -> Self {
        Self::new()
    }
}

const CONCORDANCE_TABLE: &[ConcordanceEntry] = &[
    // IPC (1860) -> BNS (2023)
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "34", new_act: "IN-ACT-2023-45", new_sec: "3", new_subsec: Some("5"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "120B", new_act: "IN-ACT-2023-45", new_sec: "61", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "124A", new_act: "IN-ACT-2023-45", new_sec: "152", new_subsec: None, note: Some("Sedition stayed in S.G. Vombatkere v. UOI (2022); replaced with BNS 152 (acts endangering sovereignty/unity)") },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "141", new_act: "IN-ACT-2023-45", new_sec: "189", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "143", new_act: "IN-ACT-2023-45", new_sec: "189", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "147", new_act: "IN-ACT-2023-45", new_sec: "191", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "148", new_act: "IN-ACT-2023-45", new_sec: "191", new_subsec: Some("3"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "149", new_act: "IN-ACT-2023-45", new_sec: "190", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "153A", new_act: "IN-ACT-2023-45", new_sec: "196", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "295A", new_act: "IN-ACT-2023-45", new_sec: "299", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "299", new_act: "IN-ACT-2023-45", new_sec: "100", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "300", new_act: "IN-ACT-2023-45", new_sec: "101", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "302", new_act: "IN-ACT-2023-45", new_sec: "103", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "303", new_act: "IN-ACT-2023-45", new_sec: "104", new_subsec: None, note: Some("IPC 303 struck down in Mithu v. State of Punjab (1983) 2 SCC 277") },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "304", new_act: "IN-ACT-2023-45", new_sec: "105", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "304A", new_act: "IN-ACT-2023-45", new_sec: "106", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "304B", new_act: "IN-ACT-2023-45", new_sec: "80", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "306", new_act: "IN-ACT-2023-45", new_sec: "108", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "307", new_act: "IN-ACT-2023-45", new_sec: "109", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "309", new_act: "IN-ACT-2023-45", new_sec: "226", new_subsec: None, note: Some("General attempt to commit suicide omitted; BNS 226 covers attempt to compel public servant") },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "323", new_act: "IN-ACT-2023-45", new_sec: "115", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "324", new_act: "IN-ACT-2023-45", new_sec: "118", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "325", new_act: "IN-ACT-2023-45", new_sec: "117", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "326", new_act: "IN-ACT-2023-45", new_sec: "118", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "354", new_act: "IN-ACT-2023-45", new_sec: "74", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "354A", new_act: "IN-ACT-2023-45", new_sec: "75", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "354B", new_act: "IN-ACT-2023-45", new_sec: "76", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "354C", new_act: "IN-ACT-2023-45", new_sec: "77", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "354D", new_act: "IN-ACT-2023-45", new_sec: "78", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "363", new_act: "IN-ACT-2023-45", new_sec: "137", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "364A", new_act: "IN-ACT-2023-45", new_sec: "140", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "375", new_act: "IN-ACT-2023-45", new_sec: "63", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "376", new_act: "IN-ACT-2023-45", new_sec: "64", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "376D", new_act: "IN-ACT-2023-45", new_sec: "70", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "378", new_act: "IN-ACT-2023-45", new_sec: "303", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "379", new_act: "IN-ACT-2023-45", new_sec: "303", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "380", new_act: "IN-ACT-2023-45", new_sec: "305", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "383", new_act: "IN-ACT-2023-45", new_sec: "308", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "384", new_act: "IN-ACT-2023-45", new_sec: "308", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "390", new_act: "IN-ACT-2023-45", new_sec: "309", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "392", new_act: "IN-ACT-2023-45", new_sec: "309", new_subsec: Some("4"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "395", new_act: "IN-ACT-2023-45", new_sec: "310", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "403", new_act: "IN-ACT-2023-45", new_sec: "314", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "405", new_act: "IN-ACT-2023-45", new_sec: "316", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "406", new_act: "IN-ACT-2023-45", new_sec: "316", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "409", new_act: "IN-ACT-2023-45", new_sec: "316", new_subsec: Some("5"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "415", new_act: "IN-ACT-2023-45", new_sec: "318", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "417", new_act: "IN-ACT-2023-45", new_sec: "318", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "420", new_act: "IN-ACT-2023-45", new_sec: "318", new_subsec: Some("4"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "441", new_act: "IN-ACT-2023-45", new_sec: "329", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "447", new_act: "IN-ACT-2023-45", new_sec: "329", new_subsec: Some("3"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "448", new_act: "IN-ACT-2023-45", new_sec: "329", new_subsec: Some("4"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "463", new_act: "IN-ACT-2023-45", new_sec: "336", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "465", new_act: "IN-ACT-2023-45", new_sec: "336", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "467", new_act: "IN-ACT-2023-45", new_sec: "338", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "468", new_act: "IN-ACT-2023-45", new_sec: "336", new_subsec: Some("3"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "471", new_act: "IN-ACT-2023-45", new_sec: "340", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "494", new_act: "IN-ACT-2023-45", new_sec: "82", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "498A", new_act: "IN-ACT-2023-45", new_sec: "85", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "499", new_act: "IN-ACT-2023-45", new_sec: "356", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "500", new_act: "IN-ACT-2023-45", new_sec: "356", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "503", new_act: "IN-ACT-2023-45", new_sec: "351", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "504", new_act: "IN-ACT-2023-45", new_sec: "352", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "506", new_act: "IN-ACT-2023-45", new_sec: "351", new_subsec: Some("2"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "509", new_act: "IN-ACT-2023-45", new_sec: "79", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1860-45", old_sec: "511", new_act: "IN-ACT-2023-45", new_sec: "62", new_subsec: None, note: None },

    // CrPC (1973) -> BNSS (2023)
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "41", new_act: "IN-ACT-2023-46", new_sec: "35", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "41A", new_act: "IN-ACT-2023-46", new_sec: "35", new_subsec: Some("3"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "50", new_act: "IN-ACT-2023-46", new_sec: "47", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "57", new_act: "IN-ACT-2023-46", new_sec: "58", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "70", new_act: "IN-ACT-2023-46", new_sec: "72", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "82", new_act: "IN-ACT-2023-46", new_sec: "84", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "91", new_act: "IN-ACT-2023-46", new_sec: "94", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "125", new_act: "IN-ACT-2023-46", new_sec: "144", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "144", new_act: "IN-ACT-2023-46", new_sec: "163", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "154", new_act: "IN-ACT-2023-46", new_sec: "173", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "156", new_act: "IN-ACT-2023-46", new_sec: "175", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "161", new_act: "IN-ACT-2023-46", new_sec: "180", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "164", new_act: "IN-ACT-2023-46", new_sec: "183", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "167", new_act: "IN-ACT-2023-46", new_sec: "187", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "173", new_act: "IN-ACT-2023-46", new_sec: "193", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "190", new_act: "IN-ACT-2023-46", new_sec: "210", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "197", new_act: "IN-ACT-2023-46", new_sec: "218", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "200", new_act: "IN-ACT-2023-46", new_sec: "223", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "202", new_act: "IN-ACT-2023-46", new_sec: "225", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "227", new_act: "IN-ACT-2023-46", new_sec: "250", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "239", new_act: "IN-ACT-2023-46", new_sec: "262", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "313", new_act: "IN-ACT-2023-46", new_sec: "351", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "319", new_act: "IN-ACT-2023-46", new_sec: "358", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "320", new_act: "IN-ACT-2023-46", new_sec: "359", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "357A", new_act: "IN-ACT-2023-46", new_sec: "396", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "374", new_act: "IN-ACT-2023-46", new_sec: "415", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "389", new_act: "IN-ACT-2023-46", new_sec: "430", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "397", new_act: "IN-ACT-2023-46", new_sec: "438", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "401", new_act: "IN-ACT-2023-46", new_sec: "442", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "436", new_act: "IN-ACT-2023-46", new_sec: "478", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "437", new_act: "IN-ACT-2023-46", new_sec: "480", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "438", new_act: "IN-ACT-2023-46", new_sec: "482", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "439", new_act: "IN-ACT-2023-46", new_sec: "483", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "468", new_act: "IN-ACT-2023-46", new_sec: "514", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1974-02", old_sec: "482", new_act: "IN-ACT-2023-46", new_sec: "528", new_subsec: None, note: None },

    // Indian Evidence Act (1872) -> Bharatiya Sakshya Adhiniyam (2023)
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "3", new_act: "IN-ACT-2023-47", new_sec: "2", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "8", new_act: "IN-ACT-2023-47", new_sec: "6", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "17", new_act: "IN-ACT-2023-47", new_sec: "15", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "24", new_act: "IN-ACT-2023-47", new_sec: "22", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "25", new_act: "IN-ACT-2023-47", new_sec: "23", new_subsec: Some("1"), note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "27", new_act: "IN-ACT-2023-47", new_sec: "23", new_subsec: Some("2"), note: Some("Proviso to BSA 23(2)") },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "32", new_act: "IN-ACT-2023-47", new_sec: "26", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "45", new_act: "IN-ACT-2023-47", new_sec: "39", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "65B", new_act: "IN-ACT-2023-47", new_sec: "63", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "101", new_act: "IN-ACT-2023-47", new_sec: "104", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "112", new_act: "IN-ACT-2023-47", new_sec: "116", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "113B", new_act: "IN-ACT-2023-47", new_sec: "118", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "114", new_act: "IN-ACT-2023-47", new_sec: "119", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "115", new_act: "IN-ACT-2023-47", new_sec: "121", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "133", new_act: "IN-ACT-2023-47", new_sec: "138", new_subsec: None, note: None },
    ConcordanceEntry { old_act: "IN-ACT-1872-01", old_sec: "145", new_act: "IN-ACT-2023-47", new_sec: "148", new_subsec: None, note: None },
];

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
        aliases.insert("evidence act", "IN-ACT-1872-01");
        aliases.insert("indian evidence act", "IN-ACT-1872-01");

        // Constitution
        aliases.insert("constitution", "IN-CONSTITUTION-1950");
        aliases.insert("constitution of india", "IN-CONSTITUTION-1950");
        aliases.insert("coi", "IN-CONSTITUTION-1950");

        // Commercial, Banking, Insolvency & Technology legislation
        aliases.insert("dpdp", "IN-ACT-2023-22");
        aliases.insert("dpdp act", "IN-ACT-2023-22");
        aliases.insert("digital personal data protection", "IN-ACT-2023-22");
        aliases.insert("it act", "IN-ACT-2000-21");
        aliases.insert("information technology act", "IN-ACT-2000-21");
        aliases.insert("companies act", "IN-ACT-2013-18");
        aliases.insert("ni act", "IN-ACT-1881-26");
        aliases.insert("negotiable instruments act", "IN-ACT-1881-26");
        aliases.insert("ibc", "IN-ACT-2016-31");
        aliases.insert("insolvency and bankruptcy code", "IN-ACT-2016-31");
        aliases.insert("cgst", "IN-ACT-2017-12");
        aliases.insert("cgst act", "IN-ACT-2017-12");
        aliases.insert("sebi act", "IN-ACT-1992-15");
        aliases.insert("fema", "IN-ACT-1999-42");
        aliases.insert("pmla", "IN-ACT-2003-15");
        aliases.insert("rera", "IN-ACT-2016-16");

        // Common civil & special statutes
        aliases.insert("cpc", "IN-ACT-1908-05");
        aliases.insert("code of civil procedure", "IN-ACT-1908-05");
        aliases.insert("contract act", "IN-ACT-1872-09");
        aliases.insert("indian contract act", "IN-ACT-1872-09");
        aliases.insert("ica", "IN-ACT-1872-09");
        aliases.insert("tpa", "IN-ACT-1882-04");
        aliases.insert("transfer of property act", "IN-ACT-1882-04");
        aliases.insert("specific relief act", "IN-ACT-1963-47");
        aliases.insert("sra", "IN-ACT-1963-47");
        aliases.insert("arbitration act", "IN-ACT-1996-26");
        aliases.insert("arbitration and conciliation act", "IN-ACT-1996-26");
        aliases.insert("limitation act", "IN-ACT-1963-36");
        aliases.insert("hma", "IN-ACT-1955-25");
        aliases.insert("hindu marriage act", "IN-ACT-1955-25");
        aliases.insert("consumer protection act", "IN-ACT-2019-35");
        aliases.insert("cpa", "IN-ACT-2019-35");
        aliases.insert("pocso", "IN-ACT-2012-32");
        aliases.insert("ndps", "IN-ACT-1985-61");
        aliases.insert("rti", "IN-ACT-2005-22");
        aliases.insert("rti act", "IN-ACT-2005-22");
        aliases.insert("motor vehicles act", "IN-ACT-1988-59");
        aliases.insert("mv act", "IN-ACT-1988-59");
        aliases.insert("posh", "IN-ACT-2013-14");
        aliases.insert("posh act", "IN-ACT-2013-14");
        aliases.insert("sexual harassment of women at workplace", "IN-ACT-2013-14");
        aliases.insert("pwdv", "IN-ACT-2005-43");
        aliases.insert("pwdv act", "IN-ACT-2005-43");
        aliases.insert("domestic violence act", "IN-ACT-2005-43");
        aliases.insert("arb", "IN-ACT-1996-26");

        // Map canonical short IDs to actual knowledge-base/central-acts/ directory slugs
        let mut act_slugs = HashMap::new();
        act_slugs.insert("IN-ACT-1860-45", "in-act-1860-indian-penal-code-1860");
        act_slugs.insert("IN-ACT-1974-02", "in-act-1974-code-of-criminal-procedure-1973");
        act_slugs.insert("IN-ACT-1872-01", "in-act-1872-indian-evidence-act-1872");
        act_slugs.insert("IN-CONSTITUTION-1950", "in-act-1950-constitution-of-india");
        act_slugs.insert("IN-ACT-2023-45", "in-act-2023-bharatiya-nyaya-sanhita-2023");
        act_slugs.insert("IN-ACT-2023-46", "in-act-2023-bharatiya-nagarik-suraksha-sanhita-2023");
        act_slugs.insert("IN-ACT-2023-47", "in-act-2023-bharatiya-sakshya-adhiniyam-2023");
        act_slugs.insert("IN-ACT-2023-22", "in-act-2023-digital-personal-data-protection-act-2023");
        act_slugs.insert("IN-ACT-2000-21", "in-act-2000-information-technology-act-2000");
        act_slugs.insert("IN-ACT-2013-18", "in-act-2013-companies-act-2013");
        act_slugs.insert("IN-ACT-1881-26", "in-act-1881-negotiable-instruments-act-1881");
        act_slugs.insert("IN-ACT-2016-31", "in-act-2016-insolvency-and-bankruptcy-code-2016");
        act_slugs.insert("IN-ACT-2017-12", "in-act-2017-central-goods-and-services-tax-act-2017");
        act_slugs.insert("IN-ACT-1992-15", "in-act-1992-securities-and-exchange-board-of-india-act-1992");
        act_slugs.insert("IN-ACT-1999-42", "in-act-1999-foreign-exchange-management-act-1999");
        act_slugs.insert("IN-ACT-2003-15", "in-act-2003-prevention-of-money-laundering-act-2002");
        act_slugs.insert("IN-ACT-2016-16", "in-act-2016-real-estate-regulation-and-development-act-2016");
        act_slugs.insert("IN-ACT-1908-05", "in-act-1908-code-of-civil-procedure-1908");
        act_slugs.insert("IN-ACT-1872-09", "in-act-1872-indian-contract-act-1872");
        act_slugs.insert("IN-ACT-1882-04", "in-act-1882-transfer-of-property-act-1882");
        act_slugs.insert("IN-ACT-1963-47", "in-act-1963-specific-relief-act-1963");
        act_slugs.insert("IN-ACT-1996-26", "in-act-1996-arbitration-and-conciliation-act-1996");
        act_slugs.insert("IN-ACT-1963-36", "in-act-1963-limitation-act-1963");
        act_slugs.insert("IN-ACT-1955-25", "in-act-1955-hindu-marriage-act-1955");
        act_slugs.insert("IN-ACT-2019-35", "in-act-2019-consumer-protection-act-2019");
        act_slugs.insert("IN-ACT-2012-32", "in-act-2012-protection-of-children-from-sexual-offences-act-2012");
        act_slugs.insert("IN-ACT-1985-61", "in-act-1985-narcotic-drugs-and-psychotropic-substances-act-1985");
        act_slugs.insert("IN-ACT-2005-22", "in-act-2005-right-to-information-act-2005");
        act_slugs.insert("IN-ACT-1988-59", "in-act-1988-motor-vehicles-act-1988");
        act_slugs.insert("IN-ACT-2013-14", "in-act-2013-sexual-harassment-of-women-at-workplace-prevention-prohibition-and-redressal-act-2013");
        act_slugs.insert("IN-ACT-2005-43", "in-act-2005-protection-of-women-from-domestic-violence-act-2005");

        let mut act_names = HashMap::new();
        act_names.insert("IN-ACT-1860-45", "Indian Penal Code, 1860");
        act_names.insert("IN-ACT-1974-02", "Code of Criminal Procedure, 1973");
        act_names.insert("IN-ACT-1872-01", "Indian Evidence Act, 1872");
        act_names.insert("IN-CONSTITUTION-1950", "Constitution of India, 1950");
        act_names.insert("IN-ACT-2023-45", "Bharatiya Nyaya Sanhita, 2023");
        act_names.insert("IN-ACT-2023-46", "Bharatiya Nagarik Suraksha Sanhita, 2023");
        act_names.insert("IN-ACT-2023-47", "Bharatiya Sakshya Adhiniyam, 2023");
        act_names.insert("IN-ACT-2023-22", "Digital Personal Data Protection Act, 2023");
        act_names.insert("IN-ACT-2000-21", "Information Technology Act, 2000");
        act_names.insert("IN-ACT-2013-18", "Companies Act, 2013");
        act_names.insert("IN-ACT-1881-26", "Negotiable Instruments Act, 1881");
        act_names.insert("IN-ACT-2016-31", "Insolvency and Bankruptcy Code, 2016");
        act_names.insert("IN-ACT-1908-05", "Code of Civil Procedure, 1908");
        act_names.insert("IN-ACT-1872-09", "Indian Contract Act, 1872");
        act_names.insert("IN-ACT-1882-04", "Transfer of Property Act, 1882");
        act_names.insert("IN-ACT-1963-47", "Specific Relief Act, 1963");
        act_names.insert("IN-ACT-1996-26", "Arbitration and Conciliation Act, 1996");

        // Pattern 1: "Section 420 IPC", "u/s 420 IPC", "S. 318(4) of BNS", "Sec 498-A IPC", "Sec. 138 NI Act, 1881", "302 I.P.C."
        let prefix_regex = Regex::new(
            r"(?i)^(?:(?:u/s|under\s+section|section|sec|s)\.?\s*)?(\d+)(?:-?([A-Z]{1,2}))?(?:\((\d+)\))?(?:\s*(?:of|under|,)?\s*(?:the)?\s*([a-zA-Z.\s,0-9()\-]+))$"
        ).expect("Valid prefix citation regex");

        // Pattern 2: "BNS 318(4)", "IPC 420", "IPC 498-A", "NI Act 138", "Indian Contract Act, 1872 10", "Real Estate (Regulation and Development) Act, 2016 18"
        let statute_first_regex = Regex::new(
            r"(?i)^([a-zA-Z.\s(),\-]+?(?:,?\s*\d{4})?)\s+(?:u/s\s+|Section\s+|Sec\.?\s*|S\.?\s*)?(\d+)(?:-?([A-Z]{1,2}))?(?:\((\d+)\))?$"
        ).expect("Valid statute-first citation regex");

        // Pattern 3: "Article 21", "Art. 21 Constitution", "Art 14"
        let article_regex = Regex::new(
            r"(?i)^(?:Article|Art)\.?\s*(\d+[A-Z]?)(?:\((\d+)\))?(?:\s*(?:of|under)?\s*(?:the)?\s*([a-zA-Z\s]+))?$"
        ).expect("Valid article citation regex");

        // Pattern 4: "Order 39 Rule 1 CPC" / "O. 7 R. 11 CPC"
        let order_rule_regex = Regex::new(
            r"(?i)^(?:Order|O)\.?\s*([IVXLCDM\d]+)\s*(?:Rule|R)\.?\s*(\d+[A-Z]?)(?:\s*(?:of|under)?\s*(?:the)?\s*([a-zA-Z\s]+))?$"
        ).expect("Valid order/rule citation regex");

        let mut resolver = Self {
            prefix_regex,
            statute_first_regex,
            article_regex,
            order_rule_regex,
            aliases,
            act_slugs,
            act_names,
            dynamic_aliases: HashMap::new(),
            dynamic_slugs: HashMap::new(),
        };
        // Generically derive normalized Act title aliases from every known slug in `act_slugs`
        // (e.g. "in-act-2016-real-estate-regulation-and-development-act-2016" -> "real estate regulation and development act").
        let slug_entries: Vec<(String, String)> = resolver
            .act_slugs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        for (act_id, slug) in slug_entries {
            let mut name = slug.as_str();
            if let Some(rest) = name.strip_prefix("in-act-") {
                if rest.len() > 5 && rest.as_bytes()[4] == b'-' && rest[..4].chars().all(|c| c.is_ascii_digit()) {
                    name = &rest[5..];
                }
            }
            let cleaned = Self::clean_statute_name(&name.replace('-', " "));
            if cleaned.len() >= 6 && !resolver.aliases.contains_key(cleaned.as_str()) {
                resolver.dynamic_aliases.insert(cleaned, act_id);
            }
        }
        resolver
    }

    /// Dynamically register all Act IDs from `statutes.db` so every ingested Act resolves
    /// without maintaining a hand-coded alias list.
    pub fn load_corpus_aliases(&mut self, conn: &rusqlite::Connection) -> usize {
        let mut count = 0usize;
        let Ok(mut stmt) = conn.prepare("SELECT DISTINCT act_id FROM statutes") else {
            return 0;
        };
        let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) else {
            return 0;
        };
        for act_id in rows.flatten() {
            let slug = act_id.to_lowercase().replace('_', "-");
            let mut name = slug.as_str();
            if let Some(rest) = name.strip_prefix("in-act-") {
                // Strip leading 4-digit year segment e.g. "1958-delhi-rent-control-act-1958"
                name = if rest.len() > 5 && rest.as_bytes()[4] == b'-' && rest[..4].chars().all(|c| c.is_ascii_digit()) {
                    &rest[5..]
                } else {
                    rest
                };
            }
            let cleaned = Self::clean_statute_name(&name.replace('-', " "));
            if cleaned.len() >= 6 && !self.dynamic_aliases.contains_key(&cleaned) {
                self.dynamic_aliases.insert(cleaned, act_id.clone());
                self.dynamic_slugs.insert(act_id, slug);
                count += 1;
            }
        }
        count
    }

    pub fn resolve(&self, query: &str) -> Option<CitationMatch> {
        let query_clean = query.trim();

        // Pattern 3: Constitutional Articles ("Art. 21", "Article 14 of Constitution")
        if let Some(caps) = self.article_regex.captures(query_clean) {
            let art_num = caps.get(1)?.as_str().to_uppercase();
            let sub = caps.get(2).map(|m| m.as_str().to_string());
            let act_raw = caps.get(3).map(|m| m.as_str().trim().to_lowercase());
            let act_id = match act_raw.as_deref() {
                None | Some("") => "IN-CONSTITUTION-1950",
                Some(raw) => self.find_act_id(raw).unwrap_or("IN-CONSTITUTION-1950"),
            };
            return Some(self.build_match(act_id, art_num, sub));
        }

        // Pattern 4: CPC Order / Rule ("Order 39 Rule 1 CPC", "O. 7 R. 11 CPC")
        if let Some(caps) = self.order_rule_regex.captures(query_clean) {
            let order = caps.get(1)?.as_str().to_uppercase();
            let rule = caps.get(2)?.as_str().to_uppercase();
            let act_raw = caps.get(3).map(|m| m.as_str().trim().to_lowercase());
            let act_id = match act_raw.as_deref() {
                None | Some("") => "IN-ACT-1908-05",
                Some(raw) => self.find_act_id(raw).unwrap_or("IN-ACT-1908-05"),
            };
            return Some(self.build_match(act_id, format!("O{}R{}", order, rule), None));
        }

        // Pattern 1: Section first ("Sec 420 IPC", "u/s 498-A IPC")
        if let Some(caps) = self.prefix_regex.captures(query_clean) {
            let mut sec_num = caps.get(1)?.as_str().to_string();
            if let Some(suffix) = caps.get(2) {
                sec_num.push_str(&suffix.as_str().to_uppercase());
            }
            let subsection = caps.get(3).map(|m| m.as_str().to_string());
            if let Some(statute_match) = caps.get(4) {
                let statute_raw = Self::clean_statute_name(statute_match.as_str());
                if let Some(act_id) = self.find_act_id(&statute_raw) {
                    return Some(self.build_match(act_id, sec_num, subsection));
                }
            }
        }

        // Pattern 2: Statute first ("BNS 318(4)", "IPC 420")
        if let Some(caps) = self.statute_first_regex.captures(query_clean) {
            let statute_raw = Self::clean_statute_name(caps.get(1)?.as_str());
            let mut sec_num = caps.get(2)?.as_str().to_string();
            if let Some(suffix) = caps.get(3) {
                sec_num.push_str(&suffix.as_str().to_uppercase());
            }
            let subsection = caps.get(4).map(|m| m.as_str().to_string());

            if let Some(act_id) = self.find_act_id(&statute_raw) {
                return Some(self.build_match(act_id, sec_num, subsection));
            }
        }

        None
    }

    /// Maps an alias or short Act ID (e.g. "bns", "IN-ACT-2023-45") to its directory slug if known
    pub fn resolve_act_slug(&self, act_id_or_alias: &str) -> String {
        let trimmed = act_id_or_alias.trim();
        let upper = trimmed.to_uppercase();
        if let Some(slug) = self.act_slugs.get(upper.as_str()) {
            return (*slug).to_string();
        }
        let lower = trimmed.to_lowercase();
        if let Some(canonical_act_id) = self.find_act_id(&lower) {
            if let Some(slug) = self.act_slugs.get(canonical_act_id) {
                return (*slug).to_string();
            }
            if let Some(slug) = self.dynamic_slugs.get(canonical_act_id) {
                return slug.clone();
            }
        }
        lower.replace('_', "-")
    }

    /// Maps an alias or short Act ID to the corpus `act_id` stored in `statutes.db`
    pub fn resolve_corpus_act_id(&self, act_id_or_alias: &str) -> String {
        let slug = self.resolve_act_slug(act_id_or_alias);
        if slug.starts_with("in-act-") {
            format!("IN-ACT-{}", &slug["in-act-".len()..])
        } else {
            act_id_or_alias.to_string()
        }
    }

    fn clean_statute_name(raw: &str) -> String {
        let lower = raw
            .trim()
            .to_lowercase()
            .replace('.', "")
            .replace(['(', ')', '-'], " ");
        // Strip trailing ", 1881" or " 2023"
        let stripped = lower.split(',').next().unwrap_or(&lower).trim();
        stripped
            .trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace())
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn find_act_id(&self, raw: &str) -> Option<&str> {
        if let Some(id) = self.aliases.get(raw) {
            return Some(id);
        }
        if let Some(id) = self.dynamic_aliases.get(raw) {
            return Some(id.as_str());
        }
        // Prefer longest matching alias to avoid "it" / "cpa" substring false positives
        let mut best: Option<(&str, &str)> = None;
        for (alias, act_id) in &self.aliases {
            if raw == *alias || raw.contains(alias) {
                if best.map_or(true, |(b_alias, _)| alias.len() > b_alias.len()) {
                    best = Some((*alias, *act_id));
                }
            }
        }
        for (alias, act_id) in &self.dynamic_aliases {
            if raw == alias.as_str() || raw.contains(alias.as_str()) {
                if best.map_or(true, |(b_alias, _)| alias.len() > b_alias.len()) {
                    best = Some((alias.as_str(), act_id.as_str()));
                }
            }
        }
        best.map(|(_, id)| id)
    }

    fn section_relative_path(&self, act_id: &str, sec_num: &str) -> String {
        let act_slug = self
            .act_slugs
            .get(act_id)
            .copied()
            .or_else(|| self.dynamic_slugs.get(act_id).map(String::as_str))
            .unwrap_or(act_id);
        let slug_lower = act_slug.to_lowercase().replace('_', "-");
        format!("central-acts/{}/sections/sec-{}.md", slug_lower, sec_num.to_lowercase())
    }

    fn is_repealed_act(act_id: &str) -> bool {
        matches!(act_id, "IN-ACT-1860-45" | "IN-ACT-1974-02" | "IN-ACT-1872-01")
    }

    fn struck_down_info(act_id: &str, sec_num: &str) -> (bool, Option<&'static str>, Option<&'static str>) {
        match (act_id, sec_num) {
            ("IN-ACT-2000-21", "66A") => (
                true,
                Some("struck_down"),
                Some("Struck down in full as unconstitutional under Article 19(1)(a) in Shreya Singhal v. Union of India, (2015) 5 SCC 1."),
            ),
            ("IN-ACT-1860-45", "303") => (
                true,
                Some("struck_down"),
                Some("Mandatory death sentence struck down in Mithu v. State of Punjab, (1983) 2 SCC 277."),
            ),
            ("IN-ACT-1860-45", "497") => (
                true,
                Some("struck_down"),
                Some("Adultery offence struck down as unconstitutional in Joseph Shine v. Union of India, (2019) 3 SCC 39; omitted in BNS."),
            ),
            ("IN-ACT-1860-45", "377") => (
                true,
                Some("partially_struck_down"),
                Some("Partially struck down (decriminalized consensual adult same-sex acts) in Navtej Singh Johar v. Union of India, (2018) 10 SCC 1; omitted in BNS."),
            ),
            ("IN-ACT-1860-45", "124A") => (
                false,
                Some("repealed"),
                Some("Proceedings stayed by Supreme Court in S.G. Vombatkere v. Union of India (2022); IPC repealed and replaced with BNS Section 152."),
            ),
            _ => (false, None, None),
        }
    }

    fn build_match(&self, act_id: &str, sec_num: String, subsection: Option<String>) -> CitationMatch {
        let canonical_id = format!("{}-SEC-{}", act_id, sec_num);
        let relative_path = self.section_relative_path(act_id, &sec_num);
        let repealed = Self::is_repealed_act(act_id);
        let (struck_down, override_status, struck_down_note) = Self::struck_down_info(act_id, &sec_num);

        let status = if let Some(s) = override_status {
            s.to_string()
        } else if repealed {
            "repealed".to_string()
        } else {
            "in_force".to_string()
        };

        let mut successor_citations = Vec::new();
        let mut predecessor_citations = Vec::new();

        // Forward lookup: repealed IPC/CrPC/IEA -> BNS/BNSS/BSA
        for entry in CONCORDANCE_TABLE {
            if entry.old_act == act_id && entry.old_sec.eq_ignore_ascii_case(&sec_num) {
                let target_sub = entry.new_subsec.map(|s| s.to_string()).or_else(|| subsection.clone());
                let target_cit = format!(
                    "{}{}",
                    entry.new_sec,
                    target_sub.as_deref().map(|s| format!("({})", s)).unwrap_or_default()
                );
                successor_citations.push(ConcordanceTarget {
                    act_id: entry.new_act.to_string(),
                    act_name: self.act_names.get(entry.new_act).copied().unwrap_or(entry.new_act).to_string(),
                    section_number: entry.new_sec.to_string(),
                    subsection: target_sub,
                    citation: target_cit,
                    canonical_id: format!("{}-SEC-{}", entry.new_act, entry.new_sec),
                    relative_path: self.section_relative_path(entry.new_act, entry.new_sec),
                    note: entry.note.map(|n| n.to_string()),
                });
            }
            // Reverse lookup: BNS/BNSS/BSA -> IPC/CrPC/IEA
            if entry.new_act == act_id && entry.new_sec.eq_ignore_ascii_case(&sec_num) {
                let matches_sub = match (&subsection, entry.new_subsec) {
                    (Some(q_sub), Some(e_sub)) => q_sub == e_sub,
                    (None, _) => true,
                    (Some(_), None) => true,
                };
                if matches_sub {
                    predecessor_citations.push(ConcordanceTarget {
                        act_id: entry.old_act.to_string(),
                        act_name: self.act_names.get(entry.old_act).copied().unwrap_or(entry.old_act).to_string(),
                        section_number: entry.old_sec.to_string(),
                        subsection: None,
                        citation: entry.old_sec.to_string(),
                        canonical_id: format!("{}-SEC-{}", entry.old_act, entry.old_sec),
                        relative_path: self.section_relative_path(entry.old_act, entry.old_sec),
                        note: entry.note.map(|n| n.to_string()),
                    });
                }
            }
        }

        let citation = format!(
            "{}{}",
            sec_num,
            subsection.as_deref().map(|s| format!("({})", s)).unwrap_or_default()
        );

        CitationMatch {
            canonical_id,
            act_id: act_id.to_string(),
            section_number: sec_num,
            subsection,
            citation,
            relative_path,
            status,
            repealed,
            struck_down,
            struck_down_note: struck_down_note.map(|s| s.to_string()),
            successor_citations,
            predecessor_citations,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ipc_420_resolves_to_bns_318_4_and_repealed() {
        let resolver = CitationResolver::new();
        let m = resolver.resolve("IPC 420").expect("should resolve IPC 420");
        assert_eq!(m.canonical_id, "IN-ACT-1860-45-SEC-420");
        assert!(m.repealed);
        assert_eq!(m.status, "repealed");
        assert_eq!(m.successor_citations.len(), 1);
        assert_eq!(m.successor_citations[0].act_id, "IN-ACT-2023-45");
        assert_eq!(m.successor_citations[0].section_number, "318");
        assert_eq!(m.successor_citations[0].subsection.as_deref(), Some("4"));
    }

    #[test]
    fn test_struck_down_provisions() {
        let resolver = CitationResolver::new();
        let m1 = resolver.resolve("Section 66A IT Act").expect("should resolve 66A");
        assert!(m1.struck_down);
        assert_eq!(m1.status, "struck_down");

        let m2 = resolver.resolve("IPC 497").expect("should resolve 497");
        assert!(m2.struck_down);
        assert!(m2.repealed);
    }

    #[test]
    fn test_expanded_aliases_and_formats() {
        let resolver = CitationResolver::new();
        assert_eq!(resolver.resolve("u/s 138 NI Act, 1881").unwrap().section_number, "138");
        assert_eq!(resolver.resolve("S. 498-A IPC").unwrap().successor_citations[0].section_number, "85");
        assert_eq!(resolver.resolve("Art. 21 Constitution").unwrap().act_id, "IN-CONSTITUTION-1950");
        assert_eq!(resolver.resolve("Order 39 Rule 1 CPC").unwrap().section_number, "O39R1");
    }

    #[test]
    fn test_generic_natural_citations_with_year_and_parens() {
        let resolver = CitationResolver::new();
        assert_eq!(resolver.resolve("Indian Contract Act, 1872 10").unwrap().act_id, "IN-ACT-1872-09");
        assert_eq!(resolver.resolve("Section 10 Indian Contract Act, 1872").unwrap().section_number, "10");
        assert_eq!(resolver.resolve("Information Technology Act, 2000 43A").unwrap().act_id, "IN-ACT-2000-21");
        assert_eq!(resolver.resolve("Companies Act, 2013 166").unwrap().act_id, "IN-ACT-2013-18");
        assert_eq!(resolver.resolve("Insolvency and Bankruptcy Code, 2016 7").unwrap().act_id, "IN-ACT-2016-31");
        assert_eq!(resolver.resolve("Arbitration and Conciliation Act, 1996 34").unwrap().act_id, "IN-ACT-1996-26");
        assert_eq!(
            resolver.resolve("Real Estate (Regulation and Development) Act, 2016 18").unwrap().act_id,
            "IN-ACT-2016-16"
        );
        assert_eq!(
            resolver.resolve("Section 18 Real Estate (Regulation and Development) Act, 2016").unwrap().section_number,
            "18"
        );
    }
}
