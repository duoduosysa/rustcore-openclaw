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
    #[serde(rename = "systemPrompt")]
    pub system_prompt: Option<String>,
}

/// Agents config matching TypeScript `AgentsConfig`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentsConfig {
    pub defaults: Option<AgentDefaultsConfig>,
    pub list: Option<Vec<AgentConfig>>,
}

/// Agent defaults config — MVP subset matching `AgentDefaultsConfig`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDefaultsConfig {
    pub model: Option<AgentModelConfig>,
    /// Agent timeout in seconds. Matches TS `agents.defaults.timeoutSeconds`.
    pub timeout_seconds: Option<u64>,
    /// Typing indicator interval in seconds.
    pub typing_interval_seconds: Option<f64>,
    /// Timezone for timestamp injection. Matches TS `agents.defaults.timezone`.
    /// e.g. "Asia/Shanghai", "America/New_York", "UTC"
    pub timezone: Option<String>,
    /// Workspace directory override. Matches TS `agents.defaults.workspace`.
    pub workspace: Option<String>,
    /// Skip bootstrap file creation. Matches TS `agents.defaults.skipBootstrap`.
    pub skip_bootstrap: Option<bool>,
}

/// LLM provider credentials config.
/// Allows API keys and base URLs to be set in config.json5 instead of env vars.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProviderConfig {
    pub api_key: Option<String>,
    pub base_url: Option<String>,
}

/// LLM config section.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LlmConfig {
    pub openai: Option<LlmProviderConfig>,
    pub anthropic: Option<LlmProviderConfig>,
    pub ollama: Option<LlmProviderConfig>,
}

/// Web search configuration.
/// Matches TypeScript `tools.web.search` config section.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSearchConfig {
    pub enabled: Option<bool>,
    pub provider: Option<String>,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub count: Option<u32>,
}

/// Tools configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolsConfig {
    pub web_search: Option<WebSearchConfig>,
}

/// Send policy action. Matches TS `SessionSendPolicyAction`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SendPolicyAction {
    Allow,
    Deny,
}

/// Send policy match criteria. Matches TS `SessionSendPolicyMatch`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendPolicyMatch {
    pub channel: Option<String>,
    pub chat_type: Option<String>,
    pub key_prefix: Option<String>,
    pub raw_key_prefix: Option<String>,
}

/// Send policy rule. Matches TS `SessionSendPolicyRule`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendPolicyRule {
    pub action: SendPolicyAction,
    #[serde(rename = "match")]
    pub match_criteria: Option<SendPolicyMatch>,
}

/// Send policy config. Matches TS `SessionSendPolicyConfig`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SendPolicyConfig {
    pub default: Option<String>,
    pub rules: Option<Vec<SendPolicyRule>>,
}

/// Session config matching TS `SessionConfig` in `src/config/types.session.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionConfig {
    pub send_policy: Option<SendPolicyConfig>,
    pub main_key: Option<String>,
    pub typing_interval_seconds: Option<f64>,
}

/// TTS config section matching TS `TtsConfig` in `src/config/types.tts.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsProviderConfig {
    /// Auto-TTS mode: "off" | "always" | "inbound" | "tagged"
    pub auto: Option<String>,
    /// Legacy: enable auto-TTS when `auto` is not set.
    pub enabled: Option<bool>,
    /// Apply TTS to final replies only or to all replies: "final" | "all"
    pub mode: Option<String>,
    /// Primary TTS provider: "openai" | "elevenlabs" | "edge"
    pub provider: Option<String>,
    /// Optional model override for TTS auto-summary.
    pub summary_model: Option<String>,
    /// ElevenLabs configuration.
    pub elevenlabs: Option<TtsElevenLabsConfig>,
    /// OpenAI configuration.
    pub openai: Option<TtsOpenAiConfig>,
    /// Microsoft Edge configuration.
    pub edge: Option<TtsEdgeConfig>,
    /// Optional path for local TTS user preferences JSON.
    pub prefs_path: Option<String>,
    /// Hard cap for text sent to TTS (chars).
    pub max_text_length: Option<usize>,
    /// API request timeout (ms).
    pub timeout_ms: Option<u64>,
    // Legacy flat fields (kept for backward compat)
    pub voice: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
}

/// ElevenLabs TTS configuration. Matches TS `TtsConfig.elevenlabs`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsElevenLabsConfig {
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub voice_id: Option<String>,
    pub model_id: Option<String>,
    pub seed: Option<u32>,
    pub language_code: Option<String>,
}

/// OpenAI TTS configuration. Matches TS `TtsConfig.openai`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsOpenAiConfig {
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub voice: Option<String>,
}

/// Edge TTS configuration. Matches TS `TtsConfig.edge`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsEdgeConfig {
    pub enabled: Option<bool>,
    pub voice: Option<String>,
    pub lang: Option<String>,
    pub output_format: Option<String>,
    pub pitch: Option<String>,
    pub rate: Option<String>,
    pub volume: Option<String>,
    pub timeout_ms: Option<u64>,
}

/// Talk (voice mode) config. Matches TS `config.talk`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkConfig {
    pub voice_id: Option<String>,
    pub model_id: Option<String>,
    pub output_format: Option<String>,
    pub api_key: Option<String>,
    pub interrupt_on_speech: Option<bool>,
}

/// Top-level OpenClaw config matching TypeScript `OpenClawConfig` in `src/config/types.openclaw.ts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OpenClawConfig {
    pub gateway: Option<GatewayConfig>,
    pub agents: Option<AgentsConfig>,
    pub llm: Option<LlmConfig>,
    pub tools: Option<ToolsConfig>,
    pub session: Option<SessionConfig>,
    pub tts: Option<TtsProviderConfig>,
    pub talk: Option<TalkConfig>,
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

    /// Resolve LLM API key: config.llm.{provider}.apiKey > env var.
    pub fn resolve_api_key(&self, provider: &str) -> Option<String> {
        // Try config first
        if let Some(llm) = &self.llm {
            let provider_cfg = match provider {
                "openai" => llm.openai.as_ref(),
                "anthropic" => llm.anthropic.as_ref(),
                "ollama" => llm.ollama.as_ref(),
                _ => None,
            };
            if let Some(cfg) = provider_cfg {
                if let Some(key) = &cfg.api_key {
                    if !key.is_empty() {
                        return Some(key.clone());
                    }
                }
            }
        }
        // Fall back to env var
        let env_key = match provider {
            "openai" => "OPENAI_API_KEY",
            "anthropic" => "ANTHROPIC_API_KEY",
            _ => return None,
        };
        std::env::var(env_key).ok().filter(|v| !v.is_empty())
    }

    /// Resolve LLM base URL: config.llm.{provider}.baseUrl > env var > default.
    pub fn resolve_base_url(&self, provider: &str) -> String {
        // Try config first
        if let Some(llm) = &self.llm {
            let provider_cfg = match provider {
                "openai" => llm.openai.as_ref(),
                "anthropic" => llm.anthropic.as_ref(),
                "ollama" => llm.ollama.as_ref(),
                _ => None,
            };
            if let Some(cfg) = provider_cfg {
                if let Some(url) = &cfg.base_url {
                    if !url.is_empty() {
                        return url.clone();
                    }
                }
            }
        }
        // Fall back to env var, then default
        match provider {
            "openai" => std::env::var("OPENAI_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".to_string()),
            "anthropic" => std::env::var("ANTHROPIC_BASE_URL")
                .unwrap_or_else(|_| "https://api.anthropic.com".to_string()),
            "ollama" => std::env::var("OLLAMA_HOST")
                .unwrap_or_else(|_| "http://127.0.0.1:11434".to_string()),
            _ => String::new(),
        }
    }

    /// Resolve fallback model refs from config.
    /// Only available when using Detailed model config format.
    pub fn fallback_models(&self) -> Vec<String> {
        let agents = match &self.agents {
            Some(a) => a,
            None => return vec![],
        };
        if let Some(defaults) = &agents.defaults {
            if let Some(AgentModelConfig::Detailed { fallbacks, .. }) = &defaults.model {
                return fallbacks.clone().unwrap_or_default();
            }
        }
        vec![]
    }

    /// Resolve channel agent overrides from config.
    /// Matches TS routing/agent-override.ts.
    pub fn channel_agent_overrides(&self) -> Vec<crate::channels::plugin::ChannelAgentOverride> {
        // In the TS version these come from config.routing.agentOverrides
        // For now we return an empty list; config parsing can be extended later.
        vec![]
    }

    /// Resolve channel allowlist from config.
    /// Matches TS routing/allowlist.ts.
    pub fn channel_allowlist(&self) -> Vec<crate::channels::plugin::AllowlistEntry> {
        vec![]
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
            let default_agent = list
                .iter()
                .find(|a| a.default == Some(true))
                .or(list.first());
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
            assert!(
                cfg.gateway.unwrap().bind.is_some(),
                "failed to parse bind mode: {mode}"
            );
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

    #[test]
    fn parse_llm_config() {
        let json = r#"{
            "llm": {
                "openai": {
                    "apiKey": "sk-test123",
                    "baseUrl": "https://dashscope.aliyuncs.com/compatible-mode/v1"
                }
            }
        }"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        assert_eq!(
            cfg.resolve_api_key("openai"),
            Some("sk-test123".to_string())
        );
        assert_eq!(
            cfg.resolve_base_url("openai"),
            "https://dashscope.aliyuncs.com/compatible-mode/v1"
        );
    }

    #[test]
    fn resolve_base_url_defaults() {
        let cfg = OpenClawConfig::default();
        assert!(
            cfg.resolve_base_url("openai").contains("openai.com")
                || cfg.resolve_base_url("openai").contains("dashscope")
        );
        assert!(cfg.resolve_base_url("ollama").contains("11434"));
    }
}
