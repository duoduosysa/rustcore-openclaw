use serde::{Deserialize, Serialize};

/// A standardized inbound message from any channel.
/// Matches TypeScript `dispatchInboundMessage` in `src/auto-reply/dispatch.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboundMessage {
    pub channel: String,
    pub sender_id: String,
    pub chat_type: String, // "direct" | "group"
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to_message_id: Option<String>,
    pub session_key: String,
}

/// Resolve a session key from channel, chat type, and sender ID.
/// Format: `channel/chat_type/sender_id` for direct, `channel/group/chat_id` for groups.
/// Matches TypeScript `resolveSessionKey` in `src/routing/session-key.ts`.
pub fn resolve_session_key(channel: &str, chat_type: &str, identifier: &str) -> String {
    format!("{channel}/{chat_type}/{identifier}")
}

/// Build an InboundMessage from raw channel data.
pub fn build_inbound_message(
    channel: &str,
    sender_id: &str,
    chat_type: &str,
    text: &str,
    chat_id: Option<&str>,
    sender_name: Option<&str>,
) -> InboundMessage {
    let identifier = if chat_type == "group" {
        chat_id.unwrap_or(sender_id)
    } else {
        sender_id
    };

    InboundMessage {
        channel: channel.to_string(),
        sender_id: sender_id.to_string(),
        chat_type: chat_type.to_string(),
        text: text.to_string(),
        sender_name: sender_name.map(|s| s.to_string()),
        chat_id: chat_id.map(|s| s.to_string()),
        reply_to_message_id: None,
        session_key: resolve_session_key(channel, chat_type, identifier),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_key_direct() {
        let key = resolve_session_key("telegram", "direct", "12345");
        assert_eq!(key, "telegram/direct/12345");
    }

    #[test]
    fn session_key_group() {
        let key = resolve_session_key("discord", "group", "guild-123");
        assert_eq!(key, "discord/group/guild-123");
    }

    #[test]
    fn build_inbound_direct() {
        let msg = build_inbound_message("telegram", "user1", "direct", "Hello", None, Some("Alice"));
        assert_eq!(msg.channel, "telegram");
        assert_eq!(msg.session_key, "telegram/direct/user1");
        assert_eq!(msg.sender_name, Some("Alice".into()));
    }

    #[test]
    fn build_inbound_group() {
        let msg = build_inbound_message("discord", "user1", "group", "Hi all", Some("guild-1"), None);
        assert_eq!(msg.session_key, "discord/group/guild-1");
        assert_eq!(msg.chat_id, Some("guild-1".into()));
    }

    #[test]
    fn inbound_message_serde() {
        let msg = build_inbound_message("telegram", "123", "direct", "test", None, None);
        let json = serde_json::to_value(&msg).unwrap();
        assert_eq!(json["channel"], "telegram");
        assert_eq!(json["chatType"], "direct");
        assert_eq!(json["sessionKey"], "telegram/direct/123");
    }
}
