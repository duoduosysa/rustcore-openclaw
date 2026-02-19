/// Agents list tool — matches `src/agents/tools/agents-list-tool.ts`.
/// Lists available agents with their configurations.

use std::pin::Pin;
use std::future::Future;
use serde_json::json;

use super::common::{AgentTool, ToolExecContext, ToolResult};

pub struct AgentsListTool;

impl AgentTool for AgentsListTool {
    fn name(&self) -> &str { "agents_list" }
    fn label(&self) -> &str { "Agents" }
    fn description(&self) -> &str {
        "List available agents and their configurations."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {},
        })
    }

    fn execute<'a>(
        &'a self,
        _args: serde_json::Value,
        ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let agents = ctx.agent_store.list().await;
            let default_id = ctx.agent_store.default_id().await;
            let items: Vec<serde_json::Value> = agents.iter().map(|a| {
                json!({
                    "id": a.id,
                    "name": a.name,
                    "isDefault": a.id == default_id,
                })
            }).collect();
            ToolResult::json(&json!({
                "agents": items,
                "defaultAgentId": default_id,
            }))
        })
    }
}
