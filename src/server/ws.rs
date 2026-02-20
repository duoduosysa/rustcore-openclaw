use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket};
use serde_json::json;
use tokio::sync::{RwLock, mpsc};
use uuid::Uuid;

use crate::error::{ErrorCode, error_shape};
use crate::llm::router::ProviderRouter;
use crate::logging::create_subsystem_logger;
use crate::server::agent_store::AgentStore;
use crate::server::auth::{ResolvedGatewayAuth, authorize_gateway_connect};
use crate::server::authorize::{ClientConnect, authorize_method};
use crate::server::chat_store::{ChatMessage, ChatSessionStore};
use crate::server::cron_store::CronStore;
use crate::server::exec_approvals::ExecApprovalStore;
use crate::server::methods::ChatAbortRegistry;
use crate::server::protocol::{
    EventFrame, GATEWAY_EVENTS, GATEWAY_METHODS, RequestFrame, ResponseFrame,
};
use crate::version;

/// A connected WS client.
/// Matches TypeScript client record in `src/gateway/server-runtime-state.ts`.
#[derive(Debug)]
pub struct WsClient {
    pub conn_id: String,
    pub client_id: Option<String>,
    pub client_version: Option<String>,
    pub client_platform: Option<String>,
    pub client_mode: Option<String>,
    pub role: String,
    pub scopes: Vec<String>,
    pub tx: mpsc::UnboundedSender<String>,
}

/// Registry of all connected WS clients.
/// Matches TypeScript clients Set in `src/gateway/server-runtime-state.ts`.
#[derive(Default, Clone)]
pub struct ClientRegistry {
    clients: Arc<RwLock<HashMap<String, WsClient>>>,
}

impl ClientRegistry {
    pub async fn add(&self, client: WsClient) {
        let mut map = self.clients.write().await;
        map.insert(client.conn_id.clone(), client);
    }

    pub async fn remove(&self, conn_id: &str) {
        let mut map = self.clients.write().await;
        map.remove(conn_id);
    }

    pub async fn count(&self) -> usize {
        self.clients.read().await.len()
    }

    /// Broadcast a raw message to all connected clients.
    pub async fn broadcast(&self, message: &str) {
        let map = self.clients.read().await;
        for client in map.values() {
            let _ = client.tx.send(message.to_string());
        }
    }

    /// Broadcast a message only to specific connection IDs.
    /// Matches TypeScript `broadcastToConnIds` in `src/gateway/server-broadcast.ts`.
    pub async fn broadcast_to_conn_ids(&self, conn_ids: &[&str], message: &str) {
        let map = self.clients.read().await;
        for id in conn_ids {
            if let Some(client) = map.get(*id) {
                let _ = client.tx.send(message.to_string());
            }
        }
    }

    /// Broadcast a message to all clients with a specific role.
    pub async fn broadcast_to_role(&self, role: &str, message: &str) {
        let map = self.clients.read().await;
        for client in map.values() {
            if client.role == role {
                let _ = client.tx.send(message.to_string());
            }
        }
    }

    /// Broadcast a structured event to all clients.
    /// Matches TypeScript `broadcast(event, payload)` pattern.
    pub async fn broadcast_event(&self, event: &str, payload: serde_json::Value) {
        let frame = EventFrame::new(event, payload);
        if let Ok(msg) = serde_json::to_string(&frame) {
            self.broadcast(&msg).await;
        }
    }

    /// Get all connected connection IDs.
    pub async fn conn_ids(&self) -> Vec<String> {
        self.clients.read().await.keys().cloned().collect()
    }
}

/// Handle a new WebSocket connection.
/// Implements the full handshake flow:
/// 1. Send connect.challenge event
/// 2. Wait for connect request
/// 3. Validate auth
/// 4. Send connect response with HelloOk
/// 5. Route subsequent requests to method handlers
pub async fn handle_ws_connection(
    socket: WebSocket,
    auth: ResolvedGatewayAuth,
    registry: ClientRegistry,
    chat_store: ChatSessionStore,
    abort_registry: ChatAbortRegistry,
    agent_store: AgentStore,
    cron_store: CronStore,
    exec_approvals: ExecApprovalStore,
    provider_router: Arc<ProviderRouter>,
    dedupe: crate::auto_reply::sanitize::DedupeCache,
    hook_registry: crate::hooks::loader::HookRegistry,
    wizard_tracker: crate::server::wizard::WizardSessionTracker,
    node_registry: crate::server::node_registry::NodeRegistry,
    device_registry: crate::server::device_registry::DeviceRegistry,
    plugin_registry: crate::server::plugin_registry::PluginRegistry,
    channel_manager: crate::channels::manager::ChannelManager,
    presence: crate::server::presence::PresenceStore,
    client_ip: Option<String>,
) {
    let conn_id = Uuid::new_v4().to_string();
    let log = create_subsystem_logger("gateway/ws");
    log.info(&format!("new connection conn={conn_id}"));

    let (mut ws_tx, mut ws_rx) = socket.split();

    // Channel for sending messages to this client
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    // Spawn task to forward channel messages to WS
    let send_task = tokio::spawn(async move {
        use futures_util::SinkExt;
        while let Some(msg) = rx.recv().await {
            if ws_tx.send(Message::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });

    // Step 1: Send connect.challenge
    let nonce = Uuid::new_v4().to_string();
    let challenge = EventFrame::new(
        "connect.challenge",
        json!({"nonce": nonce, "ts": chrono_ts()}),
    );
    let _ = tx.send(serde_json::to_string(&challenge).unwrap());

    // Step 2: Wait for connect request (with timeout)
    let mut authenticated = false;
    let mut client_label = String::new();
    let mut client_connect = ClientConnect::default();

    use futures_util::StreamExt;
    let handshake_timeout = tokio::time::sleep(std::time::Duration::from_secs(10));
    tokio::pin!(handshake_timeout);

    loop {
        tokio::select! {
            _ = &mut handshake_timeout => {
                log.warn(&format!("handshake timeout conn={conn_id}"));
                break;
            }
            msg = ws_rx.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let text_str: &str = &text;
                        if !authenticated {
                            match handle_connect_request(
                                text_str, &conn_id, &auth, &tx,
                                client_ip.as_deref(),
                            ) {
                                ConnectResult::Ok(label, connect, info) => {
                                    authenticated = true;
                                    client_label = label;
                                    client_connect = connect.clone();
                                    // Cancel handshake timeout by resetting to far future
                                    handshake_timeout.as_mut().reset(tokio::time::Instant::now() + std::time::Duration::from_secs(86400 * 365));
                                    let client = WsClient {
                                        conn_id: conn_id.clone(),
                                        client_id: Some(client_label.clone()),
                                        client_version: info.version,
                                        client_platform: info.platform,
                                        client_mode: info.mode,
                                        role: connect.role.clone(),
                                        scopes: connect.scopes.clone(),
                                        tx: tx.clone(),
                                    };
                                    registry.add(client).await;
                                    log.info(&format!("connected conn={conn_id} client={client_label}"));
                                }
                                ConnectResult::Failed => {
                                    break;
                                }
                            }
                        } else {
                            // Authenticated: route request to method handlers
                            handle_authenticated_message(text_str, &conn_id, &tx, &client_connect, &chat_store, &abort_registry, &agent_store, &cron_store, &exec_approvals, &provider_router, &dedupe, &hook_registry, &wizard_tracker, &node_registry, &device_registry, &plugin_registry, &channel_manager, &presence).await;
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        let _ = tx.send(serde_json::to_string(&json!({"type":"pong"})).unwrap());
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }

    // Cleanup — broadcast disconnect and remove from registry
    registry.remove(&conn_id).await;
    send_task.abort();
    log.info(&format!("disconnected conn={conn_id}"));
}

/// Broadcast a shutdown event to all connected clients.
/// Matches TypeScript graceful shutdown in `src/gateway/server-close.ts`.
pub async fn broadcast_shutdown(registry: &ClientRegistry, reason: &str) {
    let log = create_subsystem_logger("gateway/ws");
    let frame = EventFrame::new(
        "shutdown",
        json!({
            "reason": reason,
            "ts": chrono_ts(),
        }),
    );
    if let Ok(msg) = serde_json::to_string(&frame) {
        registry.broadcast(&msg).await;
    }
    log.info(&format!("shutdown broadcast: {reason}"));
}

/// Client info extracted from connect params.
#[derive(Debug, Clone, Default)]
pub struct ClientInfo {
    pub version: Option<String>,
    pub platform: Option<String>,
    pub mode: Option<String>,
}

enum ConnectResult {
    Ok(String, ClientConnect, ClientInfo),
    Failed,
}

/// Handle the initial connect request during handshake.
/// Matches TypeScript `src/gateway/server/ws-connection/message-handler.ts:200-460`.
fn handle_connect_request(
    text: &str,
    conn_id: &str,
    auth: &ResolvedGatewayAuth,
    tx: &mpsc::UnboundedSender<String>,
    client_ip: Option<&str>,
) -> ConnectResult {
    let parsed: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => {
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::error(
                    "",
                    error_shape(ErrorCode::InvalidRequest, "invalid request frame"),
                ))
                .unwrap(),
            );
            return ConnectResult::Failed;
        }
    };

    // Validate it's a request frame with method "connect"
    if parsed.get("type").and_then(|v| v.as_str()) != Some("req")
        || parsed.get("method").and_then(|v| v.as_str()) != Some("connect")
    {
        let req_id = parsed.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let _ = tx.send(
            serde_json::to_string(&ResponseFrame::error(
                req_id,
                error_shape(
                    ErrorCode::InvalidRequest,
                    "invalid handshake: first request must be connect",
                ),
            ))
            .unwrap(),
        );
        return ConnectResult::Failed;
    }

    let req_id = parsed["id"].as_str().unwrap_or("").to_string();
    let params = &parsed["params"];

    // Protocol negotiation
    let min_proto = params
        .get("minProtocol")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    let max_proto = params
        .get("maxProtocol")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    if max_proto < version::PROTOCOL_VERSION || min_proto > version::PROTOCOL_VERSION {
        let _ = tx.send(
            serde_json::to_string(&ResponseFrame::error(
                &req_id,
                error_shape(ErrorCode::InvalidRequest, "protocol mismatch"),
            ))
            .unwrap(),
        );
        return ConnectResult::Failed;
    }

    // Auth check
    let connect_token = params
        .get("auth")
        .and_then(|a| a.get("token"))
        .and_then(|v| v.as_str());
    let connect_password = params
        .get("auth")
        .and_then(|a| a.get("password"))
        .and_then(|v| v.as_str());

    let auth_result = authorize_gateway_connect(auth, connect_token, connect_password, client_ip);
    if !auth_result.ok {
        let _ = tx.send(
            serde_json::to_string(&ResponseFrame::error(
                &req_id,
                error_shape(ErrorCode::InvalidRequest, "unauthorized"),
            ))
            .unwrap(),
        );
        return ConnectResult::Failed;
    }

    // Build HelloOk response matching TypeScript HelloOkSchema
    let client_id = params
        .get("client")
        .and_then(|c| c.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let client_display = params
        .get("client")
        .and_then(|c| c.get("displayName"))
        .and_then(|v| v.as_str())
        .unwrap_or(client_id);

    // Extract client info (1.5 Connect params)
    let client_version = params
        .get("client")
        .and_then(|c| c.get("version"))
        .and_then(|v| v.as_str())
        .map(String::from);
    let client_platform = params
        .get("client")
        .and_then(|c| c.get("platform"))
        .and_then(|v| v.as_str())
        .map(String::from);
    let client_mode = params
        .get("client")
        .and_then(|c| c.get("mode"))
        .and_then(|v| v.as_str())
        .map(String::from);

    // Build HelloOk response matching TypeScript HelloOkSchema
    // 1.4: snapshot includes initial health/presence state
    let hello_ok = json!({
        "type": "hello-ok",
        "protocol": version::PROTOCOL_VERSION,
        "server": {
            "version": version::VERSION,
            "connId": conn_id,
            "tls": null,
            "tailscaleHostname": null,
        },
        "features": {
            "methods": GATEWAY_METHODS,
            "events": GATEWAY_EVENTS,
            "channels": crate::channels::plugin::CHAT_CHANNEL_ORDER,
        },
        "snapshot": {
            "health": { "ok": true },
            "presenceVersion": 0,
            "healthVersion": 0,
        },
        "policy": {
            "maxPayload": 10_485_760,
            "maxBufferedBytes": 52_428_800,
            "tickIntervalMs": 30_000,
        },
    });

    let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, hello_ok)).unwrap());

    // Extract role and scopes from connect params
    let role = params
        .get("role")
        .and_then(|v| v.as_str())
        .unwrap_or("operator")
        .to_string();
    let scopes = params
        .get("scopes")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_else(|| vec![crate::server::authorize::ADMIN_SCOPE.to_string()]);

    ConnectResult::Ok(
        client_display.to_string(),
        ClientConnect { role, scopes },
        ClientInfo {
            version: client_version,
            platform: client_platform,
            mode: client_mode,
        },
    )
}

/// Handle messages after authentication.
async fn handle_authenticated_message(
    text: &str,
    _conn_id: &str,
    tx: &mpsc::UnboundedSender<String>,
    client: &ClientConnect,
    chat_store: &ChatSessionStore,
    abort_registry: &ChatAbortRegistry,
    agent_store: &AgentStore,
    cron_store: &CronStore,
    exec_approvals: &ExecApprovalStore,
    provider_router: &Arc<ProviderRouter>,
    dedupe: &crate::auto_reply::sanitize::DedupeCache,
    hook_registry: &crate::hooks::loader::HookRegistry,
    wizard_tracker: &crate::server::wizard::WizardSessionTracker,
    node_registry: &crate::server::node_registry::NodeRegistry,
    device_registry: &crate::server::device_registry::DeviceRegistry,
    plugin_registry: &crate::server::plugin_registry::PluginRegistry,
    channel_manager: &crate::channels::manager::ChannelManager,
    presence: &crate::server::presence::PresenceStore,
) {
    let parsed: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return,
    };

    if parsed.get("type").and_then(|v| v.as_str()) != Some("req") {
        return;
    }

    let req_id = parsed
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let method = parsed.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = parsed.get("params").cloned().unwrap_or(json!({}));

    // RPC authorization check
    if let Some(err) = authorize_method(method, client) {
        let _ = tx.send(serde_json::to_string(&ResponseFrame::error(&req_id, err)).unwrap());
        return;
    }

    match method {
        "health" => {
            let payload = json!({
                "ok": true,
                "version": version::VERSION,
                "protocol": version::PROTOCOL_VERSION,
            });
            let _ =
                tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, payload)).unwrap());
        }
        "chat.send" => {
            let message = params
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let session_key = params
                .get("sessionKey")
                .and_then(|v| v.as_str())
                .unwrap_or("default")
                .to_string();
            let run_id = params
                .get("idempotencyKey")
                .and_then(|v| v.as_str())
                .unwrap_or("run-1")
                .to_string();

            if message.trim().is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "message required"),
                    ))
                    .unwrap(),
                );
                return;
            }

            // Build MsgContext (matching TypeScript MsgContext construction in chat.send)
            let mut msg_ctx = crate::auto_reply::context::MsgContext::from_webchat(
                &session_key,
                &message,
                &run_id,
                None, // sender_id (from client connect params, future)
                None, // sender_name
            );

            // Ack immediately with runId
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"runId": run_id, "sessionKey": session_key, "status": "started"}),
                ))
                .unwrap(),
            );

            // Register cancellation token for this run
            let cancel_token = abort_registry.register(&run_id).await;

            // Build DispatchContext from server stores
            let dispatch_ctx = crate::auto_reply::dispatch::DispatchContext {
                chat_store: chat_store.clone(),
                abort_registry: abort_registry.clone(),
                provider_router: provider_router.clone(),
                exec_approvals: exec_approvals.clone(),
                dedupe: dedupe.clone(),
                hook_registry: hook_registry.clone(),
                agent_store: agent_store.clone(),
                plugin_registry: Some(plugin_registry.clone()),
            };

            // Dispatch through the full pipeline in background
            let tx2 = tx.clone();
            let run_id2 = run_id.clone();
            let abort_reg2 = abort_registry.clone();
            tokio::spawn(async move {
                let result = crate::auto_reply::dispatch::dispatch_inbound_message(
                    &mut msg_ctx,
                    &dispatch_ctx,
                    &tx2,
                    cancel_token,
                )
                .await;

                if let Some(ref e) = result.error {
                    if !result.slash_command_handled && !result.deduplicated {
                        let log = create_subsystem_logger("gateway/chat");
                        log.error(&format!("chat.send error: {e}"));
                        let event = EventFrame::new(
                            "chat",
                            json!({
                                "runId": run_id2, "sessionKey": result.session_key,
                                "seq": 0, "state": "error", "errorMessage": e
                            }),
                        );
                        let _ = tx2.send(serde_json::to_string(&event).unwrap());
                    }
                }

                // Clean up from abort registry
                abort_reg2.remove(&run_id2).await;
            });
        }
        "chat.abort" => {
            let session_key = params
                .get("sessionKey")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let run_id_opt = params.get("runId").and_then(|v| v.as_str());

            let aborted = if let Some(rid) = run_id_opt {
                abort_registry.abort(rid).await
            } else {
                let ids = abort_registry.abort_for_session(session_key).await;
                !ids.is_empty()
            };

            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "aborted": aborted,
                        "sessionKey": session_key,
                    }),
                ))
                .unwrap(),
            );
        }
        "chat.history" => {
            let session_key = params
                .get("sessionKey")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
            let messages = chat_store.get_last_n(session_key, limit).await;
            let count = chat_store.message_count(session_key).await;
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "messages": messages,
                        "count": count,
                    }),
                ))
                .unwrap(),
            );
        }
        "sessions.list" => {
            let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            let mut infos = chat_store.list_session_infos().await;
            infos.truncate(limit);
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "sessions": infos,
                        "count": infos.len(),
                    }),
                ))
                .unwrap(),
            );
        }
        "sessions.preview" => {
            let keys: Vec<String> = params
                .get("keys")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let max_chars = params
                .get("maxChars")
                .and_then(|v| v.as_u64())
                .unwrap_or(200) as usize;

            let mut previews = serde_json::Map::new();
            for key in &keys {
                let msgs = chat_store.preview_session(key, max_chars).await;
                previews.insert(key.clone(), json!(msgs));
            }
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"previews": previews}),
                ))
                .unwrap(),
            );
        }
        "sessions.resolve" => {
            let key = params
                .get("key")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let messages = chat_store.get_messages(key).await;
            let meta = chat_store.get_meta(key).await;
            let count = messages.len();
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "key": key,
                        "messages": messages,
                        "messageCount": count,
                        "label": meta.label,
                        "model": meta.model,
                    }),
                ))
                .unwrap(),
            );
        }
        "sessions.patch" => {
            let key = params.get("key").and_then(|v| v.as_str()).unwrap_or("");
            if key.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "key required"),
                    ))
                    .unwrap(),
                );
            } else {
                let patch = crate::server::chat_store::SessionMeta {
                    label: params
                        .get("label")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    model: params
                        .get("model")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    ..Default::default()
                };
                chat_store.patch_meta(key, patch).await;
                let meta = chat_store.get_meta(key).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "key": key,
                            "ok": true,
                            "meta": meta,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "sessions.reset" => {
            let key = params.get("key").and_then(|v| v.as_str()).unwrap_or("");
            if key.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "key required"),
                    ))
                    .unwrap(),
                );
            } else {
                chat_store.clear(key).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "key": key,
                            "ok": true,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "sessions.delete" => {
            let key = params.get("key").and_then(|v| v.as_str()).unwrap_or("");
            if key.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "key required"),
                    ))
                    .unwrap(),
                );
            } else {
                chat_store.clear(key).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "key": key,
                            "deleted": true,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "sessions.compact" => {
            let key = params.get("key").and_then(|v| v.as_str()).unwrap_or("");
            let max_lines = params
                .get("maxLines")
                .and_then(|v| v.as_u64())
                .unwrap_or(20) as usize;
            if key.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "key required"),
                    ))
                    .unwrap(),
                );
            } else {
                let removed = chat_store.compact_session(key, max_lines).await;
                let remaining = chat_store.message_count(key).await;
                let _ = chat_store.save_session(key).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "key": key,
                            "removed": removed,
                            "remaining": remaining,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "sessions.usage" => {
            let key = params.get("key").and_then(|v| v.as_str());
            if let Some(k) = key {
                let tokens = chat_store.estimate_session_tokens(k).await;
                let count = chat_store.message_count(k).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "sessions": [{
                                "key": k,
                                "messageCount": count,
                                "estimatedTokens": tokens,
                            }],
                        }),
                    ))
                    .unwrap(),
                );
            } else {
                let keys = chat_store.list_keys().await;
                let mut sessions = Vec::new();
                for k in &keys {
                    let tokens = chat_store.estimate_session_tokens(k).await;
                    let count = chat_store.message_count(k).await;
                    sessions.push(json!({
                        "key": k,
                        "messageCount": count,
                        "estimatedTokens": tokens,
                    }));
                }
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "sessions": sessions,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "config.get" => match crate::config::loader::read_config_raw() {
            Ok(raw) => {
                let hash = crate::config::loader::config_hash(&raw);
                let parsed = crate::config::loader::load_config().unwrap_or_default();
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "raw": raw,
                            "hash": hash,
                            "parsed": {
                                "port": parsed.gateway_port(),
                                "model": parsed.primary_model(),
                            },
                        }),
                    ))
                    .unwrap(),
                );
            }
            Err(e) => {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::Unavailable, &format!("config.get failed: {e}")),
                    ))
                    .unwrap(),
                );
            }
        },
        "config.set" | "config.apply" | "config.patch" => {
            let raw = params.get("raw").and_then(|v| v.as_str()).unwrap_or("");
            if raw.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "raw config content required"),
                    ))
                    .unwrap(),
                );
            } else {
                match crate::config::loader::save_config_raw(raw) {
                    Ok(()) => {
                        let hash = crate::config::loader::config_hash(raw);
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({
                                    "ok": true,
                                    "hash": hash,
                                    "method": method,
                                }),
                            ))
                            .unwrap(),
                        );
                    }
                    Err(e) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(
                                    ErrorCode::InvalidRequest,
                                    &format!("config write failed: {e}"),
                                ),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "config.schema" => {
            let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, json!({
                "schema": {
                    "type": "object",
                    "properties": {
                        "gateway": {"type": "object", "description": "Gateway server settings"},
                        "agents": {"type": "object", "description": "Agent configuration"},
                        "llm": {"type": "object", "description": "LLM provider credentials"},
                    }
                },
                "uiHints": {},
                "version": crate::version::VERSION,
                "generatedAt": chrono_ts().to_string(),
            }))).unwrap());
        }
        "agents.list" => {
            let agents = agent_store.list().await;
            let default_id = agent_store.default_id().await;
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "defaultId": default_id,
                        "mainKey": "default",
                        "scope": "per-sender",
                        "agents": agents,
                    }),
                ))
                .unwrap(),
            );
        }
        "agents.create" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let workspace = params
                .get("workspace")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if name.is_empty() || workspace.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "name and workspace required"),
                    ))
                    .unwrap(),
                );
            } else {
                let id = name.to_lowercase().replace(' ', "-");
                let agent = agent_store.create(&id, name, workspace).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "ok": true, "agentId": agent.id, "name": name, "workspace": workspace,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "agents.update" => {
            let agent_id = params.get("agentId").and_then(|v| v.as_str()).unwrap_or("");
            if agent_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "agentId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let name = params.get("name").and_then(|v| v.as_str());
                let model = params.get("model").and_then(|v| v.as_str());
                match agent_store.update(agent_id, name, model).await {
                    Some(_) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({
                                    "ok": true, "agentId": agent_id,
                                }),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(
                                    ErrorCode::InvalidRequest,
                                    &format!("agent not found: {agent_id}"),
                                ),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "agents.delete" => {
            let agent_id = params.get("agentId").and_then(|v| v.as_str()).unwrap_or("");
            if agent_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "agentId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let deleted = agent_store.delete(agent_id).await;
                let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, json!({
                    "ok": true, "agentId": agent_id, "removedBindings": if deleted { 1 } else { 0 },
                }))).unwrap());
            }
        }
        "models.list" => {
            let cfg = crate::config::loader::load_config().unwrap_or_default();
            let models = crate::server::agent_store::get_available_models(&cfg);
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "models": models,
                    }),
                ))
                .unwrap(),
            );
        }
        "skills.status" => {
            let cfg = crate::config::loader::load_config().unwrap_or_default();
            let workspace_override = cfg
                .agents
                .as_ref()
                .and_then(|a| a.defaults.as_ref())
                .and_then(|d| d.workspace.as_deref());
            let workspace_dir = crate::workspace::resolve_workspace_dir(workspace_override);
            let skills_dir = workspace_dir.join("skills");
            let entries = crate::agent::skills::workspace::load_skill_entries(&skills_dir);
            let skills_json: Vec<serde_json::Value> = entries
                .iter()
                .map(|e| {
                    let emoji = e.metadata.as_ref().and_then(|m| m.emoji.as_deref());
                    let homepage = e.metadata.as_ref().and_then(|m| m.homepage.as_deref());
                    json!({
                        "name": e.name,
                        "description": e.description,
                        "source": "openclaw-bundled",
                        "bundled": true,
                        "filePath": e.file_path,
                        "baseDir": std::path::Path::new(&e.file_path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                        "skillKey": e.name,
                        "emoji": emoji,
                        "homepage": homepage,
                        "always": e.metadata.as_ref().and_then(|m| m.always).unwrap_or(false),
                        "disabled": false,
                        "blockedByAllowlist": false,
                        "eligible": true,
                        "requirements": { "bins": [], "env": [], "config": [], "os": [] },
                        "missing": { "bins": [], "env": [], "config": [], "os": [] },
                        "configChecks": [],
                        "install": [],
                    })
                })
                .collect();
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "workspaceDir": workspace_dir.to_string_lossy(),
                        "managedSkillsDir": "",
                        "skills": skills_json,
                    }),
                ))
                .unwrap(),
            );
        }
        "skills.bins" => {
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "bins": [],
                    }),
                ))
                .unwrap(),
            );
        }
        "cron.list" => {
            let include_disabled = params
                .get("includeDisabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let jobs = cron_store.list(include_disabled).await;
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "jobs": jobs, "count": jobs.len(),
                    }),
                ))
                .unwrap(),
            );
        }
        "cron.status" => {
            let count = cron_store.job_count().await;
            let jobs = cron_store.list(true).await;
            let enabled = jobs.iter().filter(|j| j.enabled).count();
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "total": count, "enabled": enabled, "disabled": count - enabled,
                    }),
                ))
                .unwrap(),
            );
        }
        "cron.add" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if name.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "name required"),
                    ))
                    .unwrap(),
                );
            } else {
                let job = cron_store.add(&params).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        serde_json::to_value(&job).unwrap_or(json!({"ok": true})),
                    ))
                    .unwrap(),
                );
            }
        }
        "cron.update" => {
            let id = params
                .get("id")
                .or(params.get("jobId"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let patch = params.get("patch").cloned().unwrap_or(json!({}));
            if id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "id or jobId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match cron_store.update(id, &patch).await {
                    Some(job) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                serde_json::to_value(&job).unwrap_or(json!({"ok": true})),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(
                                    ErrorCode::InvalidRequest,
                                    &format!("cron job not found: {id}"),
                                ),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "cron.remove" => {
            let id = params
                .get("id")
                .or(params.get("jobId"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "id or jobId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let removed = cron_store.remove(id).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "ok": true, "removed": removed, "id": id,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "cron.run" => {
            let id = params
                .get("id")
                .or(params.get("jobId"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "id or jobId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match cron_store.run(id).await {
                    Some(entry) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                serde_json::to_value(&entry).unwrap_or(json!({"ok": true})),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(
                                    ErrorCode::InvalidRequest,
                                    &format!("cron job not found: {id}"),
                                ),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "cron.runs" => {
            let id = params
                .get("id")
                .or(params.get("jobId"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            if id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "id or jobId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let runs = cron_store.get_runs(id, limit).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "runs": runs, "count": runs.len(),
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "exec-approvals.get" => {
            let file = exec_approvals.get_file().await;
            let hash = crate::config::loader::config_hash(
                &serde_json::to_string(&file).unwrap_or_default(),
            );
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "path": "~/.openclaw/exec-approvals.json",
                        "exists": true,
                        "hash": hash,
                        "file": file,
                    }),
                ))
                .unwrap(),
            );
        }
        "exec-approvals.set" => {
            if let Some(file_val) = params.get("file") {
                match serde_json::from_value::<crate::server::exec_approvals::ExecApprovalsFile>(
                    file_val.clone(),
                ) {
                    Ok(file) => {
                        exec_approvals.set_file(file).await;
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({
                                    "ok": true,
                                }),
                            ))
                            .unwrap(),
                        );
                    }
                    Err(e) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(
                                    ErrorCode::InvalidRequest,
                                    &format!("invalid file: {e}"),
                                ),
                            ))
                            .unwrap(),
                        );
                    }
                }
            } else {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "file required"),
                    ))
                    .unwrap(),
                );
            }
        }
        "exec-approval.request" => {
            let command = params.get("command").and_then(|v| v.as_str()).unwrap_or("");
            if command.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "command required"),
                    ))
                    .unwrap(),
                );
            } else {
                let agent_id = params.get("agentId").and_then(|v| v.as_str());
                let session_key = params.get("sessionKey").and_then(|v| v.as_str());

                // Check allowlist first
                let allowed = exec_approvals
                    .is_command_allowed(command, agent_id.unwrap_or("main"))
                    .await;
                if allowed {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id,
                            json!({
                                "id": uuid::Uuid::new_v4().to_string(),
                                "decision": "allow",
                                "reason": "allowlisted",
                            }),
                        ))
                        .unwrap(),
                    );
                } else {
                    let req = exec_approvals
                        .request_approval(command, agent_id, session_key)
                        .await;
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id,
                            serde_json::to_value(&req).unwrap_or(json!({"ok": true})),
                        ))
                        .unwrap(),
                    );
                }
            }
        }
        "exec-approval.resolve" => {
            let id = params.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let decision = params
                .get("decision")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if id.is_empty() || decision.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "id and decision required"),
                    ))
                    .unwrap(),
                );
            } else {
                match exec_approvals.resolve_approval(id, decision).await {
                    Some(resolved) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                serde_json::to_value(&resolved).unwrap_or(json!({"ok": true})),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(
                                    ErrorCode::InvalidRequest,
                                    &format!("approval not found: {id}"),
                                ),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        // ── 2.11: channels.status RPC ──
        "channels.status" => {
            // Return status of all configured channels
            // Matches TS `server-methods/channels.ts`
            let channels = json!({
                "channels": [
                    {"id": "web", "label": "Web", "status": "connected"},
                    {"id": "telegram", "label": "Telegram", "status": "unknown"},
                ]
            });
            let _ =
                tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, channels)).unwrap());
        }
        "channels.logout" => {
            let channel = params.get("channel").and_then(|v| v.as_str()).unwrap_or("");
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"ok": true, "channel": channel}),
                ))
                .unwrap(),
            );
        }

        // ── 2.12: logs.tail RPC ──
        "logs.tail" => {
            let lines = params.get("lines").and_then(|v| v.as_u64()).unwrap_or(50);
            // Return recent log lines (stub — future: read from log ring buffer)
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"lines": [], "count": 0, "requested": lines}),
                ))
                .unwrap(),
            );
        }

        // ── 2.13: usage.status / usage.cost RPC ──
        "usage.status" => {
            let session_key = params.get("sessionKey").and_then(|v| v.as_str());
            let token_count = if let Some(sk) = session_key {
                chat_store.estimate_session_tokens(sk).await
            } else {
                0
            };
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "tokens": token_count,
                        "sessions": chat_store.list_keys().await.len(),
                    }),
                ))
                .unwrap(),
            );
        }
        "usage.cost" => {
            // Stub — future: track actual costs per provider
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"totalCostUsd": 0.0, "breakdown": {}}),
                ))
                .unwrap(),
            );
        }

        // ── 2.14: agents.files.* RPC ──
        "agents.files.list" => {
            let agent_id = params
                .get("agentId")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let agent_dir = crate::config::paths::resolve_agents_dir().join(agent_id);
            let files: Vec<String> = if agent_dir.exists() {
                std::fs::read_dir(&agent_dir)
                    .ok()
                    .map(|rd| {
                        rd.filter_map(|e| e.ok())
                            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                            .filter_map(|e| e.file_name().into_string().ok())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                vec![]
            };
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"agentId": agent_id, "files": files}),
                ))
                .unwrap(),
            );
        }
        "agents.files.get" => {
            let agent_id = params
                .get("agentId")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let file_name = params
                .get("fileName")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if file_name.is_empty() || file_name.contains("..") {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "fileName required"),
                    ))
                    .unwrap(),
                );
            } else {
                let path = crate::config::paths::resolve_agents_dir()
                    .join(agent_id)
                    .join(file_name);
                match std::fs::read_to_string(&path) {
                    Ok(content) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"agentId": agent_id, "fileName": file_name, "content": content}),
                            ))
                            .unwrap(),
                        );
                    }
                    Err(_) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(
                                    ErrorCode::NotFound,
                                    &format!("file not found: {file_name}"),
                                ),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "agents.files.set" => {
            let agent_id = params
                .get("agentId")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let file_name = params
                .get("fileName")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let content = params.get("content").and_then(|v| v.as_str()).unwrap_or("");
            if file_name.is_empty() || file_name.contains("..") {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "fileName required"),
                    ))
                    .unwrap(),
                );
            } else {
                let dir = crate::config::paths::resolve_agents_dir().join(agent_id);
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join(file_name);
                match std::fs::write(&path, content) {
                    Ok(()) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"ok": true, "agentId": agent_id, "fileName": file_name}),
                            ))
                            .unwrap(),
                        );
                    }
                    Err(e) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::Unavailable, &format!("write failed: {e}")),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "agents.identity.get" => {
            let agent_id = params
                .get("agentId")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let identity_path = crate::config::paths::resolve_agents_dir()
                .join(agent_id)
                .join("IDENTITY.md");
            let content = std::fs::read_to_string(&identity_path).unwrap_or_default();
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"agentId": agent_id, "identity": content}),
                ))
                .unwrap(),
            );
        }

        // ── 3.5: Talk subsystem (2 RPC) ──
        // Matches TS `src/gateway/server-methods/talk.ts`
        "talk.config" => {
            let cfg = crate::config::loader::load_config().unwrap_or_default();
            let talk = cfg.talk.as_ref().map(|t| {
                let mut map = serde_json::Map::new();
                if let Some(ref v) = t.voice_id {
                    map.insert("voiceId".into(), json!(v));
                }
                if let Some(ref v) = t.model_id {
                    map.insert("modelId".into(), json!(v));
                }
                if let Some(ref v) = t.output_format {
                    map.insert("outputFormat".into(), json!(v));
                }
                if let Some(v) = t.interrupt_on_speech {
                    map.insert("interruptOnSpeech".into(), json!(v));
                }
                serde_json::Value::Object(map)
            });
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"config": {"talk": talk}}),
                ))
                .unwrap(),
            );
        }
        "talk.mode" => {
            let enabled = params
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let phase = params
                .get("phase")
                .and_then(|v| v.as_str())
                .map(String::from);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let payload = json!({"enabled": enabled, "phase": phase, "ts": now});
            let _ =
                tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, payload)).unwrap());
        }

        // ── 3.6: Browser automation (1 RPC) ──
        // Matches TS `src/gateway/server-methods/browser.ts`
        "browser.request" => {
            let method_raw = params
                .get("method")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_uppercase();
            let path = params
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if method_raw.is_empty() || path.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "method and path are required"),
                    ))
                    .unwrap(),
                );
            } else if method_raw != "GET" && method_raw != "POST" && method_raw != "DELETE" {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(
                            ErrorCode::InvalidRequest,
                            "method must be GET, POST, or DELETE",
                        ),
                    ))
                    .unwrap(),
                );
            } else {
                // Stub: browser control service not yet implemented in Rust
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::Unavailable, "browser control is disabled"),
                    ))
                    .unwrap(),
                );
            }
        }

        // ── 3.7: Voicewake (2 RPC) + Update (1 RPC) ──
        // Matches TS `src/gateway/server-methods/voicewake.ts` + `update.ts`
        "voicewake.get" => {
            // Stub: returns empty triggers
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(&req_id, json!({"triggers": []})))
                    .unwrap(),
            );
        }
        "voicewake.set" => {
            let triggers = params.get("triggers").and_then(|v| v.as_array()).map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_lowercase()))
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<String>>()
            });
            match triggers {
                Some(t) => {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id,
                            json!({"triggers": t}),
                        ))
                        .unwrap(),
                    );
                }
                None => {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::error(
                            &req_id,
                            error_shape(
                                ErrorCode::InvalidRequest,
                                "voicewake.set requires triggers: string[]",
                            ),
                        ))
                        .unwrap(),
                    );
                }
            }
        }
        "update.run" => {
            // Stub: update runner not yet implemented in Rust
            let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, json!({
                "ok": false,
                "result": {"status": "error", "mode": "unknown", "reason": "update not implemented in rust gateway", "steps": [], "durationMs": 0},
            }))).unwrap());
        }

        // ── 3.4: Device subsystem (5 RPC) ──
        // Matches TS `src/gateway/server-methods/devices.ts`
        "device.pair.list" => {
            let (pending, paired) = device_registry.list().await;
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"pending": pending, "paired": paired}),
                ))
                .unwrap(),
            );
        }
        "device.pair.approve" => {
            let request_id = params
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if request_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "requestId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match device_registry.approve(&request_id).await {
                    Some((rid, device)) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"requestId": rid, "device": device}),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, "unknown requestId"),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "device.pair.reject" => {
            let request_id = params
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if request_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "requestId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match device_registry.reject(&request_id).await {
                    Some((rid, did)) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"requestId": rid, "deviceId": did}),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, "unknown requestId"),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "device.token.rotate" => {
            let device_id = params
                .get("deviceId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let role = params
                .get("role")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if device_id.is_empty() || role.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "deviceId and role required"),
                    ))
                    .unwrap(),
                );
            } else {
                let scopes = params.get("scopes").and_then(|v| v.as_array()).map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                });
                match device_registry
                    .rotate_token(&device_id, &role, scopes)
                    .await
                {
                    Some(token) => {
                        let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, json!({
                            "deviceId": device_id, "role": token.role, "token": token.token,
                            "scopes": token.scopes, "rotatedAtMs": token.rotated_at_ms.unwrap_or(token.created_at_ms),
                        }))).unwrap());
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, "unknown deviceId/role"),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "device.token.revoke" => {
            let device_id = params
                .get("deviceId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let role = params
                .get("role")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if device_id.is_empty() || role.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "deviceId and role required"),
                    ))
                    .unwrap(),
                );
            } else {
                match device_registry.revoke_token(&device_id, &role).await {
                    Some(token) => {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as u64;
                        let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, json!({
                            "deviceId": device_id, "role": token.role, "revokedAtMs": token.revoked_at_ms.unwrap_or(now),
                        }))).unwrap());
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, "unknown deviceId/role"),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }

        // ── 3.3: Node subsystem (11 RPC) ──
        // Matches TS `src/gateway/server-methods/nodes.ts`
        "node.pair.request" => {
            use crate::server::node_registry::PairingRequest;
            let node_id = params
                .get("nodeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if node_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "nodeId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                let is_repair = node_registry.get_paired(&node_id).await.is_some();
                let req = PairingRequest {
                    request_id: uuid::Uuid::new_v4().to_string(),
                    node_id: node_id.clone(),
                    display_name: params
                        .get("displayName")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    platform: params
                        .get("platform")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    version: params
                        .get("version")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    core_version: params
                        .get("coreVersion")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    ui_version: params
                        .get("uiVersion")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    device_family: params
                        .get("deviceFamily")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    model_identifier: params
                        .get("modelIdentifier")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    caps: params.get("caps").and_then(|v| v.as_array()).map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    }),
                    commands: params.get("commands").and_then(|v| v.as_array()).map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    }),
                    remote_ip: params
                        .get("remoteIp")
                        .and_then(|v| v.as_str())
                        .map(String::from),
                    silent: params.get("silent").and_then(|v| v.as_bool()),
                    is_repair,
                    ts: now,
                };
                let (result, created) = node_registry.request_pairing(req).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({"status": "pending", "request": result, "created": created}),
                    ))
                    .unwrap(),
                );
            }
        }
        "node.pair.list" => {
            let (pending, paired) = node_registry.list_pairing().await;
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"pending": pending, "paired": paired}),
                ))
                .unwrap(),
            );
        }
        "node.pair.approve" => {
            let request_id = params
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if request_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "requestId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match node_registry.approve_pairing(&request_id).await {
                    Some(node) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"requestId": request_id, "node": node}),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, "unknown requestId"),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "node.pair.reject" => {
            let request_id = params
                .get("requestId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if request_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "requestId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match node_registry.reject_pairing(&request_id).await {
                    Some((rid, nid)) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"requestId": rid, "nodeId": nid}),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, "unknown requestId"),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "node.pair.verify" => {
            let node_id = params
                .get("nodeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let token = params
                .get("token")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if node_id.is_empty() || token.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "nodeId and token required"),
                    ))
                    .unwrap(),
                );
            } else {
                match node_registry.verify_token(&node_id, &token).await {
                    Some(node) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"ok": true, "node": node}),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"ok": false}),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "node.rename" => {
            let node_id = params
                .get("nodeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let display_name = params
                .get("displayName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if node_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "nodeId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match node_registry.rename_node(&node_id, &display_name).await {
                    Some(node) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"nodeId": node.node_id, "displayName": node.display_name}),
                            ))
                            .unwrap(),
                        );
                    }
                    None => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(
                                    ErrorCode::InvalidRequest,
                                    "unknown nodeId or empty displayName",
                                ),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "node.list" => {
            let connected = node_registry.list_connected().await;
            let paired = node_registry.list_paired().await;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let mut node_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
            for n in &connected {
                node_ids.insert(n.node_id.clone());
            }
            for n in &paired {
                node_ids.insert(n.node_id.clone());
            }
            let mut nodes: Vec<serde_json::Value> = node_ids.iter().map(|nid| {
                let live = connected.iter().find(|n| n.node_id == *nid);
                let pair = paired.iter().find(|n| n.node_id == *nid);
                json!({
                    "nodeId": nid,
                    "displayName": live.and_then(|n| n.display_name.as_ref()).or(pair.and_then(|n| n.display_name.as_ref())),
                    "platform": live.and_then(|n| n.platform.as_ref()).or(pair.and_then(|n| n.platform.as_ref())),
                    "version": live.and_then(|n| n.version.as_ref()).or(pair.and_then(|n| n.version.as_ref())),
                    "caps": live.map(|n| &n.caps).unwrap_or(&vec![]),
                    "commands": live.map(|n| &n.commands).unwrap_or(&vec![]),
                    "paired": pair.is_some(),
                    "connected": live.is_some(),
                    "connectedAtMs": live.map(|n| n.connected_at_ms),
                })
            }).collect();
            nodes.sort_by(|a, b| {
                let ac = a["connected"].as_bool().unwrap_or(false);
                let bc = b["connected"].as_bool().unwrap_or(false);
                bc.cmp(&ac).then_with(|| {
                    let an = a["displayName"]
                        .as_str()
                        .or(a["nodeId"].as_str())
                        .unwrap_or("");
                    let bn = b["displayName"]
                        .as_str()
                        .or(b["nodeId"].as_str())
                        .unwrap_or("");
                    an.to_lowercase().cmp(&bn.to_lowercase())
                })
            });
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"ts": now, "nodes": nodes}),
                ))
                .unwrap(),
            );
        }
        "node.describe" => {
            let node_id = params
                .get("nodeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if node_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "nodeId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let live = node_registry.get_node(&node_id).await;
                let pair = node_registry.get_paired(&node_id).await;
                if live.is_none() && pair.is_none() {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::error(
                            &req_id,
                            error_shape(ErrorCode::InvalidRequest, "unknown nodeId"),
                        ))
                        .unwrap(),
                    );
                } else {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;
                    let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, json!({
                        "ts": now,
                        "nodeId": node_id,
                        "displayName": live.as_ref().and_then(|n| n.display_name.as_ref()).or(pair.as_ref().and_then(|n| n.display_name.as_ref())),
                        "platform": live.as_ref().and_then(|n| n.platform.as_ref()).or(pair.as_ref().and_then(|n| n.platform.as_ref())),
                        "version": live.as_ref().and_then(|n| n.version.as_ref()),
                        "caps": live.as_ref().map(|n| &n.caps).unwrap_or(&vec![]),
                        "commands": live.as_ref().map(|n| &n.commands).unwrap_or(&vec![]),
                        "paired": pair.is_some(),
                        "connected": live.is_some(),
                        "connectedAtMs": live.as_ref().map(|n| n.connected_at_ms),
                    }))).unwrap());
                }
            }
        }
        "node.invoke" => {
            let node_id = params
                .get("nodeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let command = params
                .get("command")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if node_id.is_empty() || command.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "nodeId and command required"),
                    ))
                    .unwrap(),
                );
            } else {
                let invoke_params = params.get("params").cloned();
                let timeout_ms = params.get("timeoutMs").and_then(|v| v.as_u64());
                match node_registry
                    .invoke(&node_id, &command, invoke_params, timeout_ms)
                    .await
                {
                    Ok(payload) => {
                        let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, json!({"ok": true, "nodeId": node_id, "command": command, "payload": payload}))).unwrap());
                    }
                    Err(e) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::Unavailable, &e),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "node.invoke.result" => {
            // Stub: node.invoke.result is sent by the node to return invoke results
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(&req_id, json!({"ok": true})))
                    .unwrap(),
            );
        }
        "node.event" => {
            // Stub: node.event is sent by the node to push events
            let event = params
                .get("event")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if event.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "event required"),
                    ))
                    .unwrap(),
                );
            } else {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(&req_id, json!({"ok": true})))
                        .unwrap(),
                );
            }
        }

        // ── 3.2: Wizard subsystem (4 RPC) ──
        // Matches TS `src/gateway/server-methods/wizard.ts`
        "wizard.start" => {
            let mode = params
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("full")
                .to_string();
            if let Some(running) = wizard_tracker.find_running().await {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::Unavailable, "wizard already running"),
                    ))
                    .unwrap(),
                );
            } else {
                let (session_id, result) = wizard_tracker.start(&mode).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({"sessionId": session_id, "done": result.done, "step": result.step, "status": result.status}),
                    ))
                    .unwrap(),
                );
            }
        }
        "wizard.next" => {
            let session_id = params
                .get("sessionId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if session_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "sessionId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let answer = params.get("answer").and_then(|v| {
                    let step_id = v.get("stepId").and_then(|s| s.as_str())?;
                    let value = v.get("value").cloned().unwrap_or(serde_json::Value::Null);
                    Some((step_id.to_string(), value))
                });
                let answer_ref = answer.as_ref().map(|(s, v)| (s.as_str(), v.clone()));
                match wizard_tracker.next(session_id, answer_ref).await {
                    Ok(result) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"done": result.done, "step": result.step, "status": result.status, "error": result.error}),
                            ))
                            .unwrap(),
                        );
                    }
                    Err(e) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, &e),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "wizard.cancel" => {
            let session_id = params
                .get("sessionId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if session_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "sessionId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match wizard_tracker.cancel(session_id).await {
                    Ok(result) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"status": result.status, "error": result.error}),
                            ))
                            .unwrap(),
                        );
                    }
                    Err(e) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, &e),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "wizard.status" => {
            let session_id = params
                .get("sessionId")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if session_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "sessionId required"),
                    ))
                    .unwrap(),
                );
            } else {
                match wizard_tracker.status(session_id).await {
                    Ok(result) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"status": result.status, "error": result.error}),
                            ))
                            .unwrap(),
                        );
                    }
                    Err(e) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::InvalidRequest, &e),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }

        // ── 3.1: TTS subsystem (6 RPC) ──
        // Matches TS `src/gateway/server-methods/tts.ts`
        "tts.status" => {
            use crate::auto_reply::tts::*;
            let cfg = crate::config::loader::load_config().unwrap_or_default();
            let config = resolve_tts_config(&cfg);
            let prefs_path = resolve_tts_prefs_path(&config);
            let provider = get_tts_provider(&config, &prefs_path);
            let auto_mode = resolve_tts_auto_mode(&config, &prefs_path);
            let fallback_providers: Vec<String> = resolve_tts_provider_order(&provider)
                .into_iter()
                .skip(1)
                .filter(|p| is_tts_provider_configured(&config, p))
                .collect();
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "enabled": is_tts_enabled(&config, &prefs_path),
                        "auto": auto_mode,
                        "provider": provider,
                        "fallbackProvider": fallback_providers.first(),
                        "fallbackProviders": fallback_providers,
                        "prefsPath": prefs_path.to_string_lossy(),
                        "hasOpenAIKey": resolve_tts_api_key(&config, "openai").is_some(),
                        "hasElevenLabsKey": resolve_tts_api_key(&config, "elevenlabs").is_some(),
                        "edgeEnabled": is_tts_provider_configured(&config, "edge"),
                    }),
                ))
                .unwrap(),
            );
        }
        "tts.enable" => {
            use crate::auto_reply::tts::*;
            let cfg = crate::config::loader::load_config().unwrap_or_default();
            let config = resolve_tts_config(&cfg);
            let prefs_path = resolve_tts_prefs_path(&config);
            match set_tts_enabled(&prefs_path, true) {
                Ok(()) => {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id,
                            json!({"enabled": true}),
                        ))
                        .unwrap(),
                    );
                }
                Err(e) => {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::error(
                            &req_id,
                            error_shape(ErrorCode::Unavailable, &e),
                        ))
                        .unwrap(),
                    );
                }
            }
        }
        "tts.disable" => {
            use crate::auto_reply::tts::*;
            let cfg = crate::config::loader::load_config().unwrap_or_default();
            let config = resolve_tts_config(&cfg);
            let prefs_path = resolve_tts_prefs_path(&config);
            match set_tts_enabled(&prefs_path, false) {
                Ok(()) => {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id,
                            json!({"enabled": false}),
                        ))
                        .unwrap(),
                    );
                }
                Err(e) => {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::error(
                            &req_id,
                            error_shape(ErrorCode::Unavailable, &e),
                        ))
                        .unwrap(),
                    );
                }
            }
        }
        "tts.convert" => {
            use crate::auto_reply::tts::*;
            let text = params
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if text.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "tts.convert requires text"),
                    ))
                    .unwrap(),
                );
            } else {
                let cfg = crate::config::loader::load_config().unwrap_or_default();
                let config = resolve_tts_config(&cfg);
                let prefs_path = resolve_tts_prefs_path(&config);
                let channel = params
                    .get("channel")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string());
                let result = text_to_speech(&text, &config, &prefs_path, channel.as_deref()).await;
                if result.success {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id,
                            json!({
                                "audioPath": result.audio_path,
                                "provider": result.provider,
                                "outputFormat": result.output_format,
                                "voiceCompatible": result.voice_compatible,
                            }),
                        ))
                        .unwrap(),
                    );
                } else {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::error(
                            &req_id,
                            error_shape(
                                ErrorCode::Unavailable,
                                result.error.as_deref().unwrap_or("TTS conversion failed"),
                            ),
                        ))
                        .unwrap(),
                    );
                }
            }
        }
        "tts.setProvider" => {
            use crate::auto_reply::tts::*;
            let provider = params
                .get("provider")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !is_valid_tts_provider(&provider) {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(
                            ErrorCode::InvalidRequest,
                            "Invalid provider. Use openai, elevenlabs, or edge.",
                        ),
                    ))
                    .unwrap(),
                );
            } else {
                let cfg = crate::config::loader::load_config().unwrap_or_default();
                let config = resolve_tts_config(&cfg);
                let prefs_path = resolve_tts_prefs_path(&config);
                match set_tts_provider(&prefs_path, &provider) {
                    Ok(()) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::success(
                                &req_id,
                                json!({"provider": provider}),
                            ))
                            .unwrap(),
                        );
                    }
                    Err(e) => {
                        let _ = tx.send(
                            serde_json::to_string(&ResponseFrame::error(
                                &req_id,
                                error_shape(ErrorCode::Unavailable, &e),
                            ))
                            .unwrap(),
                        );
                    }
                }
            }
        }
        "tts.providers" => {
            use crate::auto_reply::tts::*;
            let cfg = crate::config::loader::load_config().unwrap_or_default();
            let config = resolve_tts_config(&cfg);
            let prefs_path = resolve_tts_prefs_path(&config);
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "providers": [
                            {
                                "id": "openai",
                                "name": "OpenAI",
                                "configured": resolve_tts_api_key(&config, "openai").is_some(),
                                "models": OPENAI_TTS_MODELS,
                                "voices": OPENAI_TTS_VOICES,
                            },
                            {
                                "id": "elevenlabs",
                                "name": "ElevenLabs",
                                "configured": resolve_tts_api_key(&config, "elevenlabs").is_some(),
                                "models": ["eleven_multilingual_v2", "eleven_turbo_v2_5", "eleven_monolingual_v1"],
                            },
                            {
                                "id": "edge",
                                "name": "Edge TTS",
                                "configured": is_tts_provider_configured(&config, "edge"),
                                "models": [],
                            },
                        ],
                        "active": get_tts_provider(&config, &prefs_path),
                    }),
                ))
                .unwrap(),
            );
        }

        // ── 4.1: Remaining 14 RPC methods (Phase 4) ──
        // Matches TS `src/gateway/server-methods/send.ts`
        "send" => {
            let to = params
                .get("to")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let message = params
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let idem = params
                .get("idempotencyKey")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if to.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(
                            ErrorCode::InvalidRequest,
                            "invalid send params: to required",
                        ),
                    ))
                    .unwrap(),
                );
            } else if message.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(
                            ErrorCode::InvalidRequest,
                            "invalid send params: text or media is required",
                        ),
                    ))
                    .unwrap(),
                );
            } else {
                let channel_raw = params
                    .get("channel")
                    .and_then(|v| v.as_str())
                    .unwrap_or("telegram");
                let channel = crate::channels::plugin::normalize_channel_id(channel_raw)
                    .unwrap_or_else(|| channel_raw.to_string());

                // Deliver via channel_manager.send_message (routes to ChannelPlugin)
                let channel_mgr = channel_manager.clone();
                let tx_send = tx.clone();
                let req_id_send = req_id.clone();
                let to_send = to.clone();
                let msg_send = message.clone();
                let idem_send = idem.clone();
                let ch = channel.clone();
                tokio::spawn(async move {
                    match channel_mgr.send_message(&ch, &to_send, &msg_send).await {
                        Ok(()) => {
                            let _ = tx_send.send(
                                serde_json::to_string(&ResponseFrame::success(
                                    &req_id_send,
                                    json!({ "runId": idem_send, "channel": ch, "ok": true }),
                                ))
                                .unwrap(),
                            );
                        }
                        Err(e) => {
                            let _ = tx_send.send(
                                serde_json::to_string(&ResponseFrame::error(
                                    &req_id_send,
                                    error_shape(
                                        ErrorCode::Unavailable,
                                        &format!("send failed: {e}"),
                                    ),
                                ))
                                .unwrap(),
                            );
                        }
                    }
                });
            }
        }
        // Matches TS `src/gateway/server-methods/agent.ts`
        "agent" => {
            let message = params
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let session_key = params
                .get("sessionKey")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string());
            if message.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "message required"),
                    ))
                    .unwrap(),
                );
            } else {
                let run_id = uuid::Uuid::new_v4().to_string();
                let now = chrono_ts();
                let sk = session_key.unwrap_or_else(|| "webchat".to_string());
                let dispatch_ctx = crate::auto_reply::dispatch::DispatchContext {
                    chat_store: chat_store.clone(),
                    abort_registry: abort_registry.clone(),
                    provider_router: provider_router.clone(),
                    exec_approvals: exec_approvals.clone(),
                    dedupe: dedupe.clone(),
                    hook_registry: hook_registry.clone(),
                    agent_store: agent_store.clone(),
                    plugin_registry: Some(plugin_registry.clone()),
                };
                let mut ctx = crate::auto_reply::context::MsgContext {
                    body: message.clone(),
                    raw_body: message.clone(),
                    body_for_agent: message.clone(),
                    body_for_commands: message.clone(),
                    session_key: sk.clone(),
                    surface: "webchat".to_string(),
                    message_sid: run_id.clone(),
                    command_authorized: true,
                    ..Default::default()
                };
                let tx_clone = tx.clone();
                let req_id_clone = req_id.clone();
                let run_id_clone = run_id.clone();
                let sk_clone = sk.clone();
                let cancel = tokio_util::sync::CancellationToken::new();
                tokio::spawn(async move {
                    let sk = sk_clone;
                    let _result = crate::auto_reply::dispatch::dispatch_inbound_message(
                        &mut ctx,
                        &dispatch_ctx,
                        &tx_clone,
                        cancel,
                    )
                    .await;
                    let _ = tx_clone.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id_clone,
                            json!({
                                "runId": ctx.message_sid, "sessionKey": sk, "status": "completed",
                            }),
                        ))
                        .unwrap(),
                    );
                });
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "runId": run_id, "sessionKey": sk, "status": "started", "ts": now,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }
        "agent.wait" => {
            let run_id = params
                .get("runId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if run_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "runId required"),
                    ))
                    .unwrap(),
                );
            } else {
                // Stub: agent job tracking not yet implemented
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({"runId": run_id, "status": "timeout"}),
                    ))
                    .unwrap(),
                );
            }
        }
        // Matches TS `src/gateway/server-methods/system.ts`
        "wake" => {
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(&req_id, json!({"ok": true})))
                    .unwrap(),
            );
        }
        "last-heartbeat" => {
            let now = chrono_ts();
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"ts": now, "uptimeMs": now}),
                ))
                .unwrap(),
            );
        }
        "set-heartbeats" => {
            let enabled = params.get("enabled").and_then(|v| v.as_bool());
            match enabled {
                Some(e) => {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id,
                            json!({"ok": true, "enabled": e}),
                        ))
                        .unwrap(),
                    );
                }
                None => {
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::error(
                            &req_id,
                            error_shape(
                                ErrorCode::InvalidRequest,
                                "invalid set-heartbeats params: enabled (boolean) required",
                            ),
                        ))
                        .unwrap(),
                    );
                }
            }
        }
        "system-presence" => {
            let entries = presence.list().await;
            let list: Vec<serde_json::Value> = entries
                .iter()
                .map(|e| {
                    json!({
                        "connId": e.conn_id,
                        "clientId": e.client_id,
                        "displayName": e.display_name,
                        "status": e.status,
                        "lastSeenMs": e.last_seen_ms,
                    })
                })
                .collect();
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"clients": list, "count": list.len()}),
                ))
                .unwrap(),
            );
        }
        "system-event" => {
            let text = params
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if text.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "text required"),
                    ))
                    .unwrap(),
                );
            } else {
                // Emit system event on this connection (full broadcast via ClientRegistry in gateway)
                let event =
                    EventFrame::new("system-event", json!({"text": text, "ts": chrono_ts()}));
                let _ = tx.send(serde_json::to_string(&event).unwrap());
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(&req_id, json!({"ok": true})))
                        .unwrap(),
                );
            }
        }
        // Matches TS `src/gateway/server-methods/skills.ts`
        "skills.install" => {
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if name.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "name required"),
                    ))
                    .unwrap(),
                );
            } else {
                // Stub: skill installation not yet implemented
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(
                            ErrorCode::Unavailable,
                            "skill installation not implemented in rust gateway",
                        ),
                    ))
                    .unwrap(),
                );
            }
        }
        "skills.update" => {
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if name.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "name required"),
                    ))
                    .unwrap(),
                );
            } else {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(
                            ErrorCode::Unavailable,
                            "skill update not implemented in rust gateway",
                        ),
                    ))
                    .unwrap(),
                );
            }
        }
        // Matches TS `src/gateway/server-methods/exec-approvals.ts`
        "exec.approval.waitDecision" => {
            let approval_id = params
                .get("approvalId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if approval_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "approvalId required"),
                    ))
                    .unwrap(),
                );
            } else {
                // Real async wait for decision with timeout
                let store = exec_approvals.clone();
                let tx_wait = tx.clone();
                let req_id_wait = req_id.clone();
                let aid = approval_id.clone();
                tokio::spawn(async move {
                    let decision = store.wait_for_decision(&aid).await;
                    let _ = tx_wait.send(
                        serde_json::to_string(&ResponseFrame::success(
                            &req_id_wait,
                            json!({"approvalId": aid, "decision": decision}),
                        ))
                        .unwrap(),
                    );
                });
            }
        }
        "exec.approvals.node.get" => {
            let node_id = params
                .get("nodeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if node_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "nodeId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let approvals = exec_approvals.get_node_approvals(&node_id).await;
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({"nodeId": node_id, "approvals": approvals}),
                    ))
                    .unwrap(),
                );
            }
        }
        "exec.approvals.node.set" => {
            let node_id = params
                .get("nodeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if node_id.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "nodeId required"),
                    ))
                    .unwrap(),
                );
            } else {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({"ok": true, "nodeId": node_id}),
                    ))
                    .unwrap(),
                );
            }
        }
        // Enhanced sessions.resolve with agent/model context
        "sessions.resolve" => {
            let key = params
                .get("key")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if key.is_empty() {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(ErrorCode::InvalidRequest, "key required"),
                    ))
                    .unwrap(),
                );
            } else {
                // Real session resolution from chat_store + agent_store
                let cfg = crate::config::loader::load_config().unwrap_or_default();
                let messages = chat_store.get_messages(&key).await;
                let session_exists = !messages.is_empty();
                let session_agent = chat_store.get_session_meta(&key, "agent_id").await;
                let requested_agent = params
                    .get("agentId")
                    .and_then(|v| v.as_str())
                    .map(String::from);
                let resolved_agent = requested_agent
                    .or(session_agent)
                    .unwrap_or_else(|| crate::agent::scope::resolve_default_agent_id(&cfg));
                let model = cfg.primary_model().unwrap_or_default();
                let message_count = messages.len();
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "key": key,
                            "agentId": resolved_agent,
                            "model": model,
                            "exists": session_exists,
                            "messageCount": message_count,
                            "resolved": true,
                        }),
                    ))
                    .unwrap(),
                );
            }
        }

        // ── 3.8: Plugin fallback dispatch ──
        // Matches TS `opts.extraHandlers?.[req.method]` in `handleGatewayRequest`
        _ => {
            if let Some(handler) = plugin_registry.get_handler(method).await {
                let result = handler(params.clone()).await;
                if result.ok {
                    let payload = result.payload.unwrap_or(json!(null));
                    let _ = tx.send(
                        serde_json::to_string(&ResponseFrame::success(&req_id, payload)).unwrap(),
                    );
                } else {
                    let err = result
                        .error
                        .unwrap_or(json!({"code": -1, "message": "plugin error"}));
                    let _ = tx.send(
                        serde_json::to_string(
                            &json!({"type": "res", "id": req_id, "ok": false, "error": err}),
                        )
                        .unwrap(),
                    );
                }
            } else {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::error(
                        &req_id,
                        error_shape(
                            ErrorCode::InvalidRequest,
                            &format!("unknown method: {method}"),
                        ),
                    ))
                    .unwrap(),
                );
            }
        }
    }
}

// NOTE: call_llm_streaming has been removed.
// LLM calls now go through auto_reply::dispatch::dispatch_inbound_message
// which provides the full 16-step pipeline matching TypeScript's dispatchInboundMessage.

pub fn chrono_ts() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn client_registry_add_remove() {
        let registry = ClientRegistry::default();
        let (tx, _rx) = mpsc::unbounded_channel();
        let client = WsClient {
            conn_id: "conn-1".to_string(),
            client_id: Some("test".to_string()),
            client_version: None,
            client_platform: None,
            client_mode: None,
            role: "operator".to_string(),
            scopes: vec![],
            tx,
        };
        registry.add(client).await;
        assert_eq!(registry.count().await, 1);

        registry.remove("conn-1").await;
        assert_eq!(registry.count().await, 0);
    }

    #[tokio::test]
    async fn client_registry_broadcast() {
        let registry = ClientRegistry::default();
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let (tx2, mut rx2) = mpsc::unbounded_channel();

        registry
            .add(WsClient {
                conn_id: "c1".to_string(),
                client_id: None,
                client_version: None,
                client_platform: None,
                client_mode: None,
                role: "operator".to_string(),
                scopes: vec![],
                tx: tx1,
            })
            .await;
        registry
            .add(WsClient {
                conn_id: "c2".to_string(),
                client_id: None,
                client_version: None,
                client_platform: None,
                client_mode: None,
                role: "operator".to_string(),
                scopes: vec![],
                tx: tx2,
            })
            .await;

        registry.broadcast("hello").await;
        assert_eq!(rx1.recv().await.unwrap(), "hello");
        assert_eq!(rx2.recv().await.unwrap(), "hello");
    }
}
