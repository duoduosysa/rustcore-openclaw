use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

/// A single chat message in a session.
/// Matches OpenAI/Anthropic message format used by TypeScript agent runner.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<u64>,
}

impl ChatMessage {
    pub fn user(content: &str) -> Self {
        Self {
            role: "user".to_string(),
            content: content.to_string(),
            name: None,
            timestamp: Some(now_ms()),
        }
    }

    pub fn assistant(content: &str) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.to_string(),
            name: None,
            timestamp: Some(now_ms()),
        }
    }

    pub fn system(content: &str) -> Self {
        Self {
            role: "system".to_string(),
            content: content.to_string(),
            name: None,
            timestamp: Some(now_ms()),
        }
    }
}

/// In-memory store for chat sessions.
/// Each session is identified by a session key (e.g. "webchat", "telegram/direct/42").
/// Matches TypeScript SessionStore in `src/agents/session-dirs.ts`.
/// Session metadata for sessions.patch fields.
/// Matches TypeScript session patch fields from SessionsPatchParamsSchema.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
}

#[derive(Default, Clone)]
pub struct ChatSessionStore {
    sessions: Arc<RwLock<HashMap<String, Vec<ChatMessage>>>>,
    metadata: Arc<RwLock<HashMap<String, SessionMeta>>>,
    sessions_dir: Option<std::path::PathBuf>,
}

impl ChatSessionStore {
    /// Create a new store with a sessions directory for persistence.
    pub fn with_dir(sessions_dir: std::path::PathBuf) -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            metadata: Arc::new(RwLock::new(HashMap::new())),
            sessions_dir: Some(sessions_dir),
        }
    }

    /// Get all messages for a session.
    pub async fn get_messages(&self, session_key: &str) -> Vec<ChatMessage> {
        let map = self.sessions.read().await;
        map.get(session_key).cloned().unwrap_or_default()
    }

    /// Append a message to a session and auto-save to disk.
    pub async fn append(&self, session_key: &str, message: ChatMessage) {
        {
            let mut map = self.sessions.write().await;
            map.entry(session_key.to_string())
                .or_default()
                .push(message);
        }
        // Auto-save to disk (best-effort, don't fail the append)
        let _ = self.save_session(session_key).await;
    }

    /// Get message count for a session.
    pub async fn message_count(&self, session_key: &str) -> usize {
        let map = self.sessions.read().await;
        map.get(session_key).map(|v| v.len()).unwrap_or(0)
    }

    /// List all session keys.
    pub async fn list_keys(&self) -> Vec<String> {
        let map = self.sessions.read().await;
        map.keys().cloned().collect()
    }

    /// Clear a session and remove its file.
    pub async fn clear(&self, session_key: &str) {
        let mut map = self.sessions.write().await;
        map.remove(session_key);
        // Remove file
        if let Some(path) = self.session_file_path(session_key) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Get the last N messages for a session.
    pub async fn get_last_n(&self, session_key: &str, n: usize) -> Vec<ChatMessage> {
        let map = self.sessions.read().await;
        match map.get(session_key) {
            Some(msgs) if msgs.len() > n => msgs[msgs.len() - n..].to_vec(),
            Some(msgs) => msgs.clone(),
            None => vec![],
        }
    }

    /// Save a single session to a JSONL file.
    /// File format is compatible with TypeScript SessionManager.
    pub async fn save_session(&self, session_key: &str) -> Result<(), String> {
        let dir = match &self.sessions_dir {
            Some(d) => d.clone(),
            None => return Ok(()), // No persistence configured
        };

        let messages = {
            let map = self.sessions.read().await;
            match map.get(session_key) {
                Some(msgs) => msgs.clone(),
                None => return Ok(()),
            }
        };

        // Sanitize session key for filename (replace / with _)
        let filename = session_key.replace('/', "_").replace('\\', "_");
        let path = dir.join(format!("{filename}.jsonl"));

        // Write in a blocking task to avoid blocking the async runtime
        tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&dir).map_err(|e| format!("create sessions dir: {e}"))?;

            let mut lines = Vec::new();

            // Header line (compatible with TS format)
            lines.push(
                serde_json::to_string(&serde_json::json!({
                    "type": "session",
                    "version": 7,
                    "id": filename,
                    "timestamp": chrono_iso(),
                }))
                .map_err(|e| format!("serialize header: {e}"))?,
            );

            // Message lines
            for msg in &messages {
                let content = serde_json::json!([{"type": "text", "text": msg.content}]);
                lines.push(
                    serde_json::to_string(&serde_json::json!({
                        "type": "message",
                        "message": {
                            "role": msg.role,
                            "content": content,
                            "timestamp": msg.timestamp,
                        }
                    }))
                    .map_err(|e| format!("serialize message: {e}"))?,
                );
            }

            let content = lines.join("\n") + "\n";
            std::fs::write(&path, content).map_err(|e| format!("write session file: {e}"))?;

            Ok(())
        })
        .await
        .map_err(|e| format!("spawn blocking: {e}"))?
    }

    /// Load all sessions from the sessions directory.
    pub async fn load_all(&self) -> usize {
        let dir = match &self.sessions_dir {
            Some(d) => d.clone(),
            None => return 0,
        };

        if !dir.exists() {
            return 0;
        }

        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => return 0,
        };

        let mut count = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }

            match load_session_file(&path) {
                Ok((key, messages)) if !messages.is_empty() => {
                    let mut map = self.sessions.write().await;
                    map.insert(key, messages);
                    count += 1;
                }
                _ => {}
            }
        }
        count
    }

    /// Precise token count using tiktoken cl100k_base encoding.
    /// Matches TypeScript `agents/token-estimation.ts` (tiktoken).
    pub fn estimate_tokens(text: &str) -> usize {
        use tiktoken_rs::cl100k_base;
        match cl100k_base() {
            Ok(bpe) => bpe.encode_with_special_tokens(text).len(),
            Err(_) => {
                // Fallback: ~4 chars per token for English, ~2 for CJK
                (text.len() + 2) / 3
            }
        }
    }

    /// Estimate total tokens for a session.
    pub async fn estimate_session_tokens(&self, session_key: &str) -> usize {
        let map = self.sessions.read().await;
        match map.get(session_key) {
            Some(msgs) => msgs
                .iter()
                .map(|m| Self::estimate_tokens(&m.content) + 4)
                .sum(),
            None => 0,
        }
    }

    /// Truncate session history to fit within a token budget.
    /// Keeps the system message (if any) and the most recent messages.
    /// Returns the number of messages removed.
    pub async fn truncate_to_token_budget(&self, session_key: &str, max_tokens: usize) -> usize {
        let mut map = self.sessions.write().await;
        let msgs = match map.get_mut(session_key) {
            Some(m) => m,
            None => return 0,
        };

        if msgs.is_empty() {
            return 0;
        }

        // Separate system messages from the rest
        let system_msgs: Vec<_> = msgs
            .iter()
            .filter(|m| m.role == "system")
            .cloned()
            .collect();
        let non_system: Vec<_> = msgs
            .iter()
            .filter(|m| m.role != "system")
            .cloned()
            .collect();

        let system_tokens: usize = system_msgs
            .iter()
            .map(|m| Self::estimate_tokens(&m.content) + 4)
            .sum();
        let remaining_budget = max_tokens.saturating_sub(system_tokens);

        // Walk backwards through non-system messages, accumulating tokens
        let mut kept = Vec::new();
        let mut used_tokens = 0;
        for msg in non_system.iter().rev() {
            let msg_tokens = Self::estimate_tokens(&msg.content) + 4;
            if used_tokens + msg_tokens > remaining_budget && !kept.is_empty() {
                break;
            }
            used_tokens += msg_tokens;
            kept.push(msg.clone());
        }
        kept.reverse();

        let removed = msgs.len() - system_msgs.len() - kept.len();

        // Rebuild: system messages first, then kept messages
        let mut new_msgs = system_msgs;
        new_msgs.extend(kept);
        *msgs = new_msgs;

        removed
    }

    /// Get metadata for a session.
    pub async fn get_meta(&self, session_key: &str) -> SessionMeta {
        let map = self.metadata.read().await;
        map.get(session_key).cloned().unwrap_or_default()
    }

    /// Get a specific metadata field for a session by name.
    /// Convenience helper matching TS session store field access.
    pub async fn get_session_meta(&self, session_key: &str, field: &str) -> Option<String> {
        let map = self.metadata.read().await;
        let meta = map.get(session_key)?;
        match field {
            "label" => meta.label.clone(),
            "model" => meta.model.clone(),
            "agent_id" => meta.agent_id.clone(),
            _ => None,
        }
    }

    /// Update metadata for a session (merge non-None fields).
    pub async fn patch_meta(&self, session_key: &str, patch: SessionMeta) {
        let mut map = self.metadata.write().await;
        let meta = map.entry(session_key.to_string()).or_default();
        if patch.label.is_some() {
            meta.label = patch.label;
        }
        if patch.model.is_some() {
            meta.model = patch.model;
        }
        if patch.agent_id.is_some() {
            meta.agent_id = patch.agent_id;
        }
        meta.updated_at = Some(now_ms());
    }

    /// Get session info for sessions.list — returns (key, message_count, first_msg_preview, last_msg_time).
    pub async fn list_session_infos(&self) -> Vec<serde_json::Value> {
        let sessions = self.sessions.read().await;
        let metadata = self.metadata.read().await;
        let mut infos = Vec::new();

        for (key, msgs) in sessions.iter() {
            if msgs.is_empty() {
                continue;
            }

            let first_user_msg = msgs.iter().find(|m| m.role == "user");
            let title = first_user_msg
                .map(|m| {
                    if m.content.len() > 80 {
                        format!("{}...", &m.content[..77])
                    } else {
                        m.content.clone()
                    }
                })
                .unwrap_or_default();

            let last_ts = msgs.last().and_then(|m| m.timestamp).unwrap_or(0);
            let meta = metadata.get(key).cloned().unwrap_or_default();

            infos.push(serde_json::json!({
                "key": key,
                "messageCount": msgs.len(),
                "title": title,
                "label": meta.label,
                "model": meta.model,
                "lastMessageAt": last_ts,
                "createdAt": meta.created_at.unwrap_or(msgs.first().and_then(|m| m.timestamp).unwrap_or(0)),
            }));
        }

        // Sort by lastMessageAt descending
        infos.sort_by(|a, b| {
            let ta = a["lastMessageAt"].as_u64().unwrap_or(0);
            let tb = b["lastMessageAt"].as_u64().unwrap_or(0);
            tb.cmp(&ta)
        });

        infos
    }

    /// Get a preview of session messages (first + last few).
    pub async fn preview_session(
        &self,
        session_key: &str,
        max_chars: usize,
    ) -> Vec<serde_json::Value> {
        let map = self.sessions.read().await;
        let msgs = match map.get(session_key) {
            Some(m) => m,
            None => return vec![],
        };

        msgs.iter()
            .map(|m| {
                let content = if m.content.len() > max_chars {
                    format!("{}...", &m.content[..max_chars.saturating_sub(3)])
                } else {
                    m.content.clone()
                };
                serde_json::json!({
                    "role": m.role,
                    "content": content,
                    "timestamp": m.timestamp,
                })
            })
            .collect()
    }

    /// Compact a session: keep only the last N messages (+ system messages).
    pub async fn compact_session(&self, session_key: &str, max_lines: usize) -> usize {
        let mut map = self.sessions.write().await;
        let msgs = match map.get_mut(session_key) {
            Some(m) => m,
            None => return 0,
        };

        if msgs.len() <= max_lines {
            return 0;
        }

        let system_msgs: Vec<_> = msgs
            .iter()
            .filter(|m| m.role == "system")
            .cloned()
            .collect();
        let non_system: Vec<_> = msgs
            .iter()
            .filter(|m| m.role != "system")
            .cloned()
            .collect();

        let keep_count = max_lines.saturating_sub(system_msgs.len());
        let kept: Vec<_> = if non_system.len() > keep_count {
            non_system[non_system.len() - keep_count..].to_vec()
        } else {
            non_system
        };

        let removed = msgs.len() - system_msgs.len() - kept.len();
        let mut new_msgs = system_msgs;
        new_msgs.extend(kept);
        *msgs = new_msgs;

        removed
    }

    fn session_file_path(&self, session_key: &str) -> Option<std::path::PathBuf> {
        self.sessions_dir.as_ref().map(|dir| {
            let filename = session_key.replace('/', "_").replace('\\', "_");
            dir.join(format!("{filename}.jsonl"))
        })
    }
}

/// Load a session from a JSONL file.
fn load_session_file(path: &std::path::Path) -> Result<(String, Vec<ChatMessage>), String> {
    let content = std::fs::read_to_string(path).map_err(|e| format!("read: {e}"))?;

    let mut session_key = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let mut messages = Vec::new();

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let parsed: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let entry_type = parsed.get("type").and_then(|v| v.as_str()).unwrap_or("");

        match entry_type {
            "session" => {
                if let Some(id) = parsed.get("id").and_then(|v| v.as_str()) {
                    session_key = id.to_string();
                }
            }
            "message" => {
                if let Some(msg) = parsed.get("message") {
                    let role = msg
                        .get("role")
                        .and_then(|v| v.as_str())
                        .unwrap_or("user")
                        .to_string();
                    let content_val = &msg["content"];

                    // Extract text from content array or string
                    let text = if let Some(s) = content_val.as_str() {
                        s.to_string()
                    } else if let Some(arr) = content_val.as_array() {
                        arr.iter()
                            .filter_map(|item| {
                                if item.get("type").and_then(|t| t.as_str()) == Some("text") {
                                    item.get("text")
                                        .and_then(|t| t.as_str())
                                        .map(|s| s.to_string())
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("")
                    } else {
                        continue;
                    };

                    let timestamp = msg.get("timestamp").and_then(|v| v.as_u64());

                    messages.push(ChatMessage {
                        role,
                        content: text,
                        name: None,
                        timestamp,
                    });
                }
            }
            _ => {}
        }
    }

    Ok((session_key, messages))
}

fn chrono_iso() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    // Simple ISO 8601 format without chrono dependency
    format!("{}Z", secs)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn basic_session_operations() {
        let store = ChatSessionStore::default();
        assert_eq!(store.message_count("test").await, 0);
        assert!(store.get_messages("test").await.is_empty());

        store.append("test", ChatMessage::user("hello")).await;
        store
            .append("test", ChatMessage::assistant("hi there"))
            .await;
        assert_eq!(store.message_count("test").await, 2);

        let msgs = store.get_messages("test").await;
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "hello");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "hi there");
    }

    #[tokio::test]
    async fn multiple_sessions() {
        let store = ChatSessionStore::default();
        store.append("a", ChatMessage::user("msg-a")).await;
        store.append("b", ChatMessage::user("msg-b")).await;

        let keys = store.list_keys().await;
        assert_eq!(keys.len(), 2);
        assert!(keys.contains(&"a".to_string()));
        assert!(keys.contains(&"b".to_string()));
    }

    #[tokio::test]
    async fn clear_session() {
        let store = ChatSessionStore::default();
        store.append("test", ChatMessage::user("hello")).await;
        assert_eq!(store.message_count("test").await, 1);
        store.clear("test").await;
        assert_eq!(store.message_count("test").await, 0);
    }

    #[tokio::test]
    async fn get_last_n() {
        let store = ChatSessionStore::default();
        for i in 0..10 {
            store
                .append("test", ChatMessage::user(&format!("msg-{i}")))
                .await;
        }
        let last3 = store.get_last_n("test", 3).await;
        assert_eq!(last3.len(), 3);
        assert_eq!(last3[0].content, "msg-7");
        assert_eq!(last3[2].content, "msg-9");
    }

    #[tokio::test]
    async fn message_serialization() {
        let msg = ChatMessage::user("hello");
        let json = serde_json::to_string(&msg).unwrap();
        assert!(json.contains("\"role\":\"user\""));
        assert!(json.contains("\"content\":\"hello\""));
        // name should be omitted when None
        assert!(!json.contains("\"name\""));
    }

    #[test]
    fn token_estimation() {
        // With tiktoken cl100k_base: "hello" = 1 token
        let hello_tokens = ChatSessionStore::estimate_tokens("hello");
        assert!(
            hello_tokens >= 1 && hello_tokens <= 2,
            "hello={hello_tokens}"
        );
        // Empty string → 0 tokens
        assert_eq!(ChatSessionStore::estimate_tokens(""), 0);
        // Long string should produce reasonable token count
        let long = "a".repeat(300);
        let long_tokens = ChatSessionStore::estimate_tokens(&long);
        assert!(long_tokens > 0 && long_tokens < 300, "long={long_tokens}");
    }

    #[tokio::test]
    async fn estimate_session_tokens() {
        let store = ChatSessionStore::default();
        store.append("t", ChatMessage::user("hello world")).await;
        store.append("t", ChatMessage::assistant("hi")).await;
        let tokens = store.estimate_session_tokens("t").await;
        assert!(tokens > 0);
    }

    #[tokio::test]
    async fn truncate_to_budget() {
        let store = ChatSessionStore::default();
        // Add a system message + many user/assistant pairs
        store
            .append("t", ChatMessage::system("You are helpful."))
            .await;
        for i in 0..20 {
            store
                .append(
                    "t",
                    ChatMessage::user(&format!(
                        "Question {i} with some padding text to increase tokens"
                    )),
                )
                .await;
            store
                .append(
                    "t",
                    ChatMessage::assistant(&format!("Answer {i} with some padding text")),
                )
                .await;
        }
        assert_eq!(store.message_count("t").await, 41); // 1 system + 40 user/assistant

        // Truncate to a small budget (200 tokens)
        let removed = store.truncate_to_token_budget("t", 200).await;
        assert!(removed > 0);

        let msgs = store.get_messages("t").await;
        // System message should be preserved
        assert_eq!(msgs[0].role, "system");
        // Should have fewer messages now
        assert!(msgs.len() < 41);
    }

    #[tokio::test]
    async fn persistence_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::with_dir(dir.path().to_path_buf());

        store
            .append("test-session", ChatMessage::user("hello"))
            .await;
        store
            .append("test-session", ChatMessage::assistant("world"))
            .await;

        // Verify file was created
        let file_path = dir.path().join("test-session.jsonl");
        assert!(file_path.exists());

        // Load into a new store
        let store2 = ChatSessionStore::with_dir(dir.path().to_path_buf());
        let loaded = store2.load_all().await;
        assert_eq!(loaded, 1);

        let msgs = store2.get_messages("test-session").await;
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "hello");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "world");
    }

    #[tokio::test]
    async fn persistence_session_key_with_slashes() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::with_dir(dir.path().to_path_buf());

        store
            .append("telegram/direct/42", ChatMessage::user("hi"))
            .await;

        // File should use _ instead of /
        let file_path = dir.path().join("telegram_direct_42.jsonl");
        assert!(file_path.exists());

        // Reload
        let store2 = ChatSessionStore::with_dir(dir.path().to_path_buf());
        let loaded = store2.load_all().await;
        assert_eq!(loaded, 1);
        assert_eq!(store2.message_count("telegram_direct_42").await, 1);
    }
}
