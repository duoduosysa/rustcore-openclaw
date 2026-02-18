use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// Channel allowlist configuration.
/// Matches TypeScript allowlist logic in `src/channels/`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelAllowlist {
    /// Per-channel allowlists: channel_id -> set of allowed sender IDs.
    lists: HashMap<String, HashSet<String>>,
}

impl ChannelAllowlist {
    /// Check if a sender is allowed on a channel.
    /// Empty allowlist = allow all. Non-empty = only listed senders.
    pub fn is_allowed(&self, channel: &str, sender_id: &str) -> bool {
        match self.lists.get(channel) {
            None => true, // No allowlist configured = allow all
            Some(set) if set.is_empty() => true,
            Some(set) => set.contains(sender_id),
        }
    }

    /// Set the allowlist for a channel.
    pub fn set(&mut self, channel: &str, allowed: Vec<String>) {
        self.lists.insert(channel.to_string(), allowed.into_iter().collect());
    }

    /// Add a sender to a channel's allowlist.
    pub fn add(&mut self, channel: &str, sender_id: &str) {
        self.lists.entry(channel.to_string()).or_default().insert(sender_id.to_string());
    }

    /// Remove a sender from a channel's allowlist.
    pub fn remove(&mut self, channel: &str, sender_id: &str) {
        if let Some(set) = self.lists.get_mut(channel) {
            set.remove(sender_id);
        }
    }
}

/// Resolve which channel a reply should be sent through based on session key.
/// Session keys have format: `channel/chat_type/sender_id`.
pub fn resolve_reply_channel(session_key: &str) -> Option<String> {
    session_key.split('/').next().map(|s| s.to_string())
}

/// Build a reply prefix for a channel message.
/// Matches TypeScript `createReplyPrefixOptions` in `src/channels/reply-prefix.ts`.
pub fn build_channel_reply_prefix(channel: &str, agent_name: Option<&str>) -> String {
    match agent_name {
        Some(name) if !name.is_empty() => format!("[{name}] "),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_empty_allows_all() {
        let list = ChannelAllowlist::default();
        assert!(list.is_allowed("telegram", "anyone"));
    }

    #[test]
    fn allowlist_restricts() {
        let mut list = ChannelAllowlist::default();
        list.set("telegram", vec!["user123".into(), "user456".into()]);
        assert!(list.is_allowed("telegram", "user123"));
        assert!(list.is_allowed("telegram", "user456"));
        assert!(!list.is_allowed("telegram", "user789"));
        // Other channels still allow all
        assert!(list.is_allowed("discord", "anyone"));
    }

    #[test]
    fn allowlist_add_remove() {
        let mut list = ChannelAllowlist::default();
        list.add("telegram", "user1");
        assert!(list.is_allowed("telegram", "user1"));
        assert!(!list.is_allowed("telegram", "user2"));

        list.add("telegram", "user2");
        assert!(list.is_allowed("telegram", "user2"));

        list.remove("telegram", "user1");
        assert!(!list.is_allowed("telegram", "user1"));
    }

    #[test]
    fn resolve_reply_channel_from_session_key() {
        assert_eq!(resolve_reply_channel("telegram/direct/123"), Some("telegram".into()));
        assert_eq!(resolve_reply_channel("discord/group/456"), Some("discord".into()));
        assert_eq!(resolve_reply_channel("webchat"), Some("webchat".into()));
    }

    #[test]
    fn channel_reply_prefix() {
        assert_eq!(build_channel_reply_prefix("telegram", Some("Bot")), "[Bot] ");
        assert_eq!(build_channel_reply_prefix("telegram", None), "");
        assert_eq!(build_channel_reply_prefix("telegram", Some("")), "");
    }
}
