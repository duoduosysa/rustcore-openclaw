/// Session management — canonical implementation is in `server::chat_store::ChatSessionStore`.
/// This module re-exports it for backward compatibility with `agent::runner` and other consumers.
///
/// The old `SessionStore` type is preserved as a type alias.
/// New code should use `crate::server::chat_store::ChatSessionStore` directly.
pub use crate::server::chat_store::ChatSessionStore;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::RwLock;

use crate::agent::session_file;
use crate::llm::provider::{ChatMessage, ChatRole};
use crate::logging::create_subsystem_logger;

/// Legacy SessionStore — kept for backward compatibility with methods.rs and tests.
/// New code should use ChatSessionStore instead.
#[derive(Clone)]
pub struct SessionStore {
    sessions: Arc<RwLock<HashMap<String, Session>>>,
    persist_dir: Option<PathBuf>,
}

impl Default for SessionStore {
    fn default() -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            persist_dir: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub key: String,
    pub messages: Vec<ChatMessage>,
}

impl SessionStore {
    /// Create a persistent session store backed by a directory.
    pub fn with_persist_dir(dir: PathBuf) -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
            persist_dir: Some(dir),
        }
    }

    /// Load all sessions from disk into memory.
    /// Call this once at startup.
    pub async fn load_from_disk(&self) {
        let Some(dir) = &self.persist_dir else { return };
        if !dir.exists() {
            return;
        }
        let log = create_subsystem_logger("session/store");
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) => {
                log.warn(&format!("failed to read sessions dir: {e}"));
                return;
            }
        };

        let mut count = 0u32;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            match session_file::load_session_from_disk(&path) {
                Ok((session_id, messages)) => {
                    if !messages.is_empty() {
                        let key = session_id.clone();
                        let mut map = self.sessions.write().await;
                        map.insert(key.clone(), Session { key, messages });
                        count += 1;
                    }
                }
                Err(e) => {
                    log.warn(&format!("failed to load session {}: {e}", path.display()));
                }
            }
        }
        if count > 0 {
            log.info(&format!("loaded {count} sessions from disk"));
        }
    }

    /// Get or create a session for the given key.
    pub async fn get_or_create(&self, key: &str) -> Session {
        let map = self.sessions.read().await;
        if let Some(session) = map.get(key) {
            return session.clone();
        }
        drop(map);

        let session = Session {
            key: key.to_string(),
            messages: Vec::new(),
        };
        let mut map = self.sessions.write().await;
        map.entry(key.to_string()).or_insert(session).clone()
    }

    /// Append a message to a session, with optional disk persistence.
    pub async fn append_message(&self, key: &str, message: ChatMessage) {
        let mut map = self.sessions.write().await;
        let session = map.entry(key.to_string()).or_insert_with(|| Session {
            key: key.to_string(),
            messages: Vec::new(),
        });
        session.messages.push(message);

        // Persist to disk if configured
        if let Some(dir) = &self.persist_dir {
            let path = dir.join(format!("{key}.jsonl"));
            if let Err(e) = session_file::save_session_to_disk(key, &session.messages, &path) {
                let log = create_subsystem_logger("session/store");
                log.warn(&format!("failed to persist session {key}: {e}"));
            }
        }
    }

    /// Get all messages for a session.
    pub async fn get_messages(&self, key: &str) -> Vec<ChatMessage> {
        let map = self.sessions.read().await;
        map.get(key).map(|s| s.messages.clone()).unwrap_or_default()
    }

    /// Clear a session's messages.
    pub async fn clear(&self, key: &str) {
        let mut map = self.sessions.write().await;
        if let Some(session) = map.get_mut(key) {
            session.messages.clear();
        }
        // Also remove from disk
        if let Some(dir) = &self.persist_dir {
            let path = dir.join(format!("{key}.jsonl"));
            let _ = std::fs::remove_file(path);
        }
    }

    /// List all session keys.
    pub async fn list_keys(&self) -> Vec<String> {
        let map = self.sessions.read().await;
        map.keys().cloned().collect()
    }

    /// Get the persistence directory (if configured).
    pub fn persist_dir(&self) -> Option<&Path> {
        self.persist_dir.as_deref()
    }

    /// Compact a session by truncating old messages.
    /// Keeps the system prompt (if any) + the last `max_messages` user/assistant messages.
    /// Matches TypeScript compaction logic in `src/auto-reply/reply/agent-runner-execution.ts`.
    pub async fn compact(&self, key: &str, max_messages: usize) {
        let mut map = self.sessions.write().await;
        let Some(session) = map.get_mut(key) else {
            return;
        };

        if session.messages.len() <= max_messages {
            return;
        }

        // Separate system messages from the rest
        let mut system_msgs: Vec<ChatMessage> = Vec::new();
        let mut other_msgs: Vec<ChatMessage> = Vec::new();

        for msg in session.messages.drain(..) {
            if msg.role == ChatRole::System {
                system_msgs.push(msg);
            } else {
                other_msgs.push(msg);
            }
        }

        // Keep system messages + last N other messages
        let keep_from = other_msgs.len().saturating_sub(max_messages);
        let kept = other_msgs.split_off(keep_from);

        session.messages = system_msgs;
        session.messages.extend(kept);

        // Re-persist if configured
        if let Some(dir) = &self.persist_dir {
            let path = dir.join(format!("{key}.jsonl"));
            let _ = session_file::save_session_to_disk(key, &session.messages, &path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn create_and_get_session() {
        let store = SessionStore::default();
        let session = store.get_or_create("test-session").await;
        assert_eq!(session.key, "test-session");
        assert!(session.messages.is_empty());
    }

    #[tokio::test]
    async fn append_and_get_messages() {
        let store = SessionStore::default();
        store
            .append_message(
                "s1",
                ChatMessage {
                    role: ChatRole::User,
                    content: "Hello".to_string(),
                },
            )
            .await;
        store
            .append_message(
                "s1",
                ChatMessage {
                    role: ChatRole::Assistant,
                    content: "Hi there!".to_string(),
                },
            )
            .await;

        let msgs = store.get_messages("s1").await;
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, ChatRole::User);
        assert_eq!(msgs[0].content, "Hello");
        assert_eq!(msgs[1].role, ChatRole::Assistant);
    }

    #[tokio::test]
    async fn clear_session() {
        let store = SessionStore::default();
        store
            .append_message(
                "s1",
                ChatMessage {
                    role: ChatRole::User,
                    content: "test".to_string(),
                },
            )
            .await;
        assert_eq!(store.get_messages("s1").await.len(), 1);

        store.clear("s1").await;
        assert_eq!(store.get_messages("s1").await.len(), 0);
    }

    #[tokio::test]
    async fn separate_sessions() {
        let store = SessionStore::default();
        store
            .append_message(
                "s1",
                ChatMessage {
                    role: ChatRole::User,
                    content: "msg1".to_string(),
                },
            )
            .await;
        store
            .append_message(
                "s2",
                ChatMessage {
                    role: ChatRole::User,
                    content: "msg2".to_string(),
                },
            )
            .await;

        assert_eq!(store.get_messages("s1").await.len(), 1);
        assert_eq!(store.get_messages("s2").await.len(), 1);
        assert_eq!(store.get_messages("s1").await[0].content, "msg1");
        assert_eq!(store.get_messages("s2").await[0].content, "msg2");
    }

    #[tokio::test]
    async fn list_keys() {
        let store = SessionStore::default();
        store
            .append_message(
                "a",
                ChatMessage {
                    role: ChatRole::User,
                    content: "x".to_string(),
                },
            )
            .await;
        store
            .append_message(
                "b",
                ChatMessage {
                    role: ChatRole::User,
                    content: "y".to_string(),
                },
            )
            .await;

        let mut keys = store.list_keys().await;
        keys.sort();
        assert_eq!(keys, vec!["a", "b"]);
    }

    #[tokio::test]
    async fn empty_session_returns_empty() {
        let store = SessionStore::default();
        let msgs = store.get_messages("nonexistent").await;
        assert!(msgs.is_empty());
    }

    #[tokio::test]
    async fn compact_keeps_recent_messages() {
        let store = SessionStore::default();
        // Add system prompt + 10 messages
        store
            .append_message(
                "s1",
                ChatMessage {
                    role: ChatRole::System,
                    content: "You are helpful.".to_string(),
                },
            )
            .await;
        for i in 0..10 {
            store
                .append_message(
                    "s1",
                    ChatMessage {
                        role: ChatRole::User,
                        content: format!("msg-{i}"),
                    },
                )
                .await;
        }
        assert_eq!(store.get_messages("s1").await.len(), 11); // 1 system + 10 user

        // Compact to keep last 4 non-system messages
        store.compact("s1", 4).await;
        let msgs = store.get_messages("s1").await;
        assert_eq!(msgs.len(), 5); // 1 system + 4 recent
        assert_eq!(msgs[0].role, ChatRole::System);
        assert_eq!(msgs[1].content, "msg-6");
        assert_eq!(msgs[4].content, "msg-9");
    }

    #[tokio::test]
    async fn compact_noop_when_under_limit() {
        let store = SessionStore::default();
        store
            .append_message(
                "s1",
                ChatMessage {
                    role: ChatRole::User,
                    content: "only one".to_string(),
                },
            )
            .await;
        store.compact("s1", 10).await;
        assert_eq!(store.get_messages("s1").await.len(), 1);
    }

    #[tokio::test]
    async fn persistent_store_saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::with_persist_dir(dir.path().to_path_buf());

        store
            .append_message(
                "p1",
                ChatMessage {
                    role: ChatRole::User,
                    content: "persistent msg".to_string(),
                },
            )
            .await;

        // File should exist on disk
        let file_path = dir.path().join("p1.jsonl");
        assert!(file_path.exists(), "session file should be written");

        // Create a new store from same dir and load
        let store2 = SessionStore::with_persist_dir(dir.path().to_path_buf());
        store2.load_from_disk().await;

        let msgs = store2.get_messages("p1").await;
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, "persistent msg");
    }

    #[tokio::test]
    async fn persistent_store_clear_removes_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::with_persist_dir(dir.path().to_path_buf());

        store
            .append_message(
                "p2",
                ChatMessage {
                    role: ChatRole::User,
                    content: "will be cleared".to_string(),
                },
            )
            .await;
        assert!(dir.path().join("p2.jsonl").exists());

        store.clear("p2").await;
        assert!(
            !dir.path().join("p2.jsonl").exists(),
            "file should be removed after clear"
        );
    }
}
