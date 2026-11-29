use std::collections::HashMap;

pub struct LegalSynonymExpander {
    synonym_map: HashMap<&'static str, Vec<&'static str>>,
}

impl Default for LegalSynonymExpander {
    fn default() -> Self {
        Self::new()
    }
}

impl LegalSynonymExpander {
    pub fn new() -> Self {
        let mut synonym_map = HashMap::new();
        synonym_map.insert("landlord", vec!["lessor", "landlord", "owner of premises"]);
        synonym_map.insert("tenant", vec!["lessee", "tenant", "occupant"]);
        synonym_map.insert("lock out", vec!["dispossessed without due process", "eviction without decree", "wrongful restraint"]);
        synonym_map.insert("eviction", vec!["dispossession", "recovery of possession", "eviction"]);
        synonym_map.insert("flat cancellation", vec!["revocation of allotment", "cancellation of agreement for sale", "promoter default"]);
        synonym_map.insert("data breach", vec!["personal data breach intimation", "unauthorised access to data", "security safeguard compromise"]);
        synonym_map.insert("cheating", vec!["dishonestly induces delivery of property", "fraudulently deceiving", "cheating"]);
        synonym_map.insert("theft", vec!["dishonestly taking moveable property", "theft", "without consent"]);
        synonym_map.insert("bail", vec!["release on bail", "anticipatory bail", "discharge on bond"]);
        synonym_map.insert("water damage", vec!["consequential loss", "hydrostatic lock", "peril of flood and storm"]);
        synonym_map.insert("stamp duty", vec!["stamp duty chargeable", "instrument duly stamped", "impounding of documents"]);

        Self { synonym_map }
    }

    pub fn expand_query(&self, query: &str) -> String {
        let q_lower = query.to_lowercase();
        let mut added_terms = Vec::new();

        for (colloquial, formal_terms) in &self.synonym_map {
            if q_lower.contains(colloquial) {
                for term in formal_terms {
                    added_terms.push(format!("\"{}\"", term));
                }
            }
        }

        if added_terms.is_empty() {
            query.to_string()
        } else {
            format!("{} OR ({})", query, added_terms.join(" OR "))
        }
    }
}
