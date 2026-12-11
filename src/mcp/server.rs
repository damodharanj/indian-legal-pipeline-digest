use crate::mcp::tools::LegalMCPTools;
use serde_json::{json, Value};
use std::sync::Arc;
use tracing::debug;

const SKILL_MD: &str = include_str!("../../skills/indian-legal-lookup/SKILL.md");
const SKILL_RESOURCE_URI: &str = "indian-law://skill/indian-legal-lookup";

pub struct MCPServer {
    tools: Arc<LegalMCPTools>,
}

impl MCPServer {
    pub fn new(tools: LegalMCPTools) -> Self {
        Self {
            tools: Arc::new(tools),
        }
    }

    pub fn from_arc(tools: Arc<LegalMCPTools>) -> Self {
        Self { tools }
    }

    pub fn handle_message(&self, req: &Value) -> Option<Value> {
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");

        debug!("MCP received method: {}", method);

        match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "mcp-indian-law",
                        "version": "0.1.0"
                    },
                    "instructions": SKILL_MD
                }
            })),

            "notifications/initialized" => None,

            "ping" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            })),

            "resources/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "resources": [
                        {
                            "uri": SKILL_RESOURCE_URI,
                            "name": "Indian Legal Lookup Skill",
                            "description": "Best-practice query, citation resolution, Act filtering, and verification workflow for this API.",
                            "mimeType": "text/markdown"
                        }
                    ]
                }
            })),

            "resources/read" => {
                let uri = req
                    .get("params")
                    .and_then(|p| p.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("");
                if uri == SKILL_RESOURCE_URI {
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "contents": [
                                {
                                    "uri": SKILL_RESOURCE_URI,
                                    "mimeType": "text/markdown",
                                    "text": SKILL_MD
                                }
                            ]
                        }
                    }))
                } else {
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": format!("Unknown resource '{}'", uri) }
                    }))
                }
            }

            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": [
                        {
                            "name": "search_statutes",
                            "description": "Deterministic search across Indian statutes by keyword, phrase, or legal concept using SQLite BM25 Okapi with legal synonym expansion.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "query": { "type": "string", "description": "Search query or citation (e.g. 'cheating property delivery', 'cheque bounce', or 'Section 420 IPC')" },
                                    "act_id": { "type": "string", "description": "Optional Act ID or alias filter (e.g. 'bns' or 'IN-ACT-2023-bharatiya-nyaya-sanhita-2023')" },
                                    "cognizable": { "type": "boolean", "description": "Optional filter for cognizable (true) or non-cognizable (false) offences" },
                                    "bailable": { "type": "boolean", "description": "Optional filter for bailable (true) or non-bailable (false) offences" },
                                    "limit": { "type": "integer", "description": "Max results to return (default 5)" }
                                },
                                "required": ["query"]
                            }
                        },
                        {
                            "name": "list_acts",
                            "description": "Search or list indexed Indian Acts with their canonical act_id and section count.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "query": { "type": "string", "description": "Optional Act title or ID substring (e.g. 'Negotiable Instruments', 'Arbitration')" },
                                    "limit": { "type": "integer", "description": "Maximum number of acts to return (default 25)" }
                                }
                            }
                        },
                        {
                            "name": "get_section",
                            "description": "Fetch the complete OKF Markdown document and YAML metadata for a specific section.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "act_id": { "type": "string", "description": "Act ID (e.g. 'IN-ACT-2023-45' or 'bns')" },
                                    "section_number": { "type": "string", "description": "Section number (e.g. '318' or '420')" }
                                },
                                "required": ["act_id", "section_number"]
                            }
                        },
                        {
                            "name": "resolve_citation",
                            "description": "Resolve a raw citation string (e.g. 'S. 420 IPC' or 'BNS 318') to its canonical OKF document path in <1ms.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "citation": { "type": "string", "description": "Raw legal citation text" }
                                },
                                "required": ["citation"]
                            }
                        },
                        {
                            "name": "get_act_outline",
                            "description": "Retrieve the full table of contents and structural outline of an Act.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "act_id": { "type": "string", "description": "Act ID (e.g. 'IN-ACT-2023-45')" }
                                },
                                "required": ["act_id"]
                            }
                        },
                        {
                            "name": "get_sync_status",
                            "description": "Inspect the synchronization status and metrics of the India Code crawler message board.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {}
                            }
                        },
                        {
                            "name": "get_recent_statutory_updates",
                            "description": "List the most recently published or amended Indian Central Acts from the change feed.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "limit": { "type": "integer", "description": "Maximum number of updates to return (default 10)" }
                                }
                            }
                        }
                    ]
                }
            })),

            "tools/call" => {
                let params = req.get("params");
                let name = params.and_then(|p| p.get("name")).and_then(|n| n.as_str()).unwrap_or("");
                let args = params.and_then(|p| p.get("arguments")).cloned().unwrap_or(json!({}));

                let result_value = match name {
                    "search_statutes" => {
                        let query = args.get("query").and_then(|q| q.as_str()).unwrap_or("");
                        let act_id = args.get("act_id").and_then(|a| a.as_str());
                        let cognizable = args.get("cognizable").and_then(|v| v.as_bool());
                        let bailable = args.get("bailable").and_then(|v| v.as_bool());
                        let limit = args.get("limit").and_then(|l| l.as_u64()).unwrap_or(5) as usize;
                        self.tools.search_statutes(query, act_id, cognizable, bailable, limit)
                    }
                    "list_acts" => {
                        let query = args.get("query").and_then(|q| q.as_str());
                        let limit = args.get("limit").and_then(|l| l.as_u64()).unwrap_or(25) as usize;
                        self.tools.list_acts(query, limit)
                    }
                    "get_section" => {
                        let act_id = args.get("act_id").and_then(|a| a.as_str()).unwrap_or("");
                        let section_number = args.get("section_number").and_then(|s| s.as_str()).unwrap_or("");
                        self.tools.get_section(act_id, section_number)
                    }
                    "resolve_citation" => {
                        let citation = args.get("citation").and_then(|c| c.as_str()).unwrap_or("");
                        self.tools.resolve_citation(citation)
                    }
                    "get_act_outline" => {
                        let act_id = args.get("act_id").and_then(|a| a.as_str()).unwrap_or("");
                        self.tools.get_act_outline(act_id)
                    }
                    "get_sync_status" => self.tools.get_sync_status(),
                    "get_recent_statutory_updates" => {
                        let limit = args.get("limit").and_then(|l| l.as_u64()).unwrap_or(10) as usize;
                        self.tools.get_recent_statutory_updates(limit)
                    }
                    _ => json!({ "error": format!("Unknown tool '{}'", name) }),
                };

                let is_error = result_value.get("error").is_some();
                Some(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "isError": is_error,
                        "content": [
                            {
                                "type": "text",
                                "text": serde_json::to_string_pretty(&result_value).unwrap_or_default()
                            }
                        ]
                    }
                }))
            }

            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method '{}' not found", method) }
            })),
        }
    }
}
