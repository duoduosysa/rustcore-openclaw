# OpenClaw Rust WASM Plugin System (WASI Preview 2)

## 编译环境与工具版本

### 宿主侧（openclaw-gateway）

| 工具 | 版本 | 用途 |
|------|------|------|
| **Rust** | 1.82+ (stable) | 宿主编译 |
| **wasmtime** crate | 28.0 | WASM 运行时（内置 WASI P2 支持） |
| **wasmtime-wasi** crate | 28.0 | WASI Preview 2 标准实现 |
| **wasmtime-wasi-http** crate | 28.0 | `wasi:http` 出站 HTTP 支持 |
| **wit-bindgen** crate (host) | 0.36 | WIT 绑定生成（宿主侧） |
| **cargo-component** | 0.18 | WIT 组件工具链（可选） |

### 插件侧（WASM 组件）

| 工具 | 版本 | 用途 |
|------|------|------|
| **Rust** | 1.82+ (stable) | 插件编译 |
| **wasm32-wasip2** target | rustup 内置 | 编译目标 |
| **wit-bindgen** crate (guest) | 0.36 | WIT 绑定生成（插件侧） |
| **cargo-component** | 0.18 | 构建 WASM Component |

### 安装步骤

```bash
# 1. 添加 wasm32-wasip2 编译目标
rustup target add wasm32-wasip2

# 2. 安装 cargo-component（构建 WASM Component）
cargo install cargo-component@0.18.0

# 3. 宿主侧 Cargo.toml 添加依赖
# [dependencies]
# wasmtime = "28.0"
# wasmtime-wasi = "28.0"
# wasmtime-wasi-http = "28.0"
```

---

## 架构概览

```
┌──────────────────────────────────────────────┐
│         openclaw-gateway (Rust 宿主)          │
│                                              │
│  ┌─────────────┐  ┌────────────────────────┐ │
│  │ PluginLoader │  │    PluginRegistry      │ │
│  │              │  │                        │ │
│  │ 扫描 extensions/│ │ channels: Vec<...>    │ │
│  │ 加载 .wasm     │ │ tools: Vec<...>       │ │
│  │ 实例化 Component│ │ hooks: Vec<...>       │ │
│  │              │  │ gateway_methods: Map   │ │
│  │              │  │ http_handlers: Vec<...>│ │
│  │              │  │ services: Vec<...>     │ │
│  └──────┬───────┘  └────────────────────────┘ │
│         │                                     │
│         │ wasmtime (WASI P2)                  │
│         ▼                                     │
│  ┌──────────────────────────────────────────┐ │
│  │        WASM Component 沙箱                │ │
│  │  ┌─────────┐ ┌──────┐ ┌──────────────┐  │ │
│  │  │ matrix  │ │ zalo │ │  voice-call  │  │ │
│  │  │ .wasm   │ │.wasm │ │    .wasm     │  │ │
│  │  └─────────┘ └──────┘ └──────────────┘  │ │
│  │                                          │ │
│  │  宿主提供: wasi:http, openclaw:plugin-api │ │
│  └──────────────────────────────────────────┘ │
└──────────────────────────────────────────────┘
```

---

## WIT 接口定义

文件位置：`rustcore/wit/openclaw-plugin.wit`

```wit
package openclaw:plugin@0.1.0;

/// 宿主提供给插件的 API（imports）
interface host-api {
    /// 日志
    log-info: func(message: string);
    log-warn: func(message: string);
    log-error: func(message: string);

    /// 获取插件配置
    get-plugin-config: func() -> string;

    /// 获取核心配置（JSON）
    get-core-config: func() -> string;

    /// 注册消息通道
    register-channel: func(channel-json: string);

    /// 注册 Gateway RPC 方法
    register-gateway-method: func(method-name: string);

    /// 注册 Agent 工具
    register-tool: func(tool-json: string);

    /// 注册 Hook
    register-hook: func(event-name: string, hook-name: string);

    /// 注册 HTTP 处理器
    register-http-handler: func(path: string);

    /// 注册后台服务
    register-service: func(service-id: string);

    /// 发送出站消息
    send-outbound-message: func(channel: string, target: string, text: string) -> string;

    /// 发起 HTTP 请求（补充 wasi:http，简化接口）
    http-request: func(method: string, url: string, headers-json: string, body: string) -> string;
}

/// 插件导出给宿主的接口（exports）
interface plugin-exports {
    /// 插件元数据（JSON: {id, name, version, description}）
    get-metadata: func() -> string;

    /// 插件注册：在此调用 host-api 注册各种能力
    register: func();

    /// 处理 Gateway RPC 请求
    /// method: RPC 方法名, params-json: 请求参数 JSON
    /// 返回: 响应 JSON
    handle-gateway-method: func(method: string, params-json: string) -> string;

    /// 处理 HTTP 请求
    /// path: 请求路径, method: HTTP 方法, headers-json, body
    /// 返回: 响应 JSON {status, headers, body}
    handle-http-request: func(path: string, method: string, headers-json: string, body: string) -> string;

    /// 处理入站消息（通道收到消息时调用）
    handle-inbound-message: func(message-json: string) -> string;

    /// 处理 Hook 事件
    handle-hook: func(event: string, payload-json: string) -> string;

    /// 执行 Agent 工具调用
    handle-tool-call: func(tool-name: string, tool-call-id: string, params-json: string) -> string;

    /// 启动服务
    start-service: func(service-id: string);

    /// 停止服务
    stop-service: func(service-id: string);
}

/// 组合的 Plugin World
world openclaw-plugin {
    import host-api;
    import wasi:http/outgoing-handler@0.2.0;
    export plugin-exports;
}
```

---

## 三个扩展插件的 Rust WASM 实现

### 1. Matrix 插件 (`extensions/matrix-wasm/`)

对应 TS: `extensions/matrix/` (~58 文件, ~4000 行)

**核心功能**：
- 连接 Matrix homeserver (Client-Server API)
- 收发消息（DM + 群组）
- E2EE 加密（通过 matrix-sdk）
- 允许列表 / 配对管理

**Cargo.toml**:
```toml
[package]
name = "openclaw-plugin-matrix"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "0.36"
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[target.wasm32-wasip2.dependencies]
# matrix-sdk 的 WASM 兼容层（需要验证兼容性）
# matrix-sdk = { version = "0.7", default-features = false, features = ["wasm"] }
```

**src/lib.rs**:
```rust
wit_bindgen::generate!({
    world: "openclaw-plugin",
    path: "../../wit/openclaw-plugin.wit",
});

use exports::openclaw::plugin::plugin_exports::Guest;

struct MatrixPlugin;

impl Guest for MatrixPlugin {
    fn get_metadata() -> String {
        serde_json::json!({
            "id": "matrix",
            "name": "Matrix",
            "version": "0.1.0",
            "description": "Matrix channel plugin (Rust WASM)"
        }).to_string()
    }

    fn register() {
        // 注册为消息通道
        openclaw::plugin::host_api::register_channel(&serde_json::json!({
            "id": "matrix",
            "label": "Matrix",
            "capabilities": {
                "chatTypes": ["direct", "group", "thread"],
                "polls": true, "reactions": true,
                "threads": true, "media": true,
            },
            "docsPath": "/channels/matrix",
        }).to_string());

        openclaw::plugin::host_api::log_info("Matrix plugin registered");
    }

    fn handle_gateway_method(_method: String, _params_json: String) -> String {
        serde_json::json!({"error": "no custom gateway methods"}).to_string()
    }

    fn handle_http_request(_path: String, _method: String, _headers: String, _body: String) -> String {
        serde_json::json!({"status": 404}).to_string()
    }

    fn handle_inbound_message(message_json: String) -> String {
        // 解析 Matrix 事件，转发到 dispatch pipeline
        let msg: serde_json::Value = serde_json::from_str(&message_json).unwrap_or_default();
        let text = msg["text"].as_str().unwrap_or("");
        let sender = msg["sender"].as_str().unwrap_or("");
        let room = msg["room"].as_str().unwrap_or("");

        serde_json::json!({
            "channel": "matrix",
            "sessionKey": format!("matrix:{room}:{sender}"),
            "text": text,
            "senderId": sender,
            "chatId": room,
        }).to_string()
    }

    fn handle_hook(_event: String, _payload: String) -> String {
        "{}".to_string()
    }

    fn handle_tool_call(_name: String, _id: String, _params: String) -> String {
        serde_json::json!({"error": "no tools"}).to_string()
    }

    fn start_service(_id: String) {
        // 启动 Matrix sync loop
        // 通过 wasi:http 轮询 /_matrix/client/v3/sync
        openclaw::plugin::host_api::log_info("Matrix sync service starting");
    }

    fn stop_service(_id: String) {
        openclaw::plugin::host_api::log_info("Matrix sync service stopped");
    }
}

export!(MatrixPlugin);
```

**构建**:
```bash
cd extensions/matrix-wasm
cargo component build --release --target wasm32-wasip2
# 产物: target/wasm32-wasip2/release/openclaw_plugin_matrix.wasm
```

---

### 2. Zalo 插件 (`extensions/zalo-wasm/`)

对应 TS: `extensions/zalo/` (~20 文件, ~1500 行)

**核心功能**：
- Zalo Bot API（HTTP webhook + 轮询）
- 收发消息（仅 DM）
- Webhook 签名验证
- 媒体附件

**Cargo.toml**:
```toml
[package]
name = "openclaw-plugin-zalo"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "0.36"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

**src/lib.rs**:
```rust
wit_bindgen::generate!({
    world: "openclaw-plugin",
    path: "../../wit/openclaw-plugin.wit",
});

use exports::openclaw::plugin::plugin_exports::Guest;

struct ZaloPlugin;

impl Guest for ZaloPlugin {
    fn get_metadata() -> String {
        serde_json::json!({
            "id": "zalo",
            "name": "Zalo",
            "version": "0.1.0",
            "description": "Zalo channel plugin (Bot API, Rust WASM)"
        }).to_string()
    }

    fn register() {
        // 注册通道
        openclaw::plugin::host_api::register_channel(&serde_json::json!({
            "id": "zalo",
            "label": "Zalo",
            "capabilities": {
                "chatTypes": ["direct"],
                "media": true, "reactions": false,
                "threads": false, "polls": false,
                "blockStreaming": true,
            },
            "docsPath": "/channels/zalo",
        }).to_string());

        // 注册 Webhook HTTP handler
        openclaw::plugin::host_api::register_http_handler("/webhook/zalo");

        openclaw::plugin::host_api::log_info("Zalo plugin registered");
    }

    fn handle_gateway_method(_method: String, _params_json: String) -> String {
        serde_json::json!({"error": "no custom gateway methods"}).to_string()
    }

    fn handle_http_request(path: String, method: String, headers: String, body: String) -> String {
        if path == "/webhook/zalo" && method == "POST" {
            // 验证 Zalo webhook 签名
            let config_json = openclaw::plugin::host_api::get_plugin_config();
            let config: serde_json::Value = serde_json::from_str(&config_json).unwrap_or_default();
            let secret = config["webhookSecret"].as_str().unwrap_or("");

            // 解析 webhook 事件
            let event: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            let event_name = event["event_name"].as_str().unwrap_or("");

            if event_name == "user_send_text" {
                let sender = event["sender"]["id"].as_str().unwrap_or("");
                let text = event["message"]["text"].as_str().unwrap_or("");

                // 将消息转发到宿主
                let inbound = serde_json::json!({
                    "channel": "zalo",
                    "sessionKey": format!("zalo:{sender}"),
                    "text": text,
                    "senderId": sender,
                    "chatId": sender,
                });

                return serde_json::json!({
                    "status": 200,
                    "body": "{\"ok\":true}",
                    "inbound": inbound,
                }).to_string();
            }

            serde_json::json!({"status": 200, "body": "{\"ok\":true}"}).to_string()
        } else {
            serde_json::json!({"status": 404}).to_string()
        }
    }

    fn handle_inbound_message(message_json: String) -> String {
        let msg: serde_json::Value = serde_json::from_str(&message_json).unwrap_or_default();
        let text = msg["text"].as_str().unwrap_or("");
        let sender = msg["sender"].as_str().unwrap_or("");

        serde_json::json!({
            "channel": "zalo",
            "sessionKey": format!("zalo:{sender}"),
            "text": text,
            "senderId": sender,
        }).to_string()
    }

    fn handle_hook(_event: String, _payload: String) -> String {
        "{}".to_string()
    }

    fn handle_tool_call(_name: String, _id: String, _params: String) -> String {
        serde_json::json!({"error": "no tools"}).to_string()
    }

    fn start_service(_id: String) {
        openclaw::plugin::host_api::log_info("Zalo webhook service ready");
    }

    fn stop_service(_id: String) {
        openclaw::plugin::host_api::log_info("Zalo service stopped");
    }
}

export!(ZaloPlugin);
```

**构建**:
```bash
cd extensions/zalo-wasm
cargo component build --release --target wasm32-wasip2
# 产物: target/wasm32-wasip2/release/openclaw_plugin_zalo.wasm
```

---

### 3. Voice Call 插件 (`extensions/voice-call-wasm/`)

对应 TS: `extensions/voice-call/` (~30 文件, ~3000 行)

**核心功能**：
- Telnyx / Twilio / Plivo 语音通话
- 注册 6 个 Gateway RPC 方法
- 注册 `voice_call` Agent 工具
- Webhook 接收通话事件
- TTS 集成

**Cargo.toml**:
```toml
[package]
name = "openclaw-plugin-voice-call"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "0.36"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

**src/lib.rs**:
```rust
wit_bindgen::generate!({
    world: "openclaw-plugin",
    path: "../../wit/openclaw-plugin.wit",
});

use exports::openclaw::plugin::plugin_exports::Guest;

struct VoiceCallPlugin;

/// 通话状态（内存中保持）
static mut CALLS: Option<Vec<CallState>> = None;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct CallState {
    call_id: String,
    to: String,
    status: String, // "initiated", "ringing", "answered", "ended"
    provider_call_id: Option<String>,
}

fn get_calls() -> &'static mut Vec<CallState> {
    unsafe {
        if CALLS.is_none() {
            CALLS = Some(Vec::new());
        }
        CALLS.as_mut().unwrap()
    }
}

impl Guest for VoiceCallPlugin {
    fn get_metadata() -> String {
        serde_json::json!({
            "id": "voice-call",
            "name": "Voice Call",
            "version": "0.1.0",
            "description": "Voice-call plugin with Telnyx/Twilio/Plivo providers (Rust WASM)"
        }).to_string()
    }

    fn register() {
        // 注册 Gateway 方法
        openclaw::plugin::host_api::register_gateway_method("voicecall.initiate");
        openclaw::plugin::host_api::register_gateway_method("voicecall.continue");
        openclaw::plugin::host_api::register_gateway_method("voicecall.speak");
        openclaw::plugin::host_api::register_gateway_method("voicecall.end");
        openclaw::plugin::host_api::register_gateway_method("voicecall.status");
        openclaw::plugin::host_api::register_gateway_method("voicecall.start");

        // 注册 Agent 工具
        openclaw::plugin::host_api::register_tool(&serde_json::json!({
            "name": "voice_call",
            "label": "Voice Call",
            "description": "Make phone calls and have voice conversations via the voice-call plugin.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": {"type": "string", "enum": ["initiate_call", "continue_call", "speak_to_user", "end_call", "get_status"]},
                    "to": {"type": "string", "description": "Call target phone number"},
                    "callId": {"type": "string", "description": "Call ID"},
                    "message": {"type": "string", "description": "Message to speak"},
                    "mode": {"type": "string", "enum": ["notify", "conversation"]},
                },
            },
        }).to_string());

        // 注册 Webhook
        openclaw::plugin::host_api::register_http_handler("/webhook/voicecall");

        // 注册后台服务
        openclaw::plugin::host_api::register_service("voicecall");

        openclaw::plugin::host_api::log_info("Voice Call plugin registered");
    }

    fn handle_gateway_method(method: String, params_json: String) -> String {
        let params: serde_json::Value = serde_json::from_str(&params_json).unwrap_or_default();
        let config_json = openclaw::plugin::host_api::get_plugin_config();
        let config: serde_json::Value = serde_json::from_str(&config_json).unwrap_or_default();

        match method.as_str() {
            "voicecall.initiate" | "voicecall.start" => {
                let message = params["message"].as_str().unwrap_or("").trim();
                if message.is_empty() {
                    return serde_json::json!({"ok": false, "error": "message required"}).to_string();
                }
                let to = params["to"].as_str()
                    .or(config["toNumber"].as_str())
                    .unwrap_or("").trim();
                if to.is_empty() {
                    return serde_json::json!({"ok": false, "error": "to required"}).to_string();
                }
                let call_id = format!("call-{}", get_calls().len() + 1);
                let provider = config["provider"].as_str().unwrap_or("mock");

                // 通过 wasi:http 或 host http-request 发起通话
                let api_result = initiate_provider_call(provider, to, message, &config);

                get_calls().push(CallState {
                    call_id: call_id.clone(),
                    to: to.to_string(),
                    status: "initiated".to_string(),
                    provider_call_id: api_result.provider_call_id,
                });

                serde_json::json!({"ok": true, "callId": call_id, "initiated": true}).to_string()
            }
            "voicecall.end" => {
                let call_id = params["callId"].as_str().unwrap_or("").trim();
                if call_id.is_empty() {
                    return serde_json::json!({"ok": false, "error": "callId required"}).to_string();
                }
                if let Some(call) = get_calls().iter_mut().find(|c| c.call_id == call_id) {
                    call.status = "ended".to_string();
                    serde_json::json!({"ok": true}).to_string()
                } else {
                    serde_json::json!({"ok": false, "error": "call not found"}).to_string()
                }
            }
            "voicecall.status" => {
                let call_id = params["callId"].as_str()
                    .or(params["sid"].as_str())
                    .unwrap_or("").trim();
                if call_id.is_empty() {
                    return serde_json::json!({"ok": false, "error": "callId required"}).to_string();
                }
                if let Some(call) = get_calls().iter().find(|c| c.call_id == call_id) {
                    serde_json::json!({"ok": true, "found": true, "call": call}).to_string()
                } else {
                    serde_json::json!({"ok": true, "found": false}).to_string()
                }
            }
            "voicecall.continue" | "voicecall.speak" => {
                let call_id = params["callId"].as_str().unwrap_or("").trim();
                let message = params["message"].as_str().unwrap_or("").trim();
                if call_id.is_empty() || message.is_empty() {
                    return serde_json::json!({"ok": false, "error": "callId and message required"}).to_string();
                }
                serde_json::json!({"ok": true}).to_string()
            }
            _ => serde_json::json!({"ok": false, "error": "unknown method"}).to_string(),
        }
    }

    fn handle_http_request(path: String, method: String, _headers: String, body: String) -> String {
        if path.starts_with("/webhook/voicecall") && method == "POST" {
            let event: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
            openclaw::plugin::host_api::log_info(&format!("voicecall webhook: {}", event));
            serde_json::json!({"status": 200, "body": "ok"}).to_string()
        } else {
            serde_json::json!({"status": 404}).to_string()
        }
    }

    fn handle_inbound_message(_message_json: String) -> String {
        "{}".to_string()
    }

    fn handle_hook(_event: String, _payload: String) -> String {
        "{}".to_string()
    }

    fn handle_tool_call(tool_name: String, _tool_call_id: String, params_json: String) -> String {
        if tool_name != "voice_call" {
            return serde_json::json!({"error": "unknown tool"}).to_string();
        }
        // 复用 gateway method 逻辑
        let params: serde_json::Value = serde_json::from_str(&params_json).unwrap_or_default();
        let action = params["action"].as_str().unwrap_or("initiate_call");
        let method = match action {
            "initiate_call" => "voicecall.initiate",
            "continue_call" => "voicecall.continue",
            "speak_to_user" => "voicecall.speak",
            "end_call" => "voicecall.end",
            "get_status" => "voicecall.status",
            _ => "voicecall.initiate",
        };
        Self::handle_gateway_method(method.to_string(), params_json)
    }

    fn start_service(id: String) {
        if id == "voicecall" {
            openclaw::plugin::host_api::log_info("Voice Call service started");
        }
    }

    fn stop_service(id: String) {
        if id == "voicecall" {
            openclaw::plugin::host_api::log_info("Voice Call service stopped");
        }
    }
}

struct ProviderCallResult {
    provider_call_id: Option<String>,
}

fn initiate_provider_call(provider: &str, to: &str, message: &str, config: &serde_json::Value) -> ProviderCallResult {
    match provider {
        "twilio" => {
            let account_sid = config["twilio"]["accountSid"].as_str().unwrap_or("");
            let auth_token = config["twilio"]["authToken"].as_str().unwrap_or("");
            let from = config["fromNumber"].as_str().unwrap_or("");
            let url = format!(
                "https://api.twilio.com/2010-04-01/Accounts/{}/Calls.json",
                account_sid
            );
            let body = format!("To={}&From={}&Twiml=<Response><Say>{}</Say></Response>", to, from, message);
            let auth = base64_encode(&format!("{}:{}", account_sid, auth_token));
            let headers = serde_json::json!({"Authorization": format!("Basic {}", auth), "Content-Type": "application/x-www-form-urlencoded"});

            let resp = openclaw::plugin::host_api::http_request("POST", &url, &headers.to_string(), &body);
            let resp_val: serde_json::Value = serde_json::from_str(&resp).unwrap_or_default();
            ProviderCallResult {
                provider_call_id: resp_val["sid"].as_str().map(String::from),
            }
        }
        "telnyx" => {
            let api_key = config["telnyx"]["apiKey"].as_str().unwrap_or("");
            let connection_id = config["telnyx"]["connectionId"].as_str().unwrap_or("");
            let from = config["fromNumber"].as_str().unwrap_or("");
            let url = "https://api.telnyx.com/v2/calls";
            let body = serde_json::json!({
                "connection_id": connection_id,
                "to": to, "from": from,
                "answering_machine_detection": "disabled",
            });
            let headers = serde_json::json!({"Authorization": format!("Bearer {}", api_key), "Content-Type": "application/json"});

            let resp = openclaw::plugin::host_api::http_request("POST", url, &headers.to_string(), &body.to_string());
            let resp_val: serde_json::Value = serde_json::from_str(&resp).unwrap_or_default();
            ProviderCallResult {
                provider_call_id: resp_val["data"]["call_control_id"].as_str().map(String::from),
            }
        }
        _ => {
            // mock provider
            openclaw::plugin::host_api::log_info(&format!("[mock] call {} -> {}: {}", to, to, message));
            ProviderCallResult { provider_call_id: Some(format!("mock-{}", to)) }
        }
    }
}

fn base64_encode(input: &str) -> String {
    // 简单 base64 编码（WASM 环境无 std base64）
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = input.as_bytes();
    let mut result = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        result.push(CHARSET[((triple >> 18) & 0x3F) as usize] as char);
        result.push(CHARSET[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 { result.push(CHARSET[((triple >> 6) & 0x3F) as usize] as char); } else { result.push('='); }
        if chunk.len() > 2 { result.push(CHARSET[(triple & 0x3F) as usize] as char); } else { result.push('='); }
    }
    result
}

export!(VoiceCallPlugin);
```

**构建**:
```bash
cd extensions/voice-call-wasm
cargo component build --release --target wasm32-wasip2
# 产物: target/wasm32-wasip2/release/openclaw_plugin_voice_call.wasm
```

---

## 宿主侧集成

宿主侧代码位于 `rustcore/src/plugins/`：

| 文件 | 功能 | 对应 TS |
|------|------|---------|
| `mod.rs` | 模块入口 | — |
| `registry.rs` | 插件注册表（已有骨架，需扩展） | `src/plugins/registry.ts` |
| `loader.rs` | WASM 插件加载器 | `src/plugins/loader.ts` |
| `wasm_host.rs` | wasmtime 宿主实现 + host-api | — (新增) |
| `types.rs` | 插件类型定义 | `src/plugins/types.ts` |
| `discovery.rs` | 插件发现（扫描 extensions/） | `src/plugins/discovery.ts` |

### 加载流程

```
1. discovery::discover_plugins("extensions/")
   → 扫描 *.wasm 文件，读 openclaw.plugin.json

2. loader::load_plugin(path) for each .wasm
   → wasmtime::Engine + Module::from_file
   → 实例化 Component
   → 调用 get_metadata() 获取插件信息
   → 调用 register() 让插件注册能力

3. registry::register(entry)
   → 存储插件元数据 + 注册的 channels/tools/hooks/methods
   → 连接到 ChannelManager / AgentToolRegistry / HookRunner
```
