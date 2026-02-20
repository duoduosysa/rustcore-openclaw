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

use crate::agent::scope::{ModelRef, resolve_agent_id_for_session, resolve_default_agent_id};
use crate::agent::skills::types::SkillSnapshot;
use crate::agent::skills::workspace::{build_skills_prompt, load_skill_entries};
use crate::auto_reply::attachments::{normalize_attachments, parse_message_with_attachments};
use crate::auto_reply::commands::handle_slash_command;
use crate::auto_reply::context::MsgContext;
use crate::auto_reply::directives;
use crate::auto_reply::reply_dispatcher::{
    ReplyDispatcher, ReplyPayload, channel_max_chars, chunk_text,
};
use crate::auto_reply::sanitize::{
    DedupeCache, DedupeEntry, SendPolicy, is_stop_command, resolve_agent_timeout_ms,
    resolve_send_policy, sanitize_message_input, validate_chat_send_params,
};
use crate::auto_reply::tool_call::parse_tool_calls;
use crate::auto_reply::tool_exec::run_command_with_timeout;
use crate::auto_reply::tools;
use crate::auto_reply::tools::common::ToolExecContext;
use crate::auto_reply::tts::{maybe_apply_tts, resolve_tts_config};
use crate::auto_reply::web_search::{
    format_search_results, is_web_search_enabled, resolve_web_search_config, search_web,
    web_search_tool_definition,
};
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
    pub agent_store: crate::server::agent_store::AgentStore,
    pub plugin_registry: Option<crate::server::plugin_registry::PluginRegistry>,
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

    // ── Step 1b: Send policy check ──
    let cfg = load_config().unwrap_or_default();
    // 4.6.7: Check channel allowlist before processing
    let allowlist = cfg.channel_allowlist();
    if !allowlist.is_empty()
        && !crate::channels::plugin::resolve_allowlist(&allowlist, &ctx.surface, &session_key)
    {
        return DispatchResult {
            run_id,
            session_key,
            response_text: String::new(),
            aborted: false,
            slash_command_handled: false,
            deduplicated: false,
            error: Some("blocked by channel allowlist".to_string()),
        };
    }

    let send_policy = resolve_send_policy(&cfg, &session_key, None, None, None);
    if send_policy == SendPolicy::Deny {
        return DispatchResult {
            run_id,
            session_key,
            response_text: String::new(),
            aborted: false,
            slash_command_handled: false,
            deduplicated: false,
            error: Some("send blocked by session policy".to_string()),
        };
    }

    // ── Step 1c: Timeout resolution ──
    let timeout_ms = resolve_agent_timeout_ms(&cfg, None, None, None);
    log.debug(&format!("agent timeout: {timeout_ms}ms"));

    // ── Step 1d: Attachment parsing ──
    if !ctx.attachments.is_empty() {
        match parse_message_with_attachments(&message, &ctx.attachments, 5_000_000) {
            Ok((updated_msg, images)) => {
                ctx.body_for_agent = updated_msg;
                ctx.images = images;
            }
            Err(e) => {
                return DispatchResult {
                    run_id,
                    session_key,
                    response_text: String::new(),
                    aborted: false,
                    slash_command_handled: false,
                    deduplicated: false,
                    error: Some(format!("attachment error: {e}")),
                };
            }
        }
    }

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
    // 2.6: Read timezone from config for timestamp injection
    let tz = cfg
        .agents
        .as_ref()
        .and_then(|a| a.defaults.as_ref())
        .and_then(|d| d.timezone.as_deref());
    ctx.inject_timestamp_with_tz(tz);

    // ── Step 5: Agent selection (per-session/per-channel override) ──
    // 2.7: Check session-level and channel-level agent overrides before default
    let session_agent = dispatch
        .chat_store
        .get_session_meta(&session_key, "agent_id")
        .await;
    // 4.6.8: Resolve per-channel agent override from config
    let channel_agent: Option<String> = {
        let overrides = cfg.channel_agent_overrides();
        crate::channels::plugin::resolve_agent_override(
            &overrides,
            &ctx.surface,
            Some(&session_key),
        )
    };
    let agent_id =
        resolve_agent_id_for_session(&cfg, session_agent.as_deref(), channel_agent.as_deref());
    ctx.agent_id = agent_id.clone();
    log.debug(&format!("agent={agent_id} session={session_key}"));

    // ── Step 6: Hooks trigger (message_received) ──
    // Matches TS internal hook: triggerInternalHook({ type: 'message', action: 'received' })
    {
        use crate::hooks::loader::{HookEventType, InternalHookEvent};
        let hook_event = InternalHookEvent::new(HookEventType::Message, "received", &session_key)
            .with_context(json!({
                "message": message,
                "agentId": ctx.agent_id,
                "surface": ctx.surface,
            }));
        dispatch.hook_registry.trigger_hook(hook_event).await;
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
    let dir_flags = directives::parse_all_directives(&message);
    let model_override = dir_flags.model_override.clone();
    let effective_message = dir_flags.effective_message.clone();
    ctx.model_override = model_override.clone();
    ctx.body_for_commands = effective_message.clone();
    let show_thinking = dir_flags.thinking.unwrap_or(false);
    let verbose_mode = dir_flags.verbose.unwrap_or(false);
    if show_thinking {
        log.debug("@thinking:on directive active");
    }
    if verbose_mode {
        log.debug("@verbose:on directive active");
    }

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

    // Workspace prompt files (AGENTS.md, SOUL.md, IDENTITY.md, USER.md, TOOLS.md)
    // Matches TypeScript agent workspace prompt injection.
    // Per-agent workspace: agent_id "research" → workspace-research/
    let workspace_override = cfg
        .agents
        .as_ref()
        .and_then(|a| a.defaults.as_ref())
        .and_then(|d| d.workspace.as_deref());
    let workspace_dir =
        crate::workspace::resolve_agent_workspace_dir(workspace_override, &agent_id);
    let workspace_files = crate::workspace::read_prompt_files(&workspace_dir);
    for (name, content) in &workspace_files {
        system_parts.push(format!("<!-- {name} -->\n{content}"));
    }

    // Agent-specific system prompt from config (overrides/supplements workspace files)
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
    // Per-agent skills: use workspace_dir/skills/ (already resolved per agent)
    let skills_dir = workspace_dir.join("skills");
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

    // ── Build tool registry (matches TS createOpenClawTools) ──
    let tool_ctx = tools::ToolContext {
        config: cfg.clone(),
        chat_store: dispatch.chat_store.clone(),
        agent_store: dispatch.agent_store.clone(),
        agent_session_key: Some(session_key.clone()),
    };
    let registered_tools = tools::create_openclaw_tools(&tool_ctx);
    let tool_map = tools::build_tool_map(&registered_tools);

    // Add tool descriptions to system prompt (matches TS behavior)
    let tools_prompt = tools::build_tools_system_prompt(&registered_tools);
    if !tools_prompt.is_empty() {
        system_parts.push(tools_prompt);
    }
    if is_web_search_enabled(&cfg) {
        system_parts.push(
            "You also have access to a `web_search` tool for current events, news, \
             weather, prices, or anything requiring up-to-date information."
                .to_string(),
        );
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
            images: vec![],
        });
    }

    // Session history → LLM messages
    // TS behavior: the last user message uses bodyForAgent (with timestamp prefix),
    // while earlier messages use raw content from history (for display).
    let history_len = history.len();
    for (i, m) in history.iter().enumerate() {
        let role = match m.role.as_str() {
            "system" => continue,
            "assistant" => ChatRole::Assistant,
            _ => ChatRole::User,
        };
        // Replace the last user message with body_for_agent (has timestamp + attachments)
        let content = if i == history_len - 1 && m.role == "user" && !ctx.body_for_agent.is_empty()
        {
            ctx.body_for_agent.clone()
        } else {
            m.content.clone()
        };
        // 2.2: Attach images to the last user message for multi-modal LLM calls
        let images = if i == history_len - 1 && m.role == "user" && !ctx.images.is_empty() {
            ctx.images
                .iter()
                .map(|img| crate::llm::provider::ImagePart {
                    url: format!("data:{};base64,{}", img.mime_type, img.data),
                    mime_type: img.mime_type.clone(),
                })
                .collect()
        } else {
            vec![]
        };
        llm_messages.push(LlmChatMessage {
            role,
            content,
            images,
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

    // ── Step 13b: Build tools definition for LLM function calling ──
    let web_search_enabled = is_web_search_enabled(&cfg);
    let mut all_tool_defs = tools::build_tools_json(&registered_tools);
    if web_search_enabled {
        all_tool_defs.push(web_search_tool_definition());
    }
    let tools_defs = if all_tool_defs.is_empty() {
        None
    } else {
        Some(all_tool_defs)
    };

    // Build ToolExecContext for executing registered tools
    let tool_exec_ctx = ToolExecContext {
        chat_store: dispatch.chat_store.clone(),
        agent_store: dispatch.agent_store.clone(),
        config: cfg.clone(),
        session_key: session_key.clone(),
    };

    // ── Step 14: LLM streaming call (with tool calling re-loop) ──
    // Architecture matches TypeScript pi-agent-core:
    //   Stream → accumulate tool_calls from delta.tool_calls → execute → inject → re-call LLM
    let max_tool_rounds = 30; // Matches TS GLOBAL_CIRCUIT_BREAKER_THRESHOLD in tool-loop-detection.ts
    let mut full_response = String::new();
    let mut seq: u64 = 0;
    let mut aborted = false;
    let mut provider_error: Option<String> = None;
    let mut current_messages = llm_messages.clone();

    for tool_round in 0..=max_tool_rounds {
        // Round 0: pass tools so LLM can call them
        // Round 1+: keep tools available so LLM can chain calls (up to max_tool_rounds)
        let opts = ChatOptions {
            model: model_ref.model.clone(),
            tools: tools_defs.clone(),
            ..Default::default()
        };

        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel::<ChatDelta>();
        let provider_fut = provider.chat_stream(current_messages.clone(), opts, delta_tx);
        // 2.4: Wrap with timeout protection matching TS agent timeout
        let provider_fut = tokio::time::timeout(Duration::from_millis(timeout_ms), provider_fut);
        tokio::pin!(provider_fut);
        let mut provider_done = false;
        let mut round_text = String::new();

        // Accumulate tool_calls from streaming deltas (like TS accumulatedToolCalls)
        // OpenAI streams tool_calls across multiple chunks with the same index
        use std::collections::HashMap;
        let mut acc_tool_calls: HashMap<usize, (String, String, String)> = HashMap::new(); // index → (id, name, arguments)

        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    aborted = true;
                    break;
                }
                result = &mut provider_fut, if !provider_done => {
                    provider_done = true;
                    match result {
                        Err(_elapsed) => {
                            provider_error = Some(format!("LLM timeout after {}ms", timeout_ms));
                            log.warn(&format!("LLM call timed out after {}ms", timeout_ms));
                        }
                        Ok(Err(e)) => {
                            provider_error = Some(e.to_string());
                        }
                        Ok(Ok(())) => {}
                    }
                }
                delta = delta_rx.recv() => {
                    match delta {
                        Some(d) => {
                            // Accumulate text content
                            if !d.content.is_empty() {
                                round_text.push_str(&d.content);
                            }

                            // Accumulate tool_calls (streamed across chunks by index)
                            for tc in &d.tool_calls {
                                let entry = acc_tool_calls.entry(tc.index).or_insert_with(|| {
                                    (String::new(), String::new(), String::new())
                                });
                                if !tc.id.is_empty() { entry.0 = tc.id.clone(); }
                                if !tc.name.is_empty() { entry.1 = tc.name.clone(); }
                                entry.2.push_str(&tc.arguments); // arguments stream incrementally
                            }

                            // Stream text deltas to client (only when NOT a tool call round)
                            if !d.content.is_empty() && acc_tool_calls.is_empty() {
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

        if aborted {
            break;
        }

        if let Some(ref e) = provider_error {
            if round_text.is_empty() && full_response.is_empty() {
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
            break;
        }

        // ── Tool call detection (from accumulated streaming tool_calls) ──
        if acc_tool_calls.is_empty() {
            // No tool calls — round_text is the final response
            if tool_round > 0 && !round_text.is_empty() {
                full_response = round_text;
                let event = EventFrame::new(
                    "chat",
                    json!({
                        "runId": run_id, "sessionKey": session_key,
                        "seq": seq, "state": "delta",
                        "delta": full_response, "done": false
                    }),
                );
                seq += 1;
                let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
            } else if tool_round == 0 && full_response.is_empty() {
                full_response = round_text;
            }
            break;
        }

        // ── Execute ALL accumulated tool calls (generic dispatch) ──
        log.info(&format!(
            "detected {} tool call(s) in round {tool_round}",
            acc_tool_calls.len()
        ));

        let mut any_executed = false;
        for (_idx, (call_id, call_name, arguments)) in &acc_tool_calls {
            let args_json: serde_json::Value = serde_json::from_str(arguments).unwrap_or_default();

            log.info(&format!("tool call: {call_name}(args={arguments})"));

            // Send tool_call indicator to client
            let event = EventFrame::new(
                "chat",
                json!({
                    "runId": run_id, "sessionKey": session_key,
                    "seq": seq, "state": "tool_call",
                    "toolName": call_name, "toolCallId": call_id,
                }),
            );
            seq += 1;
            let _ = ws_tx.send(serde_json::to_string(&event).unwrap());

            // Dispatch: web_search is special (uses Bocha API), others use tool registry
            let result_text = if call_name == "web_search" && web_search_enabled {
                let ws_config = resolve_web_search_config(&cfg);
                let query = args_json
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("search");
                if let Some(ref ws_cfg) = ws_config {
                    match search_web(query, ws_cfg).await {
                        Ok(sr) => {
                            log.info(&format!("web_search returned {} results", sr.results.len()));
                            format_search_results(&sr)
                        }
                        Err(e) => {
                            log.error(&format!("web_search failed: {e}"));
                            format!("Web search failed: {e}")
                        }
                    }
                } else {
                    "Web search not configured".to_string()
                }
            } else if let Some(tool) = tool_map.get(call_name.as_str()) {
                let result = tool.execute(args_json.clone(), &tool_exec_ctx).await;
                result.content
            } else if let Some(ref pr) = dispatch.plugin_registry {
                // 4.7.1: Fallback to plugin-registered tools
                match pr.execute_tool(call_name, args_json.clone()).await {
                    Some(result) => result.output.unwrap_or_else(|| {
                        result
                            .error
                            .unwrap_or_else(|| "plugin tool returned no output".to_string())
                    }),
                    None => format!("Unknown tool: {call_name}"),
                }
            } else {
                format!("Unknown tool: {call_name}")
            };

            // Inject tool call + result into conversation (matches TS pattern)
            current_messages.push(LlmChatMessage {
                role: ChatRole::Assistant,
                content: format!("[Calling {call_name}(...)]"),
                images: vec![],
            });
            current_messages.push(LlmChatMessage {
                role: ChatRole::User,
                content: format!(
                    "[Tool result from {call_name}]\n\n{result_text}\n\nPlease continue based on this tool result."
                ),
                images: vec![],
            });

            // Send tool_result event to client
            let event = EventFrame::new(
                "chat",
                json!({
                    "runId": run_id, "sessionKey": session_key,
                    "seq": seq, "state": "tool_result",
                    "toolName": call_name, "toolCallId": call_id,
                }),
            );
            seq += 1;
            let _ = ws_tx.send(serde_json::to_string(&event).unwrap());
            any_executed = true;
        }

        if !any_executed {
            // All tool calls were unknown — treat round_text as final
            if !round_text.is_empty() {
                full_response = round_text;
            }
            break;
        }
        // Continue loop → re-call LLM with tool results injected
    }

    // ── Step 15: Reply normalization (strip thinking + normalize) ──
    let cleaned = directives::normalize_reply(&directives::strip_thinking_tokens(&full_response));

    // ── Step 15b: TTS check (maybeApplyTtsToPayload) ──
    let tts_config = resolve_tts_config(&cfg);
    let tts_prefs_path = crate::auto_reply::tts::resolve_tts_prefs_path(&tts_config);
    let _should_tts = maybe_apply_tts(&cleaned, &tts_config, &tts_prefs_path, &ctx.surface);
    // If _should_tts is true, caller can invoke text_to_speech() async.
    // Currently TTS is off by default; provider implementations will enable it.

    // ── Step 15c: Chunked delivery via ReplyDispatcher ──
    let (mut dispatcher, _dispatcher_rx) = ReplyDispatcher::new();
    let max_chars = channel_max_chars(&ctx.surface);
    if !cleaned.is_empty() && cleaned.len() > max_chars {
        let chunks = chunk_text(&cleaned, max_chars);
        for chunk in &chunks {
            dispatcher.send_block_reply(ReplyPayload {
                text: Some(chunk.clone()),
                media_url: None,
                audio_as_voice: None,
            });
        }
    }
    dispatcher.send_final_reply(ReplyPayload {
        text: if cleaned.is_empty() {
            None
        } else {
            Some(cleaned.clone())
        },
        media_url: None,
        audio_as_voice: None,
    });
    dispatcher.mark_complete();
    // dispatcher.waitForIdle equivalent: mark_complete signals no more replies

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

    // ── Hook trigger: message replied ──
    // Matches TS: triggerInternalHook({ type: 'message', action: 'replied' })
    {
        use crate::hooks::loader::{HookEventType, InternalHookEvent};
        let hook_event = InternalHookEvent::new(HookEventType::Message, "replied", &session_key)
            .with_context(json!({
                "reply": cleaned,
                "agentId": ctx.agent_id,
                "aborted": aborted,
            }));
        dispatch.hook_registry.trigger_hook(hook_event).await;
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
            agent_store: crate::server::agent_store::AgentStore::default(),
            plugin_registry: None,
        };
    }
}
