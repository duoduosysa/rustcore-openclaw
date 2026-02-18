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

/// Channel plugin trait.
/// Each channel (Telegram, Discord, etc.) implements this.
/// Matches TypeScript `ChannelPlugin` in `src/channels/plugins/types.plugin.ts`.
pub trait ChannelPlugin: Send + Sync {
    /// Channel ID (e.g. "telegram", "discord").
    fn id(&self) -> &str;

    /// Human-readable label.
    fn label(&self) -> &str;

    /// Start the channel (begin listening for messages).
    fn start(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;

    /// Stop the channel.
    fn stop(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;

    /// Get current status.
    fn status(&self) -> ChannelStatus;

    /// Send a message to a chat via this channel.
    fn send_message(
        &self,
        chat_id: &str,
        text: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;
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
        assert_eq!(normalize_channel_id("google-chat"), Some("googlechat".into()));
    }

    #[test]
    fn normalize_channel_id_empty() {
        assert_eq!(normalize_channel_id(""), None);
        assert_eq!(normalize_channel_id("  "), None);
    }

    #[test]
    fn channel_status_serde() {
        assert_eq!(serde_json::to_string(&ChannelStatus::Connected).unwrap(), "\"connected\"");
        assert_eq!(serde_json::to_string(&ChannelStatus::Disconnected).unwrap(), "\"disconnected\"");
        assert_eq!(serde_json::to_string(&ChannelStatus::Error).unwrap(), "\"error\"");
    }
}
