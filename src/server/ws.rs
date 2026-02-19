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
                            handle_authenticated_message(text_str, &conn_id, &tx, &client_connect, &chat_store, &abort_registry, &agent_store, &cron_store, &exec_approvals, &provider_router, &dedupe, &hook_registry).await;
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
        },
        "features": {
            "methods": GATEWAY_METHODS,
            "events": GATEWAY_EVENTS,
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
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "skills": [],
                        "agentId": params.get("agentId").and_then(|v| v.as_str()).unwrap_or("main"),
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

        _ => {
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

// NOTE: call_llm_streaming has been removed.
// LLM calls now go through auto_reply::dispatch::dispatch_inbound_message
// which provides the full 16-step pipeline matching TypeScript's dispatchInboundMessage.

fn chrono_ts() -> u64 {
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
