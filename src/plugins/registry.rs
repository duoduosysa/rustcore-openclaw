use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::logging::create_subsystem_logger;

/// Plugin status. Matches TypeScript plugin lifecycle.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PluginStatus {
    #[default]
    Loaded,
    Disabled,
    Running,
    Stopped,
    Error,
}

/// A registered plugin entry.
/// Matches TypeScript `PluginRecord` in `src/plugins/registry.ts`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginEntry {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub status: PluginStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Extra RPC methods this plugin provides.
    #[serde(default)]
    pub gateway_methods: Vec<String>,
    #[serde(default)]
    pub tool_names: Vec<String>,
    #[serde(default)]
    pub hook_names: Vec<String>,
    #[serde(default)]
    pub channel_ids: Vec<String>,
    #[serde(default)]
    pub provider_ids: Vec<String>,
    #[serde(default)]
    pub cli_commands: Vec<String>,
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub http_handlers: usize,
    #[serde(default)]
    pub hook_count: usize,
}

/// Plugin registry — manages loaded plugins.
/// Matches TypeScript `src/plugins/registry.ts` + `src/plugins/services.ts`.
#[derive(Default, Clone)]
pub struct PluginRegistry {
    plugins: Arc<RwLock<HashMap<String, PluginEntry>>>,
}

impl PluginRegistry {
    /// Register a plugin.
    pub async fn register(&self, entry: PluginEntry) {
        let log = create_subsystem_logger("plugins");
        log.info(&format!(
            "registered plugin: {} v{}",
            entry.name,
            entry.version.as_deref().unwrap_or("?")
        ));
        self.plugins.write().await.insert(entry.id.clone(), entry);
    }

    /// Get a plugin by ID.
    pub async fn get(&self, id: &str) -> Option<PluginEntry> {
        self.plugins.read().await.get(id).cloned()
    }

    /// List all plugins.
    pub async fn list(&self) -> Vec<PluginEntry> {
        self.plugins.read().await.values().cloned().collect()
    }

    /// Update plugin status.
    pub async fn set_status(&self, id: &str, status: PluginStatus) -> bool {
        let mut map = self.plugins.write().await;
        if let Some(plugin) = map.get_mut(id) {
            plugin.status = status;
            true
        } else {
            false
        }
    }

    /// Remove a plugin.
    pub async fn remove(&self, id: &str) -> bool {
        self.plugins.write().await.remove(id).is_some()
    }

    /// Count plugins.
    pub async fn count(&self) -> usize {
        self.plugins.read().await.len()
    }

    /// Get all extra gateway methods from all running plugins.
    pub async fn all_gateway_methods(&self) -> Vec<String> {
        self.plugins
            .read()
            .await
            .values()
            .filter(|p| p.status == PluginStatus::Running)
            .flat_map(|p| p.gateway_methods.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn register_and_list() {
        let reg = PluginRegistry::default();
        reg.register(PluginEntry {
            id: "msteams".into(),
            name: "MS Teams".into(),
            version: Some("1.0.0".into()),
            description: Some("Teams channel".into()),
            status: PluginStatus::Loaded,
            gateway_methods: vec!["msteams.status".into()],
            ..Default::default()
        })
        .await;

        assert_eq!(reg.count().await, 1);
        let list = reg.list().await;
        assert_eq!(list[0].name, "MS Teams");
    }

    #[tokio::test]
    async fn set_status() {
        let reg = PluginRegistry::default();
        reg.register(PluginEntry {
            id: "p1".into(),
            name: "Test".into(),
            status: PluginStatus::Loaded,
            ..Default::default()
        })
        .await;

        assert!(reg.set_status("p1", PluginStatus::Running).await);
        assert_eq!(reg.get("p1").await.unwrap().status, PluginStatus::Running);
    }

    #[tokio::test]
    async fn all_gateway_methods_from_running() {
        let reg = PluginRegistry::default();
        reg.register(PluginEntry {
            id: "p1".into(),
            name: "A".into(),
            status: PluginStatus::Running,
            gateway_methods: vec!["a.method1".into()],
            ..Default::default()
        })
        .await;
        reg.register(PluginEntry {
            id: "p2".into(),
            name: "B".into(),
            status: PluginStatus::Stopped,
            gateway_methods: vec!["b.method1".into()],
            ..Default::default()
        })
        .await;

        let methods = reg.all_gateway_methods().await;
        assert_eq!(methods, vec!["a.method1"]); // Only from running plugins
    }

    #[tokio::test]
    async fn remove_plugin() {
        let reg = PluginRegistry::default();
        reg.register(PluginEntry {
            id: "x".into(),
            name: "X".into(),
            status: PluginStatus::Loaded,
            ..Default::default()
        })
        .await;
        assert!(reg.remove("x").await);
        assert_eq!(reg.count().await, 0);
    }

    #[test]
    fn plugin_entry_serde() {
        let entry = PluginEntry {
            id: "test".into(),
            name: "Test Plugin".into(),
            version: Some("2.0".into()),
            status: PluginStatus::Running,
            gateway_methods: vec!["test.ping".into()],
            ..Default::default()
        };
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(json["id"], "test");
        assert_eq!(json["status"], "running");
        assert_eq!(json["gatewayMethods"][0], "test.ping");
    }

    #[test]
    fn plugin_status_serde() {
        assert_eq!(
            serde_json::to_string(&PluginStatus::Loaded).unwrap(),
            "\"loaded\""
        );
        assert_eq!(
            serde_json::to_string(&PluginStatus::Running).unwrap(),
            "\"running\""
        );
        assert_eq!(
            serde_json::to_string(&PluginStatus::Stopped).unwrap(),
            "\"stopped\""
        );
        assert_eq!(
            serde_json::to_string(&PluginStatus::Error).unwrap(),
            "\"error\""
        );
        assert_eq!(
            serde_json::to_string(&PluginStatus::Disabled).unwrap(),
            "\"disabled\""
        );
    }
}
