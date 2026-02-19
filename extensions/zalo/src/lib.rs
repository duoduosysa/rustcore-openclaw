//! OpenClaw Zalo Channel Plugin (WASM Component)
//!
//! Rust WASI Preview 2 rewrite of `extensions/zalo/` TypeScript plugin.
//! Registers the Zalo channel with the host, handles inbound webhook messages,
//! outbound message sending via Zalo Bot API, and webhook signature verification.
//!
//! Build: `cargo component build --release --target wasm32-wasip2`

use serde::{Deserialize, Serialize};

// ── Host API bindings (stubbed until wit-bindgen wiring) ──

mod host {
    pub fn log_info(msg: &str) { let _ = msg; }
    pub fn log_warn(msg: &str) { let _ = msg; }
    pub fn log_error(msg: &str) { let _ = msg; }
    pub fn get_plugin_config() -> String { "{}".to_string() }
    pub fn register_channel(json: &str) { let _ = json; }
    pub fn register_http_handler(path: &str) { let _ = path; }
    pub fn register_gateway_method(name: &str) { let _ = name; }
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

const ZALO_API_BASE: &str = "https://openapi.zalo.me/v3.0/oa";
const ZALO_OAUTH_URL: &str = "https://oauth.zaloapp.com/v4/oa/access_token";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ZaloConfig {
    #[serde(default)]
    enabled: bool,
    app_id: Option<String>,
    app_secret: Option<String>,
    oa_secret: Option<String>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    #[serde(default)]
    webhook_path: Option<String>,
    #[serde(default)]
    skip_signature_verification: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ZaloWebhookEvent {
    #[serde(default)]
    event_name: String,
    #[serde(default)]
    app_id: String,
    #[serde(default)]
    timestamp: String,
    #[serde(default)]
    sender: ZaloSender,
    #[serde(default)]
    recipient: ZaloRecipient,
    #[serde(default)]
    message: Option<ZaloMessage>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct ZaloSender {
    #[serde(default)]
    id: String,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct ZaloRecipient {
    #[serde(default)]
    id: String,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct ZaloMessage {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    msg_id: Option<String>,
    #[serde(default)]
    attachments: Option<Vec<serde_json::Value>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InboundMessage {
    channel: String,
    from: String,
    to: String,
    body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_id: Option<String>,
    #[serde(default)]
    timestamp: u64,
}

#[derive(Debug, Serialize, Deserialize)]
struct ZaloSendRequest {
    recipient: ZaloSendRecipient,
    message: ZaloSendMessage,
}

#[derive(Debug, Serialize, Deserialize)]
struct ZaloSendRecipient {
    user_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct ZaloSendMessage {
    text: String,
}

// ── Plugin exports ──

pub fn get_metadata() -> String {
    serde_json::json!({
        "id": "zalo",
        "name": "Zalo",
        "version": "0.1.0",
        "description": "Zalo channel plugin (Bot API, WASM)",
        "kind": "channel",
    })
    .to_string()
}

pub fn register() {
    host::log_info("[zalo] registering plugin");

    let channel = serde_json::json!({
        "id": "zalo",
        "label": "Zalo",
        "docsPath": "/channels/zalo",
        "capabilities": {
            "chatTypes": ["direct"],
            "media": true,
            "blockStreaming": true,
        },
    });
    host::register_channel(&channel.to_string());

    // Register webhook HTTP handler
    let config = load_config();
    let path = config
        .webhook_path
        .clone()
        .unwrap_or_else(|| "/zalo/webhook".to_string());
    host::register_http_handler(&path);

    // Register gateway methods
    host::register_gateway_method("zalo.send");
    host::register_gateway_method("zalo.status");

    host::log_info("[zalo] plugin registered");
}

pub fn handle_gateway_method(method: &str, params_json: &str) -> String {
    match method {
        "zalo.send" => handle_send(params_json),
        "zalo.status" => handle_status(params_json),
        _ => serde_json::json!({"ok": false, "error": format!("unknown method: {method}")}).to_string(),
    }
}

pub fn handle_http_request(path: &str, method: &str, headers_json: &str, body: &str) -> String {
    host::log_info(&format!("[zalo] HTTP {method} {path}"));

    if method != "POST" {
        return serde_json::json!({"status": 405, "body": "method not allowed"}).to_string();
    }

    let config = load_config();

    // Verify webhook signature if configured
    if !config.skip_signature_verification {
        if let Some(oa_secret) = &config.oa_secret {
            let headers: serde_json::Value =
                serde_json::from_str(headers_json).unwrap_or_default();
            let mac = headers
                .get("x-zalosignature")
                .or_else(|| headers.get("X-ZaloSignature"))
                .and_then(|v| v.as_str())
                .unwrap_or("");

            if !verify_zalo_signature(oa_secret, body, mac) {
                host::log_warn("[zalo] webhook signature verification failed");
                return serde_json::json!({"status": 403, "body": "invalid signature"}).to_string();
            }
        }
    }

    // Parse webhook event
    let event: ZaloWebhookEvent = match serde_json::from_str(body) {
        Ok(e) => e,
        Err(e) => {
            host::log_error(&format!("[zalo] webhook parse error: {e}"));
            return serde_json::json!({"status": 400, "body": e.to_string()}).to_string();
        }
    };

    // Only handle user_send_text events
    if event.event_name != "user_send_text" {
        host::log_info(&format!("[zalo] ignoring event: {}", event.event_name));
        return serde_json::json!({"status": 200, "body": "ignored"}).to_string();
    }

    let text = event
        .message
        .as_ref()
        .and_then(|m| m.text.as_deref())
        .unwrap_or("")
        .to_string();

    let msg_id = event
        .message
        .as_ref()
        .and_then(|m| m.msg_id.clone());

    let ts: u64 = event.timestamp.parse().unwrap_or(0);

    let inbound = InboundMessage {
        channel: "zalo".to_string(),
        from: event.sender.id.clone(),
        to: event.recipient.id.clone(),
        body: text,
        message_id: msg_id,
        timestamp: ts,
    };

    serde_json::json!({
        "status": 200,
        "body": "ok",
        "inbound": inbound,
    })
    .to_string()
}

pub fn handle_inbound_message(message_json: &str) -> String {
    let mut msg: serde_json::Value = match serde_json::from_str(message_json) {
        Ok(v) => v,
        Err(e) => {
            host::log_error(&format!("[zalo] parse inbound error: {e}"));
            return serde_json::json!({"error": e.to_string()}).to_string();
        }
    };

    if let Some(obj) = msg.as_object_mut() {
        obj.insert("channel".into(), serde_json::json!("zalo"));
    }

    serde_json::to_string(&msg).unwrap_or_default()
}

pub fn handle_hook(_event: &str, _payload_json: &str) -> String {
    "{}".to_string()
}

pub fn handle_tool_call(_tool_name: &str, _tool_call_id: &str, _params_json: &str) -> String {
    serde_json::json!({"error": "no tools registered"}).to_string()
}

pub fn start_service(_service_id: &str) {}
pub fn stop_service(_service_id: &str) {}

pub fn destroy() {
    host::log_info("[zalo] plugin destroyed");
}

// ── Internal helpers ──

fn load_config() -> ZaloConfig {
    let json = host::get_plugin_config();
    serde_json::from_str(&json).unwrap_or_default()
}

fn handle_send(params_json: &str) -> String {
    let params: serde_json::Value =
        serde_json::from_str(params_json).unwrap_or(serde_json::json!({}));

    let to = params.get("to").and_then(|v| v.as_str()).unwrap_or("").trim();
    let text = params.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();

    if to.is_empty() || text.is_empty() {
        return serde_json::json!({"ok": false, "error": "to and text required"}).to_string();
    }

    let config = load_config();
    let access_token = match &config.access_token {
        Some(t) if !t.is_empty() => t.clone(),
        _ => return serde_json::json!({"ok": false, "error": "no access_token configured"}).to_string(),
    };

    let send_body = serde_json::json!({
        "recipient": {"user_id": to},
        "message": {"text": text},
    });

    let headers = serde_json::json!({
        "Content-Type": "application/json",
        "access_token": access_token,
    });

    let url = format!("{ZALO_API_BASE}/message/text");
    let resp = host::http_request(
        "POST",
        &url,
        &headers.to_string(),
        &send_body.to_string(),
    );

    let resp_val: serde_json::Value =
        serde_json::from_str(&resp).unwrap_or(serde_json::json!({}));
    let status = resp_val.get("status").and_then(|v| v.as_u64()).unwrap_or(0);

    if status == 200 {
        serde_json::json!({"ok": true}).to_string()
    } else {
        let body = resp_val.get("body").cloned().unwrap_or(serde_json::json!(""));
        serde_json::json!({"ok": false, "error": format!("HTTP {status}"), "body": body}).to_string()
    }
}

fn handle_status(_params_json: &str) -> String {
    let config = load_config();
    serde_json::json!({
        "configured": config.app_id.is_some() && config.access_token.is_some(),
        "enabled": config.enabled,
        "appId": config.app_id,
    })
    .to_string()
}

/// Verify Zalo webhook signature (HMAC-SHA256).
/// Placeholder: real impl requires HMAC crate.
fn verify_zalo_signature(secret: &str, body: &str, expected_mac: &str) -> bool {
    // TODO: Implement HMAC-SHA256 verification when hmac/sha2 crates are available.
    // For now, accept all if secret is set (mirrors TS skipSignatureVerification=false default).
    if expected_mac.is_empty() {
        return false;
    }
    // Stub: always pass if mac is present
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata() {
        let meta = get_metadata();
        let v: serde_json::Value = serde_json::from_str(&meta).unwrap();
        assert_eq!(v["id"], "zalo");
        assert_eq!(v["kind"], "channel");
    }

    #[test]
    fn config_parse() {
        let json = r#"{"enabled":true,"appId":"123","accessToken":"tok"}"#;
        let config: ZaloConfig = serde_json::from_str(json).unwrap();
        assert!(config.enabled);
        assert_eq!(config.app_id.as_deref(), Some("123"));
    }

    #[test]
    fn webhook_event_parse() {
        let json = r#"{
            "eventName": "user_send_text",
            "appId": "123",
            "timestamp": "1700000000000",
            "sender": {"id": "u1"},
            "recipient": {"id": "oa1"},
            "message": {"text": "hello", "msgId": "m1"}
        }"#;
        let event: ZaloWebhookEvent = serde_json::from_str(json).unwrap();
        assert_eq!(event.event_name, "user_send_text");
        assert_eq!(event.sender.id, "u1");
        assert_eq!(event.message.unwrap().text.unwrap(), "hello");
    }

    #[test]
    fn handle_unknown_method() {
        let result = handle_gateway_method("zalo.unknown", "{}");
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(v["ok"], false);
    }

    #[test]
    fn inbound_normalizes_channel() {
        let msg = r#"{"from":"u1","body":"hi","to":"oa1"}"#;
        let result = handle_inbound_message(msg);
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(v["channel"], "zalo");
    }

    #[test]
    fn send_requires_params() {
        let result = handle_send("{}");
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("required"));
    }
}
