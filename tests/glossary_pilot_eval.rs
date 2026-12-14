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
    assert!(
        contract_entries.len() >= 29,
        "Expected at least 29 Contract Act glossary entries, got {}",
        contract_entries.len()
    );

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
fn test_pilot_full_glossary_633_benchmark() {
    let eng = engine();
    let store = GlossaryStore::load_default();
    assert!(
        store.entries.len() >= 633,
        "Expected at least 633 glossary entries, got {}",
        store.entries.len()
    );

    let mut in_corpus_total = 0usize;
    let mut in_corpus_top1 = 0usize;
    let mut in_corpus_top3 = 0usize;
    let mut missing_from_corpus = 0usize;
    let mut missing_acts = HashSet::new();
    let mut misses = Vec::new();
    let mut latencies_ms = Vec::with_capacity(store.entries.len());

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
        let t0 = std::time::Instant::now();
        let res = eng.search(&entry.term, None, None, None, 5).expect("search");
        latencies_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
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

    latencies_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p50 = latencies_ms.get(latencies_ms.len() / 2).copied().unwrap_or(0.0);
    let p95 = latencies_ms
        .get(((latencies_ms.len() as f64) * 0.95) as usize)
        .copied()
        .unwrap_or(0.0);

    let top1_pct = (in_corpus_top1 as f64) * 100.0 / (in_corpus_total.max(1) as f64);
    let top3_pct = (in_corpus_top3 as f64) * 100.0 / (in_corpus_total.max(1) as f64);
    println!(
        "\n=== Full Glossary Benchmark (633 entries / 64 Acts) ===\n  In-corpus: {} | Missing from corpus: {}\n  Top-1: {}/{} ({:.1}%)\n  Top-3: {}/{} ({:.1}%)\n  Latency: p50 = {:.1} ms, p95 = {:.1} ms",
        in_corpus_total, missing_from_corpus, in_corpus_top1, in_corpus_total, top1_pct, in_corpus_top3, in_corpus_total, top3_pct, p50, p95
    );
    for m in misses.iter().take(25) {
        println!("  {}", m);
    }

    assert_eq!(
        missing_from_corpus, 0,
        "Expected 0 missing entries from corpus, got {} ({:?})",
        missing_from_corpus, missing_acts
    );
    assert!(
        top1_pct >= 95.0,
        "Expected >=95% Top-1 on in-corpus glossary terms, got {:.1}%",
        top1_pct
    );
}

#[test]
fn test_special_act_and_bail_override_stress_suite() {
    let eng = engine();

    // 1. Special-law bail overrides (verbatim + paraphrased lawyer queries) MUST rank #1
    let bail_overrides = [
        ("bail in NDPS case", "IN-ACT-1985-narcotic-drugs-and-psychotropic-substances-act-1985", "37"),
        ("commercial quantity ganja bail", "IN-ACT-1985-narcotic-drugs-and-psychotropic-substances-act-1985", "37"),
        ("bail for commercial quantity ganja recovery under NDPS", "IN-ACT-1985-narcotic-drugs-and-psychotropic-substances-act-1985", "37"),
        ("anticipatory bail in SC/ST atrocities case", "IN-ACT-1989-scheduled-castes-and-the-scheduled-tribes-prevention-of-atrocities-act-1989", "18"),
        ("can accused get pre-arrest bail under SC ST act", "IN-ACT-1989-scheduled-castes-and-the-scheduled-tribes-prevention-of-atrocities-act-1989", "18"),
        ("can accused get pre-arrest bail in caste atrocity FIR", "IN-ACT-1989-scheduled-castes-and-the-scheduled-tribes-prevention-of-atrocities-act-1989", "18"),
        ("bail under UAPA", "IN-ACT-1967-unlawful-activities-prevention-act-1967", "43D"),
        ("UAPA terrorist act bail", "IN-ACT-1967-unlawful-activities-prevention-act-1967", "43D"),
        ("bail conditions in UAPA terror funding case", "IN-ACT-1967-unlawful-activities-prevention-act-1967", "43D"),
        ("PMLA bail", "IN-ACT-2003-prevention-of-money-laundering-act-2002", "45"),
        ("anticipatory bail money laundering ED case", "IN-ACT-2003-prevention-of-money-laundering-act-2002", "45"),
        ("anticipatory bail in ED money laundering case", "IN-ACT-2003-prevention-of-money-laundering-act-2002", "45"),
    ];

    for (q, exp_act, exp_sec) in bail_overrides {
        let res = eng.search(q, None, None, None, 5).expect("search");
        assert!(
            !res.is_empty() && res[0].act_id == exp_act && res[0].section_number == exp_sec,
            "Special-law bail override '{}' expected {} sec {}, got {:?}",
            q,
            exp_act,
            exp_sec,
            res.first().map(|r| (&r.act_id, &r.section_number, &r.score))
        );
        assert_eq!(
            res[0].special_law_override,
            Some(true),
            "Expected special_law_override=true on '{}'",
            q
        );
        if exp_sec == "18" && exp_act.contains("atrocities") {
            let note = res[0].legal_note.as_deref().unwrap_or("");
            assert!(
                note.contains("482") && note.to_ascii_lowercase().contains("barred"),
                "Expected BNSS 482 bar warning on SC/ST 18, got '{}'",
                note
            );
        }
    }

    // 2. General bail control queries (must NOT regress)
    for (q, exp_sec) in [
        ("anticipatory bail", "482"),
        ("regular bail in non-bailable offence", "480"),
        ("default bail chargesheet not filed", "187"),
    ] {
        let res = eng.search(q, None, None, None, 3).expect("search");
        assert!(
            !res.is_empty()
                && res[0].act_id == "IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023"
                && res[0].section_number == exp_sec,
            "General bail control '{}' expected BNSS {}, got {:?}",
            q,
            exp_sec,
            res.first().map(|r| (&r.act_id, &r.section_number))
        );
    }

    // 3. Special-law procedure overrides
    for (q, exp_act, exp_sec) in [
        ("180 days detention under UAPA", "IN-ACT-1967-unlawful-activities-prevention-act-1967", "43D"),
        ("preliminary enquiry before FIR in SC ST atrocity case", "IN-ACT-1989-scheduled-castes-and-the-scheduled-tribes-prevention-of-atrocities-act-1989", "18A"),
        ("personal search before magistrate in NDPS", "IN-ACT-1985-narcotic-drugs-and-psychotropic-substances-act-1985", "50"),
    ] {
        let res = eng.search(q, None, None, None, 3).expect("search");
        assert!(
            !res.is_empty() && res[0].act_id == exp_act && res[0].section_number == exp_sec,
            "Special-law procedure '{}' expected {} sec {}, got {:?}",
            q,
            exp_act,
            exp_sec,
            res.first().map(|r| (&r.act_id, &r.section_number))
        );
    }

    // 4. Weak domains from lawyer review (Labour Codes, IP Acts, Arms Act)
    let domain_checks = [
        ("minimum wages", "IN-ACT-2019-code-on-wages-2019", "5"),
        ("retrenchment compensation", "IN-ACT-2020-industrial-relations-code-2020", "70"),
        ("payment of gratuity", "IN-ACT-2020-code-on-social-security-2020", "53"),
        ("maternity leave 26 weeks", "IN-ACT-2020-code-on-social-security-2020", "60"),
        ("gig workers social security", "IN-ACT-2020-code-on-social-security-2020", "114"),
        ("8 hours daily working hours", "IN-ACT-2020-occupational-safety-health-and-working-conditions-code-2020", "25"),
        ("passing off trademark", "IN-ACT-1999-trade-marks-act-1999", "27"),
        ("fair dealing copyright", "IN-ACT-1957-copyright-act-1957", "52"),
        ("section 3(d) patent non-patentable", "IN-ACT-1970-patents-act-1970", "3"),
        ("compulsory licence patent", "IN-ACT-1970-patents-act-1970", "84"),
        ("design piracy", "IN-ACT-2000-designs-act-2000", "22"),
        ("unlicensed firearm possession", "IN-ACT-1959-arms-act-1959", "25"),
        ("gun licence", "IN-ACT-1959-arms-act-1959", "3"),
        ("firing illegal weapon", "IN-ACT-1959-arms-act-1959", "27"),
    ];

    for (q, exp_act, exp_sec) in domain_checks {
        let res = eng.search(q, None, None, None, 3).expect("search");
        assert!(
            !res.is_empty() && res[0].act_id == exp_act && res[0].section_number == exp_sec,
            "Weak-domain query '{}' expected {} sec {}, got {:?}",
            q,
            exp_act,
            exp_sec,
            res.first().map(|r| (&r.act_id, &r.section_number))
        );
    }
}

#[test]
fn test_latency_stage_breakdown_30_queries() {
    let eng = engine();
    let queries = [
        "murder", "anticipatory bail", "cheating", "dowry death", "default bail",
        "bail in NDPS commercial quantity", "anticipatory bail in SC/ST atrocities case",
        "bail under UAPA", "PMLA bail twin conditions", "minimum wages",
        "retrenchment compensation", "payment of gratuity", "passing off trademark",
        "fair dealing copyright", "compulsory licence patent", "unlicensed firearm possession",
        "adverse possession", "vicarious liability of directors", "force majeure",
        "maintenance of wife", "res judicata", "specific performance",
        "dishonour of cheque", "electronic evidence certificate", "burden of proof",
        "temporary injunction", "arbitration agreement", "corporate insolvency resolution",
        "oppression and mismanagement", "right to information appeal",
    ];
    // Warm up models once
    let _ = eng.search_with_timings("warmup query", None, None, None, 10).expect("warmup");

    let mut gl = Vec::with_capacity(queries.len());
    let mut lex = Vec::with_capacity(queries.len());
    let mut vec_t = Vec::with_capacity(queries.len());
    let mut ce = Vec::with_capacity(queries.len());
    let mut tot = Vec::with_capacity(queries.len());
    let mut ce_k = Vec::with_capacity(queries.len());

    for q in queries {
        let (_, t) = eng.search_with_timings(q, None, None, None, 10).expect("profile");
        gl.push(t.glossary_ms);
        lex.push(t.lexical_ms);
        vec_t.push(t.vector_ms);
        ce.push(t.cross_encoder_ms);
        tot.push(t.total_ms);
        ce_k.push(t.ce_candidates);
    }

    let pct = |mut v: Vec<f64>| -> (f64, f64) {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p50 = v[v.len() / 2];
        let p95 = v[((v.len() as f64) * 0.95) as usize];
        (p50, p95)
    };
    let (gl50, gl95) = pct(gl);
    let (lx50, lx95) = pct(lex);
    let (vc50, vc95) = pct(vec_t);
    let (ce50, ce95) = pct(ce);
    let (tt50, tt95) = pct(tot);
    let avg_k = ce_k.iter().sum::<usize>() as f64 / ce_k.len() as f64;

    println!(
        "\n=== Per-Stage Latency Breakdown (30 queries, avg CE K={:.1}) ===\n\
         Glossary:      p50={:.1}ms  p95={:.1}ms\n\
         Lexical:       p50={:.1}ms  p95={:.1}ms\n\
         Vector+Embed:  p50={:.1}ms  p95={:.1}ms\n\
         Cross-Encoder: p50={:.1}ms  p95={:.1}ms\n\
         Total:         p50={:.1}ms  p95={:.1}ms",
        avg_k, gl50, gl95, lx50, lx95, vc50, vc95, ce50, ce95, tt50, tt95
    );
}
