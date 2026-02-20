/// OpenClaw Gateway version — mirrors package.json `version` field.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default gateway WebSocket port — matches TypeScript `startGatewayServer(port = 18789)`.
pub const DEFAULT_PORT: u16 = 18790;

/// WS protocol version — matches `PROTOCOL_VERSION = 3` in `src/gateway/protocol/schema/protocol-schemas.ts`.
pub const PROTOCOL_VERSION: u32 = 3;

/// Core package name — matches `CORE_PACKAGE_NAME` in `src/version.ts`.
pub const PACKAGE_NAME: &str = "openclaw";
