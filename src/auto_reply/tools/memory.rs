/// Memory tools — matches:
///   - `src/agents/tools/memory-tool.ts` (createMemorySearchTool, createMemoryGetTool)
/// Provides semantic search and file read from the memory system.

use std::pin::Pin;
use std::future::Future;
use serde_json::json;

use super::common::{AgentTool, ToolExecContext, ToolResult};

// ── memory_search ────────────────────────────────────────────────────────────

pub struct MemorySearchTool;

impl AgentTool for MemorySearchTool {
    fn name(&self) -> &str { "memory_search" }
    fn label(&self) -> &str { "Memory Search" }
    fn description(&self) -> &str {
        "Mandatory recall step: semantically search memory before answering questions \
         about prior work, decisions, dates, people, preferences, or todos; \
         returns top snippets."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "The search query"
                },
                "maxResults": {
                    "type": "integer",
                    "description": "Maximum number of results to return (default 5)"
                }
            },
            "required": ["query"]
        })
    }

    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        _ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let query = match args.get("query").and_then(|v| v.as_str()) {
                Some(q) => q,
                None => return ToolResult::error("query required"),
            };
            let max_results = args.get("maxResults")
                .and_then(|v| v.as_u64())
                .unwrap_or(5) as usize;

            let db_path = crate::memory::sqlite::resolve_memory_db_path();
            if !db_path.exists() {
                return ToolResult::json(&json!({
                    "results": [],
                    "disabled": true,
                    "error": "memory database not found",
                }));
            }

            let store = match crate::memory::sqlite::SqliteMemoryStore::open(&db_path) {
                Ok(s) => s,
                Err(e) => return ToolResult::json(&json!({
                    "results": [],
                    "disabled": true,
                    "error": format!("memory store error: {e}"),
                })),
            };

            match store.search_keyword(query, max_results) {
                Ok(results) => {
                    let items: Vec<serde_json::Value> = results.iter().map(|r| {
                        json!({
                            "content": r.entry.content,
                            "score": r.score,
                        })
                    }).collect();
                    ToolResult::json(&json!({
                        "results": items,
                        "query": query,
                    }))
                }
                Err(e) => ToolResult::json(&json!({
                    "results": [],
                    "error": format!("search failed: {e}"),
                })),
            }
        })
    }
}

// ── memory_get ───────────────────────────────────────────────────────────────

pub struct MemoryGetTool;

impl AgentTool for MemoryGetTool {
    fn name(&self) -> &str { "memory_get" }
    fn label(&self) -> &str { "Memory Get" }
    fn description(&self) -> &str {
        "Safe snippet read from memory; use after memory_search to pull \
         only the needed content and keep context small."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "key": {
                    "type": "string",
                    "description": "Memory entry key or content prefix to look up"
                },
                "maxResults": {
                    "type": "integer",
                    "description": "Maximum number of results (default 3)"
                }
            },
            "required": ["key"]
        })
    }

    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        _ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let key = match args.get("key").and_then(|v| v.as_str()) {
                Some(k) => k,
                None => return ToolResult::error("key required"),
            };
            let max_results = args.get("maxResults")
                .and_then(|v| v.as_u64())
                .unwrap_or(3) as usize;

            let db_path = crate::memory::sqlite::resolve_memory_db_path();
            if !db_path.exists() {
                return ToolResult::json(&json!({
                    "text": "",
                    "disabled": true,
                    "error": "memory database not found",
                }));
            }

            let store = match crate::memory::sqlite::SqliteMemoryStore::open(&db_path) {
                Ok(s) => s,
                Err(e) => return ToolResult::json(&json!({
                    "text": "",
                    "disabled": true,
                    "error": format!("memory store error: {e}"),
                })),
            };

            match store.search_keyword(key, max_results) {
                Ok(results) => {
                    let text: String = results.iter()
                        .map(|r| r.entry.content.clone())
                        .collect::<Vec<_>>()
                        .join("\n---\n");
                    ToolResult::json(&json!({
                        "key": key,
                        "text": text,
                        "resultCount": results.len(),
                    }))
                }
                Err(e) => ToolResult::json(&json!({
                    "key": key,
                    "text": "",
                    "error": format!("get failed: {e}"),
                })),
            }
        })
    }
}
