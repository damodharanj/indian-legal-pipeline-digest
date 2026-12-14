#!/usr/bin/env python3
"""
Phase 1: Reproducible Glossary Hygiene & Normalization Pipeline.

Reads raw `/Users/saranyadamo/Downloads/ile_legal_glossary.csv` (never mutates it)
and outputs `data/ile_legal_glossary_normalized.json` + validation summary.
"""

from __future__ import annotations

import csv
import json
import os
import re
import sqlite3
from collections import defaultdict
from pathlib import Path

RAW_CSV_PATH = Path("data/legal_glossary.csv")
OUT_JSON_PATH = Path("data/ile_legal_glossary_normalized.json")
DB_PATH = Path("data/statutes.db")

# Explicit known typo aliases in the raw CSV (moved to `typos`, never embedded)
KNOWN_TYPOS = {
    "kidnaping",
    "extrotion",
    "chiting",
    "forgry",
    "defamtion",
    "anticipatry bail",
    "specifc performance",
}

# Clean splits for under-split / space-joined single-alias rows
SPACE_JOINED_SPLITS = {
    "bailor bailee": ["bailor", "bailee"],
    "father mother natural guardian": ["father as natural guardian", "mother as natural guardian", "natural guardian"],
    "valid consent contract": ["valid consent", "free consent in contract"],
    "fraudulent inducement": ["fraudulent inducement", "fraud"],
    "promissory estoppel evidence": ["promissory estoppel", "estoppel in evidence"],
    "bailable bail": ["bail in bailable offence", "right to bail"],
}

# 2-3 char uppercase acronyms that require strict word-boundary + case-sensitive matching
CASE_SENSITIVE_ACRONYMS = {
    "IC", "ICC", "CoC", "MoA", "AoA", "AGM", "EGM", "CSR", "RPT",
    "KMP", "UTP", "PIO", "RTE", "SLP", "RCR", "CBT", "LCC",
}

# Short act-code aliases used in `note` cross-references
NOTE_ACT_PREFIXES = {
    "BNS": "Bharatiya Nyaya Sanhita, 2023",
    "BNSS": "Bharatiya Nagarik Suraksha Sanhita, 2023",
    "BSA": "Bharatiya Sakshya Adhiniyam, 2023",
    "IPC": "Indian Penal Code, 1860",
    "CrPC": "Code of Criminal Procedure, 1973",
    "IEA": "Indian Evidence Act, 1872",
    "CPC": "Code of Civil Procedure, 1908",
    "IT": "Information Technology Act, 2000",
    "ARB": "Arbitration and Conciliation Act, 1996",
    "IBC": "Insolvency and Bankruptcy Code, 2016",
    "COMP": "Companies Act, 2013",
    "CPA": "Consumer Protection Act, 2019",
    "POCSO": "Protection of Children from Sexual Offences Act, 2012",
    "CGST": "Central Goods and Services Tax Act, 2017",
    "LSA": "Legal Services Authorities Act, 1987",
    "ISA": "Indian Succession Act, 1925",
    "PAT": "Patents Act, 1970",
}


def norm_act_title(s: str) -> str:
    n = re.sub(r"[^a-z0-9]+", " ", s.lower()).strip()
    if n.startswith("the "):
        n = n[4:].strip()
    return n


def build_act_canonical_map(db_path: Path) -> dict[str, dict]:
    if not db_path.exists():
        return {}
    conn = sqlite3.connect(f"file:{db_path}?immutable=1", uri=True)
    cur = conn.cursor()
    cur.execute("SELECT act_id, act_title, COUNT(*) FROM statutes GROUP BY act_id")
    rows = cur.fetchall()
    conn.close()

    by_norm = defaultdict(list)
    for aid, title, cnt in rows:
        by_norm[norm_act_title(title)].append((aid, title, cnt))

    return {"rows": rows, "by_norm": dict(by_norm)}


def resolve_corpus_act_id(act_name: str, db_info: dict) -> str | None:
    if not db_info:
        return None
    n = norm_act_title(act_name)
    by_norm = db_info["by_norm"]
    candidates = by_norm.get(n, [])
    if not candidates:
        candidates = [
            (aid, title, cnt)
            for aid, title, cnt in db_info["rows"]
            if n in norm_act_title(title) or norm_act_title(title) in n
        ]
    if not candidates:
        return None
    # Prefer the full corpus act (highest section count) over 2-3 section seed stubs
    candidates.sort(key=lambda x: x[2], reverse=True)
    return candidates[0][0]


def parse_section(raw_sec: str) -> dict:
    s = raw_sec.strip()
    if s.lower() == "none":
        return {"raw": s, "base_section": "", "subsection": None, "kind": "none"}
    if s.startswith("Art."):
        inner = re.sub(r"^Art\.\s*", "", s).strip()
        m = re.match(r"^(\d+[A-Z]?)(?:\((.+)\))?$", inner)
        if m:
            return {
                "raw": s,
                "base_section": m.group(1),
                "subsection": m.group(2),
                "kind": "article",
            }
        return {"raw": s, "base_section": inner, "subsection": None, "kind": "article"}
    if s.startswith("Order "):
        return {"raw": s, "base_section": s, "subsection": None, "kind": "order_rule"}
    if s.startswith("Schedule Art."):
        num = re.sub(r"^Schedule Art\.\s*", "", s).strip()
        return {"raw": s, "base_section": num, "subsection": None, "kind": "schedule_article"}

    m = re.match(r"^(\d+[A-Z]?)(?:\((.+)\))?(\s+proviso)?$", s, re.IGNORECASE)
    if m:
        return {
            "raw": s,
            "base_section": m.group(1),
            "subsection": m.group(2),
            "kind": "subsection" if m.group(2) else "numeric",
        }
    return {"raw": s, "base_section": s, "subsection": None, "kind": "other"}


def parse_old_law(raw_old: str) -> dict:
    s = raw_old.strip()
    if not s:
        return {"raw": "", "is_new": False, "omitted": False, "entries": []}

    is_new = s.lower().startswith("none (new")
    omitted = "omitted" in s.lower()
    entries = []

    # Extract patterns like "IPC 415, 417, 420", "CrPC 265A-265L", "IPC 124A (no direct equivalent)"
    cleaned = re.sub(r"\([^)]*\)", "", s).strip()
    if cleaned.lower().startswith("none"):
        # Check if an omitted IPC section is mentioned inside parens, e.g. "none (IPC 309 omitted)"
        m_omit = re.search(r"(IPC|CrPC|IEA)\s+(\d+[A-Z]?)", s)
        if m_omit:
            entries.append({"act": NOTE_ACT_PREFIXES[m_omit.group(1)], "section": m_omit.group(2), "range_end": None})
        return {"raw": s, "is_new": is_new, "omitted": omitted, "entries": entries}

    # Match act prefix followed by comma-separated numbers or ranges
    m_act = re.match(r"^(IPC|CrPC|IEA)\s+(.+)$", cleaned)
    if m_act:
        act_full = NOTE_ACT_PREFIXES[m_act.group(1)]
        rest = m_act.group(2)
        for part in rest.split(","):
            part = part.strip()
            if not part:
                continue
            m_range = re.match(r"^(\d+[A-Z]?)\s*[-–]\s*(\d+[A-Z]?)$", part)
            if m_range:
                entries.append({"act": act_full, "section": m_range.group(1), "range_end": m_range.group(2)})
            else:
                entries.append({"act": act_full, "section": part, "range_end": None})

    return {"raw": s, "is_new": is_new, "omitted": omitted, "entries": entries}


def classify_law_status(entry_id: str, act: str, section: str, note: str) -> str:
    nl = note.lower()
    if "partially struck down" in nl or "struck down" in nl:
        return "struck_down"
    if "applies up to fy" in nl or "later periods under" in nl:
        return "period_limited"
    if "no longer an offence" in nl and section.lower() == "none":
        return "omitted"
    if act in ("Indian Penal Code, 1860", "Code of Criminal Procedure, 1973", "Indian Evidence Act, 1872"):
        return "repealed_replaced"
    return "in_force"


def extract_related_provisions(note: str, act: str = "") -> list[dict]:
    if not note.strip():
        return []
    related = []
    seen = set()

    # Match patterns like "BNS 100", "BSA 118", "IPC 299", "CPC Order 39", "CGST 74A", "CPA 85-86", "PAT 108"
    pattern = re.compile(
        r"\b(BNS|BNSS|BSA|IPC|CrPC|IEA|CPC|IT|ARB|IBC|COMP|CPA|POCSO|CGST|LSA|ISA|PAT)\s+"
        r"(Order\s+\d+|\d+[A-Z]?(?:\(\d+\))?(?:[-–]\d+[A-Z]?)?)"
    )
    relation = "cross_reference"
    nl = note.lower()
    if "definition in" in nl or "defined in" in nl:
        relation = "definition"
    elif "punishable under" in nl or "punishment" in nl:
        relation = "punishment"
    elif "procedure in" in nl or "procedure under" in nl:
        relation = "procedure"
    elif "reliefs in" in nl:
        relation = "relief"
    elif "later periods under" in nl:
        relation = "successor_period"

    for m in pattern.finditer(note):
        code, sec = m.group(1), m.group(2)
        act_full = NOTE_ACT_PREFIXES.get(code, code)
        key = (act_full, sec)
        if key not in seen:
            seen.add(key)
            related.append({
                "act": act_full,
                "section": sec,
                "relation": relation,
            })

    # Match Constitutional article references like "Art. 16(4A)"
    for m in re.finditer(r"\bArt\.\s*(\d+[A-Z]?(?:\([^)]+\))?)", note):
        sec = f"Art. {m.group(1)}"
        key = ("Constitution of India", sec)
        if key not in seen:
            seen.add(key)
            related.append({
                "act": "Constitution of India",
                "section": sec,
                "relation": relation,
            })

    # Match Schedule references like "First Schedule" / "Second Schedule"
    for m in re.finditer(r"\b((?:First|Second|Third|Fourth|Fifth|Sixth)\s+Schedule)\b", note, re.IGNORECASE):
        sec = m.group(1)
        act_full = act or "Self"
        key = (act_full, sec)
        if key not in seen:
            seen.add(key)
            related.append({
                "act": act_full,
                "section": sec,
                "relation": "schedule",
            })

    return related


def extract_special_law_override(gid: str, act: str, section: str, note: str) -> tuple[bool, list[str], str | None]:
    """
    Detects whether a glossary provision is a special-law override (lex specialis)
    that supersedes general BNSS/BNS provisions when its domain is invoked.
    """
    nl = note.lower()
    superseded: list[str] = []
    warning: str | None = None

    # Explicit bail override provisions (including PMLA 45 where note is blank)
    if gid == "G518" or ("ndps" in act.lower() or "narcotic drugs" in act.lower()) and section == "37":
        superseded = ["BNSS 480", "BNSS 482", "BNSS 483"]
        warning = "Special law (NDPS Act Sec. 37): twin conditions for bail override general BNSS bail provisions (BNSS 480/482/483)."
    elif gid == "G535" or ("atrocities" in act.lower() and section == "18"):
        superseded = ["BNSS 482"]
        warning = "Special law (SC/ST Atrocities Act Sec. 18): BNSS 482 anticipatory bail is barred."
    elif gid == "G543" or ("unlawful activities" in act.lower() and section == "43D(5)"):
        superseded = ["BNSS 480", "BNSS 482", "BNSS 483"]
        warning = "Special law (UAPA Sec. 43D(5)): prima facie true bar overrides general BNSS bail provisions (BNSS 480/482/483)."
    elif gid == "G358" or ("money-laundering" in act.lower() and section == "45"):
        superseded = ["BNSS 480", "BNSS 482", "BNSS 483"]
        warning = "Special law (PMLA Sec. 45): twin conditions for bail override general BNSS bail provisions (BNSS 480/482/483)."
    # Procedural special-law overrides
    elif gid == "G536" or ("atrocities" in act.lower() and section == "18A"):
        superseded = ["BNSS 173(3)"]
        warning = "Special law (SC/ST Atrocities Act Sec. 18A): no preliminary enquiry required before FIR registration (overrides BNSS 173(3))."
    elif gid == "G544" or ("unlawful activities" in act.lower() and section == "43D(2)"):
        superseded = ["BNSS 187"]
        warning = "Special law (UAPA Sec. 43D(2)): extended detention up to 180 days (overrides BNSS 187)."
    elif gid in ("G526", "G527", "G528") or ("narcotic drugs" in act.lower() and section in ("42", "43", "50")):
        superseded = ["BNSS 105", "BNSS 185"]
        warning = f"Special law (NDPS Act Sec. {section}): mandatory special search/seizure safeguards override general BNSS search provisions."
    elif gid == "G539" or ("unlawful activities" in act.lower() and section == "16"):
        superseded = ["BNS 113"]
        warning = "Special law (UAPA Sec. 16): special-Act terrorist act provision applies when UAPA is invoked."
    elif "special law" in nl or "overrides general bnss" in nl or "bnss 482 does not apply" in nl:
        if "bnss 482" in nl:
            superseded.append("BNSS 482")
        if "overrides general bnss" in nl or "bnss bail" in nl:
            for p in ("BNSS 480", "BNSS 482", "BNSS 483"):
                if p not in superseded:
                    superseded.append(p)
        warning = f"Special law ({act} Sec. {section}): {note}"

    return (bool(superseded), superseded, warning)


def main():
    if not RAW_CSV_PATH.exists():
        raise FileNotFoundError(f"Raw glossary not found at {RAW_CSV_PATH}")

    db_info = build_act_canonical_map(DB_PATH)
    with open(RAW_CSV_PATH, newline="", encoding="utf-8-sig") as f:
        rows = list(csv.DictReader(f))

    entries = []
    act_to_corpus = {}
    typos_count = 0
    split_count = 0

    for row in rows:
        gid = row["id"].strip()
        term = row["term"].strip()
        act = row["act"].strip()
        raw_sec = row["section"].strip()
        raw_old = row["old_law"].strip()
        note = row["note"].strip()

        if act not in act_to_corpus:
            act_to_corpus[act] = resolve_corpus_act_id(act, db_info)
        corpus_act_id = act_to_corpus[act]

        raw_aliases = [a.strip() for a in row["aliases"].split(";") if a.strip()]
        clean_aliases = []
        typos = []

        for a in raw_aliases:
            if a.lower() in KNOWN_TYPOS:
                typos.append(a)
                typos_count += 1
            elif a.lower() in SPACE_JOINED_SPLITS:
                for sp in SPACE_JOINED_SPLITS[a.lower()]:
                    if sp not in clean_aliases:
                        clean_aliases.append(sp)
                split_count += 1
            else:
                if a not in clean_aliases:
                    clean_aliases.append(a)

        # Ensure core short/colloquial phrases map cleanly to their canonical statutory entries
        extra_aliases = {
            "G010": ["cruelty by husband or in laws"],
            "G087": ["maintenance of wife"],
            "G144": ["fraud"],
            "G155": ["force majeure"],
            "G177": ["vicarious liability of directors"],
            "G484": ["minimum wages"],
        }
        for alias_add in extra_aliases.get(gid, []):
            if alias_add not in [x.lower() for x in clean_aliases]:
                clean_aliases.append(alias_add)

        # Tag short/acronym aliases with guard metadata
        guarded_aliases = []
        for a in clean_aliases:
            is_short = len(a) <= 4 or a in CASE_SENSITIVE_ACRONYMS
            ga_obj = {
                "text": a,
                "require_word_boundary": is_short,
                "case_sensitive": a in CASE_SENSITIVE_ACRONYMS,
            }
            if a == "18A" and "atrocities" in act.lower():
                ga_obj["context_required"] = [
                    "sc", "st", "sc/st", "atrocity", "atrocities", "caste", "tribe", "fir", "preliminary"
                ]
            guarded_aliases.append(ga_obj)

        law_status = classify_law_status(gid, act, raw_sec, note)
        parsed_sec = parse_section(raw_sec)
        parsed_old = parse_old_law(raw_old)
        related = extract_related_provisions(note, act)
        if gid == "G482":
            related.append({
                "act": "Limitation Act, 1963",
                "section": "27",
                "relation": "substantive_effect",
            })
        overrides_general_law, superseded_general_provisions, special_law_warning = extract_special_law_override(
            gid, act, raw_sec, note
        )

        entries.append({
            "id": gid,
            "term": term,
            "aliases": clean_aliases,
            "guarded_aliases": guarded_aliases,
            "typos": typos,
            "act": act,
            "corpus_act_id": corpus_act_id,
            "section": raw_sec,
            "parsed_section": parsed_sec,
            "old_law": raw_old,
            "parsed_old_law": parsed_old,
            "note": note,
            "law_status": law_status,
            "related_provisions": related,
            "overrides_general_law": overrides_general_law,
            "superseded_general_provisions": superseded_general_provisions,
            "special_law_warning": special_law_warning,
        })

    # Legacy special-status records (for queries directly targeting stayed/struck-down/omitted legacy sections)
    legacy_special_statuses = [
        {
            "act": "Indian Penal Code, 1860",
            "corpus_act_id": resolve_corpus_act_id("Indian Penal Code, 1860", db_info),
            "section": "124A",
            "term": "sedition",
            "law_status": "stayed",
            "successor_act": "Bharatiya Nyaya Sanhita, 2023",
            "successor_section": "152",
            "note": "IPC 124A proceedings stayed in S.G. Vombatkere v. Union of India (2022); replaced with BNS 152 (acts endangering sovereignty/unity)",
        },
        {
            "act": "Indian Penal Code, 1860",
            "corpus_act_id": resolve_corpus_act_id("Indian Penal Code, 1860", db_info),
            "section": "309",
            "term": "attempt to commit suicide",
            "law_status": "omitted",
            "successor_act": None,
            "successor_section": None,
            "note": "General attempt to commit suicide omitted in BNS; see BNS 226 for attempt to commit suicide to compel public servant",
        },
        {
            "act": "Indian Penal Code, 1860",
            "corpus_act_id": resolve_corpus_act_id("Indian Penal Code, 1860", db_info),
            "section": "497",
            "term": "adultery",
            "law_status": "struck_down",
            "successor_act": None,
            "successor_section": None,
            "note": "Struck down in Joseph Shine v. Union of India (2018); not in BNS",
        },
        {
            "act": "Indian Penal Code, 1860",
            "corpus_act_id": resolve_corpus_act_id("Indian Penal Code, 1860", db_info),
            "section": "377",
            "term": "unnatural offences",
            "law_status": "struck_down",
            "successor_act": None,
            "successor_section": None,
            "note": "Partially struck down in Navtej Singh Johar v. Union of India (2018); not in BNS",
        },
        {
            "act": "Information Technology Act, 2000",
            "corpus_act_id": resolve_corpus_act_id("Information Technology Act, 2000", db_info),
            "section": "66A",
            "term": "offensive messages online",
            "law_status": "struck_down",
            "successor_act": None,
            "successor_section": None,
            "note": "Struck down in Shreya Singhal v. Union of India (2015)",
        },
    ]

    # Validation summary against DB
    matched_in_db = 0
    base_matched_in_db = 0
    unmatched = []
    if DB_PATH.exists():
        conn = sqlite3.connect(f"file:{DB_PATH}?immutable=1", uri=True)
        cur = conn.cursor()
        cur.execute("SELECT act_id, section_number FROM statutes")
        db_secs = defaultdict(set)
        for aid, sec in cur.fetchall():
            db_secs[aid].add(sec.strip())
        conn.close()

        for e in entries:
            aid = e["corpus_act_id"]
            sec = e["section"]
            base = e["parsed_section"]["base_section"]
            if sec.lower() == "none":
                continue
            if aid and sec in db_secs[aid]:
                matched_in_db += 1
            elif aid and base in db_secs[aid]:
                base_matched_in_db += 1
            else:
                unmatched.append({"id": e["id"], "act": e["act"], "section": sec, "term": e["term"]})

    # Build multi-target old_law_map (dict[str, list]) so e.g. CrPC 436A -> [G086, G632]
    old_law_map: dict[str, list[dict]] = defaultdict(list)
    for e in entries:
        for old_ref in e["parsed_old_law"]["entries"]:
            old_act = old_ref["act"]
            sec = old_ref["section"]
            key = f"{old_act}::{sec}".lower()
            old_law_map[key].append({
                "id": e["id"],
                "act": e["act"],
                "section": e["section"],
                "term": e["term"],
            })

    output = {
        "version": 2,
        "source_file": str(RAW_CSV_PATH),
        "stats": {
            "total_entries": len(entries),
            "distinct_acts": len(act_to_corpus),
            "acts_mapped_to_corpus": sum(1 for v in act_to_corpus.values() if v),
            "typos_separated": typos_count,
            "space_joined_splits": split_count,
            "exact_section_matches": matched_in_db,
            "base_section_matches": base_matched_in_db,
            "unmatched_sections": len(unmatched),
            "special_law_overrides": sum(1 for e in entries if e["overrides_general_law"]),
            "old_law_keys": len(old_law_map),
        },
        "act_canonical_map": act_to_corpus,
        "old_law_map": dict(old_law_map),
        "legacy_special_statuses": legacy_special_statuses,
        "entries": entries,
    }

    OUT_JSON_PATH.parent.mkdir(parents=True, exist_ok=True)
    with open(OUT_JSON_PATH, "w", encoding="utf-8") as f:
        json.dump(output, f, indent=2, ensure_ascii=False)

    print(json.dumps(output["stats"], indent=2))
    print(f"Wrote normalized glossary to {OUT_JSON_PATH}")


if __name__ == "__main__":
    main()
