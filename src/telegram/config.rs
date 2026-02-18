use serde::{Deserialize, Serialize};

/// Telegram channel configuration.
/// Matches TypeScript `src/telegram/config.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelegramConfig {
    /// Bot token (required). Can also be set via TELEGRAM_BOT_TOKEN env.
    pub token: Option<String>,
    /// Allowed user IDs. Empty = allow all.
    pub allowlist: Option<Vec<String>>,
    /// Default agent ID for Telegram conversations.
    pub default_agent: Option<String>,
    /// Reply parse mode: "HTML" or "Markdown".
    pub parse_mode: Option<String>,
}

impl TelegramConfig {
    /// Resolve the bot token from config or environment.
    pub fn resolve_token(&self) -> Option<String> {
        self.token
            .clone()
            .or_else(|| std::env::var("TELEGRAM_BOT_TOKEN").ok())
    }

    /// Resolve the parse mode (default: "HTML").
    pub fn resolve_parse_mode(&self) -> &str {
        self.parse_mode.as_deref().unwrap_or("HTML")
    }

    /// Check if a user ID is allowed.
    pub fn is_user_allowed(&self, user_id: &str) -> bool {
        match &self.allowlist {
            None => true,
            Some(list) if list.is_empty() => true,
            Some(list) => list.iter().any(|id| id == user_id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config() {
        let cfg = TelegramConfig::default();
        assert!(cfg.token.is_none());
        assert!(cfg.is_user_allowed("anyone"));
        assert_eq!(cfg.resolve_parse_mode(), "HTML");
    }

    #[test]
    fn allowlist_restricts() {
        let cfg = TelegramConfig {
            allowlist: Some(vec!["123".into(), "456".into()]),
            ..Default::default()
        };
        assert!(cfg.is_user_allowed("123"));
        assert!(cfg.is_user_allowed("456"));
        assert!(!cfg.is_user_allowed("789"));
    }

    #[test]
    fn empty_allowlist_allows_all() {
        let cfg = TelegramConfig {
            allowlist: Some(vec![]),
            ..Default::default()
        };
        assert!(cfg.is_user_allowed("anyone"));
    }

    #[test]
    fn resolve_token_from_config() {
        let cfg = TelegramConfig {
            token: Some("bot-token-123".into()),
            ..Default::default()
        };
        assert_eq!(cfg.resolve_token().unwrap(), "bot-token-123");
    }

    #[test]
    fn config_serde() {
        let json = r#"{"token":"abc","allowlist":["1","2"],"parseMode":"HTML"}"#;
        let cfg: TelegramConfig = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.token.as_deref(), Some("abc"));
        assert_eq!(cfg.allowlist.as_ref().unwrap().len(), 2);
        assert_eq!(cfg.resolve_parse_mode(), "HTML");
    }
}
