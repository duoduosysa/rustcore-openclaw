/// Common tool types — matches `src/agents/tools/common.ts`.
///
/// `AgentTool` trait = TS `AnyAgentTool` (from `@mariozechner/pi-agent-core`):
///   { label, name, description, parameters (JSON Schema), execute(id, args) → result }

use std::future::Future;
use std::pin::Pin;

/// Result of a tool execution — matches TS `AgentToolResult`.
#[derive(Debug, Clone)]
pub struct ToolResult {
    pub content: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn json(value: &serde_json::Value) -> Self {
        Self {
            content: serde_json::to_string(value).unwrap_or_default(),
            is_error: false,
        }
    }

    pub fn error(message: &str) -> Self {
        Self {
            content: serde_json::json!({ "error": message }).to_string(),
            is_error: true,
        }
    }
}

/// Context passed to tool execute — matches TS tool execute args.
pub struct ToolExecContext {
    pub config: crate::config::types::OpenClawConfig,
    pub chat_store: crate::server::chat_store::ChatSessionStore,
    pub agent_store: crate::server::agent_store::AgentStore,
    pub session_key: String,
}

/// Agent tool trait — matches TS `AnyAgentTool` from `@mariozechner/pi-agent-core`.
///
/// Each tool has:
///   - `name()`: unique identifier (used in tool_calls)
///   - `label()`: display name
///   - `description()`: LLM-facing description of what the tool does
///   - `parameters()`: JSON Schema for the tool's parameters
///   - `execute()`: async function that runs the tool
pub trait AgentTool: Send + Sync {
    fn name(&self) -> &str;
    fn label(&self) -> &str;
    fn description(&self) -> &str;

    /// JSON Schema for tool parameters (OpenAI function calling format).
    fn parameters(&self) -> serde_json::Value;

    /// Execute the tool with the given arguments.
    /// Matches TS `execute(toolCallId, args, signal)`.
    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>>;
}
