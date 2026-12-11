use crate::schema::{
    NormativeType, OKFSectionDocument, OKFSectionMetadata, SectionClassification, TemporalValidity,
};
use std::collections::HashMap;

pub fn get_seed_statutes() -> Vec<OKFSectionDocument> {
    let mut docs = Vec::new();

    // ==========================================
    // 1. Bharatiya Nyaya Sanhita, 2023 (BNS)
    // ==========================================
    docs.push(OKFSectionDocument {
        metadata: OKFSectionMetadata {
            r#type: "statute_section".to_string(),
            id: "IN-ACT-2023-45-SEC-318".to_string(),
            act_id: "IN-ACT-2023-45".to_string(),
            act_title: "Bharatiya Nyaya Sanhita, 2023".to_string(),
            chapter: "Chapter XVII: Of Offences Against Property".to_string(),
            section_number: "318".to_string(),
            title: "Cheating".to_string(),
            temporal: TemporalValidity {
                enacted_date: Some("2023-12-25".to_string()),
                commenced_date: Some("2024-07-01".to_string()),
                repealed_date: None,
                status: "In Force".to_string(),
                repealed_predecessor: Some("[IPC Section 420](../../IN-ACT-1860-45-ipc/sections/sec-420.md)".to_string()),
                successor_provision: None,
            },
            jurisdiction: "IN-FED".to_string(),
            normative_type: NormativeType::Prohibition,
            classification: Some(SectionClassification {
                cognizable: Some(true),
                bailable: Some(false),
                compoundable: Some(false),
                triable_by: Some("Magistrate of the first class".to_string()),
            }),
            cross_references: vec![
                "[BNS Section 316: Criminal Breach of Trust](./sec-316.md)".to_string(),
                "[BNSS Section 482: Inherent Powers](../../IN-ACT-2023-46-bnss/sections/sec-482.md)".to_string(),
            ],
            formal_specs: {
                let mut map = HashMap::new();
                map.insert("catala".to_string(), "../../formal-specs/catala/bns/sec-318.catala_en".to_string());
                map.insert("smt2".to_string(), "../../formal-specs/smt2/bns/sec-318.smt2".to_string());
                map
            },
            tags: Vec::new(),
            doctrinal_names: Vec::new(),
            colloquial_queries: Vec::new(),
            subsection_doctrines: HashMap::new(),
            summary: None,
            last_verified: "2026-11-28".to_string(),
        },
        body_text: r#"(1) Whoever, by deceiving any person, fraudulently or dishonestly induces the person so deceived to deliver any property to any person, or to consent that any person shall retain any property, or intentionally induces the person so deceived to do or omit to do anything which he would not do or omit if he were not so deceived, and which act or omission causes or is likely to cause damage or harm to that person in body, mind, reputation or property, is said to "cheat".

(2) Whoever cheats shall be punished with imprisonment of either description for a term which may extend to three years, or with fine, or with both.

(3) Whoever cheats with the knowledge that he is likely thereby to cause wrongful loss to a person whose interest in the transaction to which the cheating relates, he was bound, either by law, or by a legal contract, to protect, shall be punished with imprisonment of either description for a term which may extend to five years, or with fine, or with both.

(4) Whoever cheats and thereby dishonestly induces the person deceived to deliver any property to any person, or to make, alter or destroy the whole or any part of a valuable security, or anything which is signed or sealed, and which is capable of being converted into a valuable security, shall be punished with imprisonment of either description for a term which may extend to seven years, and shall also be liable to fine."#.to_string(),
        provisos: vec![],
        explanations: vec![
            "A dishonest concealment of facts is a deception within the meaning of this section.".to_string(),
        ],
        illustrations: vec![
            "A, by exhibiting to Z a false sample of an article, intentionally deceives Z into believing that the article corresponds with the sample, and thereby dishonestly induces Z to buy and pay for the article. A cheats.".to_string(),
            "A, by pledging as diamond articles which he knows are not diamonds, intentionally deceives Z, and thereby dishonestly induces Z to advance money. A cheats.".to_string(),
        ],
    });

    docs.push(OKFSectionDocument {
        metadata: OKFSectionMetadata {
            r#type: "statute_section".to_string(),
            id: "IN-ACT-2023-45-SEC-316".to_string(),
            act_id: "IN-ACT-2023-45".to_string(),
            act_title: "Bharatiya Nyaya Sanhita, 2023".to_string(),
            chapter: "Chapter XVII: Of Offences Against Property".to_string(),
            section_number: "316".to_string(),
            title: "Criminal breach of trust".to_string(),
            temporal: TemporalValidity {
                enacted_date: Some("2023-12-25".to_string()),
                commenced_date: Some("2024-07-01".to_string()),
                repealed_date: None,
                status: "In Force".to_string(),
                repealed_predecessor: Some("[IPC Section 405/406](../../IN-ACT-1860-45-ipc/sections/sec-405.md)".to_string()),
                successor_provision: None,
            },
            jurisdiction: "IN-FED".to_string(),
            normative_type: NormativeType::Prohibition,
            classification: Some(SectionClassification {
                cognizable: Some(true),
                bailable: Some(false),
                compoundable: Some(false),
                triable_by: Some("Magistrate of the first class".to_string()),
            }),
            cross_references: vec!["[BNS Section 318: Cheating](./sec-318.md)".to_string()],
            formal_specs: HashMap::new(),
            tags: Vec::new(),
            doctrinal_names: Vec::new(),
            colloquial_queries: Vec::new(),
            subsection_doctrines: HashMap::new(),
            summary: None,
            last_verified: "2026-11-28".to_string(),
        },
        body_text: r#"(1) Whoever, being in any manner entrusted with property, or with any dominion over property, dishonestly misappropriates or converts to his own use that property, or dishonestly uses or disposes of that property in violation of any direction of law prescribing the mode in which such trust is to be discharged, or of any legal contract, express or implied, which he has made touching the discharge of such trust, or wilfully suffers any other person so to do, commits "criminal breach of trust".

(2) Whoever commits criminal breach of trust shall be punished with imprisonment of either description for a term which may extend to five years, or with fine, or with both."#.to_string(),
        provisos: vec![],
        explanations: vec![
            "A person, being an employer of an establishment who deducts the employee's contribution from the wages payable to the employee for credit to a Provident Fund or Family Pension Fund, shall be deemed to have been entrusted with the amount of the contribution so deducted.".to_string(),
        ],
        illustrations: vec![
            "A, being executor to the will of a deceased person, dishonestly disobeys the law which directs him to divide the effects according to the will, and appropriates them to his own use. A has committed criminal breach of trust.".to_string(),
        ],
    });

    docs.push(OKFSectionDocument {
        metadata: OKFSectionMetadata {
            r#type: "statute_section".to_string(),
            id: "IN-ACT-2023-45-SEC-303".to_string(),
            act_id: "IN-ACT-2023-45".to_string(),
            act_title: "Bharatiya Nyaya Sanhita, 2023".to_string(),
            chapter: "Chapter XVII: Of Offences Against Property".to_string(),
            section_number: "303".to_string(),
            title: "Theft".to_string(),
            temporal: TemporalValidity {
                enacted_date: Some("2023-12-25".to_string()),
                commenced_date: Some("2024-07-01".to_string()),
                repealed_date: None,
                status: "In Force".to_string(),
                repealed_predecessor: Some("[IPC Section 378/379](../../IN-ACT-1860-45-ipc/sections/sec-378.md)".to_string()),
                successor_provision: None,
            },
            jurisdiction: "IN-FED".to_string(),
            normative_type: NormativeType::Prohibition,
            classification: Some(SectionClassification {
                cognizable: Some(true),
                bailable: Some(false),
                compoundable: Some(false),
                triable_by: Some("Any Magistrate".to_string()),
            }),
            cross_references: vec![],
            formal_specs: HashMap::new(),
            tags: Vec::new(),
            doctrinal_names: Vec::new(),
            colloquial_queries: Vec::new(),
            subsection_doctrines: HashMap::new(),
            summary: None,
            last_verified: "2026-11-28".to_string(),
        },
        body_text: r#"(1) Whoever, intending to take dishonestly any moveable property out of the possession of any person without that person's consent, moves that property in order to such taking, is said to commit theft.

(2) Whoever commits theft shall be punished with imprisonment of either description for a term which may extend to three years, or with fine, or with both:

Provided that in cases of theft where the value of the stolen property is less than five thousand rupees, and a person is convicted for the first time, upon return of the value of property or restoration of the stolen property, shall be punished with community service."#.to_string(),
        provisos: vec![
            "Provided that in cases of theft where the value of the stolen property is less than five thousand rupees, and a person is convicted for the first time, upon return of the value of property or restoration of the stolen property, shall be punished with community service.".to_string(),
        ],
        explanations: vec![
            "Things attached to the earth are not the subject of theft until severed.".to_string(),
        ],
        illustrations: vec![],
    });

    // ==========================================
    // 2. Digital Personal Data Protection Act, 2023 (DPDP)
    // ==========================================
    docs.push(OKFSectionDocument {
        metadata: OKFSectionMetadata {
            r#type: "statute_section".to_string(),
            id: "IN-ACT-2023-22-SEC-8".to_string(),
            act_id: "IN-ACT-2023-22".to_string(),
            act_title: "Digital Personal Data Protection Act, 2023".to_string(),
            chapter: "Chapter II: Obligations of Data Fiduciary".to_string(),
            section_number: "8".to_string(),
            title: "General obligations of Data Fiduciary".to_string(),
            temporal: TemporalValidity {
                enacted_date: Some("2023-08-11".to_string()),
                commenced_date: Some("2023-08-11".to_string()),
                repealed_date: None,
                status: "In Force".to_string(),
                repealed_predecessor: None,
                successor_provision: None,
            },
            jurisdiction: "IN-FED".to_string(),
            normative_type: NormativeType::Obligation,
            classification: None,
            cross_references: vec![
                "[DPDP Section 6: Consent](./sec-6.md)".to_string(),
                "[DPDP Section 33: Penalties](./sec-33.md)".to_string(),
            ],
            formal_specs: HashMap::new(),
            tags: Vec::new(),
            doctrinal_names: Vec::new(),
            colloquial_queries: Vec::new(),
            subsection_doctrines: HashMap::new(),
            summary: None,
            last_verified: "2026-11-28".to_string(),
        },
        body_text: r#"(1) A Data Fiduciary shall be responsible for complying with the provisions of this Act in respect of any processing undertaken by it or on its behalf by a Data Processor.

(4) A Data Fiduciary shall implement appropriate technical and organisational measures to ensure effective adherence with the provisions of this Act and the rules made thereunder.

(5) A Data Fiduciary shall protect personal data in its possession or under its control by taking reasonable security safeguards to prevent personal data breach.

(6) In the event of a personal data breach, the Data Fiduciary shall give the Board and each affected Data Principal intimation of such breach in such form and manner as may be prescribed.

(7) A Data Fiduciary shall erase personal data, upon the Data Principal withdrawing consent or as soon as it is reasonable to assume that the specified purpose is no longer being served, whichever is earlier."#.to_string(),
        provisos: vec![],
        explanations: vec![],
        illustrations: vec![],
    });

    docs.push(OKFSectionDocument {
        metadata: OKFSectionMetadata {
            r#type: "statute_section".to_string(),
            id: "IN-ACT-2023-22-SEC-33".to_string(),
            act_id: "IN-ACT-2023-22".to_string(),
            act_title: "Digital Personal Data Protection Act, 2023".to_string(),
            chapter: "Chapter VIII: Penalties and Adjudication".to_string(),
            section_number: "33".to_string(),
            title: "Penalties for breach of obligations".to_string(),
            temporal: TemporalValidity {
                enacted_date: Some("2023-08-11".to_string()),
                commenced_date: Some("2023-08-11".to_string()),
                repealed_date: None,
                status: "In Force".to_string(),
                repealed_predecessor: None,
                successor_provision: None,
            },
            jurisdiction: "IN-FED".to_string(),
            normative_type: NormativeType::Obligation,
            classification: None,
            cross_references: vec!["[DPDP Section 8: General obligations](./sec-8.md)".to_string()],
            formal_specs: HashMap::new(),
            tags: Vec::new(),
            doctrinal_names: Vec::new(),
            colloquial_queries: Vec::new(),
            subsection_doctrines: HashMap::new(),
            summary: None,
            last_verified: "2026-11-28".to_string(),
        },
        body_text: r#"(1) If the Board determines on conclusion of an inquiry that non-compliance by a person is significant, it may impose such monetary penalty specified in the Schedule.

(2) While determining the amount of monetary penalty, the Board shall have regard to:
(a) the nature, gravity and duration of the breach;
(b) the type and nature of the personal data affected;
(c) repetitive nature of the breach;
(d) whether the person, as a result of the breach, has realised a financial gain or avoided any loss;
(e) proportionality of the penalty with respect to the breach.

Schedule of Penalties:
1. Breach in observing the obligation of Data Fiduciary to take reasonable security safeguards to prevent personal data breach under sub-section (5) of section 8: Penalty may extend up to two hundred and fifty crore rupees (₹250 Crores).
2. Breach in observing the obligation to give the Board or affected Data Principal intimation of personal data breach under sub-section (6) of section 8: Penalty may extend up to two hundred crore rupees (₹200 Crores)."#.to_string(),
        provisos: vec![],
        explanations: vec![],
        illustrations: vec![],
    });

    // ==========================================
    // 3. Information Technology Act, 2000 (IT Act)
    // ==========================================
    docs.push(OKFSectionDocument {
        metadata: OKFSectionMetadata {
            r#type: "statute_section".to_string(),
            id: "IN-ACT-2000-21-SEC-43A".to_string(),
            act_id: "IN-ACT-2000-21".to_string(),
            act_title: "Information Technology Act, 2000".to_string(),
            chapter: "Chapter IX: Penalties, Compensation and Adjudication".to_string(),
            section_number: "43A".to_string(),
            title: "Compensation for failure to protect data".to_string(),
            temporal: TemporalValidity {
                enacted_date: Some("2000-06-09".to_string()),
                commenced_date: Some("2000-10-17".to_string()),
                repealed_date: None,
                status: "In Force (Subject to DPDP transition)".to_string(),
                repealed_predecessor: None,
                successor_provision: Some("[DPDP Section 8/33](../../IN-ACT-2023-22-dpdp/sections/sec-8.md)".to_string()),
            },
            jurisdiction: "IN-FED".to_string(),
            normative_type: NormativeType::Obligation,
            classification: None,
            cross_references: vec!["[IT Act Section 66: Computer Related Offences](./sec-66.md)".to_string()],
            formal_specs: HashMap::new(),
            tags: Vec::new(),
            doctrinal_names: Vec::new(),
            colloquial_queries: Vec::new(),
            subsection_doctrines: HashMap::new(),
            summary: None,
            last_verified: "2026-11-28".to_string(),
        },
        body_text: r#"Where a body corporate, possessing, dealing or handling any sensitive personal data or information in a computer resource which it owns, controls or operates, is negligent in implementing and maintaining reasonable security practices and procedures and thereby causes wrongful loss or wrongful gain to any person, such body corporate shall be liable to pay damages by way of compensation to the person so affected."#.to_string(),
        provisos: vec![],
        explanations: vec![
            "Reasonable security practices and procedures means security practices designed to protect such information from unauthorised access, damage, use, modification, disclosure or impairment, as may be specified in an agreement between the parties or as may be specified in any law.".to_string(),
        ],
        illustrations: vec![],
    });

    docs.push(OKFSectionDocument {
        metadata: OKFSectionMetadata {
            r#type: "statute_section".to_string(),
            id: "IN-ACT-2000-21-SEC-66C".to_string(),
            act_id: "IN-ACT-2000-21".to_string(),
            act_title: "Information Technology Act, 2000".to_string(),
            chapter: "Chapter XI: Offences".to_string(),
            section_number: "66C".to_string(),
            title: "Punishment for identity theft".to_string(),
            temporal: TemporalValidity {
                enacted_date: Some("2008-12-23".to_string()),
                commenced_date: Some("2009-10-27".to_string()),
                repealed_date: None,
                status: "In Force".to_string(),
                repealed_predecessor: None,
                successor_provision: None,
            },
            jurisdiction: "IN-FED".to_string(),
            normative_type: NormativeType::Prohibition,
            classification: Some(SectionClassification {
                cognizable: Some(true),
                bailable: Some(true),
                compoundable: Some(false),
                triable_by: Some("Metropolitan Magistrate or Judicial Magistrate First Class".to_string()),
            }),
            cross_references: vec!["[BNS Section 318: Cheating](../../IN-ACT-2023-45-bns/sections/sec-318.md)".to_string()],
            formal_specs: HashMap::new(),
            tags: Vec::new(),
            doctrinal_names: Vec::new(),
            colloquial_queries: Vec::new(),
            subsection_doctrines: HashMap::new(),
            summary: None,
            last_verified: "2026-11-28".to_string(),
        },
        body_text: r#"Whoever, fraudulently or dishonestly make use of the electronic signature, password or any other unique identification feature of any other person, shall be punished with imprisonment of either description for a term which may extend to three years and shall also be liable to fine which may extend to rupees one lakh."#.to_string(),
        provisos: vec![],
        explanations: vec![],
        illustrations: vec![],
    });

    docs
}
