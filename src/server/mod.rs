// Server module — matches src/gateway/ in TypeScript.
// Will contain: http, ws, auth, protocol, clients, methods.

pub mod agent_store;
pub mod auth;
pub mod chat_store;
pub mod cron_store;
pub mod exec_approvals;
pub mod heartbeat;
pub mod http;
pub mod methods;
pub mod node_registry;
pub mod protocol;
pub mod ws;
