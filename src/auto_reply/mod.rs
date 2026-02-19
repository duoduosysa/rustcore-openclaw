// Auto-reply module — matches src/auto-reply/ in TypeScript.
// Core dispatch pipeline + slash commands + directives + tool calling.

pub mod commands;
pub mod context;
pub mod directives;
pub mod dispatch;
pub mod sanitize;
pub mod templating;
pub mod tool_call;
pub mod tool_exec;
