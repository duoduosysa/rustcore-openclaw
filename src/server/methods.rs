use std::collections::HashMap;
use std::sync::Arc;

use serde_json::json;
use tokio::sync::{RwLock, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::agent::runner::AgentRunner;
use crate::agent::scope::ModelRef;
use crate::agent::session::SessionStore;
use crate::error::{ErrorCode, error_shape};
use crate::llm::provider::LlmProvider;
use crate::logging::create_subsystem_logger;
use crate::server::protocol::{EventFrame, ResponseFrame};
use crate::version;

/// Active chat runs that can be aborted.
#[derive(Default, Clone)]
pub struct ChatAbortRegistry {
    runs: Arc<RwLock<HashMap<String, CancellationToken>>>,
}

impl ChatAbortRegistry {
    pub async fn register(&self, run_id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        self.runs
            .write()
            .await
            .insert(run_id.to_string(), token.clone());
        token
    }

    pub async fn abort(&self, run_id: &str) -> bool {
        if let Some(token) = self.runs.write().await.remove(run_id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    pub async fn abort_for_session(&self, _session_key: &str) -> Vec<String> {
        // For MVP, abort all runs (Phase 2 will track session->run mapping)
        let mut map = self.runs.write().await;
        let ids: Vec<String> = map.keys().cloned().collect();
        for token in map.values() {
            token.cancel();
        }
        map.clear();
        ids
    }

    pub async fn remove(&self, run_id: &str) {
        self.runs.write().await.remove(run_id);
    }
}

/// Shared context for method handlers.
pub struct MethodContext {
    pub chat_store: crate::server::chat_store::ChatSessionStore,
    pub provider: Arc<dyn LlmProvider>,
    pub model_ref: ModelRef,
    pub system_prompt: Option<String>,
    pub abort_registry: ChatAbortRegistry,
}

/// Handle a "chat.send" request.
/// Matches TypeScript `src/gateway/server-methods/chat.ts:704-900`.
pub async fn handle_chat_send(
    ctx: &MethodContext,
    req_id: &str,
    params: &serde_json::Value,
    tx: &mpsc::UnboundedSender<String>,
) {
    let log = create_subsystem_logger("gateway/chat");

    let session_key = params
        .get("sessionKey")
        .and_then(|v| v.as_str())
        .unwrap_or("default");
    let message = params.get("message").and_then(|v| v.as_str()).unwrap_or("");

    if message.trim().is_empty() {
        let _ = tx.send(
            serde_json::to_string(&ResponseFrame::error(
                req_id,
                error_shape(ErrorCode::InvalidRequest, "message or attachment required"),
            ))
            .unwrap(),
        );
        return;
    }

    let run_id = params
        .get("idempotencyKey")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    // Respond immediately with runId
    let _ = tx.send(
        serde_json::to_string(&ResponseFrame::success(req_id, json!({"runId": run_id}))).unwrap(),
    );

    // Register abort token
    let cancel_token = ctx.abort_registry.register(&run_id).await;

    let runner = AgentRunner {
        chat_store: ctx.chat_store.clone(),
        provider: ctx.provider.clone(),
        model_ref: ctx.model_ref.clone(),
        system_prompt: ctx.system_prompt.clone(),
    };

    // Run streaming in background
    let tx_clone = tx.clone();
    let run_id_clone = run_id.clone();
    let session_key = session_key.to_string();
    let message = message.to_string();
    let abort_registry = ctx.abort_registry.clone();

    tokio::spawn(async move {
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel::<crate::llm::provider::ChatDelta>();

        // Forward deltas as chat events
        let tx_for_events = tx_clone.clone();
        let run_id_for_events = run_id_clone.clone();
        let session_key_for_events = session_key.clone();
        let forward_task = tokio::spawn(async move {
            while let Some(delta) = delta_rx.recv().await {
                let event = EventFrame::new(
                    "chat",
                    json!({
                        "runId": run_id_for_events,
                        "sessionKey": session_key_for_events,
                        "delta": delta.content,
                        "done": delta.done,
                    }),
                );
                let _ = tx_for_events.send(serde_json::to_string(&event).unwrap());
            }
        });

        // Run the agent (with cancellation support)
        tokio::select! {
            result = runner.run_stream(&session_key, delta_tx) => {
                match result {
                    Ok(_) => {
                        log.debug(&format!("chat.send completed run={run_id_clone}"));
                    }
                    Err(e) => {
                        log.error(&format!("chat.send error run={run_id_clone}: {e}"));
                        let event = EventFrame::new("chat", json!({
                            "runId": run_id_clone,
                            "error": e,
                            "done": true,
                        }));
                        let _ = tx_clone.send(serde_json::to_string(&event).unwrap());
                    }
                }
            }
            _ = cancel_token.cancelled() => {
                log.info(&format!("chat.send aborted run={run_id_clone}"));
                let event = EventFrame::new("chat", json!({
                    "runId": run_id_clone,
                    "aborted": true,
                    "done": true,
                }));
                let _ = tx_clone.send(serde_json::to_string(&event).unwrap());
            }
        }

        abort_registry.remove(&run_id_clone).await;
        forward_task.abort();
    });
}

/// Handle a "chat.abort" request.
/// Matches TypeScript chat.abort handler.
pub async fn handle_chat_abort(
    ctx: &MethodContext,
    req_id: &str,
    params: &serde_json::Value,
    tx: &mpsc::UnboundedSender<String>,
) {
    let run_id = params.get("runId").and_then(|v| v.as_str());

    let aborted_ids = if let Some(run_id) = run_id {
        if ctx.abort_registry.abort(run_id).await {
            vec![run_id.to_string()]
        } else {
            vec![]
        }
    } else {
        let session_key = params
            .get("sessionKey")
            .and_then(|v| v.as_str())
            .unwrap_or("default");
        ctx.abort_registry.abort_for_session(session_key).await
    };

    let _ = tx.send(
        serde_json::to_string(&ResponseFrame::success(
            req_id,
            json!({
                "ok": true,
                "aborted": !aborted_ids.is_empty(),
                "runIds": aborted_ids,
            }),
        ))
        .unwrap(),
    );
}

/// Handle a "chat.history" request.
/// Matches TypeScript chat.history handler.
pub async fn handle_chat_history(
    ctx: &MethodContext,
    req_id: &str,
    params: &serde_json::Value,
    tx: &mpsc::UnboundedSender<String>,
) {
    let session_key = params
        .get("sessionKey")
        .and_then(|v| v.as_str())
        .unwrap_or("default");

    let messages = ctx.chat_store.get_messages(session_key).await;

    let history: Vec<serde_json::Value> = messages
        .iter()
        .map(|m| {
            serde_json::json!({
                "role": m.role,
                "content": m.content,
            })
        })
        .collect();

    let _ = tx.send(
        serde_json::to_string(&ResponseFrame::success(
            req_id,
            json!({
                "messages": history,
                "count": history.len(),
            }),
        ))
        .unwrap(),
    );
}

/// Handle a "health" RPC request (WS method, not HTTP endpoint).
pub async fn handle_health_rpc(req_id: &str, tx: &mpsc::UnboundedSender<String>) {
    let _ = tx.send(
        serde_json::to_string(&ResponseFrame::success(
            req_id,
            json!({
                "ok": true,
                "version": version::VERSION,
                "protocol": version::PROTOCOL_VERSION,
            }),
        ))
        .unwrap(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn abort_registry_register_and_abort() {
        let registry = ChatAbortRegistry::default();
        let token = registry.register("run-1").await;
        assert!(!token.is_cancelled());

        let aborted = registry.abort("run-1").await;
        assert!(aborted);
        assert!(token.is_cancelled());
    }

    #[tokio::test]
    async fn abort_nonexistent_returns_false() {
        let registry = ChatAbortRegistry::default();
        assert!(!registry.abort("nonexistent").await);
    }

    #[tokio::test]
    async fn abort_for_session_clears_all() {
        let registry = ChatAbortRegistry::default();
        registry.register("r1").await;
        registry.register("r2").await;

        let ids = registry.abort_for_session("any").await;
        assert_eq!(ids.len(), 2);
    }
}
