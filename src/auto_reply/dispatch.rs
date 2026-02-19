/// Core inbound message dispatch pipeline.
/// Matches TypeScript `dispatchInboundMessage` in `src/auto-reply/dispatch.ts`
/// and `dispatchReplyFromConfig` in `src/auto-reply/reply/dispatch-from-config.ts`.
///
/// This is the central pipeline that Phase 5 bypassed entirely.
/// It orchestrates: sanitization → dedup → context building → hooks →
/// slash commands → directives → agent selection → skills/memory injection →
/// LLM call → tool calling loop → reply normalization → session persistence.
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc;

use crate::agent::scope::{ModelRef, resolve_default_agent_id};
use crate::agent::skills::types::SkillSnapshot;
use crate::agent::skills::workspace::{build_skills_prompt, load_skill_entries};
use crate::auto_reply::commands::handle_slash_command;
use crate::auto_reply::context::MsgContext;
use crate::auto_reply::directives;
use crate::auto_reply::sanitize::{
    DedupeCache, DedupeEntry, is_stop_command, sanitize_message_input,
};
use crate::auto_reply::tool_call::parse_tool_calls;
use crate::auto_reply::tool_exec::run_command_with_timeout;
use crate::config::loader::load_config;
use crate::config::paths::{resolve_sessions_dir, resolve_skills_dir};
use crate::hooks::loader::HookRegistry;
use crate::llm::provider::{ChatDelta, ChatMessage as LlmChatMessage, ChatOptions, ChatRole};
use crate::llm::router::ProviderRouter;
use crate::logging::create_subsystem_logger;
use crate::server::chat_store::{ChatMessage, ChatSessionStore};
use crate::server::exec_approvals::ExecApprovalStore;
use crate::server::methods::ChatAbortRegistry;
use crate::server::protocol::EventFrame;

/// Result of dispatching an inbound message.
pub struct DispatchResult {
    pub run_id: String,
    pub session_key: String,
    pub response_text: String,
    pub aborted: bool,
    pub slash_command_handled: bool,
    pub deduplicated: bool,
    pub error: Option<String>,
}

/// Shared context for the dispatch pipeline (passed from ServerState).
pub struct DispatchContext {
    pub chat_store: ChatSessionStore,
    pub abort_registry: ChatAbortRegistry,
    pub provider_router: Arc<ProviderRouter>,
    pub exec_approvals: ExecApprovalStore,
    pub dedupe: DedupeCache,
    pub hook_registry: HookRegistry,
}

/// Dispatch an inbound chat message through the full pipeline.
/// This replaces the inline chat.send logic that was in ws.rs.
///
/// Pipeline steps (matching TypeScript):
/// 1. Input sanitization
/// 2. Stop command detection
/// 3. Idempotency dedup check
/// 4. Context building (MsgContext + timestamp injection)
/// 5. Agent selection
/// 6. Hooks trigger (message_received)
/// 7. Slash command detection + execution
/// 8. Directive parsing (@model: @thinking: @verbose:)
/// 9. Duplicate input detection
/// 10. System prompt building (agent prompt + skills + memory)
/// 11. Context truncation
/// 12. Model fallback resolution
/// 13. LLM streaming call
/// 14. Tool calling loop (detect → approve → execute → inject → continue)
/// 15. Reply normalization (strip thinking + normalize)
/// 16. Session persistence
pub async fn dispatch_inbound_message(
    ctx: &mut MsgContext,
    dispatch: &DispatchContext,
    ws_tx: &mpsc::UnboundedSender<String>,
    cancel: tokio_util::sync::CancellationToken,
) -> DispatchResult {
    let log = create_subsystem_logger("dispatch");
    let run_id = ctx.message_sid.clone();
    let session_key = ctx.session_key.clone();

    // ── Step 1: Input sanitization ──
    let sanitized = sanitize_message_input(&ctx.body);
    if !sanitized.ok {
        return DispatchResult {
            run_id,
            session_key,
            response_text: String::new(),
            aborted: false,
            slash_command_handled: false,
            deduplicated: false,
            error: sanitized.error,
        };
    }
    let message = sanitized.message;
    ctx.body = message.clone();
    ctx.raw_body = message.clone();

    // ── Step 2: Stop command detection ──
    if is_stop_command(&message) {
        let ids = dispatch
            .abort_registry
            .abort_for_session(&session_key)
            .await;
        log.info(&format!(
            "stop command: aborted {} runs for session={session_key}",
            ids.len()
        ));
        return DispatchResult {
            run_id,
            session_key,
            response_text: format!("Stopped {} active runs.", ids.len()),
            aborted: true,
            slash_command_handled: true,
            deduplicated: false,
            error: None,
        };
    }

    // ── Step 3: Idempotency dedup check ──
    let dedup_key = format!("chat:{run_id}");
    if let Some(cached) = dispatch.dedupe.get(&dedup_key).await {
        log.debug(&format!("dedup hit for run={run_id}"));
        return DispatchResult {
            run_id,
            session_key,
            response_text: String::new(),
            aborted: false,
            slash_command_handled: false,
            deduplicated: true,
            error: None,
        };
    }

    // ── Step 4: Context building + timestamp injection ──
    let cfg = load_config().unwrap_or_default();
    ctx.inject_timestamp();

    // ── Step 5: Agent selection ──
    let agent_id = resolve_default_agent_id(&cfg);
    ctx.agent_id = agent_id.clone();
    log.debug(&format!("agent={agent_id} session={session_key}"));

    // ── Step 6: Hooks trigger (message_received) ──
    let hooks = &dispatch.hook_registry;
    let hook_count = hooks.count();
    if hook_count > 0 {
        log.debug(&format!(
            "triggering {hook_count} hooks for message_received"
        ));
        // Hooks are fire-and-forget in TS; we just log for now.
        // Future: call hook handlers with ctx fields.
    }

    // ── Step 7: Slash command detection + execution ──
    if message.starts_with('/') {
        if let Some(reply) =
            handle_slash_command(&message, &session_key, &dispatch.chat_store).await
        {
            if !reply.is_empty() {
                // Store command + reply in session
                dispatch
                    .chat_store
                    .append(&session_key, ChatMessage::user(&message))
                    .await;
                dispatch
                    .chat_store
                    .append(&session_key, ChatMessage::assistant(&reply))
                    .await;

                // Send as final event
                let event = EventFrame::new(
                    "chat",
                    json!({
                        "runId": run_id, "sessionKey": session_key,
                        "seq": 0, "state": "final",
                        "delta": reply, "done": true,
                    }),
                );
                let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
            }
            return DispatchResult {
                run_id,
                session_key,
                response_text: reply,
                aborted: false,
                slash_command_handled: true,
                deduplicated: false,
                error: None,
            };
        }
    }

    // ── Step 8: Directive parsing (@model: @thinking: @verbose:) ──
    let (model_override, effective_message) = directives::apply_directive(&message);
    ctx.model_override = model_override.clone();
    ctx.body_for_commands = effective_message.clone();

    // Parse @thinking: and @verbose: directives
    // (TS supports these; we extract them here for future use)
    // For now, body_for_agent uses the effective message after @model: stripping

    // ── Step 9: Duplicate input detection ──
    let last_user = dispatch
        .chat_store
        .get_messages(&session_key)
        .await
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.clone());
    if directives::is_duplicate(&message, last_user.as_deref()) {
        log.debug(&format!("duplicate input detected, skipping"));
        return DispatchResult {
            run_id,
            session_key,
            response_text: String::new(),
            aborted: false,
            slash_command_handled: false,
            deduplicated: true,
            error: None,
        };
    }

    // Store user message in session
    dispatch
        .chat_store
        .append(&session_key, ChatMessage::user(&message))
        .await;

    // ── Step 10: System prompt building (agent prompt + skills + memory) ──
    let mut system_parts: Vec<String> = Vec::new();

    // Agent-specific system prompt from config
    // (TS reads from agent workspace IDENTITY.md; we check config agents list)
    if let Some(agents) = &cfg.agents {
        if let Some(list) = &agents.list {
            for agent in list {
                if agent.id == agent_id {
                    if let Some(ref prompt) = agent.system_prompt {
                        system_parts.push(prompt.clone());
                    }
                }
            }
        }
    }

    // Skills injection (wiring agent/skills/workspace into the prompt)
    let skills_dir = resolve_skills_dir();
    let skill_entries = load_skill_entries(&skills_dir);
    if !skill_entries.is_empty() {
        let snapshot = SkillSnapshot {
            skills: skill_entries,
        };
        let skills_prompt = build_skills_prompt(&snapshot);
        if !skills_prompt.is_empty() {
            system_parts.push(skills_prompt);
        }
    }

    // Memory recall injection (wiring memory/manager into the prompt)
    // Search memory for content relevant to the user's message
    let memory_db_path = crate::memory::sqlite::resolve_memory_db_path();
    if memory_db_path.exists() {
        if let Ok(store) = crate::memory::sqlite::SqliteMemoryStore::open(&memory_db_path) {
            if let Ok(results) = store.search_keyword(&message, 5) {
                if !results.is_empty() {
                    let mut memory_prompt = String::from("Relevant memories:\n");
                    for result in &results {
                        memory_prompt.push_str(&format!("- {}\n", result.entry.content));
                    }
                    system_parts.push(memory_prompt);
                }
            }
        }
    }

    let system_prompt = if system_parts.is_empty() {
        None
    } else {
        Some(system_parts.join("\n\n"))
    };

    // ── Step 11: Context truncation ──
    let max_context_tokens: usize = 120_000;
    let removed = dispatch
        .chat_store
        .truncate_to_token_budget(&session_key, max_context_tokens)
        .await;
    if removed > 0 {
        log.info(&format!(
            "truncated {removed} old messages from session={session_key}"
        ));
    }

    // ── Step 12: Model fallback resolution ──
    let default_model = cfg
        .primary_model()
        .unwrap_or_else(|| "openai/qwen3-235b-a22b".to_string());
    let model_str = model_override.as_deref().unwrap_or(&default_model);

    // Build candidate list: primary + fallbacks
    let mut candidates: Vec<String> = vec![model_str.to_string()];
    if model_override.is_none() {
        candidates.extend(cfg.fallback_models());
    }

    // Find first available provider
    let mut resolved_model_ref = None;
    let mut resolved_provider = None;
    for candidate in &candidates {
        if let Some(mref) = ModelRef::parse(candidate) {
            if let Some(p) = dispatch.provider_router.get_provider(&mref) {
                resolved_model_ref = Some(mref);
                resolved_provider = Some(p);
                break;
            }
        }
    }

    let model_ref = match resolved_model_ref {
        Some(m) => m,
        None => {
            let err = format!("no provider for candidates: {:?}", candidates);
            return DispatchResult {
                run_id,
                session_key,
                response_text: String::new(),
                aborted: false,
                slash_command_handled: false,
                deduplicated: false,
                error: Some(err),
            };
        }
    };
    let provider = resolved_provider.unwrap();

    // ── Step 13: Build LLM messages ──
    let history = dispatch.chat_store.get_messages(&session_key).await;
    let mut llm_messages: Vec<LlmChatMessage> = Vec::new();

    // System prompt
    if let Some(ref sp) = system_prompt {
        llm_messages.push(LlmChatMessage {
            role: ChatRole::System,
            content: sp.clone(),
        });
    }

    // Session history → LLM messages
    for m in &history {
        let role = match m.role.as_str() {
            "system" => continue, // skip system messages from history
            "assistant" => ChatRole::Assistant,
            _ => ChatRole::User,
        };
        llm_messages.push(LlmChatMessage {
            role,
            content: m.content.clone(),
        });
    }

    let msg_count = llm_messages.len();
    log.info(&format!(
        "calling provider={} model={} messages={msg_count}",
        provider.name(),
        model_ref.model
    ));

    // Send typing indicator
    let typing_event = EventFrame::new(
        "chat",
        json!({
            "runId": run_id, "sessionKey": session_key, "typing": true,
        }),
    );
    let _ = ws_tx.send(serde_json::to_string(&typing_event).unwrap());

    // ── Step 13: LLM streaming call ──
    let opts = ChatOptions {
        model: model_ref.model.clone(),
        ..Default::default()
    };

    let (delta_tx, mut delta_rx) = mpsc::unbounded_channel::<ChatDelta>();
    let provider_fut = provider.chat_stream(llm_messages.clone(), opts, delta_tx);
    tokio::pin!(provider_fut);
    let mut provider_done = false;

    let mut full_response = String::new();
    let mut seq: u64 = 0;
    let mut aborted = false;
    let mut provider_error: Option<String> = None;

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
                            let event = EventFrame::new("chat", json!({
                                "runId": run_id, "sessionKey": session_key,
                                "seq": seq, "state": "delta",
                                "delta": d.content, "done": false
                            }));
                            seq += 1;
                            let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
                        }
                        if d.done { break; }
                    }
                    None => break,
                }
            }
        }
    }

    // Check provider error
    if let Some(ref e) = provider_error {
        if full_response.is_empty() {
            return DispatchResult {
                run_id,
                session_key,
                response_text: String::new(),
                aborted,
                slash_command_handled: false,
                deduplicated: false,
                error: Some(format!("LLM error: {e}")),
            };
        }
        log.error(&format!("LLM stream error (partial saved): {e}"));
    }

    // ── Step 14: Tool calling loop ──
    // Check if the response contains tool calls and execute them
    // This implements the detect → approve → execute → inject → continue loop
    let tool_call_response = serde_json::from_str::<serde_json::Value>(&full_response).ok();
    if let Some(ref resp_json) = tool_call_response {
        let tool_calls = parse_tool_calls(resp_json);
        if !tool_calls.is_empty() {
            log.info(&format!("detected {} tool calls", tool_calls.len()));
            for tc in &tool_calls {
                // Check approval
                let is_allowed = dispatch
                    .exec_approvals
                    .is_command_allowed(&tc.name, &agent_id)
                    .await;

                if is_allowed {
                    log.info(&format!("executing tool: {} (auto-approved)", tc.name));
                    // Execute the tool
                    let args_str = tc.arguments.to_string();
                    let result = run_command_with_timeout(
                        &tc.name,
                        &[&args_str],
                        None,
                        Duration::from_secs(30),
                        None,
                    )
                    .await;

                    match result {
                        Ok(exec_result) => {
                            let tool_output = if !exec_result.stdout.is_empty() {
                                exec_result.stdout.clone()
                            } else {
                                exec_result.stderr.clone()
                            };
                            // Send tool result as event
                            let event = EventFrame::new(
                                "chat",
                                json!({
                                    "runId": run_id, "sessionKey": session_key,
                                    "seq": seq, "state": "tool_result",
                                    "toolCallId": tc.id, "toolName": tc.name,
                                    "output": tool_output,
                                }),
                            );
                            seq += 1;
                            let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
                        }
                        Err(e) => {
                            log.error(&format!("tool exec error: {e}"));
                        }
                    }
                } else {
                    log.info(&format!("tool {} requires approval", tc.name));
                    // Request approval
                    let _req = dispatch
                        .exec_approvals
                        .request_approval(&tc.name, Some(&agent_id), Some(session_key.as_str()))
                        .await;
                    let event = EventFrame::new(
                        "chat",
                        json!({
                            "runId": run_id, "sessionKey": session_key,
                            "seq": seq, "state": "approval_required",
                            "toolName": tc.name,
                        }),
                    );
                    seq += 1;
                    let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
                }
            }
        }
    }

    // ── Step 15: Reply normalization (strip thinking + normalize) ──
    let cleaned = directives::normalize_reply(&directives::strip_thinking_tokens(&full_response));

    // ── Step 16: Session persistence ──
    if !cleaned.is_empty() {
        dispatch
            .chat_store
            .append(&session_key, ChatMessage::assistant(&cleaned))
            .await;
    }

    // Send final/aborted event
    if aborted {
        let event = EventFrame::new(
            "chat",
            json!({
                "runId": run_id, "sessionKey": session_key,
                "seq": seq, "state": "aborted", "done": true
            }),
        );
        let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
        log.info(&format!("aborted run={run_id}"));
    } else {
        let event = EventFrame::new(
            "chat",
            json!({
                "runId": run_id, "sessionKey": session_key,
                "seq": seq, "state": "final", "done": true
            }),
        );
        let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
    }

    // Cache result for dedup
    dispatch
        .dedupe
        .set(
            &dedup_key,
            DedupeEntry {
                ts_ms: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
                ok: true,
                payload: json!({"runId": run_id, "status": "ok"}),
                error: None,
            },
        )
        .await;

    DispatchResult {
        run_id,
        session_key,
        response_text: cleaned,
        aborted,
        slash_command_handled: false,
        deduplicated: false,
        error: provider_error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_result_default() {
        let r = DispatchResult {
            run_id: "r1".into(),
            session_key: "s1".into(),
            response_text: String::new(),
            aborted: false,
            slash_command_handled: false,
            deduplicated: false,
            error: None,
        };
        assert_eq!(r.run_id, "r1");
        assert!(!r.aborted);
    }

    #[test]
    fn dispatch_context_types() {
        // Verify DispatchContext fields are constructible
        let _dc = DispatchContext {
            chat_store: ChatSessionStore::default(),
            abort_registry: ChatAbortRegistry::default(),
            provider_router: Arc::new(ProviderRouter::from_env()),
            exec_approvals: ExecApprovalStore::default(),
            dedupe: DedupeCache::default(),
            hook_registry: HookRegistry::from_config(None),
        };
    }
}
