use serde::{Deserialize, Serialize};

/// Channel ID type matching TypeScript `ChannelId` in `src/channels/plugins/types.core.ts`.
/// Core channels from `CHAT_CHANNEL_ORDER` in `src/channels/registry.ts`.
pub type ChannelId = String;

/// Known core channel IDs matching TypeScript `CHAT_CHANNEL_ORDER`.
pub const CHAT_CHANNEL_ORDER: &[&str] = &[
    "telegram",
    "whatsapp",
    "discord",
    "slack",
    "signal",
    "line",
    "irc",
    "googlechat",
    "imessage",
];

/// Channel status. Matches TypeScript channel plugin lifecycle.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChannelStatus {
    Connected,
    Disconnected,
    Connecting,
    Error,
}

/// Inbound message from a channel.
/// Matches TypeScript `InboundMessage` in `src/channels/plugins/types.plugin.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboundMessage {
    pub from: String,
    pub text: String,
    pub chat_id: String,
    pub channel: String,
    pub thread_id: Option<String>,
    pub group_id: Option<String>,
    pub account_id: Option<String>,
    pub sender_name: Option<String>,
}

/// Probe result from a channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub ok: bool,
    pub channel: String,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

/// Channel plugin trait.
/// Each channel (Telegram, Discord, etc.) implements this.
/// Matches TypeScript `ChannelPlugin` in `src/channels/plugins/types.plugin.ts`.
pub trait ChannelPlugin: Send + Sync {
    /// Channel ID (e.g. "telegram", "discord").
    fn id(&self) -> &str;

    /// Human-readable label.
    fn label(&self) -> &str;

    /// Start the channel (begin listening for messages).
    fn start(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;

    /// Stop the channel.
    fn stop(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;

    /// Get current status.
    fn status(&self) -> ChannelStatus;

    /// Send a message to a chat via this channel.
    fn send_message(
        &self,
        chat_id: &str,
        text: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;

    /// Probe channel connectivity.
    /// Matches TS `probe()` in ChannelPlugin interface.
    fn probe(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ProbeResult> + Send + '_>> {
        let id = self.id().to_string();
        Box::pin(async move {
            ProbeResult {
                ok: true,
                channel: id,
                latency_ms: None,
                error: None,
            }
        })
    }

    /// Handle an inbound message from the channel.
    /// Matches TS `onMessage` callback in ChannelPlugin.
    fn on_message(
        &self,
        _msg: InboundMessage,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
        Box::pin(async {})
    }

    /// Called when the channel is ready (connected and authenticated).
    /// Matches TS `onReady` callback in ChannelPlugin.
    fn on_ready(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
        Box::pin(async {})
    }
}

/// Normalize a channel ID string (lowercase, trim, resolve aliases).
/// Matches TypeScript `normalizeChatChannelId` in `src/channels/registry.ts`.
pub fn normalize_channel_id(raw: &str) -> Option<String> {
    let key = raw.trim().to_lowercase();
    if key.is_empty() {
        return None;
    }

    // Check aliases
    let resolved = match key.as_str() {
        "imsg" => "imessage",
        "internet-relay-chat" => "irc",
        "google-chat" => "googlechat",
        _ => &key,
    };

    if CHAT_CHANNEL_ORDER.contains(&resolved) {
        Some(resolved.to_string())
    } else {
        // Allow extension channel IDs (any non-empty string)
        Some(resolved.to_string())
    }
}

/// Allowlist entry for channel routing.
/// Matches TypeScript `routing/allowlist.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllowlistEntry {
    pub channel: String,
    pub chat_id: String,
    pub allowed: bool,
}

/// Resolve whether a chat is allowed on a channel.
/// Matches TS `resolveAllowlist` in `src/routing/allowlist.ts`.
pub fn resolve_allowlist(allowlist: &[AllowlistEntry], channel: &str, chat_id: &str) -> bool {
    if allowlist.is_empty() {
        return true; // No allowlist = allow all
    }
    allowlist
        .iter()
        .any(|e| e.channel == channel && e.chat_id == chat_id && e.allowed)
}

/// Per-channel agent override.
/// Matches TypeScript `routing/agent-override.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelAgentOverride {
    pub channel: String,
    pub chat_id: Option<String>,
    pub agent_id: String,
}

/// Resolve agent override for a channel + chat.
/// Matches TS `resolveChannelAgentOverride` in `src/routing/agent-override.ts`.
pub fn resolve_agent_override(
    overrides: &[ChannelAgentOverride],
    channel: &str,
    chat_id: Option<&str>,
) -> Option<String> {
    // First try exact match (channel + chat_id)
    if let Some(cid) = chat_id {
        if let Some(entry) = overrides
            .iter()
            .find(|o| o.channel == channel && o.chat_id.as_deref() == Some(cid))
        {
            return Some(entry.agent_id.clone());
        }
    }
    // Then try channel-level override (no chat_id)
    overrides
        .iter()
        .find(|o| o.channel == channel && o.chat_id.is_none())
        .map(|o| o.agent_id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_channel_order_matches_ts() {
        // Must match TypeScript CHAT_CHANNEL_ORDER exactly
        assert_eq!(CHAT_CHANNEL_ORDER[0], "telegram");
        assert_eq!(CHAT_CHANNEL_ORDER[1], "whatsapp");
        assert_eq!(CHAT_CHANNEL_ORDER[2], "discord");
        assert_eq!(CHAT_CHANNEL_ORDER[3], "slack");
        assert_eq!(CHAT_CHANNEL_ORDER[4], "signal");
        assert!(CHAT_CHANNEL_ORDER.contains(&"imessage"));
    }

    #[test]
    fn normalize_channel_id_basic() {
        assert_eq!(normalize_channel_id("telegram"), Some("telegram".into()));
        assert_eq!(normalize_channel_id("DISCORD"), Some("discord".into()));
        assert_eq!(normalize_channel_id("  Slack  "), Some("slack".into()));
    }

    #[test]
    fn normalize_channel_id_aliases() {
        assert_eq!(normalize_channel_id("imsg"), Some("imessage".into()));
        assert_eq!(
            normalize_channel_id("google-chat"),
            Some("googlechat".into())
        );
    }

    #[test]
    fn normalize_channel_id_empty() {
        assert_eq!(normalize_channel_id(""), None);
        assert_eq!(normalize_channel_id("  "), None);
    }

    #[test]
    fn channel_status_serde() {
        assert_eq!(
            serde_json::to_string(&ChannelStatus::Connected).unwrap(),
            "\"connected\""
        );
        assert_eq!(
            serde_json::to_string(&ChannelStatus::Disconnected).unwrap(),
            "\"disconnected\""
        );
        assert_eq!(
            serde_json::to_string(&ChannelStatus::Error).unwrap(),
            "\"error\""
        );
    }
}
