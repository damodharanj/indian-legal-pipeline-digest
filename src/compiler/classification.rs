use crate::schema::SectionClassification;

/// Returns Schedule I (BNSS 2023 / CrPC 1973) classification for criminal offences
/// and known special statutes. Returns `None` fields for civil/non-offence provisions.
pub fn classify_section(act_id: &str, section_number: &str, body_text: &str) -> SectionClassification {
    let act_lower = act_id.to_lowercase();
    let sec = section_number.trim().to_uppercase();

    // Bharatiya Nyaya Sanhita, 2023 (BNSS First Schedule)
    if act_lower.contains("bharatiya-nyaya-sanhita") || act_lower == "in-act-2023-45" {
        if let Some(c) = classify_bns(&sec) {
            return c;
        }
        return infer_from_punishment_text(body_text);
    }

    // Indian Penal Code, 1860 (CrPC First Schedule)
    if act_lower.contains("indian-penal-code") || act_lower == "in-act-1860-45" {
        if let Some(c) = classify_ipc(&sec) {
            return c;
        }
        return infer_from_punishment_text(body_text);
    }

    // Negotiable Instruments Act, 1881
    if act_lower.contains("negotiable-instruments") && sec == "138" {
        return SectionClassification {
            cognizable: Some(false),
            bailable: Some(true),
            compoundable: Some(true),
            triable_by: Some("Magistrate of the first class".to_string()),
        };
    }

    SectionClassification::default()
}

fn entry(cog: bool, bail: bool, comp: bool, court: &str) -> SectionClassification {
    SectionClassification {
        cognizable: Some(cog),
        bailable: Some(bail),
        compoundable: Some(comp),
        triable_by: Some(court.to_string()),
    }
}

fn classify_bns(sec: &str) -> Option<SectionClassification> {
    match sec {
        // Offences against the State & Public Tranquillity
        "147" | "148" | "152" => Some(entry(true, false, false, "Court of Session")),
        "189" | "190" | "191" => Some(entry(true, true, false, "Any Magistrate")),
        "196" | "197" => Some(entry(true, false, false, "Magistrate of the first class")),
        "299" => Some(entry(true, false, false, "Magistrate of the first class")),

        // Offences against Women & Children
        "64" | "65" | "66" | "67" | "68" | "69" | "70" | "71" => Some(entry(true, false, false, "Court of Session")),
        "72" => Some(entry(true, true, false, "Any Magistrate")),
        "74" => Some(entry(true, false, false, "Any Magistrate")),
        "75" | "76" | "77" | "78" => Some(entry(true, true, false, "Any Magistrate")),
        "79" => Some(entry(true, true, true, "Any Magistrate")),
        "80" => Some(entry(true, false, false, "Court of Session")),
        "82" => Some(entry(false, true, true, "Magistrate of the first class")),
        "85" | "86" => Some(entry(true, false, false, "Magistrate of the first class")),

        // Offences affecting Human Body
        "103" | "104" | "105" => Some(entry(true, false, false, "Court of Session")),
        "106" => Some(entry(true, true, false, "Magistrate of the first class")),
        "108" | "109" => Some(entry(true, false, false, "Court of Session")),
        "115" => Some(entry(false, true, true, "Any Magistrate")),
        "117" => Some(entry(true, true, true, "Any Magistrate")),
        "118" => Some(entry(true, false, false, "Magistrate of the first class")),
        "137" => Some(entry(true, true, false, "Magistrate of the first class")),
        "140" => Some(entry(true, false, false, "Court of Session")),

        // Offences against Property
        "303" | "304" | "305" => Some(entry(true, false, false, "Any Magistrate")),
        "308" => Some(entry(true, false, false, "Magistrate of the first class")),
        "309" | "310" => Some(entry(true, false, false, "Court of Session")),
        "314" => Some(entry(false, true, true, "Any Magistrate")),
        "316" => Some(entry(true, false, false, "Magistrate of the first class")),
        "318" => Some(entry(true, false, false, "Magistrate of the first class")),
        "329" => Some(entry(true, true, true, "Any Magistrate")),
        "336" | "338" | "340" => Some(entry(true, false, false, "Magistrate of the first class")),

        // Criminal Intimidation & Defamation
        "351" | "352" => Some(entry(false, true, true, "Any Magistrate")),
        "356" => Some(entry(false, true, true, "Magistrate of the first class")),
        _ => None,
    }
}

fn classify_ipc(sec: &str) -> Option<SectionClassification> {
    match sec {
        "124A" | "153A" | "295A" => Some(entry(true, false, false, "Court of Session")),
        "143" | "147" | "148" => Some(entry(true, true, false, "Any Magistrate")),
        "302" | "303" | "304" | "304B" | "306" | "307" => Some(entry(true, false, false, "Court of Session")),
        "304A" => Some(entry(true, true, false, "Magistrate of the first class")),
        "323" => Some(entry(false, true, true, "Any Magistrate")),
        "324" | "325" => Some(entry(true, true, true, "Any Magistrate")),
        "326" => Some(entry(true, false, false, "Magistrate of the first class")),
        "354" | "354A" | "354B" | "354C" | "354D" => Some(entry(true, true, false, "Any Magistrate")),
        "363" => Some(entry(true, true, false, "Magistrate of the first class")),
        "364A" | "376" | "376D" => Some(entry(true, false, false, "Court of Session")),
        "379" | "380" => Some(entry(true, false, false, "Any Magistrate")),
        "384" => Some(entry(true, false, false, "Magistrate of the first class")),
        "385" => Some(entry(true, true, false, "Any Magistrate")),
        "392" | "395" => Some(entry(true, false, false, "Court of Session")),
        "406" | "409" | "420" | "467" | "468" | "471" => Some(entry(true, false, false, "Magistrate of the first class")),
        "417" => Some(entry(false, true, true, "Any Magistrate")),
        "498A" => Some(entry(true, false, false, "Magistrate of the first class")),
        "499" | "500" | "504" | "506" => Some(entry(false, true, true, "Any Magistrate")),
        _ => None,
    }
}

/// Fallback for unmapped BNS/IPC sections using BNSS Schedule I Part II rule:
/// offences punishable with death, life, or >= 3 years imprisonment are cognizable & non-bailable.
fn infer_from_punishment_text(body_text: &str) -> SectionClassification {
    let lower = body_text.to_lowercase();
    if !lower.contains("punished") && !lower.contains("punishable") {
        return SectionClassification::default();
    }
    let severe = lower.contains("death")
        || lower.contains("imprisonment for life")
        || lower.contains("seven years")
        || lower.contains("ten years")
        || lower.contains("five years")
        || lower.contains("three years");

    if severe {
        SectionClassification {
            cognizable: Some(true),
            bailable: Some(false),
            compoundable: None,
            triable_by: None,
        }
    } else {
        SectionClassification {
            cognizable: Some(false),
            bailable: Some(true),
            compoundable: None,
            triable_by: None,
        }
    }
}
