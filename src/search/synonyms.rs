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
        // Property & Tenancy
        synonym_map.insert("landlord", vec!["lessor", "landlord", "owner of premises"]);
        synonym_map.insert("tenant", vec!["lessee", "tenant", "occupant"]);
        synonym_map.insert("lock out", vec!["dispossessed without due process", "eviction without decree", "wrongful restraint"]);
        synonym_map.insert("eviction", vec!["dispossession", "recovery of possession", "eviction"]);
        synonym_map.insert("flat cancellation", vec!["revocation of allotment", "cancellation of agreement for sale", "promoter default"]);

        // Banking, Commercial & Cyber
        synonym_map.insert("cheque bounce", vec!["dishonour of cheque", "insufficiency of funds", "dishonour of cheque for insufficiency"]);
        synonym_map.insert("bounced cheque", vec!["dishonour of cheque", "insufficiency of funds"]);
        synonym_map.insert("dishonoured cheque", vec!["dishonour of cheque", "insufficiency of funds"]);
        synonym_map.insert("data breach", vec!["personal data breach intimation", "unauthorised access to data", "security safeguard compromise"]);
        synonym_map.insert("stamp duty", vec!["stamp duty chargeable", "instrument duly stamped", "impounding of documents"]);
        synonym_map.insert("stay order", vec!["temporary injunction", "perpetual injunction", "stay of proceedings"]);
        synonym_map.insert("injunction", vec!["temporary injunction", "perpetual injunction", "mandatory injunction"]);
        synonym_map.insert("specific performance", vec!["specific performance of contract", "enforceability of contracts"]);

        // Criminal Law (IPC/BNS & CrPC/BNSS)
        synonym_map.insert("498a", vec!["cruelty by husband", "husband or relative of husband", "subjecting her to cruelty"]);
        synonym_map.insert("498-a", vec!["cruelty by husband", "husband or relative of husband", "subjecting her to cruelty"]);
        synonym_map.insert("dowry harassment", vec!["husband or relative of husband", "dowry death", "cruelty"]);
        synonym_map.insert("anticipatory bail", vec!["apprehending arrest", "direction for grant of bail to person apprehending arrest", "bail in non-bailable offence"]);
        synonym_map.insert("bail", vec!["release on bail", "apprehending arrest", "discharge on bond"]);
        synonym_map.insert("fir", vec!["first information report", "information in cognizable cases"]);
        synonym_map.insert("302", vec!["punishment for murder", "murder"]);
        synonym_map.insert("307", vec!["attempt to murder"]);
        synonym_map.insert("376", vec!["punishment for rape", "rape"]);
        synonym_map.insert("420", vec!["cheating and dishonestly inducing delivery of property", "cheating"]);
        synonym_map.insert("cheating", vec!["dishonestly induces delivery of property", "fraudulently deceiving", "cheating"]);
        synonym_map.insert("theft", vec!["dishonestly taking moveable property", "theft", "without consent"]);
        synonym_map.insert("criminal breach of trust", vec!["dishonestly misappropriates", "entrusted with property"]);
        synonym_map.insert("extortion", vec!["puts any person in fear of any injury", "extortion"]);
        synonym_map.insert("defamation", vec!["imputation concerning any person", "harm the reputation", "defamation"]);
        synonym_map.insert("forgery", vec!["false document", "forgery"]);

        // Family & Insurance
        synonym_map.insert("alimony", vec!["permanent alimony and maintenance", "order for maintenance"]);
        synonym_map.insert("maintenance", vec!["order for maintenance of wives children and parents", "permanent alimony"]);
        synonym_map.insert("water damage", vec!["consequential loss", "hydrostatic lock", "peril of flood and storm"]);

        Self { synonym_map }
    }

    /// Returns `(has_synonyms, expanded_terms)` where `expanded_terms` are quoted FTS5 phrases
    pub fn expand_terms(&self, query: &str) -> Vec<String> {
        let q_lower = query.to_lowercase();
        let mut added_terms = Vec::new();

        for (colloquial, formal_terms) in &self.synonym_map {
            if q_lower.contains(colloquial) {
                for term in formal_terms {
                    let quoted = format!("\"{}\"", term);
                    if !added_terms.contains(&quoted) {
                        added_terms.push(quoted);
                    }
                }
            }
        }
        added_terms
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_colloquial_synonyms() {
        let exp = LegalSynonymExpander::new();
        let q1 = exp.expand_query("cheque bounce");
        assert!(q1.contains("\"dishonour of cheque\""));

        let q2 = exp.expand_query("498a");
        assert!(q2.contains("\"husband or relative of husband\""));

        let q3 = exp.expand_query("anticipatory bail");
        assert!(q3.contains("\"apprehending arrest\""));
    }
}
