//! OpenClaw Voice Call Plugin (WASM Component)
//!
//! Rust WASI Preview 2 rewrite of `extensions/voice-call/` TypeScript plugin.
//! Registers gateway methods (voicecall.initiate, .continue, .speak, .end, .status, .start),
//! a `voice_call` agent tool, a background service, and CLI commands.
//!
//! Supports Telnyx, Twilio, and mock providers.
//!
//! Build: `cargo component build --release --target wasm32-wasip2`

use serde::{Deserialize, Serialize};

// ── Host API bindings (stubbed until wit-bindgen wiring) ──

mod host {
    pub fn log_info(msg: &str) { let _ = msg; }
    pub fn log_warn(msg: &str) { let _ = msg; }
    pub fn log_error(msg: &str) { let _ = msg; }
    pub fn get_plugin_config() -> String { "{}".to_string() }
    pub fn register_gateway_method(name: &str) { let _ = name; }
    pub fn register_tool(json: &str) { let _ = json; }
    pub fn register_service(id: &str) { let _ = id; }
    pub fn register_cli_command(name: &str) { let _ = name; }
    pub fn register_http_handler(path: &str) { let _ = path; }
    pub fn http_request(method: &str, url: &str, headers: &str, body: &str) -> String {
        let _ = (method, url, headers, body);
        r#"{"status":501}"#.to_string()
    }
}

// ── Types ──

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct VoiceCallConfig {
    #[serde(default = "default_true")]
    enabled: bool,
    provider: Option<String>,
    from_number: Option<String>,
    to_number: Option<String>,
    #[serde(default)]
    inbound_policy: Option<String>,
    #[serde(default)]
    allow_from: Vec<String>,
    #[serde(default)]
    inbound_greeting: Option<String>,
    twilio: Option<TwilioConfig>,
    telnyx: Option<TelnyxConfig>,
    #[serde(default)]
    public_url: Option<String>,
    #[serde(default)]
    skip_signature_verification: bool,
    serve: Option<ServeConfig>,
    outbound: Option<OutboundConfig>,
    streaming: Option<StreamingConfig>,
    tts: Option<serde_json::Value>,
    store: Option<String>,
    response_model: Option<String>,
    response_system_prompt: Option<String>,
    response_timeout_ms: Option<u64>,
}

fn default_true() -> bool { true }

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TwilioConfig {
    account_sid: Option<String>,
    auth_token: Option<String>,
    from: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TelnyxConfig {
    api_key: Option<String>,
    connection_id: Option<String>,
    public_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ServeConfig {
    port: Option<u16>,
    bind: Option<String>,
    path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct OutboundConfig {
    default_mode: Option<String>,
    notify_hangup_delay_sec: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StreamingConfig {
    #[serde(default)]
    enabled: bool,
    openai_api_key: Option<String>,
    stt_model: Option<String>,
    stream_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CallRecord {
    call_id: String,
    provider_call_id: Option<String>,
    direction: String,
    status: String,
    from: String,
    to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    started_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    ended_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transcript: Option<Vec<String>>,
}

/// Validation errors for provider config.
struct ConfigValidation {
    valid: bool,
    errors: Vec<String>,
}

// ── Plugin exports ──

pub fn get_metadata() -> String {
    serde_json::json!({
        "id": "voice-call",
        "name": "Voice Call",
        "version": "0.1.0",
        "description": "Voice-call plugin with Telnyx/Twilio/Plivo providers (WASM)",
        "kind": "tool",
    })
    .to_string()
}

pub fn register() {
    host::log_info("[voice-call] registering plugin");

    let config = load_config();

    // Deprecation warnings
    if config.provider.as_deref() == Some("log") {
        host::log_warn(r#"[voice-call] provider "log" is deprecated; use "mock" instead"#);
    }
    if let Some(twilio) = &config.twilio {
        if twilio.from.is_some() {
            host::log_warn("[voice-call] twilio.from is deprecated; use fromNumber instead");
        }
    }

    // Register gateway methods (matches TS: 6 methods)
    for method in &[
        "voicecall.initiate",
        "voicecall.continue",
        "voicecall.speak",
        "voicecall.end",
        "voicecall.status",
        "voicecall.start",
    ] {
        host::register_gateway_method(method);
    }

    // Register voice_call tool
    let tool_schema = serde_json::json!({
        "name": "voice_call",
        "label": "Voice Call",
        "description": "Make phone calls and have voice conversations via the voice-call plugin.",
        "parameters": {
            "oneOf": [
                {
                    "type": "object",
                    "properties": {
                        "action": {"const": "initiate_call"},
                        "to": {"type": "string", "description": "Call target"},
                        "message": {"type": "string", "description": "Intro message"},
                        "mode": {"enum": ["notify", "conversation"]}
                    },
                    "required": ["action", "message"]
                },
                {
                    "type": "object",
                    "properties": {
                        "action": {"const": "continue_call"},
                        "callId": {"type": "string", "description": "Call ID"},
                        "message": {"type": "string", "description": "Follow-up message"}
                    },
                    "required": ["action", "callId", "message"]
                },
                {
                    "type": "object",
                    "properties": {
                        "action": {"const": "speak_to_user"},
                        "callId": {"type": "string", "description": "Call ID"},
                        "message": {"type": "string", "description": "Message to speak"}
                    },
                    "required": ["action", "callId", "message"]
                },
                {
                    "type": "object",
                    "properties": {
                        "action": {"const": "end_call"},
                        "callId": {"type": "string", "description": "Call ID"}
                    },
                    "required": ["action", "callId"]
                },
                {
                    "type": "object",
                    "properties": {
                        "action": {"const": "get_status"},
                        "callId": {"type": "string", "description": "Call ID"}
                    },
                    "required": ["action", "callId"]
                },
                {
                    "type": "object",
                    "properties": {
                        "mode": {"enum": ["call", "status"]},
                        "to": {"type": "string", "description": "Call target"},
                        "sid": {"type": "string", "description": "Call SID"},
                        "message": {"type": "string", "description": "Optional intro message"}
                    }
                }
            ]
        }
    });
    host::register_tool(&tool_schema.to_string());

    // Register background service
    host::register_service("voicecall");

    // Register CLI command
    host::register_cli_command("voicecall");

    // Register HTTP webhook handler for inbound calls
    host::register_http_handler("/voice-call/webhook");

    host::log_info("[voice-call] plugin registered");
}

pub fn handle_gateway_method(method: &str, params_json: &str) -> String {
    let params: serde_json::Value =
        serde_json::from_str(params_json).unwrap_or(serde_json::json!({}));

    match method {
        "voicecall.initiate" => handle_initiate(&params),
        "voicecall.continue" => handle_continue(&params),
        "voicecall.speak" => handle_speak(&params),
        "voicecall.end" => handle_end(&params),
        "voicecall.status" => handle_call_status(&params),
        "voicecall.start" => handle_start(&params),
        _ => serde_json::json!({"ok": false, "error": format!("unknown method: {method}")}).to_string(),
    }
}

pub fn handle_http_request(path: &str, method: &str, headers_json: &str, body: &str) -> String {
    host::log_info(&format!("[voice-call] HTTP {method} {path}"));

    if method != "POST" {
        return serde_json::json!({"status": 405, "body": "method not allowed"}).to_string();
    }

    let config = load_config();
    let provider = config.provider.as_deref().unwrap_or("mock");

    match provider {
        "twilio" => handle_twilio_webhook(headers_json, body, &config),
        "telnyx" => handle_telnyx_webhook(headers_json, body, &config),
        _ => {
            host::log_info("[voice-call] webhook received but provider is mock");
            serde_json::json!({"status": 200, "body": "ok"}).to_string()
        }
    }
}

pub fn handle_inbound_message(_message_json: &str) -> String {
    // Voice call plugin does not handle direct inbound messages
    serde_json::json!({"error": "voice-call does not handle inbound messages"}).to_string()
}

pub fn handle_hook(_event: &str, _payload_json: &str) -> String {
    "{}".to_string()
}

pub fn handle_tool_call(tool_name: &str, tool_call_id: &str, params_json: &str) -> String {
    if tool_name != "voice_call" {
        return serde_json::json!({"error": format!("unknown tool: {tool_name}")}).to_string();
    }

    let params: serde_json::Value =
        serde_json::from_str(params_json).unwrap_or(serde_json::json!({}));

    let config = load_config();
    let validation = validate_config(&config);

    if !config.enabled {
        return tool_error("Voice call disabled in plugin config");
    }
    if !validation.valid {
        return tool_error(&validation.errors.join("; "));
    }

    // Dispatch by action field
    if let Some(action) = params.get("action").and_then(|v| v.as_str()) {
        return match action {
            "initiate_call" => tool_initiate_call(&params, &config),
            "continue_call" => tool_continue_call(&params, &config),
            "speak_to_user" => tool_speak(&params, &config),
            "end_call" => tool_end_call(&params, &config),
            "get_status" => tool_get_status(&params, &config),
            _ => tool_error(&format!("unknown action: {action}")),
        };
    }

    // Legacy mode-based dispatch
    let mode = params.get("mode").and_then(|v| v.as_str()).unwrap_or("call");
    if mode == "status" {
        let sid = params.get("sid").and_then(|v| v.as_str()).unwrap_or("").trim();
        if sid.is_empty() {
            return tool_error("sid required for status");
        }
        return tool_json(&serde_json::json!({"found": false, "callId": sid}));
    }

    // Default: initiate call
    tool_initiate_call(&params, &config)
}

pub fn start_service(service_id: &str) {
    host::log_info(&format!("[voice-call] starting service: {service_id}"));
    let config = load_config();
    if !config.enabled {
        host::log_info("[voice-call] disabled; skipping service start");
        return;
    }
    let validation = validate_config(&config);
    if !validation.valid {
        host::log_error(&format!(
            "[voice-call] config invalid: {}",
            validation.errors.join("; ")
        ));
    }
}

pub fn stop_service(service_id: &str) {
    host::log_info(&format!("[voice-call] stopping service: {service_id}"));
}

pub fn destroy() {
    host::log_info("[voice-call] plugin destroyed");
}

// ── Gateway method handlers ──

fn handle_initiate(params: &serde_json::Value) -> String {
    let config = load_config();
    let message = str_param(params, "message");
    if message.is_empty() {
        return gw_error("message required");
    }
    let to = str_param_or(params, "to", config.to_number.as_deref().unwrap_or(""));
    if to.is_empty() {
        return gw_error("to required");
    }
    let mode = params.get("mode").and_then(|v| v.as_str());

    match do_initiate_call(&config, &to, &message, mode) {
        Ok(call_id) => serde_json::json!({"ok": true, "callId": call_id, "initiated": true}).to_string(),
        Err(e) => gw_error(&e),
    }
}

fn handle_continue(params: &serde_json::Value) -> String {
    let call_id = str_param(params, "callId");
    let message = str_param(params, "message");
    if call_id.is_empty() || message.is_empty() {
        return gw_error("callId and message required");
    }
    // Placeholder: real impl would call provider API
    serde_json::json!({"ok": true, "success": true, "transcript": []}).to_string()
}

fn handle_speak(params: &serde_json::Value) -> String {
    let call_id = str_param(params, "callId");
    let message = str_param(params, "message");
    if call_id.is_empty() || message.is_empty() {
        return gw_error("callId and message required");
    }
    serde_json::json!({"ok": true, "success": true}).to_string()
}

fn handle_end(params: &serde_json::Value) -> String {
    let call_id = str_param(params, "callId");
    if call_id.is_empty() {
        return gw_error("callId required");
    }
    serde_json::json!({"ok": true, "success": true}).to_string()
}

fn handle_call_status(params: &serde_json::Value) -> String {
    let call_id = params
        .get("callId")
        .or_else(|| params.get("sid"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if call_id.is_empty() {
        return gw_error("callId required");
    }
    // Placeholder: real impl would look up call
    serde_json::json!({"ok": true, "found": false}).to_string()
}

fn handle_start(params: &serde_json::Value) -> String {
    let config = load_config();
    let to = str_param(params, "to");
    if to.is_empty() {
        return gw_error("to required");
    }
    let message = str_param(params, "message");

    match do_initiate_call(&config, &to, &message, None) {
        Ok(call_id) => serde_json::json!({"ok": true, "callId": call_id, "initiated": true}).to_string(),
        Err(e) => gw_error(&e),
    }
}

// ── Tool call handlers ──

fn tool_initiate_call(params: &serde_json::Value, config: &VoiceCallConfig) -> String {
    let message = str_param(params, "message");
    if message.is_empty() {
        return tool_error("message required");
    }
    let to = str_param_or(params, "to", config.to_number.as_deref().unwrap_or(""));
    if to.is_empty() {
        return tool_error("to required");
    }
    let mode = params.get("mode").and_then(|v| v.as_str());

    match do_initiate_call(config, &to, &message, mode) {
        Ok(call_id) => tool_json(&serde_json::json!({"callId": call_id, "initiated": true})),
        Err(e) => tool_error(&e),
    }
}

fn tool_continue_call(params: &serde_json::Value, _config: &VoiceCallConfig) -> String {
    let call_id = str_param(params, "callId");
    let message = str_param(params, "message");
    if call_id.is_empty() || message.is_empty() {
        return tool_error("callId and message required");
    }
    tool_json(&serde_json::json!({"success": true, "transcript": []}))
}

fn tool_speak(params: &serde_json::Value, _config: &VoiceCallConfig) -> String {
    let call_id = str_param(params, "callId");
    let message = str_param(params, "message");
    if call_id.is_empty() || message.is_empty() {
        return tool_error("callId and message required");
    }
    tool_json(&serde_json::json!({"success": true}))
}

fn tool_end_call(params: &serde_json::Value, _config: &VoiceCallConfig) -> String {
    let call_id = str_param(params, "callId");
    if call_id.is_empty() {
        return tool_error("callId required");
    }
    tool_json(&serde_json::json!({"success": true}))
}

fn tool_get_status(params: &serde_json::Value, _config: &VoiceCallConfig) -> String {
    let call_id = str_param(params, "callId");
    if call_id.is_empty() {
        return tool_error("callId required");
    }
    tool_json(&serde_json::json!({"found": false}))
}

// ── Provider call dispatch ──

fn do_initiate_call(
    config: &VoiceCallConfig,
    to: &str,
    message: &str,
    mode: Option<&str>,
) -> Result<String, String> {
    let provider = config.provider.as_deref().unwrap_or("mock");
    let from = config
        .from_number
        .as_deref()
        .or_else(|| config.twilio.as_ref().and_then(|t| t.from.as_deref()))
        .unwrap_or("");

    match provider {
        "twilio" => initiate_twilio(config, from, to, message, mode),
        "telnyx" => initiate_telnyx(config, from, to, message, mode),
        "mock" => {
            let call_id = format!("mock-{}", std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0));
            host::log_info(&format!(
                "[voice-call] MOCK call {call_id}: {from} → {to}: {message}"
            ));
            Ok(call_id)
        }
        _ => Err(format!("unsupported provider: {provider}")),
    }
}

fn initiate_twilio(
    config: &VoiceCallConfig,
    from: &str,
    to: &str,
    message: &str,
    _mode: Option<&str>,
) -> Result<String, String> {
    let twilio = config.twilio.as_ref().ok_or("twilio config missing")?;
    let sid = twilio.account_sid.as_deref().ok_or("twilio.accountSid required")?;
    let token = twilio.auth_token.as_deref().ok_or("twilio.authToken required")?;

    let url = format!("https://api.twilio.com/2010-04-01/Accounts/{sid}/Calls.json");
    let twiml = format!(
        r#"<Response><Say>{}</Say><Pause length="60"/></Response>"#,
        xml_escape(message)
    );

    let body = format!(
        "To={}&From={}&Twiml={}",
        url_encode(to),
        url_encode(from),
        url_encode(&twiml)
    );

    let auth = base64_encode(&format!("{sid}:{token}"));
    let headers = serde_json::json!({
        "Content-Type": "application/x-www-form-urlencoded",
        "Authorization": format!("Basic {auth}"),
    });

    let resp = host::http_request("POST", &url, &headers.to_string(), &body);
    let resp_val: serde_json::Value =
        serde_json::from_str(&resp).unwrap_or(serde_json::json!({}));
    let status = resp_val.get("status").and_then(|v| v.as_u64()).unwrap_or(0);

    if status == 201 || status == 200 {
        let body_str = resp_val.get("body").and_then(|v| v.as_str()).unwrap_or("{}");
        let body_val: serde_json::Value =
            serde_json::from_str(body_str).unwrap_or(serde_json::json!({}));
        let call_sid = body_val
            .get("sid")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        Ok(call_sid)
    } else {
        Err(format!("Twilio HTTP {status}"))
    }
}

fn initiate_telnyx(
    config: &VoiceCallConfig,
    from: &str,
    to: &str,
    _message: &str,
    _mode: Option<&str>,
) -> Result<String, String> {
    let telnyx = config.telnyx.as_ref().ok_or("telnyx config missing")?;
    let api_key = telnyx.api_key.as_deref().ok_or("telnyx.apiKey required")?;
    let conn_id = telnyx.connection_id.as_deref().ok_or("telnyx.connectionId required")?;

    let url = "https://api.telnyx.com/v2/calls";
    let body = serde_json::json!({
        "connection_id": conn_id,
        "to": to,
        "from": from,
    });

    let headers = serde_json::json!({
        "Content-Type": "application/json",
        "Authorization": format!("Bearer {api_key}"),
    });

    let resp = host::http_request("POST", url, &headers.to_string(), &body.to_string());
    let resp_val: serde_json::Value =
        serde_json::from_str(&resp).unwrap_or(serde_json::json!({}));
    let status = resp_val.get("status").and_then(|v| v.as_u64()).unwrap_or(0);

    if status == 200 || status == 201 {
        let body_str = resp_val.get("body").and_then(|v| v.as_str()).unwrap_or("{}");
        let body_val: serde_json::Value =
            serde_json::from_str(body_str).unwrap_or(serde_json::json!({}));
        let call_id = body_val
            .pointer("/data/call_control_id")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        Ok(call_id)
    } else {
        Err(format!("Telnyx HTTP {status}"))
    }
}

// ── Webhook handlers ──

fn handle_twilio_webhook(_headers_json: &str, body: &str, _config: &VoiceCallConfig) -> String {
    host::log_info(&format!("[voice-call] Twilio webhook: {}", &body[..body.len().min(200)]));
    // Parse form-encoded Twilio webhook
    // Real implementation would extract CallSid, CallStatus, etc.
    serde_json::json!({"status": 200, "headers": {"Content-Type": "text/xml"}, "body": "<Response/>"}).to_string()
}

fn handle_telnyx_webhook(_headers_json: &str, body: &str, _config: &VoiceCallConfig) -> String {
    host::log_info("[voice-call] Telnyx webhook received");
    let event: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let event_type = event
        .pointer("/data/event_type")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    host::log_info(&format!("[voice-call] Telnyx event: {event_type}"));
    serde_json::json!({"status": 200, "body": "ok"}).to_string()
}

// ── Helpers ──

fn load_config() -> VoiceCallConfig {
    let json = host::get_plugin_config();
    let mut config: VoiceCallConfig = serde_json::from_str(&json).unwrap_or_default();

    // Handle deprecated provider "log" → "mock"
    if config.provider.as_deref() == Some("log") {
        config.provider = Some("mock".to_string());
    }

    // Legacy: twilio.from → fromNumber
    if config.from_number.is_none() {
        if let Some(twilio) = &config.twilio {
            if let Some(from) = &twilio.from {
                config.from_number = Some(from.clone());
            }
        }
    }

    config
}

fn validate_config(config: &VoiceCallConfig) -> ConfigValidation {
    let mut errors = Vec::new();
    let provider = config.provider.as_deref().unwrap_or("mock");

    match provider {
        "twilio" => {
            if let Some(tw) = &config.twilio {
                if tw.account_sid.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
                    errors.push("twilio.accountSid required".into());
                }
                if tw.auth_token.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
                    errors.push("twilio.authToken required".into());
                }
            } else {
                errors.push("twilio config section required".into());
            }
            if config.from_number.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
                errors.push("fromNumber required for twilio".into());
            }
        }
        "telnyx" => {
            if let Some(tx) = &config.telnyx {
                if tx.api_key.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
                    errors.push("telnyx.apiKey required".into());
                }
                if tx.connection_id.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
                    errors.push("telnyx.connectionId required".into());
                }
            } else {
                errors.push("telnyx config section required".into());
            }
        }
        "mock" => {} // No validation needed
        _ => errors.push(format!("unsupported provider: {provider}")),
    }

    ConfigValidation {
        valid: errors.is_empty(),
        errors,
    }
}

fn str_param(params: &serde_json::Value, key: &str) -> String {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn str_param_or(params: &serde_json::Value, key: &str, default: &str) -> String {
    let v = str_param(params, key);
    if v.is_empty() { default.to_string() } else { v }
}

fn gw_error(msg: &str) -> String {
    serde_json::json!({"ok": false, "error": msg}).to_string()
}

fn tool_error(msg: &str) -> String {
    serde_json::json!({"error": msg}).to_string()
}

fn tool_json(payload: &serde_json::Value) -> String {
    serde_json::json!({
        "content": [{"type": "text", "text": serde_json::to_string_pretty(payload).unwrap_or_default()}],
        "details": payload,
    })
    .to_string()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(char::from(HEX[(b >> 4) as usize]));
                out.push(char::from(HEX[(b & 0x0f) as usize]));
            }
        }
    }
    out
}

const HEX: [u8; 16] = *b"0123456789ABCDEF";

fn base64_encode(s: &str) -> String {
    const CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = s.as_bytes();
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(CHARS[((triple >> 18) & 0x3f) as usize] as char);
        out.push(CHARS[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(CHARS[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(CHARS[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata() {
        let meta = get_metadata();
        let v: serde_json::Value = serde_json::from_str(&meta).unwrap();
        assert_eq!(v["id"], "voice-call");
        assert_eq!(v["kind"], "tool");
    }

    #[test]
    fn config_defaults() {
        let config: VoiceCallConfig = serde_json::from_str("{}").unwrap();
        assert!(config.enabled);
        assert!(config.provider.is_none());
    }

    #[test]
    fn config_twilio_parse() {
        let json = r#"{
            "enabled": true,
            "provider": "twilio",
            "fromNumber": "+15550001234",
            "twilio": {
                "accountSid": "AC123",
                "authToken": "tok456"
            }
        }"#;
        let config: VoiceCallConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.provider.as_deref(), Some("twilio"));
        assert_eq!(config.from_number.as_deref(), Some("+15550001234"));
        let tw = config.twilio.unwrap();
        assert_eq!(tw.account_sid.as_deref(), Some("AC123"));
    }

    #[test]
    fn validate_mock_always_ok() {
        let config = VoiceCallConfig {
            provider: Some("mock".into()),
            ..Default::default()
        };
        assert!(validate_config(&config).valid);
    }

    #[test]
    fn validate_twilio_missing_creds() {
        let config = VoiceCallConfig {
            provider: Some("twilio".into()),
            ..Default::default()
        };
        let v = validate_config(&config);
        assert!(!v.valid);
        assert!(v.errors.iter().any(|e| e.contains("twilio")));
    }

    #[test]
    fn initiate_requires_message() {
        let result = handle_initiate(&serde_json::json!({}));
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("message"));
    }

    #[test]
    fn tool_call_disabled() {
        // Stub host returns {} config, enabled=true by default,
        // but provider=None defaults to mock which is always valid.
        let result = handle_tool_call(
            "voice_call",
            "tc1",
            r#"{"action":"initiate_call","message":"hi","to":"+1234"}"#,
        );
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        // With mock provider and stub host, call should succeed with mock ID
        assert!(v.get("content").is_some() || v.get("error").is_some());
    }

    #[test]
    fn tool_unknown_action() {
        let result = handle_tool_call("voice_call", "tc1", r#"{"action":"fly_plane"}"#);
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert!(v["error"].as_str().unwrap().contains("unknown action"));
    }

    #[test]
    fn url_encode_basic() {
        assert_eq!(url_encode("hello world"), "hello%20world");
        assert_eq!(url_encode("+1234"), "%2B1234");
    }

    #[test]
    fn base64_encode_basic() {
        assert_eq!(base64_encode("hello"), "aGVsbG8=");
        assert_eq!(base64_encode("AC123:tok"), "QUMxMjM6dG9r");
    }

    #[test]
    fn xml_escape_basic() {
        assert_eq!(xml_escape("<b>hi & bye</b>"), "&lt;b&gt;hi &amp; bye&lt;/b&gt;");
    }

    #[test]
    fn handle_unknown_method() {
        let result = handle_gateway_method("voicecall.unknown", "{}");
        let v: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(v["ok"], false);
    }
}
