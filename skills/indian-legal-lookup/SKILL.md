---
name: indian-legal-lookup
description: Best-practice query, citation resolution, Act filtering, and verification workflow for the Indian Legal Knowledge Engine REST & MCP API.
---

# Indian Statutory Law Lookup (MCP & REST API)

Follow this workflow whenever querying the Indian Legal Knowledge Engine (`search_statutes`, `get_section`, `resolve_citation`, `get_act_outline`, `list_acts`, or `/api/v1/search` & `/api/v1/resolve`).

## 1. Direct Citations → Use `resolve_citation` First
- Whenever a query names a specific Act + Section/Article (e.g., `IPC 420`, `CrPC 438`, `BNS 124`, `IT Act 69A`, `Art 21`), call `resolve_citation` (or `GET /api/v1/resolve?q=...`) first.
- Check `repealed` and `successor_citations`: if the cited provision is repealed (IPC, CrPC, IEA), also fetch the `in_force` successor (BNS, BNSS, BSA) using `get_section`.

## 2. Topic / Doctrinal Queries → Use `search_statutes` with `limit: 8`
- **Never stop at result `#1`.** Inspect the top 5–8 results (`title`, `act_id`, `section_number`, `subsection`, `status`, `snippet`) to pick the substantive provision rather than an ancillary or definition section.
  - Example: prefer Indian Contract Act s. 56 over Food Security Act s. 44 for *"force majeure"*, or BNSS s. 528 over CPC s. 151 for *"quashing of FIR"*.
- **Distill long questions into 2–4 legal keywords/doctrines** (e.g., search `"dishonour of cheque"` or `"cheque bounce"`, not *"what happens if a cheque bounces due to insufficient funds"*).
- **Split multi-concept questions** into separate searches (e.g., search `"cruelty by husband"` and `"anticipatory bail"` separately instead of `"498a bail"`).

## 3. Filter by `act_id` When the Domain Is Clear
If an unfiltered search collides with an unrelated Act, re-run `search_statutes` with `act_id`:
- Criminal offences: `IN-ACT-2023-bharatiya-nyaya-sanhita-2023` (BNS)
- Criminal procedure / bail / FIR: `IN-ACT-2023-bharatiya-nagarik-suraksha-sanhita-2023` (BNSS)
- Evidence / burden / estoppel: `IN-ACT-2023-bharatiya-sakshya-adhiniyam-2023` (BSA)
- Contracts / indemnity / damages: `IN-ACT-1872-indian-contract-act-1872`
- Civil procedure: `IN-ACT-1908-code-of-civil-procedure-1908`
- Insolvency: `IN-ACT-2016-insolvency-and-bankruptcy-code-2016`
- Arbitration: `IN-ACT-1996-arbitration-and-conciliation-act-1996`
- Cyber / IT: `IN-ACT-2000-information-technology-act-2000`
- Data privacy: `IN-ACT-2023-digital-personal-data-protection-act-2023`
- Limitation periods: `IN-ACT-1963-limitation-act-1963`
- Transfer of property: `IN-ACT-1882-transfer-of-property-act-1882`
- Specific relief: `IN-ACT-1963-specific-relief-act-1963`
- Negotiable instruments: `IN-ACT-1881-negotiable-instruments-act-1881`
- Companies law: `IN-ACT-2013-companies-act-2013`
- Consumer protection: `IN-ACT-2019-consumer-protection-act-2019`
- Constitution: `IN-ACT-1950-constitution-of-india`

## 4. Verify Full Text Before Answering
- Always call `get_section(act_id, section_number)` on the chosen candidate(s) before quoting statutory text, punishments, provisos, or subsections (`(1)`, `(2)`, `(3)`), and report `status` (`in_force` vs `repealed`) accurately.
