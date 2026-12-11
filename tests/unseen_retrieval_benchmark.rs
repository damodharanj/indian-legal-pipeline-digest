use indian_legal_engine::search::indexer::LegalSearchEngine;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
struct BenchmarkCase {
    query: &'static str,
    expected_act_id: &'static str,
    expected_section: &'static str,
    expected_subsection: Option<&'static str>,
    category: &'static str,
}

const UNSEEN_FAILURE_CASES: &[BenchmarkCase] = &[
    BenchmarkCase {
        query: "acid attack",
        expected_act_id: "IN-ACT-2023-bharatiya-nyaya-sanhita-2023",
        expected_section: "124",
        expected_subsection: None,
        category: "common_phrasing",
    },
    BenchmarkCase {
        query: "default bail",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "187",
        expected_subsection: Some("3"),
        category: "doctrinal_subsection",
    },
    BenchmarkCase {
        query: "arrest without warrant",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "35",
        expected_subsection: None,
        category: "exact_title_phrase",
    },
    BenchmarkCase {
        query: "burden of proof",
        expected_act_id: "IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023",
        expected_section: "104",
        expected_subsection: None,
        category: "exact_title_stopword",
    },
    BenchmarkCase {
        query: "frustration of contract",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "56",
        expected_subsection: None,
        category: "doctrinal",
    },
    BenchmarkCase {
        query: "liquidated damages",
        expected_act_id: "IN-ACT-1872-indian-contract-act-1872",
        expected_section: "74",
        expected_subsection: None,
        category: "doctrinal",
    },
    BenchmarkCase {
        query: "blocking of websites",
        expected_act_id: "IN-ACT-2000-information-technology-act-2000",
        expected_section: "69A",
        expected_subsection: None,
        category: "doctrinal_colloquial",
    },
    BenchmarkCase {
        query: "anticipatry bail",
        expected_act_id: "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023",
        expected_section: "482",
        expected_subsection: None,
        category: "typo",
    },
];

struct BenchmarkSummary {
    total: usize,
    hit_at_1: usize,
    recall_at_10: usize,
    mrr: f64,
    failures: Vec<String>,
}

fn evaluate_cases(cases: &[BenchmarkCase]) -> BenchmarkSummary {
    let db_path = PathBuf::from("data/statutes.db");
    assert!(
        db_path.exists(),
        "data/statutes.db must exist to run retrieval benchmark"
    );
    let engine = LegalSearchEngine::new(&db_path).expect("LegalSearchEngine init");

    let mut hit_at_1 = 0usize;
    let mut recall_at_10 = 0usize;
    let mut rr_sum = 0.0f64;
    let mut failures = Vec::new();

    println!("\n=== Unseen Query Retrieval Benchmark ({} cases) ===", cases.len());
    for case in cases {
        let start = Instant::now();
        let results = engine
            .search(case.query, None, None, None, 10)
            .expect("search should not error");
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

        let rank = results.iter().position(|r| {
            r.act_id == case.expected_act_id
                && r.section_number.eq_ignore_ascii_case(case.expected_section)
                && case
                    .expected_subsection
                    .map_or(true, |sub| r.subsection.as_deref() == Some(sub))
        });

        match rank {
            Some(0) => {
                hit_at_1 += 1;
                recall_at_10 += 1;
                rr_sum += 1.0;
                println!(
                    "[PASS @1] {:26} | {:6.2}ms | {} sec {} ({})",
                    case.query,
                    elapsed_ms,
                    results[0].act_id,
                    results[0].section_number,
                    results[0].match_type
                );
            }
            Some(idx) => {
                recall_at_10 += 1;
                rr_sum += 1.0 / ((idx + 1) as f64);
                let top1 = format!(
                    "{} sec {} '{}' [{}]",
                    results[0].act_id, results[0].section_number, results[0].title, results[0].match_type
                );
                let msg = format!(
                    "[MISS @1, found @{}] '{}' (expected {} sec {}{}): got Top-1 = {}",
                    idx + 1,
                    case.query,
                    case.expected_act_id,
                    case.expected_section,
                    case.expected_subsection
                        .map(|s| format!("({})", s))
                        .unwrap_or_default(),
                    top1
                );
                println!("{}", msg);
                failures.push(msg);
            }
            None => {
                let top1 = results
                    .first()
                    .map(|r| {
                        format!(
                            "{} sec {} '{}' [{}]",
                            r.act_id, r.section_number, r.title, r.match_type
                        )
                    })
                    .unwrap_or_else(|| "<no results>".to_string());
                let msg = format!(
                    "[MISS @10] '{}' [{}] (expected {} sec {}{}): got Top-1 = {}",
                    case.query,
                    case.category,
                    case.expected_act_id,
                    case.expected_section,
                    case.expected_subsection
                        .map(|s| format!("({})", s))
                        .unwrap_or_default(),
                    top1
                );
                println!("{}", msg);
                failures.push(msg);
            }
        }
    }

    let total = cases.len();
    let mrr = rr_sum / (total as f64);
    println!(
        "Summary: Hit@1 = {}/{} ({:.1}%), Recall@10 = {}/{} ({:.1}%), MRR@10 = {:.3}\n",
        hit_at_1,
        total,
        (hit_at_1 as f64 / total as f64) * 100.0,
        recall_at_10,
        total,
        (recall_at_10 as f64 / total as f64) * 100.0,
        mrr
    );

    BenchmarkSummary {
        total,
        hit_at_1,
        recall_at_10,
        mrr,
        failures,
    }
}

#[test]
fn benchmark_unseen_failures_report() {
    let summary = evaluate_cases(UNSEEN_FAILURE_CASES);
    assert_eq!(summary.total, 8);
    assert_eq!(summary.recall_at_10, 8, "All 8 unseen failure cases must appear in Top 10");
    assert!(summary.hit_at_1 >= 7, "Expected >= 7/8 Hit@1, got {}/8", summary.hit_at_1);
}

#[test]
fn benchmark_unseen_failures_strict_top1() {
    let summary = evaluate_cases(UNSEEN_FAILURE_CASES);
    assert_eq!(
        summary.hit_at_1,
        summary.total,
        "Expected all {}/{} unseen benchmark queries at Rank 1 (Recall@10={}/{}):\n{}",
        summary.total,
        summary.total,
        summary.recall_at_10,
        summary.total,
        summary.failures.join("\n")
    );
}
