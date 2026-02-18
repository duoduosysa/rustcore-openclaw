// Agent module — matches src/agents/ in TypeScript.
// Will contain: scope, runner, session, fallback.

pub mod auth_profiles;
pub mod failover_error;
pub mod model_fallback;
pub mod runner;
pub mod scope;
pub mod session;
pub mod session_file;
pub mod skills;
pub mod subagent;
