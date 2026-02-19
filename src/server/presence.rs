//! Presence tracking — tracks connected client presence state.
//! Matches TypeScript `src/gateway/server-methods/system.ts` presence RPCs.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// A presence entry for a connected client.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceEntry {
    pub conn_id: String,
    pub client_id: String,
    pub display_name: Option<String>,
    pub status: String,
    pub last_seen_ms: u64,
}

/// Presence store — tracks all connected client presence.
/// Matches TS presence tracking in `src/gateway/server-methods/system.ts`.
#[derive(Clone, Default)]
pub struct PresenceStore {
    entries: Arc<RwLock<HashMap<String, PresenceEntry>>>,
}

impl PresenceStore {
    /// Set presence for a connection.
    pub async fn set(&self, conn_id: &str, entry: PresenceEntry) {
        self.entries.write().await.insert(conn_id.to_string(), entry);
    }

    /// Remove presence for a connection (on disconnect).
    pub async fn remove(&self, conn_id: &str) {
        self.entries.write().await.remove(conn_id);
    }

    /// Update last_seen timestamp for a connection.
    pub async fn touch(&self, conn_id: &str) {
        let now = crate::server::ws::chrono_ts();
        let mut map = self.entries.write().await;
        if let Some(entry) = map.get_mut(conn_id) {
            entry.last_seen_ms = now;
        }
    }

    /// Get all presence entries.
    pub async fn list(&self) -> Vec<PresenceEntry> {
        self.entries.read().await.values().cloned().collect()
    }

    /// Get presence for a specific connection.
    pub async fn get(&self, conn_id: &str) -> Option<PresenceEntry> {
        self.entries.read().await.get(conn_id).cloned()
    }

    /// Count online clients.
    pub async fn count(&self) -> usize {
        self.entries.read().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn set_and_list() {
        let store = PresenceStore::default();
        store.set("conn-1", PresenceEntry {
            conn_id: "conn-1".into(),
            client_id: "client-a".into(),
            display_name: Some("Alice".into()),
            status: "online".into(),
            last_seen_ms: 1000,
        }).await;
        store.set("conn-2", PresenceEntry {
            conn_id: "conn-2".into(),
            client_id: "client-b".into(),
            display_name: None,
            status: "online".into(),
            last_seen_ms: 2000,
        }).await;

        assert_eq!(store.count().await, 2);
        let list = store.list().await;
        assert_eq!(list.len(), 2);
    }

    #[tokio::test]
    async fn remove_presence() {
        let store = PresenceStore::default();
        store.set("conn-1", PresenceEntry {
            conn_id: "conn-1".into(),
            client_id: "x".into(),
            display_name: None,
            status: "online".into(),
            last_seen_ms: 0,
        }).await;
        assert_eq!(store.count().await, 1);
        store.remove("conn-1").await;
        assert_eq!(store.count().await, 0);
    }

    #[tokio::test]
    async fn touch_updates_last_seen() {
        let store = PresenceStore::default();
        store.set("conn-1", PresenceEntry {
            conn_id: "conn-1".into(),
            client_id: "x".into(),
            display_name: None,
            status: "online".into(),
            last_seen_ms: 0,
        }).await;
        store.touch("conn-1").await;
        let entry = store.get("conn-1").await.unwrap();
        assert!(entry.last_seen_ms > 0);
    }
}
