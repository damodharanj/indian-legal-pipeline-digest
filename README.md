# Indian Legal Engine (`mcp-indian-law`)

An ultra-fast, zero-embedding legal knowledge base and Model Context Protocol (MCP) server for Indian Law, built in Rust.

```
[OKF Markdown on Disk] ──► Sovereign Source of Truth (Git-Versioned)
          ▲
          │ (Scanned to build)
          ▼
[SQLite FTS5 Database] ──► Sub-Millisecond Search Index (BM25 Okapi)
          ▲
          │ (Used by)
          ▼
[Dual Interface: Axum REST API + Native MCP Server for AI Agents]
```

## Features
- **Open Knowledge Format (OKF)**: Every Act is decomposed into atomic `sec-{n}.md` files with rich YAML frontmatter (penalties, cognizable/bailable classification, provisos, cross-reference links).
- **Sub-Millisecond Search (< 0.5ms)**: SQLite FTS5 inverted index with field-weighted BM25 Okapi ranking (Title 5x, Body 1.5x, Illustrations 0.5x).
- **Deterministic Citation Normalizer**: Instantly resolves variations like `"S. 420 IPC"`, `"Sec 420"`, `"BNS 318(4)"`, `"DPDP 8"` to canonical OKF document paths in microseconds.
- **Domain Legal Synonym Expansion**: Bridges colloquial citizen/business language (*"lock out"*, *"flat cancellation"*, *"data breach"*) to statutory terminology (*"dispossessed without due process"*, *"revocation of allotment"*, *"personal data breach intimation"*).
- **Ultra-Lean Resource Usage**: Entire release binary is **~6.6 MB**, runs 24/7 on **< 20 MB RAM**.
- **Model Context Protocol (MCP)**: Plugs directly into **Claude Desktop**, **Cursor**, **Antigravity**, **Cline**, and **LangChain**.

---

## Quick Start

### 1. Build & Seed Foundational Statutes
```bash
cargo build --release

# Seed Bharatiya Nyaya Sanhita (BNS), DPDP Act 2023, and IT Act 2000
./target/release/indian-legal-engine seed
```

### 2. Search & Resolve Citations via CLI
```bash
# High-precision BM25 search
./target/release/indian-legal-engine search "cheating property delivery"

# Instant legal citation resolution (<1ms)
./target/release/indian-legal-engine resolve "BNS 318(4)"
./target/release/indian-legal-engine resolve "S. 420 IPC"
./target/release/indian-legal-engine resolve "IT Act 43A"
```

### 3. Run the HTTP REST & MCP API
```bash
./target/release/indian-legal-engine serve --bind 127.0.0.1:8080
```
- **MCP (Streamable HTTP JSON-RPC 2.0)**: `POST /mcp` (and `POST /api/v1/mcp`), `GET /mcp` (discovery / SSE)
- **Search**: `GET /api/v1/search?q=cheating&limit=5`
- **Section**: `GET /api/v1/statutes/IN-ACT-2023-45/sections/318`
- **Resolve**: `GET /api/v1/resolve?citation=BNS+318(4)`
- **Outline**: `GET /api/v1/statutes/IN-ACT-2023-45/outline`

---

## Connecting to AI Agents via MCP (HTTP API)

Start the server (`indian-legal-engine serve`) and connect your MCP client over HTTP using your API key (no local binary execution required):

### Claude Desktop / Cursor / Antigravity (`mcp.json` / `claude_desktop_config.json`)
```json
{
  "mcpServers": {
    "indian-law": {
      "type": "http",
      "url": "http://127.0.0.1:8080/mcp",
      "headers": {
        "Authorization": "Bearer YOUR_API_KEY"
      }
    }
  }
}
```

### Available MCP Tools for Agents:
1. `search_statutes(query: str, act_id?: str, limit?: int)`
2. `get_section(act_id: str, section_number: str)`
3. `resolve_citation(citation: str)`
4. `get_act_outline(act_id: str)`
5. `get_sync_status()`
6. `get_recent_statutory_updates(limit?: int)`

---

## Running Tests
```bash
cargo test
```
