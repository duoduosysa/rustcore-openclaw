use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket};
use serde_json::json;
use tokio::sync::{RwLock, mpsc};
use uuid::Uuid;

use crate::error::{ErrorCode, error_shape};
use crate::logging::create_subsystem_logger;
use crate::server::auth::{ResolvedGatewayAuth, authorize_gateway_connect};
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
                            handle_authenticated_message(text_str, &conn_id, &tx).await;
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

            // Ack immediately
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(&req_id, json!({"runId": run_id})))
                    .unwrap(),
            );

            // Call LLM in background
            let tx2 = tx.clone();
            let run_id2 = run_id.clone();
            let session_key2 = session_key.clone();
            tokio::spawn(async move {
                let log = create_subsystem_logger("gateway/chat");
                match call_llm_streaming(&message, &run_id2, &session_key2, &tx2).await {
                    Ok(()) => log.debug(&format!("chat.send done run={run_id2}")),
                    Err(e) => {
                        log.error(&format!("chat.send error: {e}"));
                        let event = EventFrame::new(
                            "chat",
                            json!({"runId": run_id2, "error": e, "done": true}),
                        );
                        let _ = tx2.send(serde_json::to_string(&event).unwrap());
                    }
                }
            });
        }
        "chat.history" => {
            // Simplified — return empty for now
            let _ = tx.send(
                serde_json::to_string(&ResponseFrame::success(
                    &req_id,
                    json!({"messages":[],"count":0}),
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

/// Call the LLM using OpenAI-compatible API and stream deltas back via WS events.
async fn call_llm_streaming(
    message: &str,
    run_id: &str,
    session_key: &str,
    tx: &mpsc::UnboundedSender<String>,
) -> Result<(), String> {
    let log = create_subsystem_logger("gateway/llm");

    // Read config
    let cfg = crate::config::loader::load_config().unwrap_or_default();
    let model_str = cfg
        .primary_model()
        .unwrap_or_else(|| "qwen3-235b-a22b".to_string());

    // Parse provider prefix (e.g. "openai/qwen3" -> provider="openai", model="qwen3")
    let (provider, model_name) = if let Some(slash) = model_str.find('/') {
        (
            model_str[..slash].to_string(),
            model_str[slash + 1..].to_string(),
        )
    } else {
        ("openai".to_string(), model_str.clone())
    };

    // Resolve API key and base URL from config.json5, falling back to env vars
    let api_key = cfg.resolve_api_key(&provider).unwrap_or_default();
    let base_url = cfg.resolve_base_url(&provider);

    if api_key.is_empty() && provider != "ollama" {
        return Err(format!(
            "API key not configured. Set it in config.json5 under llm.{provider}.apiKey, or via environment variable."
        ));
    }

    log.info(&format!("calling model={model_name} base={base_url}"));

    let client = reqwest::Client::new();
    let resp = client
        .post(&format!("{base_url}/chat/completions"))
        .bearer_auth(&api_key)
        .json(&json!({
            "model": model_name,
            "messages": [{"role": "user", "content": message}],
            "stream": true,
        }))
        .send()
        .await
        .map_err(|e| format!("LLM request failed: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("LLM error {status}: {body}"));
    }

    // Parse SSE stream
    use futures_util::StreamExt;
    let mut stream = resp.bytes_stream();
    let mut buffer = String::new();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("stream read: {e}"))?;
        buffer.push_str(&String::from_utf8_lossy(&bytes));

        while let Some(nl) = buffer.find('\n') {
            let line = buffer[..nl].to_string();
            buffer = buffer[nl + 1..].to_string();
            let line = line.trim();
            if line.is_empty() || !line.starts_with("data: ") {
                continue;
            }
            let data = &line[6..];
            if data == "[DONE]" {
                let event = EventFrame::new(
                    "chat",
                    json!({"runId": run_id, "sessionKey": session_key, "delta": "", "done": true}),
                );
                let _ = tx.send(serde_json::to_string(&event).unwrap());
                return Ok(());
            }
            if let Ok(obj) = serde_json::from_str::<serde_json::Value>(data) {
                let delta = obj
                    .get("choices")
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("delta"))
                    .and_then(|d| d.get("content"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if !delta.is_empty() {
                    let event = EventFrame::new(
                        "chat",
                        json!({"runId": run_id, "sessionKey": session_key, "delta": delta, "done": false}),
                    );
                    let _ = tx.send(serde_json::to_string(&event).unwrap());
                }
            }
        }
    }

    // Stream ended without [DONE]
    let event = EventFrame::new(
        "chat",
        json!({"runId": run_id, "sessionKey": session_key, "delta": "", "done": true}),
    );
    let _ = tx.send(serde_json::to_string(&event).unwrap());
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
