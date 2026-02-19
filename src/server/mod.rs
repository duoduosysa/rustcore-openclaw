// Server module — matches src/gateway/ in TypeScript.
// Will contain: http, ws, auth, protocol, clients, methods.

pub mod agent_store;
pub mod auth;
pub mod authorize;
pub mod chat_store;
pub mod cron_store;
pub mod device_auth;
pub mod device_registry;
pub mod discovery;
pub mod exec_approvals;
pub mod heartbeat;
pub mod http;
pub mod lanes;
pub mod maintenance;
pub mod methods;
pub mod node_registry;
pub mod open_responses;
pub mod plugin_registry;
pub mod presence;
pub mod protocol;
pub mod rate_limit;
pub mod restart_sentinel;
pub mod session_key;
pub mod tailscale;
pub mod wizard;
pub mod ws;
pub mod ws_logging;
