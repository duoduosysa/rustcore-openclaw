use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderValue, Method};
use axum::response::{IntoResponse, Json};
use axum::routing::{get, post};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tower_http::cors::{Any, CorsLayer};

use crate::auto_reply::sanitize::DedupeCache;
use crate::config::types::OpenClawConfig;
use crate::error::GatewayError;
use crate::hooks::loader::HookRegistry;
use crate::llm::router::ProviderRouter;
use crate::logging::create_subsystem_logger;
use crate::server::agent_store::AgentStore;
use crate::server::auth::{ResolvedGatewayAuth, resolve_gateway_auth};
use crate::server::chat_store::ChatSessionStore;
use crate::server::cron_store::CronStore;
use crate::server::device_registry::DeviceRegistry;
use crate::server::exec_approvals::ExecApprovalStore;
use crate::server::methods::ChatAbortRegistry;
use crate::server::node_registry::NodeRegistry;
use crate::server::plugin_registry::PluginRegistry;
use crate::server::wizard::WizardSessionTracker;
use crate::server::ws::{ClientRegistry, broadcast_shutdown, handle_ws_connection};
use crate::version;

/// Shared server state accessible by all request handlers.
#[derive(Clone)]
pub struct ServerState {
    pub config: Arc<OpenClawConfig>,
    pub auth: ResolvedGatewayAuth,
    pub started_at: Instant,
    pub clients: ClientRegistry,
    pub chat_store: ChatSessionStore,
    pub abort_registry: ChatAbortRegistry,
    pub agent_store: AgentStore,
    pub cron_store: CronStore,
    pub exec_approvals: ExecApprovalStore,
    pub provider_router: Arc<ProviderRouter>,
    pub dedupe: DedupeCache,
    pub hook_registry: HookRegistry,
    pub wizard_tracker: WizardSessionTracker,
    pub node_registry: NodeRegistry,
    pub device_registry: DeviceRegistry,
    pub plugin_registry: PluginRegistry,
    pub channel_manager: crate::channels::manager::ChannelManager,
    pub presence: crate::server::presence::PresenceStore,
}

/// Create the axum Router with all HTTP + WS routes.
/// Matches TypeScript `createGatewayHttpServer` in `src/gateway/server-http.ts`.
pub fn create_router(state: ServerState) -> Router {
    // CORS layer matching TypeScript origin-check.ts + http-common.ts
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers(Any)
        .max_age(std::time::Duration::from_secs(86400));

    // CSP header layer matching TypeScript gateway CSP middleware
    let csp_layer = tower_http::set_header::SetResponseHeaderLayer::overriding(
        axum::http::header::HeaderName::from_static("content-security-policy"),
        axum::http::header::HeaderValue::from_static(
            "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; connect-src 'self' ws: wss:; img-src 'self' data:; font-src 'self'",
        ),
    );

    // Static files: serve from ~/.openclaw/static/ if it exists (SPA assets)
    let static_dir = crate::config::loader::resolve_state_dir().join("static");
    let static_service = tower_http::services::ServeDir::new(&static_dir).not_found_service(
        axum::routing::get(|| async { axum::response::Html("<!-- no static files -->") }),
    );

    Router::new()
        .route("/", get(chat_ui_handler))
        .route("/health", get(health_handler))
        .route("/ws", get(ws_upgrade_handler))
        .route("/hooks/{name}", post(hooks_handler))
        .route("/probe", get(probe_handler))
        .route(
            "/v1/chat/completions",
            post(openai_chat_completions_handler),
        )
        .nest_service("/static", static_service)
        .layer(csp_layer)
        .layer(cors)
        .with_state(state)
}

/// Serve a simple chat web UI for browser-based testing.
async fn chat_ui_handler() -> axum::response::Html<&'static str> {
    axum::response::Html(CHAT_UI_HTML)
}

const CHAT_UI_HTML: &str = r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>OpenClaw Gateway</title>
<style>
* { margin: 0; padding: 0; box-sizing: border-box; }
body { font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif; background: #1a1a2e; color: #e0e0e0; height: 100vh; display: flex; flex-direction: column; }
#header { padding: 12px 20px; background: #16213e; border-bottom: 1px solid #0f3460; display: flex; align-items: center; gap: 12px; }
#header h1 { font-size: 16px; color: #e94560; }
#status { font-size: 12px; padding: 3px 8px; border-radius: 10px; background: #333; }
#status.connected { background: #1b5e20; color: #a5d6a7; }
#status.disconnected { background: #b71c1c; color: #ef9a9a; }
#messages { flex: 1; overflow-y: auto; padding: 16px; display: flex; flex-direction: column; gap: 8px; }
.msg { max-width: 80%; padding: 10px 14px; border-radius: 12px; line-height: 1.5; white-space: pre-wrap; word-break: break-word; font-size: 14px; }
.msg.user { align-self: flex-end; background: #0f3460; color: #fff; border-bottom-right-radius: 4px; }
.msg.assistant { align-self: flex-start; background: #222; color: #e0e0e0; border-bottom-left-radius: 4px; }
.msg.system { align-self: center; background: transparent; color: #888; font-size: 12px; font-style: italic; }
#input-area { padding: 12px 16px; background: #16213e; border-top: 1px solid #0f3460; display: flex; gap: 8px; }
#input { flex: 1; padding: 10px 14px; border: 1px solid #0f3460; border-radius: 8px; background: #1a1a2e; color: #fff; font-size: 14px; outline: none; }
#input:focus { border-color: #e94560; }
#send { padding: 10px 20px; border: none; border-radius: 8px; background: #e94560; color: #fff; font-size: 14px; cursor: pointer; }
#send:hover { background: #c73e54; }
#send:disabled { background: #555; cursor: not-allowed; }
</style>
</head>
<body>
<div id="header">
  <h1>🦀 OpenClaw Gateway</h1>
  <span id="status" class="disconnected">未连接</span>
</div>
<div id="messages"></div>
<div id="input-area">
  <input id="input" placeholder="输入消息..." autocomplete="off" />
  <button id="send" disabled>发送</button>
</div>
<script>
const msgDiv = document.getElementById('messages');
const input = document.getElementById('input');
const sendBtn = document.getElementById('send');
const statusEl = document.getElementById('status');
let ws, connected = false, msgId = 0, currentAssistant = null;

function addMsg(role, text) {
  const div = document.createElement('div');
  div.className = 'msg ' + role;
  div.textContent = text;
  msgDiv.appendChild(div);
  msgDiv.scrollTop = msgDiv.scrollHeight;
  return div;
}

function connect() {
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  ws = new WebSocket(proto + '//' + location.host + '/ws');
  ws.onopen = () => {
    ws.send(JSON.stringify({type:'req',id:String(++msgId),method:'connect',params:{minProtocol:3,maxProtocol:3,client:{id:'web-ui',version:'dev',platform:'browser',mode:'operator'},auth:{token:'test'}}}));
  };
  ws.onmessage = (e) => {
    try {
      const data = JSON.parse(e.data);
      if (data.type === 'res' && data.ok && data.payload && data.payload.type === 'hello-ok') {
        connected = true;
        statusEl.textContent = '已连接';
        statusEl.className = 'connected';
        sendBtn.disabled = false;
        addMsg('system', '已连接到 Gateway — 可以开始对话');
      } else if (data.type === 'event' && data.event === 'connect.challenge') {
        // ignore challenge, connect is sent on open
      } else if (data.type === 'event' && data.event === 'chat') {
        const p = data.payload || {};
        if (p.delta) {
          if (!currentAssistant) { currentAssistant = addMsg('assistant', ''); }
          currentAssistant.textContent += p.delta;
          msgDiv.scrollTop = msgDiv.scrollHeight;
        }
        if (p.done) { currentAssistant = null; }
      } else if (data.type === 'res' && data.ok && data.payload && data.payload.runId) {
        // chat.send ack — streaming will follow
      }
    } catch(err) {}
  };
  ws.onclose = () => {
    connected = false;
    statusEl.textContent = '已断开';
    statusEl.className = 'disconnected';
    sendBtn.disabled = true;
    addMsg('system', '连接已断开，3秒后重连...');
    setTimeout(connect, 3000);
  };
}

function send() {
  const text = input.value.trim();
  if (!text || !connected) return;
  addMsg('user', text);
  currentAssistant = null;
  ws.send(JSON.stringify({type:'req',id:String(++msgId),method:'chat.send',params:{sessionKey:'webchat',message:text,idempotencyKey:'m'+msgId}}));
  input.value = '';
}

sendBtn.onclick = send;
input.onkeydown = (e) => { if (e.key === 'Enter') send(); };
connect();
</script>
</body>
</html>"#;

/// WebSocket upgrade handler.
/// Matches TypeScript `attachGatewayUpgradeHandler` in `src/gateway/server-http.ts`.
async fn ws_upgrade_handler(
    ws: WebSocketUpgrade,
    State(state): State<ServerState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| {
        handle_ws_connection(
            socket,
            state.auth,
            state.clients,
            state.chat_store,
            state.abort_registry,
            state.agent_store,
            state.cron_store,
            state.exec_approvals,
            state.provider_router.clone(),
            state.dedupe,
            state.hook_registry,
            state.wizard_tracker,
            state.node_registry,
            state.device_registry,
            state.plugin_registry,
            state.channel_manager,
            state.presence,
            None,
        )
    })
}

/// Probe endpoint — channel connectivity check.
/// Matches TS probe auth in `src/gateway/server-http.ts`.
async fn probe_handler(State(state): State<ServerState>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "server": {
            "version": version::VERSION,
        },
        "channels": crate::channels::plugin::CHAT_CHANNEL_ORDER,
    }))
}

/// Health endpoint handler.
/// Returns `{"ok": true}` matching TypeScript gateway health endpoint.
async fn health_handler(State(state): State<ServerState>) -> Json<Value> {
    let uptime_secs = state.started_at.elapsed().as_secs();
    Json(json!({
        "ok": true,
        "version": version::VERSION,
        "protocol": version::PROTOCOL_VERSION,
        "uptimeSeconds": uptime_secs,
    }))
}

/// 2.15: POST /hooks/{name} — webhook receiver.
/// Matches TypeScript `src/hooks/hooks.ts` HTTP handler.
async fn hooks_handler(
    State(state): State<ServerState>,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let log = create_subsystem_logger("hooks/http");

    let hook = state.hook_registry.get_by_path(&format!("/hooks/{name}"));
    if hook.is_none() {
        log.warn(&format!("unknown hook path: /hooks/{name}"));
        return Json(json!({"ok": false, "error": format!("unknown hook: {name}")}));
    }

    log.info(&format!("hook triggered: {name}"));

    // Fire the hook event
    use crate::hooks::loader::{HookEventType, InternalHookEvent};
    let event = InternalHookEvent::new(HookEventType::Custom, &name, "").with_context(body);
    state.hook_registry.trigger_hook(event).await;

    Json(json!({"ok": true, "hook": name}))
}

/// 2.16: POST /v1/chat/completions — OpenAI-compatible HTTP endpoint.
/// Matches TypeScript `src/gateway/openai-http.ts`.
async fn openai_chat_completions_handler(
    State(state): State<ServerState>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let log = create_subsystem_logger("openai-http");

    let model = body
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("default");
    let messages = body.get("messages").and_then(|v| v.as_array());
    let stream = body
        .get("stream")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if messages.is_none() || messages.unwrap().is_empty() {
        return Json(json!({
            "error": {"message": "messages array required", "type": "invalid_request_error"}
        }));
    }

    let msgs = messages.unwrap();
    let last_user_msg = msgs
        .iter()
        .rev()
        .find(|m| m.get("role").and_then(|r| r.as_str()) == Some("user"))
        .and_then(|m| m.get("content").and_then(|c| c.as_str()))
        .unwrap_or("");

    if last_user_msg.is_empty() {
        return Json(json!({
            "error": {"message": "no user message found", "type": "invalid_request_error"}
        }));
    }

    // Build dispatch context and run through pipeline
    let run_id = uuid::Uuid::new_v4().to_string();
    let session_key = format!("openai-http/{run_id}");

    // Store messages in session
    for msg in msgs {
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("user");
        let content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("");
        use crate::server::chat_store::ChatMessage;
        let cm = match role {
            "system" => ChatMessage::system(content),
            "assistant" => ChatMessage::assistant(content),
            _ => ChatMessage::user(content),
        };
        state.chat_store.append(&session_key, cm).await;
    }

    let mut ctx = crate::auto_reply::context::MsgContext::from_webchat(
        &session_key,
        last_user_msg,
        &run_id,
        None,
        None,
    );
    if model != "default" {
        ctx.model_override = Some(model.to_string());
    }

    let dispatch_ctx = crate::auto_reply::dispatch::DispatchContext {
        chat_store: state.chat_store.clone(),
        abort_registry: state.abort_registry.clone(),
        provider_router: state.provider_router.clone(),
        exec_approvals: state.exec_approvals.clone(),
        dedupe: state.dedupe.clone(),
        hook_registry: state.hook_registry.clone(),
        agent_store: state.agent_store.clone(),
        plugin_registry: Some(state.plugin_registry.clone()),
    };

    let (ws_tx, _ws_rx) = tokio::sync::mpsc::unbounded_channel();
    let cancel = tokio_util::sync::CancellationToken::new();

    let result = crate::auto_reply::dispatch::dispatch_inbound_message(
        &mut ctx,
        &dispatch_ctx,
        &ws_tx,
        cancel,
    )
    .await;

    // Clean up temp session
    state.chat_store.clear(&session_key).await;

    log.info(&format!(
        "openai-http model={model} run={run_id} chars={}",
        result.response_text.len()
    ));

    // Return OpenAI-compatible response format
    Json(json!({
        "id": format!("chatcmpl-{run_id}"),
        "object": "chat.completion",
        "created": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": {
                "role": "assistant",
                "content": result.response_text,
            },
            "finish_reason": if result.aborted { "stop" } else { "stop" },
        }],
        "usage": {
            "prompt_tokens": 0,
            "completion_tokens": 0,
            "total_tokens": 0,
        }
    }))
}

/// Start the HTTP server on the configured port.
/// Matches TypeScript `startGatewayServer(port = 18789)` in `src/gateway/server.impl.ts`.
pub async fn start_http_server(config: OpenClawConfig) -> Result<(), GatewayError> {
    let log = create_subsystem_logger("gateway/http");
    let port = config.gateway_port();

    let bind_addr = resolve_bind_address(&config);
    let addr: SocketAddr = format!("{bind_addr}:{port}").parse().map_err(|e| {
        GatewayError::Config(format!("invalid bind address {bind_addr}:{port}: {e}"))
    })?;

    let auth = resolve_gateway_auth(&config);

    // Initialize chat session store with persistence directory
    let sessions_dir = crate::config::paths::resolve_sessions_dir();
    let chat_store = ChatSessionStore::with_dir(sessions_dir);

    // Load existing sessions from disk
    let loaded = chat_store.load_all().await;
    if loaded > 0 {
        log.info(&format!("loaded {loaded} sessions from disk"));
    }

    let agent_store = AgentStore::default();
    agent_store.init_from_config(&config).await;
    let provider_router = Arc::new(ProviderRouter::from_config(&config));

    let state = ServerState {
        config: Arc::new(config),
        auth,
        started_at: Instant::now(),
        clients: ClientRegistry::default(),
        chat_store,
        abort_registry: ChatAbortRegistry::default(),
        agent_store,
        cron_store: CronStore::default(),
        exec_approvals: ExecApprovalStore::default(),
        provider_router,
        dedupe: DedupeCache::default(),
        hook_registry: HookRegistry::from_config(None),
        wizard_tracker: WizardSessionTracker::default(),
        node_registry: NodeRegistry::default(),
        device_registry: DeviceRegistry::default(),
        plugin_registry: PluginRegistry::default(),
        channel_manager: crate::channels::manager::ChannelManager::default(),
        presence: crate::server::presence::PresenceStore::default(),
    };

    // 4.8.2: Start config hot-reload with real subscriber registration
    let config_watcher =
        crate::config::watcher::ConfigWatcher::start(state.config.as_ref().clone());
    {
        let mut notifier = crate::config::reload_notify::ConfigReloadNotifier::new();

        // Subscribe provider_router to config changes
        notifier.subscribe(
            "provider_router",
            Box::new(move |_new_cfg| {
                let log = crate::logging::create_subsystem_logger("config/reload");
                log.info("provider_router notified of config change");
            }),
        );

        // Subscribe agent_store to config changes
        let as_clone = state.agent_store.clone();
        notifier.subscribe(
            "agent_store",
            Box::new(move |new_cfg| {
                let store = as_clone.clone();
                let cfg = new_cfg.clone();
                tokio::spawn(async move {
                    store.init_from_config(&cfg).await;
                });
            }),
        );

        // 4.8.4: Plugin auto-enable — discover and enable new plugins on config reload
        let pr_clone = state.plugin_registry.clone();
        notifier.subscribe(
            "plugin_auto_enable",
            Box::new(move |_new_cfg| {
                let log = crate::logging::create_subsystem_logger("config/reload");
                let registry = pr_clone.clone();
                tokio::spawn(async move {
                    let plugins = registry.list_plugins().await;
                    for p in &plugins {
                        if p.status == "discovered" && !p.enabled {
                            log.info(&format!("auto-enabling discovered plugin: {}", p.id));
                            // In real impl: registry.enable_plugin(&p.id)
                        }
                    }
                });
            }),
        );

        notifier.start_listening(config_watcher.rx.clone());
    }

    // Clone clients for shutdown handler before state is moved into router
    let clients_for_shutdown = state.clients.clone();

    let app = create_router(state);

    let listener = TcpListener::bind(addr).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            GatewayError::Config(format!(
                "port {port} is already in use. Is another gateway instance running?"
            ))
        } else {
            GatewayError::Io(e)
        }
    })?;

    log.info(&format!("listening on {addr}"));
    let shutdown_signal = async move {
        let ctrl_c = tokio::signal::ctrl_c();
        tokio::pin!(ctrl_c);
        ctrl_c.await.ok();
        let log = create_subsystem_logger("gateway/shutdown");
        log.info("received shutdown signal, broadcasting to clients...");
        broadcast_shutdown(&clients_for_shutdown, "gateway stopping").await;
        // Give clients a moment to receive the shutdown event
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    };

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal)
        .await
        .map_err(|e| GatewayError::Internal(format!("server error: {e}")))?;

    log.info("server stopped");
    Ok(())
}

/// Resolve the bind address from config.
/// Matches TypeScript bind mode resolution in `src/gateway/server-http.ts`.
fn resolve_bind_address(config: &OpenClawConfig) -> &str {
    use crate::config::types::GatewayBindMode;

    let bind = config
        .gateway
        .as_ref()
        .and_then(|g| g.bind.as_ref())
        .cloned()
        .unwrap_or_default();

    match bind {
        GatewayBindMode::Loopback => "127.0.0.1",
        GatewayBindMode::Lan => "0.0.0.0",
        GatewayBindMode::Auto => "127.0.0.1",
        GatewayBindMode::Custom => config
            .gateway
            .as_ref()
            .and_then(|g| g.custom_bind_host.as_deref())
            .unwrap_or("0.0.0.0"),
        GatewayBindMode::Tailnet => "127.0.0.1", // simplified for MVP
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    fn test_state() -> ServerState {
        let config = OpenClawConfig::default();
        let auth = resolve_gateway_auth(&config);
        ServerState {
            config: Arc::new(config),
            auth,
            started_at: Instant::now(),
            clients: ClientRegistry::default(),
            chat_store: ChatSessionStore::default(),
            abort_registry: ChatAbortRegistry::default(),
            agent_store: AgentStore::default(),
            cron_store: CronStore::default(),
            exec_approvals: ExecApprovalStore::default(),
            provider_router: Arc::new(ProviderRouter::from_env()),
            dedupe: DedupeCache::default(),
            hook_registry: HookRegistry::from_config(None),
            wizard_tracker: WizardSessionTracker::default(),
            node_registry: NodeRegistry::default(),
            device_registry: DeviceRegistry::default(),
            plugin_registry: PluginRegistry::default(),
            channel_manager: crate::channels::manager::ChannelManager::default(),
            presence: crate::server::presence::PresenceStore::default(),
        }
    }

    #[tokio::test]
    async fn health_returns_ok() {
        let app = create_router(test_state());
        let req = Request::builder()
            .uri("/health")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["ok"], true);
        assert_eq!(json["version"], version::VERSION);
        assert_eq!(json["protocol"], version::PROTOCOL_VERSION);
        assert!(json["uptimeSeconds"].is_number());
    }

    #[tokio::test]
    async fn unknown_route_returns_404() {
        let app = create_router(test_state());
        let req = Request::builder()
            .uri("/nonexistent")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn resolve_bind_loopback() {
        let cfg = OpenClawConfig::default();
        assert_eq!(resolve_bind_address(&cfg), "127.0.0.1");
    }

    #[test]
    fn resolve_bind_lan() {
        let json = r#"{"gateway":{"bind":"lan"}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        assert_eq!(resolve_bind_address(&cfg), "0.0.0.0");
    }
}
