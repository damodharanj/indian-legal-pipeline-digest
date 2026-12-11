use indian_legal_engine::search::indexer::LegalSearchEngine;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
struct BlindCase {
    query: &'static str,
    expected_act_id: &'static str,
    expected_section: &'static str,
    expected_subsection: Option<&'static str>,
    category: &'static str,
}

const BLIND_50_CASES: &[BlindCase] = &[
    // --- Doctrinal (15) ---
    BlindCase {
        query: "promissory estoppel",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "121",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "double jeopardy",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "337",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "adverse possession",
        expected_act_id: "IN-ACT-1963-limitation-act-1963",
        expected_section: "27",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "force majeure",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "56",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "dying declaration",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "26",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "hostile witness",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "157",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "moratorium insolvency",
        expected_act_id: "IN-ACT-2016-insolvency-and-bankruptcy-code-2016",
        expected_section: "14",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "specific performance",
        expected_act_id: "IN-ACT-1963-specific-relief-act-1963",
        expected_section: "10",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "lis pendens",
        expected_act_id: "IN-ACT-1882-transfer-of-property-act-1882",
        expected_section: "52",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "anticipatory breach of contract",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "39",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "oppression and mismanagement",
        expected_act_id: "IN-ACT-2013-companies-act-2013",
        expected_section: "241",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "right to privacy",
        expected_act_id: "IN-ACT-1950-constitution-of-india",
        expected_section: "21",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "quashing of fir",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "528",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "electronic evidence certificate",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "63",
        expected_subsection: None,
        category: "doctrinal",
    },
    BlindCase {
        query: "condonation of delay",
        expected_act_id: "IN-ACT-1963-limitation-act-1963",
        expected_section: "5",
        expected_subsection: None,
        category: "doctrinal",
    },
    // --- Colloquial (12) ---
    BlindCase {
        query: "cheque bounce",
        expected_act_id: "IN-ACT-1881-negotiable-instruments-act-1881",
        expected_section: "138",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "bail in non bailable offence",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "480",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "punishment for murder",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "103",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "cruelty by husband or in laws",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "85",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "defamation punishment",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "356",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "snatching",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "304",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "consent for personal data processing",
        expected_act_id: "IN-ACT-2023-digital-personal-data-protection-act-2023",
        expected_section: "6",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "data breach intimation",
        expected_act_id: "IN-ACT-2023-digital-personal-data-protection-act-2023",
        expected_section: "8",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "legal recognition of electronic signatures",
        expected_act_id: "IN-ACT-2000-information-technology-act-2000",
        expected_section: "5",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "interim relief in arbitration",
        expected_act_id: "IN-ACT-1996-arbitration-and-conciliation-act-1996",
        expected_section: "9",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "setting aside arbitral award",
        expected_act_id: "IN-ACT-1996-arbitration-and-conciliation-act-1996",
        expected_section: "34",
        expected_subsection: None,
        category: "colloquial",
    },
    BlindCase {
        query: "filing fir in police station",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "173",
        expected_subsection: None,
        category: "colloquial",
    },
    // --- Exact-Title (10) ---
    BlindCase {
        query: "criminal conspiracy",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "61",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "culpable homicide",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "100",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "extortion",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "308",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "dowry death",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "80",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "cheating",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "318",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "theft",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "303",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "kidnapping",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "137",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "forgery",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "336",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "arbitration agreement",
        expected_act_id: "IN-ACT-1996-arbitration-and-conciliation-act-1996",
        expected_section: "7",
        expected_subsection: None,
        category: "exact_title",
    },
    BlindCase {
        query: "organised crime",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "111",
        expected_subsection: None,
        category: "exact_title",
    },
    // --- Typo (8) ---
    BlindCase {
        query: "cheeting",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "318",
        expected_subsection: None,
        category: "typo",
    },
    BlindCase {
        query: "defamaton",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "356",
        expected_subsection: None,
        category: "typo",
    },
    BlindCase {
        query: "criminl conspiracy",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "61",
        expected_subsection: None,
        category: "typo",
    },
    BlindCase {
        query: "extorion",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "308",
        expected_subsection: None,
        category: "typo",
    },
    BlindCase {
        query: "arbitraton agreement",
        expected_act_id: "IN-ACT-1996-arbitration-and-conciliation-act-1996",
        expected_section: "7",
        expected_subsection: None,
        category: "typo",
    },
    BlindCase {
        query: "specifc performance",
        expected_act_id: "IN-ACT-1963-specific-relief-act-1963",
        expected_section: "10",
        expected_subsection: None,
        category: "typo",
    },
    BlindCase {
        query: "dying declartion",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "26",
        expected_subsection: None,
        category: "typo",
    },
    BlindCase {
        query: "anticiptory bail",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "482",
        expected_subsection: None,
        category: "typo",
    },
    // --- Subsection / Long-Title (5) ---
    BlindCase {
        query: "protection of life and personal liberty",
        expected_act_id: "IN-ACT-1950-constitution-of-india",
        expected_section: "21",
        expected_subsection: None,
        category: "subsection_or_phrase",
    },
    BlindCase {
        query: "power to issue directions for interception",
        expected_act_id: "IN-ACT-2000-information-technology-act-2000",
        expected_section: "69",
        expected_subsection: None,
        category: "subsection_or_phrase",
    },
    BlindCase {
        query: "appointment of arbitrators",
        expected_act_id: "IN-ACT-1996-arbitration-and-conciliation-act-1996",
        expected_section: "11",
        expected_subsection: None,
        category: "subsection_or_phrase",
    },
    BlindCase {
        query: "computer related offences",
        expected_act_id: "IN-ACT-2000-information-technology-act-2000",
        expected_section: "66",
        expected_subsection: None,
        category: "subsection_or_phrase",
    },
    BlindCase {
        query: "perpetual injunction when granted",
        expected_act_id: "IN-ACT-1963-specific-relief-act-1963",
        expected_section: "38",
        expected_subsection: None,
        category: "subsection_or_phrase",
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
fn benchmark_blind_50_report() {
    assert_eq!(BLIND_50_CASES.len(), 50);
    let db_path = PathBuf::from("data/statutes.db");
    assert!(db_path.exists(), "data/statutes.db must exist");
    let engine = LegalSearchEngine::new(&db_path).expect("LegalSearchEngine init");

    let mut by_cat: BTreeMap<&'static str, CatStats> = BTreeMap::new();
    let mut latencies_ms: Vec<f64> = Vec::with_capacity(BLIND_50_CASES.len());

    println!("\n=== Blind 50-Query Retrieval Benchmark ===");
    for case in BLIND_50_CASES {
        let start = Instant::now();
        let results = engine
            .search(case.query, None, None, None, 10)
            .expect("search should succeed");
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
                    "[MISS @10] ({}) '{}' (expected {} sec {}) -> got {}",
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
            "  {:22} Hit@1 = {}/{} ({:.1}%), Recall@10 = {}/{} ({:.1}%), MRR = {:.3}",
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
        "\nOverall (50 queries): Hit@1 = {}/{} ({:.1}%), Recall@10 = {}/{} ({:.1}%), MRR@10 = {:.3}, p95 latency = {:.1}ms\n",
        hit1,
        total,
        (hit1 as f64 / total as f64) * 100.0,
        recall10,
        total,
        (recall10 as f64 / total as f64) * 100.0,
        rr_sum / total as f64,
        p95_ms
    );
}
