use serde_json::json;
use std::future::Future;
/// Session tools — matches:
///   - `src/agents/tools/sessions-list-tool.ts`
///   - `src/agents/tools/sessions-history-tool.ts`
///   - `src/agents/tools/sessions-send-tool.ts`
///   - `src/agents/tools/session-status-tool.ts`
use std::pin::Pin;

use super::common::{AgentTool, ToolExecContext, ToolResult};

// ── sessions_list ────────────────────────────────────────────────────────────

pub struct SessionsListTool;

impl AgentTool for SessionsListTool {
    fn name(&self) -> &str {
        "sessions_list"
    }
    fn label(&self) -> &str {
        "Sessions"
    }
    fn description(&self) -> &str {
        "List sessions with optional filters and last messages."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "limit": {
                    "type": "integer",
                    "description": "Maximum number of sessions to return"
                },
                "activeMinutes": {
                    "type": "integer",
                    "description": "Only show sessions active in the last N minutes"
                }
            }
        })
    }

    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

            let mut infos = ctx.chat_store.list_session_infos().await;
            infos.truncate(limit);
            let total = infos.len();

            ToolResult::json(&json!({
                "sessions": infos,
                "total": total,
            }))
        })
    }
}

// ── sessions_history ─────────────────────────────────────────────────────────

pub struct SessionsHistoryTool;

impl AgentTool for SessionsHistoryTool {
    fn name(&self) -> &str {
        "sessions_history"
    }
    fn label(&self) -> &str {
        "Session History"
    }
    fn description(&self) -> &str {
        "Fetch message history for a session."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "sessionKey": {
                    "type": "string",
                    "description": "Session key to fetch history for"
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum number of messages to return"
                }
            },
            "required": ["sessionKey"]
        })
    }

    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let session_key = match args.get("sessionKey").and_then(|v| v.as_str()) {
                Some(k) => k,
                None => return ToolResult::error("sessionKey required"),
            };
            let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;

            let messages = ctx.chat_store.get_messages(session_key).await;
            let total = messages.len();
            let start = if total > limit { total - limit } else { 0 };
            let items: Vec<serde_json::Value> = messages[start..]
                .iter()
                .map(|m| {
                    json!({
                        "role": m.role,
                        "content": if m.content.len() > 500 {
                            format!("{}...", &m.content[..500])
                        } else {
                            m.content.clone()
                        },
                    })
                })
                .collect();

            ToolResult::json(&json!({
                "sessionKey": session_key,
                "messages": items,
                "total": total,
                "truncated": total > limit,
            }))
        })
    }
}

// ── sessions_send ────────────────────────────────────────────────────────────

pub struct SessionsSendTool;

impl AgentTool for SessionsSendTool {
    fn name(&self) -> &str {
        "sessions_send"
    }
    fn label(&self) -> &str {
        "Session Send"
    }
    fn description(&self) -> &str {
        "Send a message into another session. Use sessionKey to identify the target."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "sessionKey": {
                    "type": "string",
                    "description": "Target session key"
                },
                "message": {
                    "type": "string",
                    "description": "Message to send"
                }
            },
            "required": ["sessionKey", "message"]
        })
    }

    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let session_key = match args.get("sessionKey").and_then(|v| v.as_str()) {
                Some(k) => k,
                None => return ToolResult::error("sessionKey required"),
            };
            let message = match args.get("message").and_then(|v| v.as_str()) {
                Some(m) => m,
                None => return ToolResult::error("message required"),
            };

            // Append user message to the target session
            ctx.chat_store
                .append(
                    session_key,
                    crate::server::chat_store::ChatMessage::user(message),
                )
                .await;

            ToolResult::json(&json!({
                "ok": true,
                "sessionKey": session_key,
                "status": "sent",
            }))
        })
    }
}

// ── session_status ───────────────────────────────────────────────────────────

pub struct SessionStatusTool;

impl AgentTool for SessionStatusTool {
    fn name(&self) -> &str {
        "session_status"
    }
    fn label(&self) -> &str {
        "Session Status"
    }
    fn description(&self) -> &str {
        "Show session status card (usage + message count). Use for model-use questions."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "sessionKey": {
                    "type": "string",
                    "description": "Session key (defaults to current session)"
                }
            }
        })
    }

    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let session_key = args
                .get("sessionKey")
                .and_then(|v| v.as_str())
                .unwrap_or(&ctx.session_key);

            let tokens = ctx.chat_store.estimate_session_tokens(session_key).await;
            let count = ctx.chat_store.message_count(session_key).await;

            ToolResult::json(&json!({
                "sessionKey": session_key,
                "messageCount": count,
                "estimatedTokens": tokens,
            }))
        })
    }
}
