use indian_legal_engine::search::glossary::GlossaryStore;
use indian_legal_engine::search::indexer::LegalSearchEngine;
use std::collections::HashSet;
use std::path::PathBuf;

fn engine() -> LegalSearchEngine {
    let db_path = PathBuf::from("data/statutes.db");
    assert!(db_path.exists(), "data/statutes.db must exist");
    LegalSearchEngine::new(&db_path).expect("LegalSearchEngine init")
}

#[test]
fn test_pilot_contract_act_29_entries() {
    let eng = engine();
    let store = GlossaryStore::load_default();
    let contract_entries: Vec<_> = store
        .entries
        .iter()
        .filter(|e| e.act == "Indian Contract Act, 1872")
        .collect();
    assert_eq!(contract_entries.len(), 29, "Expected 29 Contract Act glossary entries");

    let mut passed_top1 = 0usize;
    let mut passed_top3 = 0usize;
    let mut misses = Vec::new();

    for entry in &contract_entries {
        let base_sec = &entry.parsed_section.base_section;
        let res = eng.search(&entry.term, None, None, None, 5).expect("search");
        let rank = res.iter().position(|r| {
            r.act_id == "IN-ACT-1872-indian-contract-act-1872"
                && (r.section_number.eq_ignore_ascii_case(&entry.section)
                    || r.section_number.eq_ignore_ascii_case(base_sec))
        });
        match rank {
            Some(0) => {
                passed_top1 += 1;
                passed_top3 += 1;
            }
            Some(r) if r < 3 => {
                passed_top3 += 1;
                misses.push(format!("{} (Sec {}): found @{}", entry.term, entry.section, r + 1));
            }
            _ => {
                let got = res
                    .first()
                    .map(|r| format!("{} sec {}", r.act_id, r.section_number))
                    .unwrap_or_else(|| "NONE".to_string());
                misses.push(format!("{} (Sec {}): MISS (top1={})", entry.term, entry.section, got));
            }
        }
    }

    println!(
        "\nContract Act 29-entry eval: Top-1 = {}/29, Top-3 = {}/29",
        passed_top1, passed_top3
    );
    for m in &misses {
        println!("  {}", m);
    }

    // Specific critical checks: free consent (14), coercion (15), undue influence (16), bailment (148), bailor, bailee
    for (q, expected_sec) in [
        ("free consent", "14"),
        ("coercion", "15"),
        ("undue influence", "16"),
        ("bailment", "148"),
        ("bailor", "148"),
        ("bailee", "148"),
    ] {
        let res = eng.search(q, None, None, None, 3).expect("search");
        assert!(
            !res.is_empty()
                && res[0].act_id == "IN-ACT-1872-indian-contract-act-1872"
                && res[0].section_number == expected_sec,
            "Expected '{}' -> Contract Act Sec {}, got {:?}",
            q,
            expected_sec,
            res.first().map(|r| (&r.act_id, &r.section_number))
        );
    }

    assert_eq!(passed_top3, 29, "All 29 Contract Act entries must be in Top-3");
}

#[test]
fn test_pilot_temporal_special_status_and_disambiguation() {
    let eng = engine();

    // 1. Live default precedence
    let sed = eng.search("sedition", None, None, None, 5).expect("search");
    assert!(!sed.is_empty());
    assert_eq!(sed[0].act_id, "IN-ACT-2023-bharatiya-nyaya-sanhita-2023");
    assert_eq!(sed[0].section_number, "152");
    assert_eq!(sed[0].law_status.as_deref(), Some("in_force"));
    assert!(sed[0]
        .legal_note
        .as_deref()
        .unwrap_or("")
        .contains("Vombatkere"));

    for (q, exp_act, exp_sec) in [
        ("murder", "IN-ACT-2023-bharatiya-nyaya-sanhita-2023", "103"),
        ("cheating", "IN-ACT-2023-bharatiya-nyaya-sanhita-2023", "318"),
        ("anticipatory bail", "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023", "482"),
        ("chiting", "IN-ACT-2023-bharatiya-nyaya-sanhita-2023", "318"),
        ("rajdroh", "IN-ACT-2023-bharatiya-nyaya-sanhita-2023", "152"),
        ("hatya", "IN-ACT-2023-bharatiya-nyaya-sanhita-2023", "103"),
    ] {
        let res = eng.search(q, None, None, None, 3).expect("search");
        assert!(
            !res.is_empty() && res[0].act_id == exp_act && res[0].section_number == exp_sec,
            "Query '{}' expected {} sec {}, got {:?}",
            q,
            exp_act,
            exp_sec,
            res.first().map(|r| (&r.act_id, &r.section_number))
        );
    }

    // 2. Explicit legacy intent
    let ipc_124a = eng.search("IPC 124A", None, None, None, 5).expect("search");
    assert!(!ipc_124a.is_empty());
    assert_eq!(ipc_124a[0].act_id, "IN-ACT-1860-indian-penal-code-1860");
    assert_eq!(ipc_124a[0].section_number, "124A");
    assert_eq!(ipc_124a[0].law_status.as_deref(), Some("stayed"));
    assert!(ipc_124a
        .iter()
        .any(|r| r.act_id == "IN-ACT-2023-bharatiya-nyaya-sanhita-2023" && r.section_number == "152"));

    let crpc_438 = eng.search("CrPC 438", None, None, None, 5).expect("search");
    assert!(!crpc_438.is_empty());
    assert_eq!(crpc_438[0].act_id, "IN-ACT-1974-code-of-criminal-procedure-1973");
    assert!(crpc_438
        .iter()
        .any(|r| r.act_id == "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023" && r.section_number == "482"));

    let fir_2021 = eng.search("2021 FIR under IPC 420", None, None, None, 5).expect("search");
    assert!(!fir_2021.is_empty());
    assert_eq!(fir_2021[0].act_id, "IN-ACT-1860-indian-penal-code-1860");
    assert_eq!(fir_2021[0].section_number, "420");

    // 3. Omitted / struck-down
    let adultery = eng.search("adultery", None, None, None, 3).expect("search");
    assert!(!adultery.is_empty());
    assert_eq!(adultery[0].law_status.as_deref(), Some("struck_down"));

    let ipc_497 = eng.search("IPC 497", None, None, None, 3).expect("search");
    assert!(!ipc_497.is_empty());
    assert_eq!(ipc_497[0].law_status.as_deref(), Some("struck_down"));

    let ipc_377 = eng.search("IPC 377", None, None, None, 3).expect("search");
    assert!(!ipc_377.is_empty());
    assert_eq!(ipc_377[0].law_status.as_deref(), Some("struck_down"));

    let s66a = eng.search("section 66A IT Act", None, None, None, 3).expect("search");
    assert!(!s66a.is_empty());
    assert_eq!(s66a[0].law_status.as_deref(), Some("struck_down"));

    let ipc_309 = eng
        .search("attempt to commit suicide IPC 309", None, None, None, 3)
        .expect("search");
    assert!(!ipc_309.is_empty());
    assert_eq!(ipc_309[0].law_status.as_deref(), Some("omitted"));

    // 4. Period-limited
    let cgst = eng
        .search("GST demand without fraud", None, None, None, 3)
        .expect("search");
    assert!(!cgst.is_empty());
    assert_eq!(
        cgst[0].act_id,
        "IN-ACT-2017-central-goods-and-services-tax-act-2017"
    );
    assert_eq!(cgst[0].section_number, "73");
    assert_eq!(cgst[0].law_status.as_deref(), Some("period_limited"));

    // 5. Multi-Act disambiguation
    let duress_contract = eng
        .search("duress in signing a contract", None, None, None, 3)
        .expect("search");
    assert_eq!(duress_contract[0].act_id, "IN-ACT-1872-indian-contract-act-1872");
    assert_eq!(duress_contract[0].section_number, "15");

    let duress_bns = eng
        .search("act done under threat duress offence", None, None, None, 3)
        .expect("search");
    assert_eq!(duress_bns[0].act_id, "IN-ACT-2023-bharatiya-nyaya-sanhita-2023");
    assert_eq!(duress_bns[0].section_number, "32");

    let arb_9 = eng
        .search("section 9 petition interim relief arbitration", None, None, None, 3)
        .expect("search");
    assert_eq!(arb_9[0].act_id, "IN-ACT-1996-arbitration-and-conciliation-act-1996");
    assert_eq!(arb_9[0].section_number, "9");

    let ibc_9 = eng
        .search("section 9 petition operational creditor", None, None, None, 3)
        .expect("search");
    assert_eq!(ibc_9[0].act_id, "IN-ACT-2016-insolvency-and-bankruptcy-code-2016");
    assert_eq!(ibc_9[0].section_number, "9");

    let fraud_contract = eng
        .search("fraud in contract inducement", None, None, None, 3)
        .expect("search");
    assert_eq!(fraud_contract[0].act_id, "IN-ACT-1872-indian-contract-act-1872");
    assert_eq!(fraud_contract[0].section_number, "17");

    let fraud_420 = eng.search("cheating fraud 420", None, None, None, 3).expect("search");
    assert_eq!(fraud_420[0].act_id, "IN-ACT-2023-bharatiya-nyaya-sanhita-2023");
    assert_eq!(fraud_420[0].section_number, "318");

    // 6. Negative short-acronym guard: IC must NOT fire on "public" or "traffic"
    let neg = eng.search("public traffic", None, None, None, 3).expect("search");
    assert!(
        !neg.iter().any(|r| {
            r.retrieval_signals
                .as_ref()
                .and_then(|s| s.glossary_hit.as_deref())
                == Some("IC")
        }),
        "IC acronym must not false-fire on 'public traffic'"
    );
}

#[test]
fn test_pilot_full_glossary_482_benchmark() {
    let eng = engine();
    let store = GlossaryStore::load_default();
    assert_eq!(store.entries.len(), 482);

    let mut in_corpus_total = 0usize;
    let mut in_corpus_top1 = 0usize;
    let mut in_corpus_top3 = 0usize;
    let mut missing_from_corpus = 0usize;
    let mut missing_acts = HashSet::new();
    let mut misses = Vec::new();

    for entry in &store.entries {
        let Some(ref aid) = entry.corpus_act_id else {
            missing_from_corpus += 1;
            missing_acts.insert(entry.act.clone());
            continue;
        };

        // Check if this (act_id, section) exists in statutes.db
        let base_sec = &entry.parsed_section.base_section;
        let is_in_corpus = entry.parsed_section.kind == "none"
            || eng.get_by_act_and_section(aid, &entry.section).ok().flatten().is_some()
            || (!base_sec.is_empty()
                && eng.get_by_act_and_section(aid, base_sec).ok().flatten().is_some());

        if !is_in_corpus {
            missing_from_corpus += 1;
            missing_acts.insert(entry.act.clone());
            continue;
        }

        in_corpus_total += 1;
        let res = eng.search(&entry.term, None, None, None, 5).expect("search");
        let rank = if entry.parsed_section.kind == "none" {
            res.iter().position(|r| {
                r.law_status.as_deref() == Some(entry.law_status.as_str())
            })
        } else {
            res.iter().position(|r| {
                r.act_id == *aid
                    && (r.section_number.eq_ignore_ascii_case(&entry.section)
                        || r.section_number.eq_ignore_ascii_case(base_sec))
            })
        };

        match rank {
            Some(0) => {
                in_corpus_top1 += 1;
                in_corpus_top3 += 1;
            }
            Some(r) if r < 3 => {
                in_corpus_top3 += 1;
                misses.push(format!(
                    "[TOP3 @{}] {} | {} ({} sec {})",
                    r + 1,
                    entry.id,
                    entry.term,
                    entry.act,
                    entry.section
                ));
            }
            _ => {
                let got = res
                    .first()
                    .map(|r| format!("{} sec {}", r.act_id, r.section_number))
                    .unwrap_or_else(|| "NONE".to_string());
                misses.push(format!(
                    "[MISS] {} | {} ({} sec {}) -> got {}",
                    entry.id, entry.term, entry.act, entry.section, got
                ));
            }
        }
    }

    let top1_pct = (in_corpus_top1 as f64) * 100.0 / (in_corpus_total.max(1) as f64);
    let top3_pct = (in_corpus_top3 as f64) * 100.0 / (in_corpus_total.max(1) as f64);
    println!(
        "\n=== Full Glossary Benchmark (482 entries) ===\n  In-corpus: {} | Missing from corpus: {}\n  Top-1: {}/{} ({:.1}%)\n  Top-3: {}/{} ({:.1}%)",
        in_corpus_total, missing_from_corpus, in_corpus_top1, in_corpus_total, top1_pct, in_corpus_top3, in_corpus_total, top3_pct
    );
    for m in misses.iter().take(25) {
        println!("  {}", m);
    }

    assert!(
        top1_pct >= 95.0,
        "Expected >=95% Top-1 on in-corpus glossary terms, got {:.1}%",
        top1_pct
    );
}
