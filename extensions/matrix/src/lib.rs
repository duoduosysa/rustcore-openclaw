//! OpenClaw Matrix Channel Plugin (WASM Component)
//!
//! Rust WASI Preview 2 rewrite of `extensions/matrix/` TypeScript plugin.
//! Registers the Matrix channel with the host, handles inbound/outbound messages,
//! HTTP webhook requests, and Matrix homeserver probing.
//!
//! Build: `cargo component build --release --target wasm32-wasip2`

use serde::{Deserialize, Serialize};

// ── Host API bindings (stubbed until wit-bindgen wiring) ──

mod host {
    pub fn log_info(msg: &str) {
        // Will be replaced by wit-bindgen import: host-api.log-info
        let _ = msg;
    }
    pub fn log_warn(msg: &str) {
        let _ = msg;
    }
    pub fn log_error(msg: &str) {
        let _ = msg;
    }
    pub fn get_plugin_config() -> String {
        // Will be replaced by wit-bindgen import: host-api.get-plugin-config
        "{}".to_string()
    }
    pub fn register_channel(json: &str) {
        let _ = json;
    }
    pub fn register_gateway_method(name: &str) {
        let _ = name;
    }
    pub fn register_http_handler(path: &str) {
        let _ = path;
    }
    pub fn send_outbound_message(channel: &str, target: &str, text: &str) -> String {
        let _ = (channel, target, text);
        r#"{"ok":false,"error":"stub"}"#.to_string()
    }
    pub fn http_request(method: &str, url: &str, headers: &str, body: &str) -> String {
        let _ = (method, url, headers, body);
        r#"{"status":501}"#.to_string()
    }
}

// ── Types ──

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct MatrixConfig {
    #[serde(default)]
    enabled: bool,
    homeserver: Option<String>,
    user_id: Option<String>,
    access_token: Option<String>,
    password: Option<String>,
    device_name: Option<String>,
    #[serde(default)]
    initial_sync_limit: Option<u32>,
    #[serde(default)]
    reply_to_mode: Option<String>,
    #[serde(default)]
    media_max_mb: Option<u32>,
    dm: Option<MatrixDmConfig>,
    #[serde(default)]
    group_policy: Option<String>,
    groups: Option<serde_json::Value>,
    rooms: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct MatrixDmConfig {
    #[serde(default)]
    policy: Option<String>,
    #[serde(default)]
    allow_from: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChannelRegistration {
    id: String,
    label: String,
    docs_path: String,
    capabilities: ChannelCapabilities,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChannelCapabilities {
    chat_types: Vec<String>,
    polls: bool,
    reactions: bool,
    threads: bool,
    media: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InboundMessage {
    channel: String,
    from: String,
    to: String,
    body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sender_name: Option<String>,
    #[serde(default)]
    is_group: bool,
    #[serde(default)]
    timestamp: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct ProbeResult {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default)]
    elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    homeserver: Option<String>,
}

// ── Plugin exports (will be wired via wit-bindgen) ──

/// Return plugin metadata JSON.
pub fn get_metadata() -> String {
    serde_json::json!({
        "id": "matrix",
        "name": "Matrix",
        "version": "0.1.0",
        "description": "Matrix channel plugin (WASM)",
        "kind": "channel",
    })
    .to_string()
}

/// Called once at load. Register channel + gateway methods + HTTP handler.
pub fn register() {
    host::log_info("[matrix] registering plugin");

    // Register channel
    let channel = ChannelRegistration {
        id: "matrix".to_string(),
        label: "Matrix".to_string(),
        docs_path: "/channels/matrix".to_string(),
        capabilities: ChannelCapabilities {
            chat_types: vec!["direct".into(), "group".into(), "thread".into()],
            polls: true,
            reactions: true,
            threads: true,
            media: true,
        },
    };
    let channel_json = serde_json::to_string(&channel).unwrap_or_default();
    host::register_channel(&channel_json);

    // Register gateway methods for probe/status
    host::register_gateway_method("matrix.probe");
    host::register_gateway_method("matrix.status");

    // Register HTTP webhook handler for push notifications
    host::register_http_handler("/matrix/webhook");

    host::log_info("[matrix] plugin registered");
}

/// Handle Gateway RPC method.
pub fn handle_gateway_method(method: &str, params_json: &str) -> String {
    match method {
        "matrix.probe" => handle_probe(params_json),
        "matrix.status" => handle_status(params_json),
        _ => serde_json::json!({"ok": false, "error": format!("unknown method: {method}")}).to_string(),
    }
}

/// Handle HTTP webhook request (Matrix push notifications / appservice transactions).
pub fn handle_http_request(path: &str, method: &str, headers_json: &str, body: &str) -> String {
    host::log_info(&format!("[matrix] HTTP {method} {path}"));

    if method == "PUT" && path.contains("/_matrix/app/v1/transactions/") {
        return handle_appservice_transaction(body);
    }

    if method == "POST" && path.ends_with("/matrix/webhook") {
        return handle_webhook_post(body);
    }

    serde_json::json!({
        "status": 404,
        "body": "not found",
    })
    .to_string()
}

/// Handle inbound message from the Matrix channel monitor.
pub fn handle_inbound_message(message_json: &str) -> String {
    let msg: serde_json::Value = match serde_json::from_str(message_json) {
        Ok(v) => v,
        Err(e) => {
            host::log_error(&format!("[matrix] parse inbound error: {e}"));
            return serde_json::json!({"error": e.to_string()}).to_string();
        }
    };

    // Normalize: ensure channel=matrix, apply target normalization
    let mut normalized = msg.clone();
    if let Some(obj) = normalized.as_object_mut() {
        obj.insert("channel".into(), serde_json::json!("matrix"));

        // Strip "matrix:" prefix from sender if present
        if let Some(from) = obj.get("from").and_then(|v| v.as_str()) {
            let clean = from.strip_prefix("matrix:").unwrap_or(from);
            obj.insert("from".into(), serde_json::json!(clean));
        }
    }

    serde_json::to_string(&normalized).unwrap_or_default()
}

/// Handle hook event.
pub fn handle_hook(event: &str, payload_json: &str) -> String {
    host::log_info(&format!("[matrix] hook: {event}"));
    "{}".to_string()
}

/// Cleanup on unload.
pub fn destroy() {
    host::log_info("[matrix] plugin destroyed");
}

// ── Internal helpers ──

fn handle_probe(params_json: &str) -> String {
    let params: serde_json::Value =
        serde_json::from_str(params_json).unwrap_or(serde_json::json!({}));

    // Read config to get homeserver + access token
    let config_json = host::get_plugin_config();
    let config: MatrixConfig =
        serde_json::from_str(&config_json).unwrap_or_default();

    let homeserver = params
        .get("homeserver")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or(config.homeserver.clone())
        .unwrap_or_default();

    let access_token = params
        .get("accessToken")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or(config.access_token.clone())
        .unwrap_or_default();

    if homeserver.is_empty() || access_token.is_empty() {
        return serde_json::json!({
            "ok": false,
            "error": "homeserver and accessToken required",
            "elapsedMs": 0,
        })
        .to_string();
    }

    // Probe: GET /_matrix/client/v3/account/whoami
    let url = format!(
        "{}/_matrix/client/v3/account/whoami",
        homeserver.trim_end_matches('/')
    );
    let headers = serde_json::json!({
        "Authorization": format!("Bearer {access_token}"),
    })
    .to_string();

    let start = std::time::SystemTime::now();
    let resp = host::http_request("GET", &url, &headers, "");
    let elapsed = start
        .elapsed()
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let resp_val: serde_json::Value =
        serde_json::from_str(&resp).unwrap_or(serde_json::json!({}));
    let status = resp_val.get("status").and_then(|v| v.as_u64()).unwrap_or(0);

    if status == 200 {
        let body: serde_json::Value = resp_val
            .get("body")
            .and_then(|v| serde_json::from_str(v.as_str().unwrap_or("{}")).ok())
            .unwrap_or(serde_json::json!({}));
        let user_id = body.get("user_id").and_then(|v| v.as_str()).map(String::from);
        serde_json::json!({
            "ok": true,
            "elapsedMs": elapsed,
            "userId": user_id,
            "homeserver": homeserver,
        })
        .to_string()
    } else {
        serde_json::json!({
            "ok": false,
            "error": format!("HTTP {status}"),
            "elapsedMs": elapsed,
        })
        .to_string()
    }
}

fn handle_status(_params_json: &str) -> String {
    let config_json = host::get_plugin_config();
    let config: MatrixConfig =
        serde_json::from_str(&config_json).unwrap_or_default();

    serde_json::json!({
        "configured": config.homeserver.is_some() && config.access_token.is_some(),
        "enabled": config.enabled,
        "homeserver": config.homeserver,
    })
    .to_string()
}

fn handle_appservice_transaction(body: &str) -> String {
    let txn: serde_json::Value =
        serde_json::from_str(body).unwrap_or(serde_json::json!({}));
    let events = txn.get("events").and_then(|v| v.as_array());

    if let Some(events) = events {
        host::log_info(&format!(
            "[matrix] appservice transaction: {} events",
            events.len()
        ));
        // Each event would be parsed and forwarded as an inbound message
        // via handle_inbound_message. For now, acknowledge.
    }

    serde_json::json!({"status": 200, "body": "{}"}).to_string()
}

fn handle_webhook_post(body: &str) -> String {
    host::log_info("[matrix] webhook POST received");

    // Parse the webhook body as an inbound event
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(event) => {
            let inbound = handle_inbound_message(&event.to_string());
            serde_json::json!({
                "status": 200,
                "body": "ok",
                "inbound": serde_json::from_str::<serde_json::Value>(&inbound).ok(),
            })
            .to_string()
        }
        Err(e) => {
            host::log_error(&format!("[matrix] webhook parse error: {e}"));
            serde_json::json!({"status": 400, "body": e.to_string()}).to_string()
        }
    }
}

/// Normalize a Matrix messaging target.
/// Matches TS `normalizeMatrixMessagingTarget`.
fn normalize_matrix_target(raw: &str) -> Option<String> {
    let mut normalized = raw.trim().to_string();
    if normalized.is_empty() {
        return None;
    }
    if normalized.to_lowercase().starts_with("matrix:") {
        normalized = normalized["matrix:".len()..].trim().to_string();
    }
    // Strip room:/channel:/user: prefix
    let stripped = if let Some(rest) = normalized
        .strip_prefix("room:")
        .or_else(|| normalized.strip_prefix("channel:"))
        .or_else(|| normalized.strip_prefix("user:"))
    {
        rest.trim().to_string()
    } else {
        normalized
    };

    if stripped.is_empty() {
        None
    } else {
        Some(stripped)
    }
}

/// Normalize Matrix allow-list entry.
fn normalize_matrix_allow_entry(entry: &str) -> String {
    let s = entry.trim();
    if let Some(rest) = s.strip_prefix("matrix:") {
        rest.to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata() {
        let meta = get_metadata();
        let v: serde_json::Value = serde_json::from_str(&meta).unwrap();
        assert_eq!(v["id"], "matrix");
        assert_eq!(v["kind"], "channel");
    }

    #[test]
    fn normalize_target() {
        assert_eq!(
            normalize_matrix_target("matrix:!abc:server.org"),
            Some("!abc:server.org".into())
        );
        assert_eq!(
            normalize_matrix_target("room:!xyz:example.com"),
            Some("!xyz:example.com".into())
        );
        assert_eq!(
            normalize_matrix_target("user:@alice:matrix.org"),
            Some("@alice:matrix.org".into())
        );
        assert_eq!(normalize_matrix_target("  "), None);
        assert_eq!(
            normalize_matrix_target("@bob:server.net"),
            Some("@bob:server.net".into())
        );
    }

    #[test]
    fn normalize_allow() {
        assert_eq!(normalize_matrix_allow_entry("matrix:@user:host"), "@user:host");
        assert_eq!(normalize_matrix_allow_entry("@user:host"), "@user:host");
    }

    #[test]
    fn config_parse() {
        let json = r#"{"enabled":true,"homeserver":"https://matrix.org","accessToken":"tok123"}"#;
        let config: MatrixConfig = serde_json::from_str(json).unwrap();
        assert!(config.enabled);
        assert_eq!(config.homeserver.as_deref(), Some("https://matrix.org"));
        assert_eq!(config.access_token.as_deref(), Some("tok123"));
    }

    #[test]
    fn handle_unknown_method() {
        let result = handle_gateway_method("matrix.unknown", "{}");
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(v["ok"], false);
    }

    #[test]
    fn inbound_normalizes_channel() {
        let msg = r#"{"from":"matrix:@alice:m.org","body":"hello","to":"!room:m.org"}"#;
        let result = handle_inbound_message(msg);
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(v["channel"], "matrix");
        assert_eq!(v["from"], "@alice:m.org");
    }
}
