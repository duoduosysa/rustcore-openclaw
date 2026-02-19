use crate::config::types::{AgentModelConfig, OpenClawConfig};

/// A parsed model reference (provider + model name).
/// Matches TypeScript model ref format "provider/model" used throughout OpenClaw.
/// Example: "ollama/qwen3-coder:32b" -> provider="ollama", model="qwen3-coder:32b"
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRef {
    pub provider: String,
    pub model: String,
}

impl ModelRef {
    /// Parse a "provider/model" string into a ModelRef.
    /// Matches TypeScript `resolveConfiguredModelRef` in `src/agents/agent-scope.ts`.
    pub fn parse(s: &str) -> Option<ModelRef> {
        let trimmed = s.trim();
        let slash_pos = trimmed.find('/')?;
        if slash_pos == 0 || slash_pos == trimmed.len() - 1 {
            return None;
        }
        Some(ModelRef {
            provider: trimmed[..slash_pos].to_string(),
            model: trimmed[slash_pos + 1..].to_string(),
        })
    }

    /// Reconstruct the "provider/model" string.
    pub fn to_string(&self) -> String {
        format!("{}/{}", self.provider, self.model)
    }
}

impl std::fmt::Display for ModelRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.provider, self.model)
    }
}

/// Resolve the default agent ID from config.
/// Matches TypeScript `resolveDefaultAgentId` in `src/agents/agent-scope.ts`.
/// Returns the ID of the agent marked as default, or the first agent, or "default".
pub fn resolve_default_agent_id(config: &OpenClawConfig) -> String {
    if let Some(agents) = &config.agents {
        if let Some(list) = &agents.list {
            // First agent with default=true
            if let Some(agent) = list.iter().find(|a| a.default == Some(true)) {
                return agent.id.clone();
            }
            // Otherwise first agent
            if let Some(agent) = list.first() {
                return agent.id.clone();
            }
        }
    }
    "default".to_string()
}

/// Resolve the primary model ref from config.
/// Checks agents.defaults.model, then the default agent's model.
pub fn resolve_primary_model_ref(config: &OpenClawConfig) -> Option<ModelRef> {
    let model_str = config.primary_model()?;
    ModelRef::parse(&model_str)
}

/// Resolve agent ID with per-session and per-channel overrides.
/// Matches TypeScript `resolveAgentIdForSession` in `src/auto-reply/agent-select.ts`.
///
/// Priority: session_agent > channel_agent > default agent from config
pub fn resolve_agent_id_for_session(
    config: &OpenClawConfig,
    session_agent: Option<&str>,
    channel_agent: Option<&str>,
) -> String {
    // Per-session override takes highest priority
    if let Some(sa) = session_agent {
        if !sa.is_empty() {
            // Validate agent exists in config
            if agent_exists_in_config(config, sa) {
                return sa.to_string();
            }
        }
    }

    // Per-channel override is next
    if let Some(ca) = channel_agent {
        if !ca.is_empty() {
            if agent_exists_in_config(config, ca) {
                return ca.to_string();
            }
        }
    }

    // Fall back to default
    resolve_default_agent_id(config)
}

/// Check if an agent ID exists in the config agent list.
fn agent_exists_in_config(config: &OpenClawConfig, agent_id: &str) -> bool {
    if let Some(agents) = &config.agents {
        if let Some(list) = &agents.list {
            return list.iter().any(|a| a.id == agent_id);
        }
    }
    false
}

/// Extract fallback model refs from config.
pub fn resolve_fallback_model_refs(config: &OpenClawConfig) -> Vec<ModelRef> {
    let mut fallbacks = Vec::new();

    if let Some(agents) = &config.agents {
        if let Some(defaults) = &agents.defaults {
            if let Some(AgentModelConfig::Detailed {
                fallbacks: Some(fb),
                ..
            }) = &defaults.model
            {
                for s in fb {
                    if let Some(mr) = ModelRef::parse(s) {
                        fallbacks.push(mr);
                    }
                }
            }
        }
    }

    fallbacks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_model_ref_ollama() {
        let mr = ModelRef::parse("ollama/qwen3-coder:32b").unwrap();
        assert_eq!(mr.provider, "ollama");
        assert_eq!(mr.model, "qwen3-coder:32b");
    }

    #[test]
    fn parse_model_ref_openai() {
        let mr = ModelRef::parse("openai/gpt-4.1").unwrap();
        assert_eq!(mr.provider, "openai");
        assert_eq!(mr.model, "gpt-4.1");
    }

    #[test]
    fn parse_model_ref_anthropic() {
        let mr = ModelRef::parse("anthropic/claude-sonnet-4-20250514").unwrap();
        assert_eq!(mr.provider, "anthropic");
        assert_eq!(mr.model, "claude-sonnet-4-20250514");
    }

    #[test]
    fn parse_model_ref_with_nested_slash() {
        // Some model names may have nested paths
        let mr = ModelRef::parse("openrouter/anthropic/claude-3.5-sonnet").unwrap();
        assert_eq!(mr.provider, "openrouter");
        assert_eq!(mr.model, "anthropic/claude-3.5-sonnet");
    }

    #[test]
    fn parse_model_ref_invalid() {
        assert!(ModelRef::parse("").is_none());
        assert!(ModelRef::parse("noslash").is_none());
        assert!(ModelRef::parse("/model").is_none());
        assert!(ModelRef::parse("provider/").is_none());
    }

    #[test]
    fn model_ref_to_string() {
        let mr = ModelRef {
            provider: "ollama".to_string(),
            model: "llama3".to_string(),
        };
        assert_eq!(mr.to_string(), "ollama/llama3");
    }

    #[test]
    fn resolve_default_agent_id_from_list() {
        let json = r#"{"agents":{"list":[{"id":"helper"},{"id":"main","default":true}]}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        assert_eq!(resolve_default_agent_id(&cfg), "main");
    }

    #[test]
    fn resolve_default_agent_id_first_when_no_default() {
        let json = r#"{"agents":{"list":[{"id":"first"},{"id":"second"}]}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        assert_eq!(resolve_default_agent_id(&cfg), "first");
    }

    #[test]
    fn resolve_default_agent_id_fallback() {
        let cfg = OpenClawConfig::default();
        assert_eq!(resolve_default_agent_id(&cfg), "default");
    }

    #[test]
    fn resolve_primary_model_from_config() {
        let json = r#"{"agents":{"defaults":{"model":"ollama/qwen3-coder:32b"}}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        let mr = resolve_primary_model_ref(&cfg).unwrap();
        assert_eq!(mr.provider, "ollama");
        assert_eq!(mr.model, "qwen3-coder:32b");
    }

    #[test]
    fn resolve_fallback_models() {
        let json = r#"{"agents":{"defaults":{"model":{"primary":"openai/gpt-4.1","fallbacks":["anthropic/claude-sonnet-4-20250514","ollama/llama3"]}}}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        let fbs = resolve_fallback_model_refs(&cfg);
        assert_eq!(fbs.len(), 2);
        assert_eq!(fbs[0].provider, "anthropic");
        assert_eq!(fbs[1].provider, "ollama");
    }
}
