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
}

impl ProviderRouter {
    /// Build a router from environment/config.
    /// Automatically registers providers based on available API keys.
    pub fn from_env() -> Self {
        let mut providers: HashMap<String, Box<dyn LlmProvider>> = HashMap::new();

        // Ollama is always available (local)
        let ollama_url = std::env::var("OLLAMA_HOST").ok();
        providers.insert(
            "ollama".to_string(),
            Box::new(OllamaProvider::new(ollama_url.as_deref())),
        );

        // OpenAI if key is set
        if let Ok(key) = std::env::var("OPENAI_API_KEY") {
            let base_url = std::env::var("OPENAI_BASE_URL").ok();
            providers.insert(
                "openai".to_string(),
                Box::new(OpenAiProvider::new(&key, base_url.as_deref())),
            );
        }

        // Anthropic if key is set
        if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
            let base_url = std::env::var("ANTHROPIC_BASE_URL").ok();
            providers.insert(
                "anthropic".to_string(),
                Box::new(AnthropicProvider::new(&key, base_url.as_deref())),
            );
        }

        Self { providers }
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
