use serde::{Deserialize, Serialize};

/// Gateway bind mode matching TypeScript `GatewayBindMode` in `src/config/types.gateway.ts`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum GatewayBindMode {
    Auto,
    Lan,
    #[default]
    Loopback,
    Custom,
    Tailnet,
}

/// Gateway auth mode matching TypeScript `GatewayAuthMode`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum GatewayAuthMode {
    Token,
    Password,
    TrustedProxy,
}

/// Gateway auth config matching TypeScript `GatewayAuthConfig`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayAuthConfig {
    pub mode: Option<GatewayAuthMode>,
    pub token: Option<String>,
    pub password: Option<String>,
    pub allow_tailscale: Option<bool>,
}

/// Gateway config matching TypeScript `GatewayConfig` in `src/config/types.gateway.ts`.
/// MVP subset — only fields needed for Phase 1.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayConfig {
    pub port: Option<u16>,
    pub mode: Option<String>,
    pub bind: Option<GatewayBindMode>,
    pub custom_bind_host: Option<String>,
    pub auth: Option<GatewayAuthConfig>,
    pub trusted_proxies: Option<Vec<String>>,
}

/// Agent model config — can be a simple "provider/model" string or an object.
/// Matches TypeScript `AgentModelConfig` in `src/config/types.agents.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AgentModelConfig {
    Simple(String),
    Detailed {
        primary: Option<String>,
        fallbacks: Option<Vec<String>>,
    },
}

/// Single agent config matching TypeScript `AgentConfig`.
/// MVP subset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    pub id: String,
    pub default: Option<bool>,
    pub name: Option<String>,
    pub workspace: Option<String>,
    #[serde(rename = "agentDir")]
    pub agent_dir: Option<String>,
    pub model: Option<AgentModelConfig>,
}

/// Agents config matching TypeScript `AgentsConfig`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentsConfig {
    pub defaults: Option<AgentDefaultsConfig>,
    pub list: Option<Vec<AgentConfig>>,
}

/// Agent defaults config — MVP subset matching `AgentDefaultsConfig`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentDefaultsConfig {
    pub model: Option<AgentModelConfig>,
}

/// Top-level OpenClaw config matching TypeScript `OpenClawConfig` in `src/config/types.openclaw.ts`.
/// MVP subset — only fields needed for Phase 1 (gateway + agents).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OpenClawConfig {
    pub gateway: Option<GatewayConfig>,
    pub agents: Option<AgentsConfig>,
}

impl OpenClawConfig {
    /// Resolve the gateway port (default 18789).
    /// Matches TypeScript `startGatewayServer(port = 18789)`.
    pub fn gateway_port(&self) -> u16 {
        self.gateway
            .as_ref()
            .and_then(|g| g.port)
            .unwrap_or(crate::version::DEFAULT_PORT)
    }

    /// Resolve the primary model ref string (e.g. "ollama/qwen3-coder:32b").
    pub fn primary_model(&self) -> Option<String> {
        let agents = self.agents.as_ref()?;

        // Check agents.defaults.model first
        if let Some(defaults) = &agents.defaults {
            if let Some(model) = &defaults.model {
                return match model {
                    AgentModelConfig::Simple(s) => Some(s.clone()),
                    AgentModelConfig::Detailed { primary, .. } => primary.clone(),
                };
            }
        }

        // Then check the default agent in agents.list
        if let Some(list) = &agents.list {
            let default_agent = list.iter().find(|a| a.default == Some(true)).or(list.first());
            if let Some(agent) = default_agent {
                if let Some(model) = &agent.model {
                    return match model {
                        AgentModelConfig::Simple(s) => Some(s.clone()),
                        AgentModelConfig::Detailed { primary, .. } => primary.clone(),
                    };
                }
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gateway_port_default() {
        let cfg = OpenClawConfig::default();
        assert_eq!(cfg.gateway_port(), 18789);
    }

    #[test]
    fn gateway_port_custom() {
        let cfg = OpenClawConfig {
            gateway: Some(GatewayConfig {
                port: Some(9999),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(cfg.gateway_port(), 9999);
    }

    #[test]
    fn parse_simple_model_config() {
        let json = r#"{"agents":{"defaults":{"model":"ollama/qwen3-coder:32b"}}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.primary_model().unwrap(), "ollama/qwen3-coder:32b");
    }

    #[test]
    fn parse_detailed_model_config() {
        let json = r#"{"agents":{"defaults":{"model":{"primary":"openai/gpt-4.1","fallbacks":["anthropic/claude-sonnet-4-20250514"]}}}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.primary_model().unwrap(), "openai/gpt-4.1");
    }

    #[test]
    fn parse_gateway_auth_config() {
        let json = r#"{"gateway":{"port":18789,"auth":{"mode":"token","token":"my-secret"}}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        let auth = cfg.gateway.unwrap().auth.unwrap();
        assert_eq!(auth.mode, Some(GatewayAuthMode::Token));
        assert_eq!(auth.token, Some("my-secret".to_string()));
    }

    #[test]
    fn parse_gateway_bind_modes() {
        for mode in ["auto", "lan", "loopback", "custom", "tailnet"] {
            let json = format!(r#"{{"gateway":{{"bind":"{}"}}}}"#, mode);
            let cfg: OpenClawConfig = serde_json::from_str(&json).unwrap();
            assert!(cfg.gateway.unwrap().bind.is_some(), "failed to parse bind mode: {mode}");
        }
    }

    #[test]
    fn gateway_auth_mode_serde() {
        assert_eq!(
            serde_json::to_string(&GatewayAuthMode::Token).unwrap(),
            "\"token\""
        );
        assert_eq!(
            serde_json::to_string(&GatewayAuthMode::Password).unwrap(),
            "\"password\""
        );
        assert_eq!(
            serde_json::to_string(&GatewayAuthMode::TrustedProxy).unwrap(),
            "\"trusted-proxy\""
        );
    }

    #[test]
    fn primary_model_from_agent_list() {
        let json = r#"{"agents":{"list":[{"id":"main","default":true,"model":"ollama/llama3"}]}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.primary_model().unwrap(), "ollama/llama3");
    }

    #[test]
    fn primary_model_none_when_empty() {
        let cfg = OpenClawConfig::default();
        assert!(cfg.primary_model().is_none());
    }
}
