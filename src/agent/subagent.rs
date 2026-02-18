use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::RwLock;

use crate::agent::scope::ModelRef;

/// A registered sub-agent that can be delegated to by the main agent.
/// Matches TypeScript `src/agents/subagent-registry.ts`.
#[derive(Debug, Clone)]
pub struct SubagentEntry {
    pub agent_id: String,
    pub name: String,
    pub description: Option<String>,
    pub model_ref: Option<ModelRef>,
    pub allowed_tools: Option<Vec<String>>,
}

/// Registry for managing sub-agents.
/// Matches TypeScript `SubagentRegistry` in `src/agents/subagent-registry.ts`.
#[derive(Default, Clone)]
pub struct SubagentRegistry {
    agents: Arc<RwLock<HashMap<String, SubagentEntry>>>,
}

impl SubagentRegistry {
    /// Register a sub-agent.
    pub async fn register(&self, entry: SubagentEntry) {
        let mut map = self.agents.write().await;
        map.insert(entry.agent_id.clone(), entry);
    }

    /// Find a sub-agent by ID.
    pub async fn find(&self, agent_id: &str) -> Option<SubagentEntry> {
        self.agents.read().await.get(agent_id).cloned()
    }

    /// Find a sub-agent by name (case-insensitive).
    pub async fn find_by_name(&self, name: &str) -> Option<SubagentEntry> {
        let lower = name.to_lowercase();
        self.agents.read().await.values()
            .find(|e| e.name.to_lowercase() == lower)
            .cloned()
    }

    /// List all registered sub-agents.
    pub async fn list(&self) -> Vec<SubagentEntry> {
        self.agents.read().await.values().cloned().collect()
    }

    /// Remove a sub-agent.
    pub async fn remove(&self, agent_id: &str) -> bool {
        self.agents.write().await.remove(agent_id).is_some()
    }

    /// Count registered sub-agents.
    pub async fn count(&self) -> usize {
        self.agents.read().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn register_and_find() {
        let reg = SubagentRegistry::default();
        reg.register(SubagentEntry {
            agent_id: "helper".into(),
            name: "Helper Bot".into(),
            description: Some("Helps with tasks".into()),
            model_ref: ModelRef::parse("ollama/llama3"),
            allowed_tools: None,
        }).await;

        let found = reg.find("helper").await;
        assert!(found.is_some());
        assert_eq!(found.unwrap().name, "Helper Bot");
    }

    #[tokio::test]
    async fn find_by_name_case_insensitive() {
        let reg = SubagentRegistry::default();
        reg.register(SubagentEntry {
            agent_id: "a1".into(),
            name: "Code Reviewer".into(),
            description: None,
            model_ref: None,
            allowed_tools: None,
        }).await;

        assert!(reg.find_by_name("code reviewer").await.is_some());
        assert!(reg.find_by_name("CODE REVIEWER").await.is_some());
        assert!(reg.find_by_name("nonexistent").await.is_none());
    }

    #[tokio::test]
    async fn list_and_count() {
        let reg = SubagentRegistry::default();
        assert_eq!(reg.count().await, 0);

        reg.register(SubagentEntry {
            agent_id: "a1".into(), name: "A".into(),
            description: None, model_ref: None, allowed_tools: None,
        }).await;
        reg.register(SubagentEntry {
            agent_id: "a2".into(), name: "B".into(),
            description: None, model_ref: None, allowed_tools: None,
        }).await;

        assert_eq!(reg.count().await, 2);
        assert_eq!(reg.list().await.len(), 2);
    }

    #[tokio::test]
    async fn remove_agent() {
        let reg = SubagentRegistry::default();
        reg.register(SubagentEntry {
            agent_id: "x".into(), name: "X".into(),
            description: None, model_ref: None, allowed_tools: None,
        }).await;

        assert!(reg.remove("x").await);
        assert!(!reg.remove("x").await); // Already removed
        assert_eq!(reg.count().await, 0);
    }
}
