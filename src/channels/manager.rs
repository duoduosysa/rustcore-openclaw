use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::RwLock;

use crate::channels::plugin::{ChannelPlugin, ChannelStatus};
use crate::logging::create_subsystem_logger;

/// Channel manager — manages all registered channel plugins.
/// Matches TypeScript `createChannelManager` in `src/gateway/server-channels.ts`.
#[derive(Default, Clone)]
pub struct ChannelManager {
    channels: Arc<RwLock<HashMap<String, Arc<dyn ChannelPlugin>>>>,
}

/// Channel status entry for RPC responses.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelStatusEntry {
    pub id: String,
    pub label: String,
    pub status: ChannelStatus,
}

impl ChannelManager {
    /// Register a channel plugin.
    pub async fn register(&self, plugin: Arc<dyn ChannelPlugin>) {
        let id = plugin.id().to_string();
        self.channels.write().await.insert(id, plugin);
    }

    /// Start all enabled channels.
    pub async fn start_all(&self) {
        let log = create_subsystem_logger("channels");
        let map = self.channels.read().await;
        for (id, plugin) in map.iter() {
            match plugin.start().await {
                Ok(()) => log.info(&format!("started channel: {id}")),
                Err(e) => log.error(&format!("failed to start channel {id}: {e}")),
            }
        }
    }

    /// Stop all channels.
    pub async fn stop_all(&self) {
        let log = create_subsystem_logger("channels");
        let map = self.channels.read().await;
        for (id, plugin) in map.iter() {
            match plugin.stop().await {
                Ok(()) => log.debug(&format!("stopped channel: {id}")),
                Err(e) => log.warn(&format!("failed to stop channel {id}: {e}")),
            }
        }
    }

    /// Start a single channel by ID.
    pub async fn start_channel(&self, id: &str) -> Result<(), String> {
        let map = self.channels.read().await;
        let plugin = map.get(id).ok_or(format!("channel not found: {id}"))?;
        plugin.start().await
    }

    /// Stop a single channel by ID.
    pub async fn stop_channel(&self, id: &str) -> Result<(), String> {
        let map = self.channels.read().await;
        let plugin = map.get(id).ok_or(format!("channel not found: {id}"))?;
        plugin.stop().await
    }

    /// Get status of all channels.
    pub async fn status(&self) -> Vec<ChannelStatusEntry> {
        let map = self.channels.read().await;
        map.values().map(|p| ChannelStatusEntry {
            id: p.id().to_string(),
            label: p.label().to_string(),
            status: p.status(),
        }).collect()
    }

    /// Send a message through a specific channel.
    pub async fn send_message(&self, channel_id: &str, chat_id: &str, text: &str) -> Result<(), String> {
        let map = self.channels.read().await;
        let plugin = map.get(channel_id).ok_or(format!("channel not found: {channel_id}"))?;
        plugin.send_message(chat_id, text).await
    }

    /// Count registered channels.
    pub async fn count(&self) -> usize {
        self.channels.read().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct MockChannel {
        id: String,
        started: Arc<AtomicBool>,
    }

    impl ChannelPlugin for MockChannel {
        fn id(&self) -> &str { &self.id }
        fn label(&self) -> &str { "Mock" }
        fn start(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
            self.started.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
        fn stop(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
            self.started.store(false, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }
        fn status(&self) -> ChannelStatus {
            if self.started.load(Ordering::SeqCst) { ChannelStatus::Connected } else { ChannelStatus::Disconnected }
        }
        fn send_message(&self, _: &str, _: &str) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn register_and_status() {
        let mgr = ChannelManager::default();
        let started = Arc::new(AtomicBool::new(false));
        mgr.register(Arc::new(MockChannel { id: "test".into(), started })).await;
        assert_eq!(mgr.count().await, 1);

        let statuses = mgr.status().await;
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].id, "test");
        assert_eq!(statuses[0].status, ChannelStatus::Disconnected);
    }

    #[tokio::test]
    async fn start_and_stop_channel() {
        let mgr = ChannelManager::default();
        let started = Arc::new(AtomicBool::new(false));
        mgr.register(Arc::new(MockChannel { id: "ch1".into(), started: started.clone() })).await;

        mgr.start_channel("ch1").await.unwrap();
        assert!(started.load(Ordering::SeqCst));
        assert_eq!(mgr.status().await[0].status, ChannelStatus::Connected);

        mgr.stop_channel("ch1").await.unwrap();
        assert!(!started.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn start_nonexistent_channel() {
        let mgr = ChannelManager::default();
        assert!(mgr.start_channel("nope").await.is_err());
    }
}
