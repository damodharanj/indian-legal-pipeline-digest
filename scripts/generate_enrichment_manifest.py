#!/usr/bin/env python3
"""
Offline Corpus-Wide Doc2Query Manifest Generator for Indian Legal OKF Corpus.

Iterates over OKF `sec-*.md` files in `knowledge-base/central-acts/`, calls a fast
LLM API (Gemini or OpenAI-compatible) to extract grounded doctrinal names,
colloquial search queries, plain-English summaries, and subsection-specific
doctrines, and writes a resumable JSONL manifest compatible with:

    cargo run --release -- enrich --manifest knowledge-base/enrichment/doc2query.jsonl

Zero external dependencies (Python 3.9+ stdlib only).
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import random
import re
import sys
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

CORE_ACT_PREFIXES = (
    "in-act-1950-constitution-of-india",
    "in-act-2023-bharatiya-nyaya-sanhita-2023",
    "in-act-2023-bharatiya-nagarik-suraksha-sanhita-2023",
    "in-act-2023-bharatiya-sakshya-adhiniyam-2023",
    "in-act-1872-indian-contract-act-1872",
    "in-act-1908-code-of-civil-procedure-1908",
    "in-act-1882-transfer-of-property-act-1882",
    "in-act-1963-specific-relief-act-1963",
    "in-act-2000-information-technology-act-2000",
    "in-act-2013-companies-act-2013",
    "in-act-2016-insolvency-and-bankruptcy-code-2016",
    "in-act-1996-arbitration-and-conciliation-act-1996",
    "in-act-1881-negotiable-instruments-act-1881",
    "in-act-1963-limitation-act-1963",
    "in-act-2019-consumer-protection-act-2019",
    "in-act-2023-digital-personal-data-protection-act-2023",
)

GENERIC_STOP_TERMS = {
    "indian law",
    "law",
    "section",
    "act",
    "statute",
    "provision",
    "legal",
    "india",
    "court",
    "rules",
    "regulation",
    "parliament",
}

SYSTEM_PROMPT = """You are an expert Indian statutory law indexer.
Given ONE statutory section (Act title, section number, heading, and full text),
return a single JSON object with strictly grounded retrieval metadata:
{
  "doctrinal_names": ["..."],
  "colloquial_queries": ["..."],
  "plain_english_summary": "...",
  "subsection_doctrines": {"3": ["..."]}
}

Rules:
1. doctrinal_names: Established Indian legal doctrines, maxims, or common-law labels
   specifically embodied by THIS section (e.g., "res judicata", "default bail",
   "frustration of contract", "liquidated damages"). Return [] if none apply. NEVER invent.
2. colloquial_queries: 5 to 8 realistic, natural queries a lawyer or citizen would
   search to find THIS section (plain language, practical phrasing, legacy terms).
   Avoid generic phrases like "indian law" or "section".
3. plain_english_summary: 1 to 2 concise sentences in modern legal English explaining
   what this section actually does.
4. subsection_doctrines: Map of subsection number (e.g. "3") to doctrinal names/queries
   ONLY when a specific subsection carries a distinct legal doctrine. Return {} otherwise.
5. Output ONLY valid JSON, no markdown fences or commentary."""


def parse_okf_markdown(path: Path) -> Optional[Dict[str, Any]]:
    """Extract key frontmatter fields and body text from an OKF section Markdown file."""
    text = path.read_text(encoding="utf-8", errors="replace")
    if not text.startswith("---\n"):
        return None
    end_idx = text.find("\n---\n", 4)
    if end_idx == -1:
        return None
    fm_raw = text[4:end_idx]
    body = text[end_idx + 5 :].strip()

    def extract_scalar(key: str) -> str:
        m = re.search(rf"^{re.escape(key)}:\s*(.+)$", fm_raw, re.MULTILINE)
        if not m:
            return ""
        val = m.group(1).strip()
        if (val.startswith("'") and val.endswith("'")) or (val.startswith('"') and val.endswith('"')):
            val = val[1:-1]
        return val

    sec_id = extract_scalar("id")
    act_id = extract_scalar("act_id")
    act_title = extract_scalar("act_title")
    section_number = extract_scalar("section_number")
    title = extract_scalar("title")
    if not sec_id or not act_id or not section_number or not title:
        return None

    return {
        "id": sec_id,
        "act_id": act_id,
        "act_title": act_title,
        "section_number": section_number,
        "title": title,
        "body": body[:6000],
        "path": str(path),
    }


def call_gemini(
    api_key: str, model: str, user_prompt: str, timeout: float = 45.0
) -> str:
    url = (
        f"https://generativelanguage.googleapis.com/v1beta/models/"
        f"{model}:generateContent?key={api_key}"
    )
    payload = {
        "system_instruction": {"parts": [{"text": SYSTEM_PROMPT}]},
        "contents": [{"role": "user", "parts": [{"text": user_prompt}]}],
        "generationConfig": {
            "temperature": 0.1,
            "responseMimeType": "application/json",
        },
    }
    req = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    return data["candidates"][0]["content"]["parts"][0]["text"]


def call_openai_compatible(
    api_key: str, base_url: str, model: str, user_prompt: str, timeout: float = 45.0
) -> str:
    url = f"{base_url.rstrip('/')}/chat/completions"
    payload = {
        "model": model,
        "temperature": 0.1,
        "response_format": {"type": "json_object"},
        "messages": [
            {"role": "system", "content": SYSTEM_PROMPT},
            {"role": "user", "content": user_prompt},
        ],
    }
    req = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers={
            "Content-Type": "application/json",
            "Authorization": f"Bearer {api_key}",
        },
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    return data["choices"][0]["message"]["content"]


def call_llm_with_backoff(
    provider: str,
    api_key: str,
    base_url: str,
    model: str,
    user_prompt: str,
    max_retries: int = 5,
) -> str:
    for attempt in range(max_retries):
        try:
            if provider == "gemini":
                return call_gemini(api_key, model, user_prompt)
            return call_openai_compatible(api_key, base_url, model, user_prompt)
        except urllib.error.HTTPError as e:
            if e.code in (429, 500, 502, 503, 504) and attempt + 1 < max_retries:
                sleep_s = (2**attempt) + random.uniform(0.1, 0.8)
                time.sleep(sleep_s)
                continue
            raise
        except (urllib.error.URLError, TimeoutError, json.JSONDecodeError, KeyError, IndexError):
            if attempt + 1 < max_retries:
                time.sleep((1.5**attempt) + random.uniform(0.1, 0.5))
                continue
            raise
    raise RuntimeError("Exhausted retries")


def clean_term_list(raw: Any, max_items: int = 10) -> List[str]:
    if not isinstance(raw, list):
        return []
    out: List[str] = []
    seen = set()
    for item in raw:
        if not isinstance(item, str):
            continue
        cleaned = " ".join(item.strip().split())
        lower = cleaned.lower()
        if (
            len(cleaned) < 3
            or len(cleaned) > 120
            or lower in GENERIC_STOP_TERMS
            or lower in seen
        ):
            continue
        seen.add(lower)
        out.append(cleaned)
        if len(out) >= max_items:
            break
    return out


def validate_and_build_record(
    section: Dict[str, Any], raw_json_text: str
) -> Optional[Dict[str, Any]]:
    text = raw_json_text.strip()
    if text.startswith("```"):
        text = re.sub(r"^```(?:json)?\s*|\s*```$", "", text, flags=re.DOTALL).strip()

    parsed = json.loads(text)
    if not isinstance(parsed, dict):
        return None

    doctrinal_names = clean_term_list(parsed.get("doctrinal_names"), max_items=8)
    colloquial_queries = clean_term_list(parsed.get("colloquial_queries"), max_items=8)
    summary_raw = parsed.get("plain_english_summary") or parsed.get("summary") or ""
    summary = " ".join(str(summary_raw).strip().split())

    if len(colloquial_queries) < 2 and len(doctrinal_names) == 0:
        return None
    if len(summary) < 15:
        return None

    sub_raw = parsed.get("subsection_doctrines", {})
    subsection_doctrines: Dict[str, List[str]] = {}
    if isinstance(sub_raw, dict):
        for k, v in sub_raw.items():
            sub_key = str(k).strip().strip("()")
            if not sub_key or len(sub_key) > 12:
                continue
            vals = clean_term_list(v, max_items=6)
            if vals:
                subsection_doctrines[sub_key] = vals

    return {
        "id": section["id"],
        "act_id": section["act_id"],
        "section_number": section["section_number"],
        "doctrinal_names": doctrinal_names,
        "colloquial_queries": colloquial_queries,
        "summary": summary,
        "subsection_doctrines": subsection_doctrines,
    }


def collect_sections(
    kb_dir: Path, all_acts: bool, act_filters: Optional[List[str]]
) -> List[Dict[str, Any]]:
    acts_root = kb_dir / "central-acts"
    if not acts_root.is_dir():
        raise FileNotFoundError(f"Missing directory: {acts_root}")

    sections: List[Dict[str, Any]] = []
    for act_dir in sorted(acts_root.iterdir()):
        if not act_dir.is_dir():
            continue
        name = act_dir.name.lower()
        if act_filters:
            if not any(f.lower() in name for f in act_filters):
                continue
        elif not all_acts:
            if not any(name.startswith(p) for p in CORE_ACT_PREFIXES):
                continue

        sec_dir = act_dir / "sections"
        if not sec_dir.is_dir():
            continue
        for md_path in sorted(sec_dir.glob("sec-*.md")):
            parsed = parse_okf_markdown(md_path)
            if parsed is not None:
                sections.append(parsed)
    return sections


def load_existing_ids(output_path: Path) -> set[str]:
    done: set[str] = set()
    if not output_path.exists():
        return done
    with output_path.open("r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
                if isinstance(obj, dict) and obj.get("id"):
                    done.add(str(obj["id"]).lower())
            except json.JSONDecodeError:
                continue
    return done


def detect_provider_and_key(
    provider_arg: str,
) -> Tuple[str, str, str, str]:
    gemini_key = os.environ.get("GEMINI_API_KEY", "").strip()
    openai_key = os.environ.get("OPENAI_API_KEY", "").strip()
    base_url = os.environ.get("LLM_BASE_URL", "https://api.openai.com/v1").strip()
    model = os.environ.get("LLM_MODEL", "").strip()

    if provider_arg == "gemini" or (provider_arg == "auto" and gemini_key):
        return (
            "gemini",
            gemini_key,
            "",
            model or "gemini-2.0-flash",
        )
    if provider_arg == "openai" or (provider_arg == "auto" and openai_key):
        return (
            "openai",
            openai_key,
            base_url,
            model or "gpt-4o-mini",
        )
    return ("auto", "", base_url, model or "gemini-2.0-flash")


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Generate corpus-wide Doc2Query enrichment JSONL manifest for OKF sections."
    )
    parser.add_argument(
        "--kb-dir",
        type=Path,
        default=Path("knowledge-base"),
        help="Path to OKF knowledge-base directory (default: knowledge-base)",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=Path("knowledge-base/enrichment/doc2query.jsonl"),
        help="Output JSONL manifest path",
    )
    parser.add_argument(
        "--provider",
        choices=["auto", "gemini", "openai"],
        default="auto",
        help="LLM API provider (auto detects GEMINI_API_KEY or OPENAI_API_KEY)",
    )
    parser.add_argument(
        "--all-acts",
        action="store_true",
        help="Process all acts in knowledge-base/central-acts instead of only core acts",
    )
    parser.add_argument(
        "--acts",
        nargs="*",
        default=None,
        help="Optional substring filters for act directory names",
    )
    parser.add_argument(
        "--concurrency",
        type=int,
        default=8,
        help="Number of concurrent API worker threads (default: 8)",
    )
    parser.add_argument(
        "--limit",
        type=int,
        default=0,
        help="Maximum number of new sections to process (0 = unlimited)",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Inspect sections and print sample prompts/outputs without writing manifest",
    )
    args = parser.parse_args()

    sections = collect_sections(args.kb_dir, args.all_acts, args.acts)
    done_ids = load_existing_ids(args.output)
    pending = [s for s in sections if s["id"].lower() not in done_ids]
    if args.limit > 0:
        pending = pending[: args.limit]

    print(
        f"Discovered {len(sections)} sections ({len(done_ids)} already checkpointed, {len(pending)} pending)."
    )

    provider, api_key, base_url, model = detect_provider_and_key(args.provider)
    if not api_key:
        if args.dry_run:
            print("[dry-run] No GEMINI_API_KEY / OPENAI_API_KEY set; showing first 2 prompts:")
            for sec in pending[:2]:
                print(
                    f"\n--- {sec['id']} ({sec['act_title']} s.{sec['section_number']}: {sec['title']}) ---\n"
                    f"{sec['body'][:400]}..."
                )
            return 0
        print(
            "Error: Set GEMINI_API_KEY or OPENAI_API_KEY (with optional LLM_BASE_URL / LLM_MODEL).",
            file=sys.stderr,
        )
        return 1

    if not pending:
        print("Nothing pending to process.")
        return 0

    if not args.dry_run:
        args.output.parent.mkdir(parents=True, exist_ok=True)

    write_lock = threading.Lock()
    stats = {"ok": 0, "rejected": 0, "errors": 0}

    def process_one(sec: Dict[str, Any]) -> None:
        user_prompt = (
            f"Act: {sec['act_title']} ({sec['act_id']})\n"
            f"Section: {sec['section_number']}\n"
            f"Heading: {sec['title']}\n\n"
            f"Text:\n{sec['body']}"
        )
        try:
            raw = call_llm_with_backoff(provider, api_key, base_url, model, user_prompt)
            rec = validate_and_build_record(sec, raw)
            if rec is None:
                with write_lock:
                    stats["rejected"] += 1
                return
            if args.dry_run:
                with write_lock:
                    stats["ok"] += 1
                    print(json.dumps(rec, ensure_ascii=False, indent=2))
            else:
                line = json.dumps(rec, ensure_ascii=False)
                with write_lock:
                    with args.output.open("a", encoding="utf-8") as f:
                        f.write(line + "\n")
                    stats["ok"] += 1
                    if stats["ok"] % 50 == 0:
                        print(f"Progress: {stats['ok']}/{len(pending)} enriched...")
        except Exception as exc:
            with write_lock:
                stats["errors"] += 1
                print(f"[warn] {sec['id']}: {exc}", file=sys.stderr)

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.concurrency)) as pool:
        list(pool.map(process_one, pending))

    print(
        f"Done. ok={stats['ok']} rejected={stats['rejected']} errors={stats['errors']} output={args.output}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
