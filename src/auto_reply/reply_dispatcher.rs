/// Reply dispatcher — manages chunked delivery, tool results, and final replies.
/// Matches TypeScript `createReplyDispatcher` in `src/auto-reply/reply/reply-dispatcher.ts`.
///
/// The dispatcher queues reply parts and delivers them in order:
/// - Block replies (streaming chunks)
/// - Tool results (from tool calling)
/// - Final reply (complete response)
///
/// It also handles chunking for channel-specific limits (e.g. Telegram 4096 chars).

use tokio::sync::mpsc;

/// A reply payload that can be dispatched.
#[derive(Debug, Clone)]
pub struct ReplyPayload {
    pub text: Option<String>,
    pub media_url: Option<String>,
    pub audio_as_voice: Option<bool>,
}

/// The kind of reply dispatch.
#[derive(Debug, Clone, PartialEq)]
pub enum DispatchKind {
    Block,
    ToolResult,
    Final,
}

/// Queued counts for each dispatch kind.
#[derive(Debug, Clone, Default)]
pub struct QueuedCounts {
    pub block: usize,
    pub tool_result: usize,
    pub r#final: usize,
}

/// Reply dispatcher manages the delivery pipeline.
/// Matches TypeScript `ReplyDispatcher` interface.
pub struct ReplyDispatcher {
    tx: mpsc::UnboundedSender<(DispatchKind, ReplyPayload)>,
    counts: QueuedCounts,
    completed: bool,
}

impl ReplyDispatcher {
    /// Create a new dispatcher with a channel for receiving dispatched replies.
    pub fn new() -> (Self, mpsc::UnboundedReceiver<(DispatchKind, ReplyPayload)>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (
            Self {
                tx,
                counts: QueuedCounts::default(),
                completed: false,
            },
            rx,
        )
    }

    /// Send a block (streaming chunk) reply.
    pub fn send_block_reply(&mut self, payload: ReplyPayload) -> bool {
        self.counts.block += 1;
        self.tx.send((DispatchKind::Block, payload)).is_ok()
    }

    /// Send a tool result reply.
    pub fn send_tool_result(&mut self, payload: ReplyPayload) -> bool {
        self.counts.tool_result += 1;
        self.tx.send((DispatchKind::ToolResult, payload)).is_ok()
    }

    /// Send the final reply.
    pub fn send_final_reply(&mut self, payload: ReplyPayload) -> bool {
        self.counts.r#final += 1;
        self.tx.send((DispatchKind::Final, payload)).is_ok()
    }

    /// Mark the dispatcher as complete (no more replies will be sent).
    pub fn mark_complete(&mut self) {
        self.completed = true;
    }

    /// Check if dispatcher is complete.
    pub fn is_complete(&self) -> bool {
        self.completed
    }

    /// Get queued counts.
    pub fn get_queued_counts(&self) -> QueuedCounts {
        self.counts.clone()
    }
}

/// Chunk a long text into parts that fit within a channel's message limit.
/// Matches TypeScript `chunkMessage` in `src/telegram/delivery.ts`.
pub fn chunk_text(text: &str, max_chars: usize) -> Vec<String> {
    if text.len() <= max_chars {
        return vec![text.to_string()];
    }

    let mut chunks = Vec::new();
    let mut remaining = text;

    while !remaining.is_empty() {
        if remaining.len() <= max_chars {
            chunks.push(remaining.to_string());
            break;
        }

        // Try to split at a paragraph break
        let search_range = &remaining[..max_chars];
        let split_pos = search_range.rfind("\n\n")
            .or_else(|| search_range.rfind('\n'))
            .or_else(|| search_range.rfind(". "))
            .or_else(|| search_range.rfind(' '))
            .unwrap_or(max_chars);

        let (chunk, rest) = remaining.split_at(split_pos);
        chunks.push(chunk.trim().to_string());
        remaining = rest.trim_start_matches('\n').trim_start();
    }

    chunks.into_iter().filter(|c| !c.is_empty()).collect()
}

/// Channel-specific message size limits.
pub fn channel_max_chars(channel: &str) -> usize {
    match channel {
        "telegram" => 4096,
        "discord" => 2000,
        "slack" => 40000,
        "signal" => 60000,
        "whatsapp" => 65536,
        _ => 100_000, // internal/web: effectively unlimited
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatcher_basic_flow() {
        let (mut dispatcher, mut rx) = ReplyDispatcher::new();

        dispatcher.send_block_reply(ReplyPayload {
            text: Some("chunk 1".into()),
            media_url: None,
            audio_as_voice: None,
        });
        dispatcher.send_final_reply(ReplyPayload {
            text: Some("done".into()),
            media_url: None,
            audio_as_voice: None,
        });
        dispatcher.mark_complete();

        let counts = dispatcher.get_queued_counts();
        assert_eq!(counts.block, 1);
        assert_eq!(counts.r#final, 1);
        assert!(dispatcher.is_complete());

        // Receive
        let (kind1, payload1) = rx.try_recv().unwrap();
        assert_eq!(kind1, DispatchKind::Block);
        assert_eq!(payload1.text.unwrap(), "chunk 1");

        let (kind2, payload2) = rx.try_recv().unwrap();
        assert_eq!(kind2, DispatchKind::Final);
        assert_eq!(payload2.text.unwrap(), "done");
    }

    #[test]
    fn chunk_short_text() {
        let chunks = chunk_text("Hello world", 4096);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], "Hello world");
    }

    #[test]
    fn chunk_long_text() {
        let text = "a".repeat(5000);
        let chunks = chunk_text(&text, 4096);
        assert!(chunks.len() >= 2);
        for chunk in &chunks {
            assert!(chunk.len() <= 4096);
        }
    }

    #[test]
    fn chunk_at_paragraph_break() {
        let text = format!("{}\n\n{}", "a".repeat(100), "b".repeat(100));
        let chunks = chunk_text(&text, 150);
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].starts_with('a'));
        assert!(chunks[1].starts_with('b'));
    }

    #[test]
    fn channel_limits() {
        assert_eq!(channel_max_chars("telegram"), 4096);
        assert_eq!(channel_max_chars("discord"), 2000);
        assert!(channel_max_chars("internal") > 10000);
    }
}
