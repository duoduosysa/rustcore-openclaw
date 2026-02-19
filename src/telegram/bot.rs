use std::sync::Arc;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

use crate::auto_reply::context::MsgContext;
use crate::auto_reply::dispatch::{DispatchContext, dispatch_inbound_message};
use crate::auto_reply::sanitize::DedupeCache;
use crate::channels::plugin::{ChannelPlugin, ChannelStatus};
use crate::hooks::loader::HookRegistry;
use crate::llm::router::ProviderRouter;
use crate::logging::create_subsystem_logger;
use crate::server::agent_store::AgentStore;
use crate::server::chat_store::{ChatMessage, ChatSessionStore};
use crate::server::exec_approvals::ExecApprovalStore;
use crate::server::methods::ChatAbortRegistry;
use crate::telegram::api::TelegramApi;
use crate::telegram::config::TelegramConfig;
use crate::telegram::format::markdown_to_telegram_html;
use crate::telegram::parse::{is_command, parse_command, parse_update};

/// Telegram Bot lifecycle manager.
/// Matches TypeScript `telegram/bot.ts`.
pub struct TelegramBot {
    api: TelegramApi,
    config: TelegramConfig,
    chat_store: ChatSessionStore,
    abort_registry: ChatAbortRegistry,
    provider_router: Arc<ProviderRouter>,
    agent_store: AgentStore,
    dedupe: DedupeCache,
    hook_registry: HookRegistry,
    offset: Arc<RwLock<u64>>,
    cancel: CancellationToken,
    bot_username: Arc<RwLock<Option<String>>>,
}

impl ChannelPlugin for TelegramBot {
    fn id(&self) -> &str {
        "telegram"
    }
    fn label(&self) -> &str {
        "Telegram"
    }

    fn start(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(self.start())
    }

    fn stop(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async {
            self.stop();
            Ok(())
        })
    }

    fn status(&self) -> ChannelStatus {
        if self.cancel.is_cancelled() {
            ChannelStatus::Disconnected
        } else {
            ChannelStatus::Connected
        }
    }

    fn send_message(
        &self,
        chat_id: &str,
        text: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        let chat_id_num: i64 = chat_id.parse().unwrap_or(0);
        let text = text.to_string();
        let parse_mode = self.config.resolve_parse_mode().to_string();
        Box::pin(async move {
            self.api
                .send_message(chat_id_num, &text, Some(&parse_mode))
                .await?;
            Ok(())
        })
    }
}

impl TelegramBot {
    pub fn new(
        config: TelegramConfig,
        chat_store: ChatSessionStore,
        provider_router: Arc<ProviderRouter>,
    ) -> Result<Self, String> {
        let token = config
            .resolve_token()
            .ok_or("Telegram bot token not configured")?;
        let api = TelegramApi::new(&token);
        Ok(Self {
            api,
            config,
            chat_store,
            abort_registry: ChatAbortRegistry::default(),
            provider_router,
            agent_store: AgentStore::default(),
            dedupe: DedupeCache::default(),
            hook_registry: HookRegistry::from_config(None),
            offset: Arc::new(RwLock::new(0)),
            cancel: CancellationToken::new(),
            bot_username: Arc::new(RwLock::new(None)),
        })
    }

    /// Start the bot: verify token via getMe, then run long polling loop.
    pub async fn start(&self) -> Result<(), String> {
        let log = create_subsystem_logger("telegram/bot");

        // Verify bot token
        let me = self.api.get_me().await?;
        log.info(&format!(
            "Telegram bot started: @{} (id={})",
            me.username.as_deref().unwrap_or("?"),
            me.id
        ));
        *self.bot_username.write().await = me.username;

        // Long polling loop
        loop {
            tokio::select! {
                _ = self.cancel.cancelled() => {
                    log.info("Telegram bot stopping");
                    break;
                }
                result = self.poll_updates() => {
                    if let Err(e) = result {
                        log.error(&format!("poll error: {e}"));
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    }
                }
            }
        }
        Ok(())
    }

    /// Stop the bot.
    pub fn stop(&self) {
        self.cancel.cancel();
    }

    /// Poll for updates and process them.
    async fn poll_updates(&self) -> Result<(), String> {
        let offset = *self.offset.read().await;
        let updates = self.api.get_updates(offset, 30).await?;

        for update in &updates {
            // Update offset
            let new_offset = update.update_id as u64 + 1;
            let mut off = self.offset.write().await;
            if new_offset > *off {
                *off = new_offset;
            }
            drop(off);

            // Process the update
            if let Err(e) = self.handle_update(update).await {
                let log = create_subsystem_logger("telegram/bot");
                log.error(&format!("handle update error: {e}"));
            }
        }
        Ok(())
    }

    /// Handle a single update.
    async fn handle_update(&self, update: &crate::telegram::api::Update) -> Result<(), String> {
        let log = create_subsystem_logger("telegram/bot");
        let inbound = match parse_update(update) {
            Some(msg) => msg,
            None => return Ok(()), // Skip non-text messages
        };

        // Check allowlist
        if !self.config.is_user_allowed(&inbound.sender_id) {
            log.debug(&format!(
                "ignoring message from non-allowed user {}",
                inbound.sender_id
            ));
            return Ok(());
        }

        let chat_id = update.message.as_ref().map(|m| m.chat.id).unwrap_or(0);
        let session_key = inbound.session_key.clone();

        // Handle bot commands
        if is_command(&inbound.text) {
            if let Some((cmd, _args)) = parse_command(&inbound.text) {
                match cmd {
                    "start" => {
                        self.api.send_message(chat_id, "👋 Hello! I'm your OpenClaw AI assistant. Send me a message to start chatting.", Some("HTML")).await?;
                        return Ok(());
                    }
                    "help" => {
                        self.api.send_message(chat_id, "🤖 <b>OpenClaw Bot</b>\n\nJust send me a message and I'll reply using AI.\n\nCommands:\n/start - Start\n/help - Help\n/clear - Clear history\n/info - Bot info", Some("HTML")).await?;
                        return Ok(());
                    }
                    "clear" => {
                        self.chat_store.clear(&session_key).await;
                        self.api
                            .send_message(chat_id, "🗑️ Chat history cleared.", Some("HTML"))
                            .await?;
                        return Ok(());
                    }
                    "info" => {
                        let msg_count = self.chat_store.message_count(&session_key).await;
                        let info = format!(
                            "ℹ️ <b>Bot Info</b>\nVersion: {}\nSession: <code>{}</code>\nMessages: {}",
                            crate::version::VERSION,
                            session_key,
                            msg_count
                        );
                        self.api.send_message(chat_id, &info, Some("HTML")).await?;
                        return Ok(());
                    }
                    _ => {} // Unknown commands fall through to LLM
                }
            }
        }

        // 2.10: Route through dispatch pipeline instead of inline LLM call
        log.info(&format!(
            "dispatch session={session_key} user={}",
            inbound.sender_id
        ));

        let run_id = uuid::Uuid::new_v4().to_string();
        let mut ctx = MsgContext::from_webchat(
            &session_key,
            &inbound.text,
            &run_id,
            Some(&inbound.sender_id),
            inbound.sender_name.as_deref(),
        );
        ctx.provider = "telegram".to_string();
        ctx.surface = "telegram".to_string();
        ctx.originating_channel = "telegram".to_string();
        ctx.chat_type = inbound.chat_type.clone();

        let dispatch_ctx = DispatchContext {
            chat_store: self.chat_store.clone(),
            abort_registry: self.abort_registry.clone(),
            provider_router: self.provider_router.clone(),
            exec_approvals: ExecApprovalStore::default(),
            dedupe: self.dedupe.clone(),
            hook_registry: self.hook_registry.clone(),
            agent_store: self.agent_store.clone(),
            plugin_registry: None,
        };

        // Use a dummy ws_tx — Telegram doesn't use WebSocket events,
        // but dispatch needs it for event streaming. We discard events.
        let (ws_tx, mut _ws_rx) = tokio::sync::mpsc::unbounded_channel();
        let cancel = CancellationToken::new();

        let result = dispatch_inbound_message(&mut ctx, &dispatch_ctx, &ws_tx, cancel).await;

        let cleaned = result.response_text;

        // Send reply (convert Markdown to Telegram HTML, chunk if needed)
        let html = markdown_to_telegram_html(&cleaned);
        let chunks = chunk_telegram_message(&html, 4096);
        for chunk in &chunks {
            self.api
                .send_message(chat_id, chunk, Some(self.config.resolve_parse_mode()))
                .await?;
        }

        Ok(())
    }
}

/// Split a long message into chunks that fit Telegram's 4096 char limit.
/// Matches TypeScript `telegram/delivery.ts` chunking.
fn chunk_telegram_message(text: &str, max_len: usize) -> Vec<String> {
    if text.len() <= max_len {
        return vec![text.to_string()];
    }

    let mut chunks = Vec::new();
    let mut remaining = text;

    while !remaining.is_empty() {
        if remaining.len() <= max_len {
            chunks.push(remaining.to_string());
            break;
        }

        // Find a good split point (newline near max_len)
        let split_at = remaining[..max_len].rfind('\n').unwrap_or(max_len);

        chunks.push(remaining[..split_at].to_string());
        remaining = remaining[split_at..].trim_start_matches('\n');
    }

    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_short_message() {
        let chunks = chunk_telegram_message("Hello", 4096);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], "Hello");
    }

    #[test]
    fn chunk_long_message() {
        let text = "Line\n".repeat(2000); // ~10000 chars
        let chunks = chunk_telegram_message(&text, 4096);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(chunk.len() <= 4096);
        }
    }

    #[test]
    fn chunk_no_newlines() {
        let text = "a".repeat(5000);
        let chunks = chunk_telegram_message(&text, 4096);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].len(), 4096);
    }
}
