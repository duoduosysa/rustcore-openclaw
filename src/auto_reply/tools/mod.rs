/// Agent tools module — matches `src/agents/tools/` in TypeScript.
///
/// Architecture (1:1 with TS):
///   - `AgentTool` trait = TS `AnyAgentTool` (from `@mariozechner/pi-agent-core`)
///   - `ToolRegistry` = TS `createOpenClawTools()` return value
///   - Each tool file exports a `create_xxx_tool()` factory function
///   - Tools are registered in `create_openclaw_tools()` and passed to the dispatch loop
///   - The dispatch loop accumulates `delta.tool_calls` from SSE, looks up the tool by name,
///     calls `execute()`, and injects the result back into the conversation.

pub mod common;
pub mod cron;
pub mod agents_list;
pub mod sessions;
pub mod gateway;
pub mod memory;

use std::collections::HashMap;
use std::sync::Arc;

use common::AgentTool;

use crate::config::types::OpenClawConfig;
use crate::server::chat_store::ChatSessionStore;
use crate::server::agent_store::AgentStore;

/// Context passed to tool factories — matches TS `createOpenClawTools` options.
pub struct ToolContext {
    pub config: OpenClawConfig,
    pub chat_store: ChatSessionStore,
    pub agent_store: AgentStore,
    pub agent_session_key: Option<String>,
}

/// Create all available OpenClaw tools.
/// Matches TypeScript `createOpenClawTools()` in `src/agents/openclaw-tools.ts`.
pub fn create_openclaw_tools(ctx: &ToolContext) -> Vec<Arc<dyn AgentTool>> {
    let mut tools: Vec<Arc<dyn AgentTool>> = Vec::new();

    // Cron tool (manages cron jobs via gateway RPC)
    tools.push(Arc::new(cron::CronTool));

    // Agents list tool
    tools.push(Arc::new(agents_list::AgentsListTool));

    // Session tools
    tools.push(Arc::new(sessions::SessionsListTool));
    tools.push(Arc::new(sessions::SessionsHistoryTool));
    tools.push(Arc::new(sessions::SessionsSendTool));
    tools.push(Arc::new(sessions::SessionStatusTool));

    // Gateway tool (config get/set/schema)
    tools.push(Arc::new(gateway::GatewayTool));

    // Memory tools
    tools.push(Arc::new(memory::MemorySearchTool));
    tools.push(Arc::new(memory::MemoryGetTool));

    // web_search is handled separately in dispatch.rs (uses streaming tool_calls)
    // It will be migrated to this registry in a future refactor.

    tools
}

/// Build a lookup map from tool name → tool.
pub fn build_tool_map(tools: &[Arc<dyn AgentTool>]) -> HashMap<String, Arc<dyn AgentTool>> {
    tools.iter().map(|t| (t.name().to_string(), Arc::clone(t))).collect()
}

/// Build the OpenAI `tools` parameter JSON array from registered tools.
/// Matches how TS passes tool definitions to the LLM via the `tools` field.
pub fn build_tools_json(tools: &[Arc<dyn AgentTool>]) -> Vec<serde_json::Value> {
    tools.iter().map(|t| {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": t.name(),
                "description": t.description(),
                "parameters": t.parameters(),
            }
        })
    }).collect()
}

/// Build a system prompt section describing available tools.
pub fn build_tools_system_prompt(tools: &[Arc<dyn AgentTool>]) -> String {
    if tools.is_empty() {
        return String::new();
    }
    let mut lines = vec!["You have access to the following tools:".to_string()];
    for t in tools {
        lines.push(format!("- `{}`: {}", t.name(), t.description()));
    }
    lines.push("\nUse tools when the user's request requires real-time data, gateway operations, or accessing session/memory information. Call tools via function calling.".to_string());
    lines.join("\n")
}
