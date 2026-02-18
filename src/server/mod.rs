// Server module — matches src/gateway/ in TypeScript.
// Will contain: http, ws, auth, protocol, clients, methods.

pub mod auth;
pub mod heartbeat;
pub mod http;
pub mod methods;
pub mod node_registry;
pub mod protocol;
pub mod ws;
