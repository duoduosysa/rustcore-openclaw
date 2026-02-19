use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

pub use crate::agent::subagent::SubagentRegistry;

/// Agent summary matching TypeScript AgentSummarySchema.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSummary {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Model choice matching TypeScript ModelChoiceSchema.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
    pub provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<bool>,
}

/// In-memory agent store for agents.* RPC methods.
#[derive(Default, Clone)]
pub struct AgentStore {
    agents: Arc<RwLock<HashMap<String, AgentSummary>>>,
    default_id: Arc<RwLock<String>>,
}

impl AgentStore {
    /// Initialize with a default agent from config.
    pub async fn init_from_config(&self, config: &crate::config::types::OpenClawConfig) {
        let model = config.primary_model();
        let agent = AgentSummary {
            id: "main".to_string(),
            name: Some("Main Agent".to_string()),
            workspace: None,
            model,
        };
        let mut map = self.agents.write().await;
        map.insert("main".to_string(), agent);
        *self.default_id.write().await = "main".to_string();
    }

    pub async fn list(&self) -> Vec<AgentSummary> {
        self.agents.read().await.values().cloned().collect()
    }

    pub async fn get(&self, id: &str) -> Option<AgentSummary> {
        self.agents.read().await.get(id).cloned()
    }

    pub async fn create(&self, id: &str, name: &str, workspace: &str) -> AgentSummary {
        let agent = AgentSummary {
            id: id.to_string(),
            name: Some(name.to_string()),
            workspace: Some(workspace.to_string()),
            model: None,
        };
        self.agents
            .write()
            .await
            .insert(id.to_string(), agent.clone());
        agent
    }

    pub async fn update(
        &self,
        id: &str,
        name: Option<&str>,
        model: Option<&str>,
    ) -> Option<AgentSummary> {
        let mut map = self.agents.write().await;
        let agent = map.get_mut(id)?;
        if let Some(n) = name {
            agent.name = Some(n.to_string());
        }
        if let Some(m) = model {
            agent.model = Some(m.to_string());
        }
        Some(agent.clone())
    }

    pub async fn delete(&self, id: &str) -> bool {
        self.agents.write().await.remove(id).is_some()
    }

    pub async fn default_id(&self) -> String {
        self.default_id.read().await.clone()
    }
}

/// Get available models based on configured provider.
pub fn get_available_models(config: &crate::config::types::OpenClawConfig) -> Vec<ModelChoice> {
    let mut models = Vec::new();

    // Add configured model
    if let Some(model_str) = config.primary_model() {
        let (provider, name) = if let Some(slash) = model_str.find('/') {
            (
                model_str[..slash].to_string(),
                model_str[slash + 1..].to_string(),
            )
        } else {
            ("openai".to_string(), model_str.clone())
        };
        models.push(ModelChoice {
            id: model_str.clone(),
            name: name.clone(),
            provider,
            context_window: None,
            reasoning: None,
        });
    }

    // Add some well-known models
    let well_known = [
        ("openai/gpt-4.1", "gpt-4.1", "openai", 1000000),
        ("openai/gpt-4.1-mini", "gpt-4.1-mini", "openai", 1000000),
        (
            "anthropic/claude-sonnet-4-20250514",
            "claude-sonnet-4-20250514",
            "anthropic",
            200000,
        ),
        (
            "ollama/qwen3-coder:32b",
            "qwen3-coder:32b",
            "ollama",
            128000,
        ),
    ];

    for (id, name, provider, ctx) in &well_known {
        if !models.iter().any(|m| m.id == *id) {
            models.push(ModelChoice {
                id: id.to_string(),
                name: name.to_string(),
                provider: provider.to_string(),
                context_window: Some(*ctx),
                reasoning: None,
            });
        }
    }

    models
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn agent_crud() {
        let store = AgentStore::default();
        assert!(store.list().await.is_empty());

        store.create("test", "Test Agent", "/workspace").await;
        assert_eq!(store.list().await.len(), 1);
        assert_eq!(
            store.get("test").await.unwrap().name,
            Some("Test Agent".to_string())
        );

        store.update("test", Some("Updated"), None).await;
        assert_eq!(
            store.get("test").await.unwrap().name,
            Some("Updated".to_string())
        );

        assert!(store.delete("test").await);
        assert!(store.list().await.is_empty());
    }

    #[test]
    fn model_choice_serialization() {
        let model = ModelChoice {
            id: "openai/gpt-4.1".to_string(),
            name: "gpt-4.1".to_string(),
            provider: "openai".to_string(),
            context_window: Some(1000000),
            reasoning: None,
        };
        let json = serde_json::to_string(&model).unwrap();
        assert!(json.contains("\"id\":\"openai/gpt-4.1\""));
        assert!(json.contains("\"provider\":\"openai\""));
        assert!(json.contains("\"contextWindow\":1000000"));
        // reasoning should be omitted when None
        assert!(!json.contains("reasoning"));
    }

    #[test]
    fn get_models_includes_configured() {
        let cfg: crate::config::types::OpenClawConfig =
            serde_json::from_str(r#"{"agents":{"defaults":{"model":"openai/qwen3-max"}}}"#)
                .unwrap();
        let models = get_available_models(&cfg);
        assert!(models.iter().any(|m| m.id == "openai/qwen3-max"));
    }
}
