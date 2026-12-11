use indian_legal_engine::search::indexer::LegalSearchEngine;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
struct LawyerCase {
    query: &'static str,
    expected_act_id: &'static str,
    expected_section: &'static str,
    expected_subsection: Option<&'static str>,
    category: &'static str,
}

/// Comprehensive 65-case adversarial lawyer benchmark covering realistic queries
/// a practicing lawyer or automated QA agent (e.g. Claude Code) throws at the API.
const LAWYER_ADVERSARIAL_CASES: &[LawyerCase] = &[
    // --- Criminal Law: BNS & BNSS (20) ---
    LawyerCase {
        query: "zero fir",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "173",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "quashing of fir",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "528",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "medical examination of rape victim",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "184",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "compounding of offences",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "359",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "plea bargaining",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "290",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "proclaimed offender",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "84",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "maintenance of wife",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "144",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "double jeopardy",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "337",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "bail in bailable offence",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "478",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "chargesheet filing by police",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "193",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "snatching",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "304",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "false promise to marry",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "69",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "organised crime",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "111",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "hit and run causing death",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "106",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "sedition endangering sovereignty",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "152",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "cruelty by husband",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "85",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "attempt to suicide to compel public servant",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "226",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "criminal intimidation",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "351",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "criminal breach of trust",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "316",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    LawyerCase {
        query: "destruction of evidence",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "238",
        expected_subsection: None,
        category: "criminal_bns_bnss",
    },
    // --- Evidence Law: BSA (9) ---
    LawyerCase {
        query: "dying declaration",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "26",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    LawyerCase {
        query: "electronic evidence certificate",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "63",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    LawyerCase {
        query: "hostile witness",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "157",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    LawyerCase {
        query: "promissory estoppel",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "121",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    LawyerCase {
        query: "confession to police officer",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "23",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    LawyerCase {
        query: "accomplice evidence",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "138",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    LawyerCase {
        query: "leading questions",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "146",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    LawyerCase {
        query: "lawyer client privileged communication",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "132",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    LawyerCase {
        query: "self incriminating answer by witness",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "137",
        expected_subsection: None,
        category: "evidence_bsa",
    },
    // --- Commercial, Contract, Arbitration, IBC, Consumer (15) ---
    LawyerCase {
        query: "force majeure",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "56",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "anticipatory breach of contract",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "39",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "contingent contract",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "31",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "indemnity",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "124",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "lawful consideration and object",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "23",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "what agreements are contracts",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "10",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "cheque bounce",
        expected_act_id: "IN-ACT-1881-negotiable-instruments-act-1881",
        expected_section: "138",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "vicarious liability of directors",
        expected_act_id: "IN-ACT-1881-negotiable-instruments-act-1881",
        expected_section: "141",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "moratorium",
        expected_act_id: "IN-ACT-2016-insolvency-and-bankruptcy-code-2016",
        expected_section: "14",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "corporate insolvency by financial creditor",
        expected_act_id: "IN-ACT-2016-insolvency-and-bankruptcy-code-2016",
        expected_section: "7",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "interim relief in arbitration",
        expected_act_id: "IN-ACT-1996-arbitration-and-conciliation-act-1996",
        expected_section: "9",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "setting aside arbitral award",
        expected_act_id: "IN-ACT-1996-arbitration-and-conciliation-act-1996",
        expected_section: "34",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "oppression and mismanagement",
        expected_act_id: "IN-ACT-2013-companies-act-2013",
        expected_section: "241",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "product manufacturer liability",
        expected_act_id: "IN-ACT-2019-consumer-protection-act-2019",
        expected_section: "84",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    LawyerCase {
        query: "filing consumer complaint",
        expected_act_id: "IN-ACT-2019-consumer-protection-act-2019",
        expected_section: "35",
        expected_subsection: None,
        category: "commercial_contract_ibc",
    },
    // --- Civil, Property, Limitation, Constitution, IT & DPDP (10) ---
    LawyerCase {
        query: "right to privacy",
        expected_act_id: "IN-ACT-1950-constitution-of-india",
        expected_section: "21",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "lis pendens",
        expected_act_id: "IN-ACT-1882-transfer-of-property-act-1882",
        expected_section: "52",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "lease of immovable property",
        expected_act_id: "IN-ACT-1882-transfer-of-property-act-1882",
        expected_section: "105",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "adverse possession",
        expected_act_id: "IN-ACT-1963-limitation-act-1963",
        expected_section: "27",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "condonation of delay",
        expected_act_id: "IN-ACT-1963-limitation-act-1963",
        expected_section: "5",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "specific performance",
        expected_act_id: "IN-ACT-1963-specific-relief-act-1963",
        expected_section: "10",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "interception of phone calls",
        expected_act_id: "IN-ACT-2000-information-technology-act-2000",
        expected_section: "69",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "intermediary safe harbour",
        expected_act_id: "IN-ACT-2000-information-technology-act-2000",
        expected_section: "79",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "data breach intimation",
        expected_act_id: "IN-ACT-2023-digital-personal-data-protection-act-2023",
        expected_section: "8",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    LawyerCase {
        query: "inherent powers of civil court",
        expected_act_id: "IN-ACT-1908-code-of-civil-procedure-1908",
        expected_section: "151",
        expected_subsection: None,
        category: "civil_const_tech",
    },
    // --- Typos, Shorthand & Conversational (11) ---
    LawyerCase {
        query: "specifc performance",
        expected_act_id: "IN-ACT-1963-specific-relief-act-1963",
        expected_section: "10",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "dying declartion",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "26",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "criminl conspiracy",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "61",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "cheeting",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "318",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "arbitraton agreement",
        expected_act_id: "IN-ACT-1996-arbitration-and-conciliation-act-1996",
        expected_section: "7",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "u/s 138 ni act",
        expected_act_id: "IN-ACT-1881-negotiable-instruments-act-1881",
        expected_section: "138",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "498a bail",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "85",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "what happens if a cheque bounces due to insufficient funds",
        expected_act_id: "IN-ACT-1881-negotiable-instruments-act-1881",
        expected_section: "138",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "punishment for fake news endangering public order",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "353",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "release of seized vehicle or property by magistrate",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "497",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
    LawyerCase {
        query: "obscene acts and songs in public place",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "296",
        expected_subsection: None,
        category: "typos_and_shorthand",
    },
];

#[derive(Default)]
struct CatStats {
    total: usize,
    hit1: usize,
    recall10: usize,
    rr_sum: f64,
}

#[test]
fn benchmark_lawyer_adversarial_65_report() {
    assert_eq!(LAWYER_ADVERSARIAL_CASES.len(), 65);
    let db_path = PathBuf::from("data/statutes.db");
    assert!(db_path.exists(), "data/statutes.db must exist");
    let engine = LegalSearchEngine::new(&db_path).expect("LegalSearchEngine init");

    let mut by_cat: BTreeMap<&'static str, CatStats> = BTreeMap::new();
    let mut latencies_ms: Vec<f64> = Vec::with_capacity(LAWYER_ADVERSARIAL_CASES.len());

    println!("\n=== Lawyer Adversarial 65-Query Benchmark ===");
    for case in LAWYER_ADVERSARIAL_CASES {
        let start = Instant::now();
        let results = engine
            .search(case.query, None, None, None, 10)
            .expect("search should not error");
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        latencies_ms.push(ms);

        let rank = results.iter().position(|r| {
            r.act_id == case.expected_act_id
                && r.section_number.eq_ignore_ascii_case(case.expected_section)
                && case
                    .expected_subsection
                    .map_or(true, |sub| r.subsection.as_deref() == Some(sub))
        });

        let entry = by_cat.entry(case.category).or_default();
        entry.total += 1;
        match rank {
            Some(0) => {
                entry.hit1 += 1;
                entry.recall10 += 1;
                entry.rr_sum += 1.0;
            }
            Some(idx) => {
                entry.recall10 += 1;
                entry.rr_sum += 1.0 / ((idx + 1) as f64);
                println!(
                    "[MISS @1, found @{}] ({}) '{}' -> got {} sec {} '{}'",
                    idx + 1,
                    case.category,
                    case.query,
                    results[0].act_id,
                    results[0].section_number,
                    results[0].title
                );
            }
            None => {
                let top1 = results
                    .first()
                    .map(|r| format!("{} sec {} '{}'", r.act_id, r.section_number, r.title))
                    .unwrap_or_else(|| "<none>".to_string());
                println!(
                    "[MISS @10] ({}) '{}' (exp {} sec {}) -> got {}",
                    case.category, case.query, case.expected_act_id, case.expected_section, top1
                );
            }
        }
    }

    latencies_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95_idx = ((latencies_ms.len() as f64) * 0.95).ceil() as usize;
    let p95_ms = latencies_ms
        .get(p95_idx.saturating_sub(1).min(latencies_ms.len() - 1))
        .copied()
        .unwrap_or(0.0);

    let mut total = 0usize;
    let mut hit1 = 0usize;
    let mut recall10 = 0usize;
    let mut rr_sum = 0.0f64;

    println!("\nCategory Breakdown:");
    for (cat, st) in &by_cat {
        total += st.total;
        hit1 += st.hit1;
        recall10 += st.recall10;
        rr_sum += st.rr_sum;
        println!(
            "  {:26} Hit@1 = {}/{} ({:.1}%), Recall@10 = {}/{} ({:.1}%), MRR = {:.3}",
            cat,
            st.hit1,
            st.total,
            (st.hit1 as f64 / st.total as f64) * 100.0,
            st.recall10,
            st.total,
            (st.recall10 as f64 / st.total as f64) * 100.0,
            st.rr_sum / st.total as f64
        );
    }

    println!(
        "\nOverall (65 queries): Hit@1 = {}/{} ({:.1}%), Recall@10 = {}/{} ({:.1}%), MRR@10 = {:.3}, p95 latency = {:.1}ms\n",
        hit1,
        total,
        (hit1 as f64 / total as f64) * 100.0,
        recall10,
        total,
        (recall10 as f64 / total as f64) * 100.0,
        rr_sum / total as f64,
        p95_ms
    );

    assert!(recall10 >= 58, "Expected >= 58/65 Recall@10, got {}/65", recall10);
}

#[test]
fn test_lawyer_api_safety_and_fuzzing() {
    let db_path = PathBuf::from("data/statutes.db");
    assert!(db_path.exists(), "data/statutes.db must exist");
    let engine = LegalSearchEngine::new(&db_path).expect("LegalSearchEngine init");

    // Malformed, symbol-only, SQL/FTS5 injection, out-of-range, and Unicode queries must never panic or error
    let fuzz_inputs = [
        "",
        "   ",
        "???",
        "* * *",
        "AND OR NOT NEAR",
        "(((",
        "\"unclosed quote",
        "title:murder",
        "' OR 1=1 --",
        "'; DROP TABLE statutes; --",
        "BNS 9999",
        "IPC 0",
        "Section -1",
        "धारा 302 IPC",
    ];
    for q in fuzz_inputs {
        let res = engine.search(q, None, None, None, 5);
        assert!(res.is_ok(), "Search errored on fuzz input {:?}", q);
    }

    // limit=0 must return empty vec without panicking
    let zero_lim = engine.search("murder", None, None, None, 0).expect("limit=0 ok");
    assert!(zero_lim.is_empty());
}
