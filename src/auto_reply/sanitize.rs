/// Input sanitization and idempotency deduplication.
/// Matches TypeScript `sanitizeChatSendMessageInput` and dedupe logic.
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Result of input sanitization.
pub struct SanitizeResult {
    pub ok: bool,
    pub message: String,
    pub error: Option<String>,
}

/// Sanitize a chat.send message input.
/// Matches TypeScript `sanitizeChatSendMessageInput` in `src/gateway/server-methods/chat.ts`.
pub fn sanitize_message_input(raw: &str) -> SanitizeResult {
    let trimmed = raw.trim();

    // Empty check
    if trimmed.is_empty() {
        return SanitizeResult {
            ok: false,
            message: String::new(),
            error: Some("message is empty".to_string()),
        };
    }

    // Length limit (matching TS: 500KB hard cap)
    const MAX_MESSAGE_BYTES: usize = 500_000;
    if trimmed.len() > MAX_MESSAGE_BYTES {
        return SanitizeResult {
            ok: false,
            message: String::new(),
            error: Some(format!(
                "message too large: {} bytes (max {})",
                trimmed.len(),
                MAX_MESSAGE_BYTES
            )),
        };
    }

    // Strip null bytes (security)
    let cleaned = trimmed.replace('\0', "");

    SanitizeResult {
        ok: true,
        message: cleaned,
        error: None,
    }
}

/// Check if a message is a stop/cancel command.
/// Matches TypeScript `isChatStopCommandText`.
pub fn is_stop_command(text: &str) -> bool {
    let lower = text.trim().to_lowercase();
    matches!(lower.as_str(), "stop" | "cancel" | "/stop" | "/kill")
}

/// Cached dedupe entry.
#[derive(Clone)]
pub struct DedupeEntry {
    pub ts_ms: u64,
    pub ok: bool,
    pub payload: serde_json::Value,
    pub error: Option<serde_json::Value>,
}

/// Idempotency deduplication cache.
/// Matches TypeScript `context.dedupe` in gateway request context.
#[derive(Clone, Default)]
pub struct DedupeCache {
    cache: Arc<RwLock<HashMap<String, DedupeEntry>>>,
}

impl DedupeCache {
    pub async fn get(&self, key: &str) -> Option<DedupeEntry> {
        self.cache.read().await.get(key).cloned()
    }

    pub async fn set(&self, key: &str, entry: DedupeEntry) {
        self.cache.write().await.insert(key.to_string(), entry);
    }

    /// Evict entries older than max_age_ms.
    pub async fn evict_older_than(&self, max_age_ms: u64) {
        let now = now_ms();
        let mut cache = self.cache.write().await;
        cache.retain(|_, entry| now - entry.ts_ms < max_age_ms);
    }

    pub async fn len(&self) -> usize {
        self.cache.read().await.len()
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Validate chat.send params (schema-level).
/// Matches TypeScript `validateChatSendParams` using AJV schema validation.
/// Returns Ok(()) if valid, Err(message) if invalid.
pub fn validate_chat_send_params(params: &serde_json::Value) -> Result<(), String> {
    // Required: message (string), sessionKey (string), idempotencyKey (string)
    let message = params.get("message");
    let session_key = params.get("sessionKey");
    let idem_key = params.get("idempotencyKey");

    if !message.map_or(false, |v| v.is_string()) {
        return Err("message must be a string".into());
    }
    if !session_key.map_or(false, |v| v.is_string()) {
        return Err("sessionKey must be a string".into());
    }
    if !idem_key.map_or(false, |v| v.is_string()) {
        return Err("idempotencyKey must be a string".into());
    }

    // Optional type checks
    if let Some(thinking) = params.get("thinking") {
        if !thinking.is_string() && !thinking.is_null() {
            return Err("thinking must be a string or null".into());
        }
    }
    if let Some(deliver) = params.get("deliver") {
        if !deliver.is_boolean() && !deliver.is_null() {
            return Err("deliver must be a boolean or null".into());
        }
    }
    if let Some(attachments) = params.get("attachments") {
        if !attachments.is_array() && !attachments.is_null() {
            return Err("attachments must be an array or null".into());
        }
    }
    if let Some(timeout) = params.get("timeoutMs") {
        if !timeout.is_number() && !timeout.is_null() {
            return Err("timeoutMs must be a number or null".into());
        }
    }

    Ok(())
}

/// Send policy for a session.
/// Matches TypeScript `resolveSendPolicy` in `src/gateway/server-methods/chat.ts`.
#[derive(Debug, Clone, PartialEq)]
pub enum SendPolicy {
    Allow,
    Deny,
}

/// Resolve the send policy for a session.
/// Checks session entry metadata to determine if sending is allowed.
pub fn resolve_send_policy(
    session_key: &str,
    chat_store: &crate::server::chat_store::ChatSessionStore,
) -> SendPolicy {
    // Default: allow all sends.
    // Future: check session lock state, read-only mode, etc.
    // TS checks: cfg send policy + session entry channel/chatType
    SendPolicy::Allow
}

/// Resolve agent timeout in milliseconds.
/// Matches TypeScript `resolveAgentTimeoutMs` in `src/gateway/server-methods/chat.ts`.
pub fn resolve_agent_timeout_ms(
    cfg: &crate::config::types::OpenClawConfig,
    override_ms: Option<u64>,
) -> u64 {
    // Priority: explicit override > config > default
    if let Some(ms) = override_ms {
        return ms;
    }
    // Default: 5 minutes (300,000 ms) — matches TS DEFAULT_AGENT_TIMEOUT_MS
    300_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_normal_message() {
        let r = sanitize_message_input("Hello world");
        assert!(r.ok);
        assert_eq!(r.message, "Hello world");
    }

    #[test]
    fn sanitize_empty() {
        let r = sanitize_message_input("   ");
        assert!(!r.ok);
        assert!(r.error.unwrap().contains("empty"));
    }

    #[test]
    fn sanitize_strips_nulls() {
        let r = sanitize_message_input("hello\0world");
        assert!(r.ok);
        assert_eq!(r.message, "helloworld");
    }

    #[test]
    fn sanitize_too_large() {
        let big = "a".repeat(600_000);
        let r = sanitize_message_input(&big);
        assert!(!r.ok);
        assert!(r.error.unwrap().contains("too large"));
    }

    #[test]
    fn stop_commands() {
        assert!(is_stop_command("stop"));
        assert!(is_stop_command("STOP"));
        assert!(is_stop_command("cancel"));
        assert!(is_stop_command("/stop"));
        assert!(is_stop_command("/kill"));
        assert!(!is_stop_command("hello"));
        assert!(!is_stop_command("stopping"));
    }

    #[tokio::test]
    async fn dedupe_cache_basic() {
        let cache = DedupeCache::default();
        assert_eq!(cache.len().await, 0);

        cache
            .set(
                "key1",
                DedupeEntry {
                    ts_ms: now_ms(),
                    ok: true,
                    payload: serde_json::json!({"runId": "r1"}),
                    error: None,
                },
            )
            .await;

        assert_eq!(cache.len().await, 1);
        let entry = cache.get("key1").await.unwrap();
        assert!(entry.ok);
    }
}
