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

/// Strip disallowed control characters from a message.
/// Matches TypeScript `stripDisallowedChatControlChars`.
/// Keeps: TAB(9), LF(10), CR(13), printable chars (>=32, !=127).
fn strip_disallowed_control_chars(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            let code = c as u32;
            code == 9 || code == 10 || code == 13 || (code >= 32 && code != 127)
        })
        .collect()
}

/// Sanitize a chat.send message input.
/// Matches TypeScript `sanitizeChatSendMessageInput` in `src/gateway/server-methods/chat.ts`.
/// Steps: NFC normalize → null byte check → control char strip → length check.
pub fn sanitize_message_input(raw: &str) -> SanitizeResult {
    // NFC normalization (TS: message.normalize("NFC"))
    use unicode_normalization::UnicodeNormalization;
    let normalized: String = raw.nfc().collect();

    // Null byte check (TS: if (normalized.includes("\u0000")))
    if normalized.contains('\0') {
        return SanitizeResult {
            ok: false,
            message: String::new(),
            error: Some("message must not contain null bytes".to_string()),
        };
    }

    // Strip disallowed control chars
    let cleaned = strip_disallowed_control_chars(&normalized);
    let trimmed = cleaned.trim();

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

    SanitizeResult {
        ok: true,
        message: trimmed.to_string(),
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
/// Matches TypeScript `SessionSendPolicyDecision` in `src/sessions/send-policy.ts`.
#[derive(Debug, Clone, PartialEq)]
pub enum SendPolicy {
    Allow,
    Deny,
}

/// Normalize a send policy string to a SendPolicy value.
fn normalize_send_policy(raw: Option<&str>) -> Option<SendPolicy> {
    match raw.map(|s| s.trim().to_lowercase()).as_deref() {
        Some("allow") => Some(SendPolicy::Allow),
        Some("deny") => Some(SendPolicy::Deny),
        _ => None,
    }
}

/// Derive chat type from session key (e.g. "telegram:group:123" → "group").
fn derive_chat_type_from_key(key: &str) -> Option<&str> {
    if key.contains(":group:") {
        Some("group")
    } else if key.contains(":channel:") {
        Some("channel")
    } else {
        None
    }
}

/// Derive channel from session key (e.g. "telegram:group:123" → "telegram").
fn derive_channel_from_key(key: &str) -> Option<&str> {
    key.split(':').next().filter(|s| !s.is_empty())
}

/// Strip agent session key prefix (e.g. "agent:main:" prefix).
fn strip_agent_session_key_prefix(key: &str) -> &str {
    if let Some(rest) = key.strip_prefix("agent:") {
        if let Some(pos) = rest.find(':') {
            return &rest[pos + 1..];
        }
    }
    key
}

/// Resolve the send policy for a session.
/// Full rule-based matching from TS `resolveSendPolicy` in `src/sessions/send-policy.ts`.
pub fn resolve_send_policy(
    cfg: &crate::config::types::OpenClawConfig,
    session_key: &str,
    channel: Option<&str>,
    chat_type: Option<&str>,
    entry_send_policy: Option<&str>,
) -> SendPolicy {
    // Entry-level override wins
    if let Some(decision) = normalize_send_policy(entry_send_policy) {
        return decision;
    }

    let session_cfg = match &cfg.session {
        Some(s) => s,
        None => return SendPolicy::Allow,
    };
    let policy = match &session_cfg.send_policy {
        Some(p) => p,
        None => return SendPolicy::Allow,
    };

    let resolved_channel = channel
        .or_else(|| derive_channel_from_key(session_key))
        .map(|s| s.to_lowercase());
    let resolved_chat_type = chat_type
        .or_else(|| derive_chat_type_from_key(session_key))
        .map(|s| s.to_lowercase());
    let raw_key_norm = session_key.to_lowercase();
    let stripped_key = strip_agent_session_key_prefix(session_key);
    let stripped_key_norm = stripped_key.to_lowercase();

    let mut allowed_match = false;
    for rule in policy.rules.as_deref().unwrap_or(&[]) {
        let action = normalize_send_policy(Some(match &rule.action {
            crate::config::types::SendPolicyAction::Allow => "allow",
            crate::config::types::SendPolicyAction::Deny => "deny",
        }))
        .unwrap_or(SendPolicy::Allow);

        let m = match &rule.match_criteria {
            Some(m) => m,
            None => {
                // No match criteria — rule always matches
                if action == SendPolicy::Deny {
                    return SendPolicy::Deny;
                }
                allowed_match = true;
                continue;
            }
        };

        // Channel match
        if let Some(ref match_channel) = m.channel {
            let mc = match_channel.trim().to_lowercase();
            if !mc.is_empty() {
                if resolved_channel.as_deref() != Some(&mc) {
                    continue;
                }
            }
        }
        // Chat type match
        if let Some(ref match_chat_type) = m.chat_type {
            let mct = match_chat_type.trim().to_lowercase();
            if !mct.is_empty() {
                if resolved_chat_type.as_deref() != Some(&mct) {
                    continue;
                }
            }
        }
        // Raw key prefix match
        if let Some(ref match_raw_prefix) = m.raw_key_prefix {
            let mrp = match_raw_prefix.trim().to_lowercase();
            if !mrp.is_empty() && !raw_key_norm.starts_with(&mrp) {
                continue;
            }
        }
        // Key prefix match (checks both raw and stripped)
        if let Some(ref match_prefix) = m.key_prefix {
            let mp = match_prefix.trim().to_lowercase();
            if !mp.is_empty()
                && !raw_key_norm.starts_with(&mp)
                && !stripped_key_norm.starts_with(&mp)
            {
                continue;
            }
        }

        // All match criteria passed
        if action == SendPolicy::Deny {
            return SendPolicy::Deny;
        }
        allowed_match = true;
    }

    if allowed_match {
        return SendPolicy::Allow;
    }

    // Fallback to policy default
    normalize_send_policy(policy.default.as_deref()).unwrap_or(SendPolicy::Allow)
}

/// Constants matching TS `src/agents/timeout.ts`.
const DEFAULT_AGENT_TIMEOUT_SECONDS: u64 = 600;
const MAX_SAFE_TIMEOUT_MS: u64 = 2_147_000_000;

/// Resolve agent timeout in seconds from config.
/// Matches TS `resolveAgentTimeoutSeconds`.
pub fn resolve_agent_timeout_seconds(cfg: &crate::config::types::OpenClawConfig) -> u64 {
    let seconds = cfg
        .agents
        .as_ref()
        .and_then(|a| a.defaults.as_ref())
        .and_then(|d| d.timeout_seconds)
        .unwrap_or(DEFAULT_AGENT_TIMEOUT_SECONDS);
    seconds.max(1)
}

/// Resolve agent timeout in milliseconds.
/// Full implementation matching TS `resolveAgentTimeoutMs` in `src/agents/timeout.ts`.
///
/// Priority: override_ms > override_seconds > config > default.
/// Special: 0 means "no timeout" (MAX_SAFE_TIMEOUT_MS), negative means "use default".
pub fn resolve_agent_timeout_ms(
    cfg: &crate::config::types::OpenClawConfig,
    override_ms: Option<i64>,
    override_seconds: Option<i64>,
    min_ms: Option<u64>,
) -> u64 {
    let min = min_ms.unwrap_or(1).max(1);
    let clamp = |ms: u64| -> u64 { ms.max(min).min(MAX_SAFE_TIMEOUT_MS) };
    let default_ms = clamp(resolve_agent_timeout_seconds(cfg) * 1000);

    // Override in milliseconds
    if let Some(ms) = override_ms {
        if ms == 0 {
            return MAX_SAFE_TIMEOUT_MS;
        }
        if ms < 0 {
            return default_ms;
        }
        return clamp(ms as u64);
    }

    // Override in seconds
    if let Some(s) = override_seconds {
        if s == 0 {
            return MAX_SAFE_TIMEOUT_MS;
        }
        if s < 0 {
            return default_ms;
        }
        return clamp((s as u64) * 1000);
    }

    default_ms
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
    fn sanitize_rejects_null_bytes() {
        let r = sanitize_message_input("hello\0world");
        assert!(!r.ok);
        assert!(r.error.unwrap().contains("null bytes"));
    }

    #[test]
    fn sanitize_strips_control_chars() {
        // BEL (0x07) and DEL (0x7F) should be stripped
        let r = sanitize_message_input("hello\x07world\x7F!");
        assert!(r.ok);
        assert_eq!(r.message, "helloworld!");
    }

    #[test]
    fn sanitize_keeps_tabs_and_newlines() {
        let r = sanitize_message_input("line1\n\tline2\r\nline3");
        assert!(r.ok);
        assert!(r.message.contains('\n'));
        assert!(r.message.contains('\t'));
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

    // ── Send policy tests ──

    #[test]
    fn send_policy_default_allow() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert_eq!(
            resolve_send_policy(&cfg, "main", None, None, None),
            SendPolicy::Allow
        );
    }

    #[test]
    fn send_policy_entry_override_deny() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert_eq!(
            resolve_send_policy(&cfg, "main", None, None, Some("deny")),
            SendPolicy::Deny
        );
    }

    #[test]
    fn send_policy_entry_override_allow() {
        let cfg = crate::config::types::OpenClawConfig {
            session: Some(crate::config::types::SessionConfig {
                send_policy: Some(crate::config::types::SendPolicyConfig {
                    default: Some("deny".into()),
                    rules: None,
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            resolve_send_policy(&cfg, "main", None, None, Some("allow")),
            SendPolicy::Allow
        );
    }

    #[test]
    fn send_policy_config_default_deny() {
        let cfg = crate::config::types::OpenClawConfig {
            session: Some(crate::config::types::SessionConfig {
                send_policy: Some(crate::config::types::SendPolicyConfig {
                    default: Some("deny".into()),
                    rules: None,
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            resolve_send_policy(&cfg, "main", None, None, None),
            SendPolicy::Deny
        );
    }

    #[test]
    fn send_policy_channel_rule_match() {
        use crate::config::types::*;
        let cfg = OpenClawConfig {
            session: Some(SessionConfig {
                send_policy: Some(SendPolicyConfig {
                    default: Some("deny".into()),
                    rules: Some(vec![SendPolicyRule {
                        action: SendPolicyAction::Allow,
                        match_criteria: Some(SendPolicyMatch {
                            channel: Some("telegram".into()),
                            ..Default::default()
                        }),
                    }]),
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        // telegram channel → allow
        assert_eq!(
            resolve_send_policy(&cfg, "telegram:user:123", Some("telegram"), None, None),
            SendPolicy::Allow
        );
        // discord channel → deny (no matching rule, fallback to default)
        assert_eq!(
            resolve_send_policy(&cfg, "discord:user:456", Some("discord"), None, None),
            SendPolicy::Deny
        );
    }

    #[test]
    fn send_policy_deny_rule_match() {
        use crate::config::types::*;
        let cfg = OpenClawConfig {
            session: Some(SessionConfig {
                send_policy: Some(SendPolicyConfig {
                    default: Some("allow".into()),
                    rules: Some(vec![SendPolicyRule {
                        action: SendPolicyAction::Deny,
                        match_criteria: Some(SendPolicyMatch {
                            chat_type: Some("group".into()),
                            ..Default::default()
                        }),
                    }]),
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            resolve_send_policy(&cfg, "telegram:group:123", None, Some("group"), None),
            SendPolicy::Deny
        );
        assert_eq!(
            resolve_send_policy(&cfg, "telegram:user:123", None, None, None),
            SendPolicy::Allow
        );
    }

    #[test]
    fn send_policy_derive_channel_from_key() {
        assert_eq!(
            derive_channel_from_key("telegram:user:123"),
            Some("telegram")
        );
        assert_eq!(
            derive_channel_from_key("discord:group:456"),
            Some("discord")
        );
    }

    #[test]
    fn send_policy_derive_chat_type_from_key() {
        assert_eq!(
            derive_chat_type_from_key("telegram:group:123"),
            Some("group")
        );
        assert_eq!(
            derive_chat_type_from_key("telegram:channel:456"),
            Some("channel")
        );
        assert_eq!(derive_chat_type_from_key("telegram:user:789"), None);
    }

    #[test]
    fn strip_agent_prefix() {
        assert_eq!(
            strip_agent_session_key_prefix("agent:main:telegram:user:1"),
            "telegram:user:1"
        );
        assert_eq!(
            strip_agent_session_key_prefix("telegram:user:1"),
            "telegram:user:1"
        );
    }

    // ── Timeout tests ──

    #[test]
    fn timeout_default() {
        let cfg = crate::config::types::OpenClawConfig::default();
        let ms = resolve_agent_timeout_ms(&cfg, None, None, None);
        assert_eq!(ms, 600_000); // 600 seconds * 1000
    }

    #[test]
    fn timeout_from_config() {
        let cfg = crate::config::types::OpenClawConfig {
            agents: Some(crate::config::types::AgentsConfig {
                defaults: Some(crate::config::types::AgentDefaultsConfig {
                    timeout_seconds: Some(120),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(resolve_agent_timeout_ms(&cfg, None, None, None), 120_000);
    }

    #[test]
    fn timeout_override_ms() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert_eq!(resolve_agent_timeout_ms(&cfg, Some(5000), None, None), 5000);
    }

    #[test]
    fn timeout_override_seconds() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert_eq!(resolve_agent_timeout_ms(&cfg, None, Some(30), None), 30_000);
    }

    #[test]
    fn timeout_zero_means_no_timeout() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert_eq!(
            resolve_agent_timeout_ms(&cfg, Some(0), None, None),
            MAX_SAFE_TIMEOUT_MS
        );
        assert_eq!(
            resolve_agent_timeout_ms(&cfg, None, Some(0), None),
            MAX_SAFE_TIMEOUT_MS
        );
    }

    #[test]
    fn timeout_negative_means_default() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert_eq!(
            resolve_agent_timeout_ms(&cfg, Some(-1), None, None),
            600_000
        );
    }

    #[test]
    fn timeout_clamped_to_max() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert_eq!(
            resolve_agent_timeout_ms(&cfg, Some(i64::MAX), None, None),
            MAX_SAFE_TIMEOUT_MS
        );
    }

    #[test]
    fn timeout_min_ms_enforced() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert_eq!(
            resolve_agent_timeout_ms(&cfg, Some(1), None, Some(5000)),
            5000
        );
    }
}
