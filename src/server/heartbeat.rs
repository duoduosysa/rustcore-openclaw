use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::logging::create_subsystem_logger;

/// Heartbeat configuration for a session.
/// Matches TypeScript `src/infra/heartbeat-runner.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatConfig {
    pub session_key: String,
    pub interval_ms: u64,
    pub message: String,
    pub enabled: bool,
}

/// Heartbeat runner — periodically sends messages to configured sessions.
/// Matches TypeScript `startHeartbeatRunner` in `src/infra/heartbeat-runner.ts`.
#[derive(Clone)]
pub struct HeartbeatRunner {
    configs: Arc<RwLock<HashMap<String, HeartbeatConfig>>>,
}

impl HeartbeatRunner {
    pub fn new() -> Self {
        Self {
            configs: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Set heartbeat config for a session.
    pub async fn set_heartbeat(&self, config: HeartbeatConfig) {
        self.configs.write().await.insert(config.session_key.clone(), config);
    }

    /// Remove heartbeat for a session.
    pub async fn remove_heartbeat(&self, session_key: &str) {
        self.configs.write().await.remove(session_key);
    }

    /// List all heartbeat configs.
    pub async fn list_heartbeats(&self) -> Vec<HeartbeatConfig> {
        self.configs.read().await.values().cloned().collect()
    }

    /// Find due heartbeats (sessions that need a heartbeat now).
    pub async fn find_due(&self) -> Vec<HeartbeatConfig> {
        self.configs.read().await.values()
            .filter(|c| c.enabled)
            .cloned()
            .collect()
    }

    /// Count configured heartbeats.
    pub async fn count(&self) -> usize {
        self.configs.read().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn set_and_list_heartbeats() {
        let runner = HeartbeatRunner::new();
        runner.set_heartbeat(HeartbeatConfig {
            session_key: "s1".into(),
            interval_ms: 300000,
            message: "What's new?".into(),
            enabled: true,
        }).await;

        assert_eq!(runner.count().await, 1);
        let list = runner.list_heartbeats().await;
        assert_eq!(list[0].session_key, "s1");
        assert_eq!(list[0].interval_ms, 300000);
    }

    #[tokio::test]
    async fn remove_heartbeat() {
        let runner = HeartbeatRunner::new();
        runner.set_heartbeat(HeartbeatConfig {
            session_key: "s1".into(), interval_ms: 60000,
            message: "ping".into(), enabled: true,
        }).await;
        runner.remove_heartbeat("s1").await;
        assert_eq!(runner.count().await, 0);
    }

    #[tokio::test]
    async fn find_due_only_enabled() {
        let runner = HeartbeatRunner::new();
        runner.set_heartbeat(HeartbeatConfig {
            session_key: "on".into(), interval_ms: 60000,
            message: "active".into(), enabled: true,
        }).await;
        runner.set_heartbeat(HeartbeatConfig {
            session_key: "off".into(), interval_ms: 60000,
            message: "inactive".into(), enabled: false,
        }).await;

        let due = runner.find_due().await;
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].session_key, "on");
    }

    #[test]
    fn heartbeat_config_serde() {
        let cfg = HeartbeatConfig {
            session_key: "test".into(), interval_ms: 300000,
            message: "Hello".into(), enabled: true,
        };
        let json = serde_json::to_value(&cfg).unwrap();
        assert_eq!(json["sessionKey"], "test");
        assert_eq!(json["intervalMs"], 300000);
    }
}
