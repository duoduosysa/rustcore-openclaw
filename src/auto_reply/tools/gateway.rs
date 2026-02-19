use serde_json::json;
use std::future::Future;
/// Gateway tool — matches `src/agents/tools/gateway-tool.ts`.
/// Provides config get/set/schema operations via the gateway.
use std::pin::Pin;

use super::common::{AgentTool, ToolExecContext, ToolResult};

pub struct GatewayTool;

impl AgentTool for GatewayTool {
    fn name(&self) -> &str {
        "gateway"
    }
    fn label(&self) -> &str {
        "Gateway"
    }
    fn description(&self) -> &str {
        "Gateway operations: config.get (read config), config.schema (get config schema), \
         config.set (update config). Use action parameter to specify the operation."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["config.get", "config.set", "config.schema"],
                    "description": "The gateway action to perform"
                },
                "raw": {
                    "type": "string",
                    "description": "Raw config content (for config.set)"
                }
            },
            "required": ["action"]
        })
    }

    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        _ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");

            match action {
                "config.get" => match crate::config::loader::read_config_raw() {
                    Ok(raw) => {
                        let hash = crate::config::loader::config_hash(&raw);
                        ToolResult::json(&json!({
                            "ok": true,
                            "raw": raw,
                            "hash": hash,
                        }))
                    }
                    Err(e) => ToolResult::error(&format!("config.get failed: {e}")),
                },
                "config.schema" => ToolResult::json(&json!({
                    "ok": true,
                    "schema": {
                        "type": "object",
                        "description": "OpenClaw Gateway configuration (JSON5 format)",
                        "sections": ["gateway", "agents", "llm", "tools", "session", "cron"],
                    }
                })),
                "config.set" => {
                    let raw = match args.get("raw").and_then(|v| v.as_str()) {
                        Some(r) => r,
                        None => {
                            return ToolResult::error("raw config content required for config.set");
                        }
                    };
                    match crate::config::loader::save_config_raw(raw) {
                        Ok(_) => ToolResult::json(&json!({
                            "ok": true,
                            "hash": crate::config::loader::config_hash(raw),
                        })),
                        Err(e) => ToolResult::error(&format!("config.set failed: {e}")),
                    }
                }
                _ => ToolResult::error(&format!("unknown gateway action: {action}")),
            }
        })
    }
}
