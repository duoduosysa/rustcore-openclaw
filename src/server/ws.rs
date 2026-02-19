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
use crate::server::chat_store::{ChatMessage, ChatSessionStore};
use crate::server::cron_store::CronStore;
use crate::server::exec_approvals::ExecApprovalStore;
use crate::server::methods::ChatAbortRegistry;
use crate::server::protocol::{
    EventFrame, GATEWAY_EVENTS, GATEWAY_METHODS, RequestFrame, ResponseFrame,
};
use crate::version;

/// A connected WS client.
#[derive(Debug)]
pub struct WsClient {
    pub conn_id: String,
    pub client_id: Option<String>,
    pub role: String,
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

    pub async fn broadcast(&self, message: &str) {
        let map = self.clients.read().await;
        for client in map.values() {
            let _ = client.tx.send(message.to_string());
        }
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
                                ConnectResult::Ok(label) => {
                                    authenticated = true;
                                    client_label = label;
                                    // Cancel handshake timeout by resetting to far future
                                    handshake_timeout.as_mut().reset(tokio::time::Instant::now() + std::time::Duration::from_secs(86400 * 365));
                                    let client = WsClient {
                                        conn_id: conn_id.clone(),
                                        client_id: Some(client_label.clone()),
                                        role: "operator".to_string(),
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
                            handle_authenticated_message(text_str, &conn_id, &tx, &chat_store, &abort_registry, &agent_store, &cron_store, &exec_approvals, &provider_router).await;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }

    // Cleanup
    registry.remove(&conn_id).await;
    send_task.abort();
    log.info(&format!("disconnected conn={conn_id}"));
}

enum ConnectResult {
    Ok(String),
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
        "snapshot": {},
        "policy": {
            "maxPayload": 10_485_760,
            "maxBufferedBytes": 52_428_800,
            "tickIntervalMs": 30_000,
        },
    });

    let _ = tx.send(serde_json::to_string(&ResponseFrame::success(&req_id, hello_ok)).unwrap());

    ConnectResult::Ok(client_display.to_string())
}

/// Handle messages after authentication.
async fn handle_authenticated_message(
    text: &str,
    _conn_id: &str,
    tx: &mpsc::UnboundedSender<String>,
    chat_store: &ChatSessionStore,
    abort_registry: &ChatAbortRegistry,
    agent_store: &AgentStore,
    cron_store: &CronStore,
    exec_approvals: &ExecApprovalStore,
    provider_router: &Arc<ProviderRouter>,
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

            // Check if this is a slash command
            if let Some(reply) = crate::auto_reply::commands::handle_slash_command(
                &message,
                &session_key,
                chat_store,
            )
            .await
            {
                // Store user command + system reply in history
                chat_store
                    .append(&session_key, ChatMessage::user(&message))
                    .await;
                if !reply.is_empty() {
                    chat_store
                        .append(&session_key, ChatMessage::assistant(&reply))
                        .await;
                }
                let msg_count = chat_store.message_count(&session_key).await;
                // Ack
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({"runId": run_id, "sessionKey": session_key, "messageCount": msg_count}),
                    ))
                    .unwrap(),
                );
                // Send reply as chat event
                if !reply.is_empty() {
                    let event = EventFrame::new(
                        "chat",
                        json!({"runId": run_id, "sessionKey": session_key, "seq": 0, "state": "delta", "delta": reply, "done": false}),
                    );
                    let _ = tx.send(serde_json::to_string(&event).unwrap());
                }
                let done_event = EventFrame::new(
                    "chat",
                    json!({"runId": run_id, "sessionKey": session_key, "seq": 1, "state": "final", "done": true}),
                );
                let _ = tx.send(serde_json::to_string(&done_event).unwrap());
                return;
            }

            // Check for input dedup (skip if identical to last user message)
            let last_user = chat_store
                .get_messages(&session_key)
                .await
                .iter()
                .rev()
                .find(|m| m.role == "user")
                .map(|m| m.content.clone());
            if crate::auto_reply::directives::is_duplicate(&message, last_user.as_deref()) {
                let _ = tx.send(
                    serde_json::to_string(&ResponseFrame::success(
                        &req_id,
                        json!({
                            "runId": run_id, "sessionKey": session_key, "deduplicated": true,
                        }),
                    ))
                    .unwrap(),
                );
                return;
            }

            // Parse @model: directive for per-message model override
            let (model_override, effective_message) =
                crate::auto_reply::directives::apply_directive(&message);

            // Store original user message in session history
            chat_store
                .append(&session_key, ChatMessage::user(&message))
                .await;

            // Ack immediately
            let msg_count = chat_store.message_count(&session_key).await;
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({
                        "runId": run_id,
                        "sessionKey": session_key,
                        "messageCount": msg_count,
                    }),
                ))
                .unwrap(),
            );

            // Send typing indicator
            let typing_event = EventFrame::new(
                "chat",
                json!({
                    "runId": run_id, "sessionKey": session_key, "typing": true,
                }),
            );
            let _ = tx.send(serde_json::to_string(&typing_event).unwrap());

            // Register cancellation token for this run
            let cancel_token = abort_registry.register(&run_id).await;

            // Call LLM in background via ProviderRouter → LlmProvider
            let tx2 = tx.clone();
            let run_id2 = run_id.clone();
            let session_key2 = session_key.clone();
            let store2 = chat_store.clone();
            let abort_reg2 = abort_registry.clone();
            let router2 = provider_router.clone();
            tokio::spawn(async move {
                let log = create_subsystem_logger("gateway/chat");
                match call_llm_streaming(
                    &session_key2,
                    &run_id2,
                    &tx2,
                    &store2,
                    cancel_token,
                    model_override.as_deref(),
                    &router2,
                )
                .await
                {
                    Ok(()) => log.debug(&format!("chat.send done run={run_id2}")),
                    Err(e) => {
                        log.error(&format!("chat.send error: {e}"));
                        let event = EventFrame::new(
                            "chat",
                            json!({
                                "runId": run_id2, "sessionKey": session_key2,
                                "seq": 0, "state": "error", "errorMessage": e
                            }),
                        );
                        let _ = tx2.send(serde_json::to_string(&event).unwrap());
                    }
                }
                // Clean up from registry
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

/// Call the LLM via ProviderRouter → LlmProvider::chat_stream.
/// This is the proper call chain matching TypeScript:
///   chat.send → agent-runner → model-fallback → LLM provider
/// Reads full conversation history from ChatSessionStore for multi-turn.
/// Checks CancellationToken to support chat.abort.
async fn call_llm_streaming(
    session_key: &str,
    run_id: &str,
    ws_tx: &mpsc::UnboundedSender<String>,
    chat_store: &ChatSessionStore,
    cancel: tokio_util::sync::CancellationToken,
    model_override: Option<&str>,
    router: &ProviderRouter,
) -> Result<(), String> {
    use crate::agent::failover_error::classify_failover_reason;
    use crate::agent::scope::ModelRef;
    use crate::llm::provider::{
        ChatDelta, ChatMessage as LlmChatMessage, ChatOptions, ChatRole, LlmError,
    };

    let log = create_subsystem_logger("gateway/llm");

    // Resolve primary model + fallback candidates
    let cfg = crate::config::loader::load_config().unwrap_or_default();
    let default_model = cfg
        .primary_model()
        .unwrap_or_else(|| "openai/qwen3-235b-a22b".to_string());
    let model_str = model_override.unwrap_or(&default_model);

    // Build candidate list: primary + fallbacks from config
    let mut candidates: Vec<String> = vec![model_str.to_string()];
    if model_override.is_none() {
        // Only add fallbacks when not using a per-message override
        candidates.extend(cfg.fallback_models());
    }

    // Find the first available provider
    let mut model_ref = None;
    let mut provider = None;
    for candidate in &candidates {
        if let Some(mref) = ModelRef::parse(candidate) {
            if let Some(p) = router.get_provider(&mref) {
                log.debug(&format!("resolved provider={} for {candidate}", p.name()));
                model_ref = Some(mref);
                provider = Some(p);
                break;
            } else {
                log.warn(&format!(
                    "provider not configured for candidate: {candidate}"
                ));
            }
        }
    }

    let model_ref = model_ref.ok_or_else(|| {
        format!("no provider available for any candidate: {:?}. Set API key in config.json5 under llm.<provider>.apiKey", candidates)
    })?;
    let provider = provider.unwrap();

    // Truncate context if it exceeds token budget
    let max_context_tokens: usize = 120_000;
    let removed = chat_store
        .truncate_to_token_budget(session_key, max_context_tokens)
        .await;
    if removed > 0 {
        log.info(&format!(
            "truncated {removed} old messages from session={session_key}"
        ));
    }

    // Build messages from session history using LlmProvider's ChatMessage type
    let history = chat_store.get_messages(session_key).await;
    let messages: Vec<LlmChatMessage> = history
        .iter()
        .map(|m| LlmChatMessage {
            role: match m.role.as_str() {
                "system" => ChatRole::System,
                "assistant" => ChatRole::Assistant,
                _ => ChatRole::User,
            },
            content: m.content.clone(),
        })
        .collect();

    let msg_count = messages.len();
    log.info(&format!(
        "calling provider={} model={} messages={msg_count}",
        provider.name(),
        model_ref.model
    ));

    let opts = ChatOptions {
        model: model_ref.model.clone(),
        ..Default::default()
    };

    // Create a delta channel for the provider to stream into
    let (delta_tx, mut delta_rx) = mpsc::unbounded_channel::<ChatDelta>();

    // Run LLM provider stream and delta forwarding concurrently with cancellation
    let mut full_response = String::new();
    let mut seq: u64 = 0;
    let mut aborted = false;
    let mut provider_error: Option<String> = None;

    // Pin the provider future so we can poll it in select!
    let provider_fut = provider.chat_stream(messages, opts, delta_tx);
    tokio::pin!(provider_fut);
    let mut provider_done = false;

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                aborted = true;
                break;
            }
            result = &mut provider_fut, if !provider_done => {
                provider_done = true;
                if let Err(e) = result {
                    provider_error = Some(e.to_string());
                }
            }
            delta = delta_rx.recv() => {
                match delta {
                    Some(d) => {
                        if !d.content.is_empty() {
                            full_response.push_str(&d.content);
                            let event = EventFrame::new(
                                "chat",
                                json!({
                                    "runId": run_id, "sessionKey": session_key,
                                    "seq": seq, "state": "delta",
                                    "delta": d.content, "done": false
                                }),
                            );
                            seq += 1;
                            let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
                        }
                        if d.done {
                            break;
                        }
                    }
                    None => break, // channel closed (provider finished)
                }
            }
        }
    }

    // If provider had an error and we got no response, propagate it
    if let Some(e) = provider_error {
        if full_response.is_empty() {
            return Err(format!("LLM error: {e}"));
        }
        log.error(&format!("LLM stream error (partial response saved): {e}"));
    }

    // Store response (with thinking tokens stripped and normalized)
    let cleaned = crate::auto_reply::directives::normalize_reply(
        &crate::auto_reply::directives::strip_thinking_tokens(&full_response),
    );
    if !cleaned.is_empty() {
        chat_store
            .append(session_key, ChatMessage::assistant(&cleaned))
            .await;
    }

    // Send final/aborted event
    if aborted {
        let event = EventFrame::new(
            "chat",
            json!({"runId": run_id, "sessionKey": session_key, "seq": seq, "state": "aborted", "done": true}),
        );
        let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
        log.info(&format!("aborted run={run_id}"));
    } else {
        let event = EventFrame::new(
            "chat",
            json!({"runId": run_id, "sessionKey": session_key, "seq": seq, "state": "final", "done": true}),
        );
        let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
    }
    Ok(())
}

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
            role: "operator".to_string(),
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
                role: "operator".to_string(),
                tx: tx1,
            })
            .await;
        registry
            .add(WsClient {
                conn_id: "c2".to_string(),
                client_id: None,
                role: "operator".to_string(),
                tx: tx2,
            })
            .await;

        registry.broadcast("hello").await;
        assert_eq!(rx1.recv().await.unwrap(), "hello");
        assert_eq!(rx2.recv().await.unwrap(), "hello");
    }
}
