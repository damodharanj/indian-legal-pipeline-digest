# AGENTS.md: Indian Legal Knowledge Engine & MCP Server

## Overview
High-performance, zero-embedding legal data infrastructure for Indian Statutory Law.
It compiles Acts into **Open Knowledge Format (OKF)** Markdown bundles on disk, maintains a sub-millisecond **SQLite FTS5 BM25** search index, and exposes both an **Axum HTTP REST API** and a **Model Context Protocol (MCP)** server for autonomous AI agents.

## Core Principles
1. **Source of Truth**: Plain OKF Markdown files in `knowledge-base/central-acts/{act_id}/sections/sec-{n}.md`.
2. **Speed Index**: `data/statutes.db` (SQLite FTS5). Rebuildable at any time with `cargo run -- index`.
3. **Zero Vector Embeddings**: No vector databases or embedding models. Deterministic citation routing + multi-column BM25 Okapi + legal synonym expansion.
4. **Agent Integration**: Exposes MCP tools (`search_statutes`, `get_section`, `resolve_citation`, `get_act_outline`, `get_sync_status`, `get_recent_statutory_updates`) over Streamable HTTP JSON-RPC 2.0 (`POST /mcp` and `POST /api/v1/mcp`).

## Key Files & Layout
- `src/main.rs`: Unified CLI entrypoint (`seed`, `index`, `search`, `resolve`, `serve`).
- `src/schema.rs`: OKF Section and Act metadata schema models.
- `src/compiler.rs`: OKF Markdown serializer and index generator.
- `src/search/citation.rs`: O(1) Regex Trie legal citation normalizer (`S. 420 IPC`, `BNS 318(4)`).
- `src/search/synonyms.rs`: Domain legal synonym expansion.
- `src/search/indexer.rs`: SQLite FTS5 database builder and query engine.
- `src/mcp/server.rs`: JSON-RPC 2.0 Model Context Protocol server.
- `src/crawler/ledger.rs`: SQLite message board task ledger (`crawler_sync_board`).
- `src/crawler/client.rs`: Pure Rust HTTP client for India Code DSpace REST API.
- `src/crawler/downloader.rs`: Concurrent, rate-limited PDF streamer with MD5 verification.
- `src/api/feed.rs`: Real-time RSS 2.0 and Atom statutory syndication feed generator.
- `src/api/routes.rs`: Axum HTTP REST endpoints (`/api/v1/search`, `/api/v1/sync/status`, `/api/v1/feed.rss`).
- `knowledge-base/`: Canonical Git-versioned OKF Markdown corpus.
- `data/raw/pdfs/`: Downloaded bare act PDFs directly from official bitstreams.
- `data/statutes.db`: Local SQLite search index and sync ledger.

## Common Agent Commands
- Run seed compiler: `cargo run --release -- seed`
- Rebuild index from Markdown: `cargo run --release -- index`
- Sync India Code catalog: `cargo run --release -- sync`
- Check sync board status: `cargo run --release -- sync-status`
- Download PDFs: `cargo run --release -- download-pdfs --limit 10 --concurrency 2`
- Run continuous watcher: `cargo run --release -- watch --interval-secs 86400`
- Search statute: `cargo run --release -- search "<QUERY>"`
- Resolve citation: `cargo run --release -- resolve "<CITATION>"`
- Start REST & MCP HTTP API: `cargo run --release -- serve --bind 127.0.0.1:8080` (MCP endpoint at `/mcp` and `/api/v1/mcp`)
- Run test suite: `cargo test`
