//! Server session key — runId → sessionKey mapping.
//! Matches TypeScript `src/gateway/server-session-key.ts`.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Maps runId → sessionKey for agent run tracking.
/// Matches TS `resolveSessionKeyForRun`.
#[derive(Default, Clone)]
pub struct SessionKeyMap {
    inner: Arc<RwLock<HashMap<String, String>>>,
}

impl SessionKeyMap {
    /// Register a runId → sessionKey mapping.
    pub async fn register(&self, run_id: &str, session_key: &str) {
        self.inner
            .write()
            .await
            .insert(run_id.to_string(), session_key.to_string());
    }

    /// Resolve sessionKey for a runId.
    pub async fn resolve(&self, run_id: &str) -> Option<String> {
        self.inner.read().await.get(run_id).cloned()
    }

    /// Remove a mapping (when run completes).
    pub async fn remove(&self, run_id: &str) {
        self.inner.write().await.remove(run_id);
    }

    /// Count active mappings.
    pub async fn len(&self) -> usize {
        self.inner.read().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn register_resolve_remove() {
        let map = SessionKeyMap::default();
        map.register("run-1", "webchat").await;
        assert_eq!(map.resolve("run-1").await, Some("webchat".into()));
        assert_eq!(map.resolve("run-2").await, None);
        map.remove("run-1").await;
        assert_eq!(map.resolve("run-1").await, None);
    }
}
