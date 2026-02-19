use std::collections::HashMap;

use crate::agent::scope::ModelRef;
use crate::llm::anthropic::AnthropicProvider;
use crate::llm::ollama::OllamaProvider;
use crate::llm::openai::OpenAiProvider;
use crate::llm::provider::LlmProvider;

/// Routes a "provider/model" string to the correct LlmProvider instance.
/// Matches TypeScript model fallback candidate resolution in
/// `src/agents/model-fallback.ts`.
pub struct ProviderRouter {
    providers: HashMap<String, Box<dyn LlmProvider>>,
    /// Auth profile store for multi-key rotation (used by failover).
    pub auth_store: crate::agent::auth_profiles::AuthProfileStore,
}

impl ProviderRouter {
    /// Build a router from environment variables only.
    pub fn from_env() -> Self {
        let cfg = crate::config::types::OpenClawConfig::default();
        Self::from_config(&cfg)
    }

    /// Build a router from config + env vars.
    /// Config takes priority over env vars for API keys and base URLs.
    /// Matches TypeScript provider resolution in `src/agents/model-fallback.ts`.
    pub fn from_config(config: &crate::config::types::OpenClawConfig) -> Self {
        let mut providers: HashMap<String, Box<dyn LlmProvider>> = HashMap::new();

        // Ollama is always available (local)
        let ollama_url = config.resolve_base_url("ollama");
        providers.insert(
            "ollama".to_string(),
            Box::new(OllamaProvider::new(Some(&ollama_url))),
        );

        // OpenAI (also covers 阿里云 DashScope and other compatible APIs)
        if let Some(key) = config.resolve_api_key("openai") {
            let base_url = config.resolve_base_url("openai");
            providers.insert(
                "openai".to_string(),
                Box::new(OpenAiProvider::new(&key, Some(&base_url))),
            );
        }

        // Anthropic
        if let Some(key) = config.resolve_api_key("anthropic") {
            let base_url = config.resolve_base_url("anthropic");
            providers.insert(
                "anthropic".to_string(),
                Box::new(AnthropicProvider::new(&key, Some(&base_url))),
            );
        }

        Self {
            providers,
            auth_store: crate::agent::auth_profiles::AuthProfileStore::new(
                std::time::Duration::from_secs(60),
            ),
        }
    }

    /// Get the provider for a given model ref.
    pub fn get_provider(&self, model_ref: &ModelRef) -> Option<&dyn LlmProvider> {
        self.providers.get(&model_ref.provider).map(|p| p.as_ref())
    }

    /// Check if a provider is registered.
    pub fn has_provider(&self, provider_name: &str) -> bool {
        self.providers.contains_key(provider_name)
    }

    /// List registered provider names.
    pub fn provider_names(&self) -> Vec<&str> {
        self.providers.keys().map(|s| s.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn router_always_has_ollama() {
        let router = ProviderRouter::from_env();
        assert!(router.has_provider("ollama"));
    }

    #[test]
    fn router_get_provider_by_model_ref() {
        let router = ProviderRouter::from_env();
        let model_ref = ModelRef::parse("ollama/llama3").unwrap();
        let provider = router.get_provider(&model_ref);
        assert!(provider.is_some());
        assert_eq!(provider.unwrap().name(), "ollama");
    }

    #[test]
    fn router_unknown_provider_returns_none() {
        let router = ProviderRouter::from_env();
        let model_ref = ModelRef::parse("unknown-provider/model").unwrap();
        assert!(router.get_provider(&model_ref).is_none());
    }
}
