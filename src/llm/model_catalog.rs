//! Dynamic model catalog — fetches available models from configured providers.
//! Matches TypeScript `src/agents/model-catalog.ts` + `src/gateway/server-model-catalog.ts`.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::config::types::OpenClawConfig;
use crate::logging::create_subsystem_logger;

/// A model catalog entry.
/// Matches TS `ModelCatalogEntry`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalogEntry {
    pub id: String,
    pub name: String,
    pub provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<Vec<String>>,
}

impl ModelCatalogEntry {
    /// Check if this model supports image/vision input.
    pub fn supports_vision(&self) -> bool {
        self.input
            .as_ref()
            .map(|i| i.iter().any(|s| s == "image"))
            .unwrap_or(false)
    }
}

/// Cached model catalog with TTL-based refresh.
#[derive(Clone)]
pub struct ModelCatalog {
    cache: Arc<RwLock<CatalogCache>>,
    config: Arc<OpenClawConfig>,
}

struct CatalogCache {
    entries: Vec<ModelCatalogEntry>,
    fetched_at: Option<std::time::Instant>,
    ttl: Duration,
}

/// Default cache TTL (5 minutes).
const DEFAULT_CACHE_TTL: Duration = Duration::from_secs(300);

impl ModelCatalog {
    /// Create a new model catalog from config.
    pub fn new(config: &OpenClawConfig) -> Self {
        Self {
            cache: Arc::new(RwLock::new(CatalogCache {
                entries: Vec::new(),
                fetched_at: None,
                ttl: DEFAULT_CACHE_TTL,
            })),
            config: Arc::new(config.clone()),
        }
    }

    /// Create with custom TTL.
    pub fn with_ttl(config: &OpenClawConfig, ttl: Duration) -> Self {
        Self {
            cache: Arc::new(RwLock::new(CatalogCache {
                entries: Vec::new(),
                fetched_at: None,
                ttl,
            })),
            config: Arc::new(config.clone()),
        }
    }

    /// Get all models, using cache if available.
    pub async fn list(&self) -> Vec<ModelCatalogEntry> {
        {
            let cache = self.cache.read().await;
            if let Some(fetched_at) = cache.fetched_at {
                if fetched_at.elapsed() < cache.ttl {
                    return cache.entries.clone();
                }
            }
        }
        self.refresh().await
    }

    /// Force refresh the catalog from all providers.
    pub async fn refresh(&self) -> Vec<ModelCatalogEntry> {
        let log = create_subsystem_logger("model-catalog");
        let mut all_models = Vec::new();

        // Fetch from OpenAI-compatible API (also covers 阿里云 DashScope)
        if self.config.resolve_api_key("openai").is_some() {
            match fetch_openai_models(&self.config).await {
                Ok(models) => {
                    log.debug(&format!("openai: {} models", models.len()));
                    all_models.extend(models);
                }
                Err(e) => log.warn(&format!("openai model fetch failed: {e}")),
            }
        }

        // Fetch from Ollama (local)
        match fetch_ollama_models(&self.config).await {
            Ok(models) => {
                log.debug(&format!("ollama: {} models", models.len()));
                all_models.extend(models);
            }
            Err(e) => log.debug(&format!("ollama not available: {e}")),
        }

        // Anthropic — hardcoded list (no list API)
        if self.config.resolve_api_key("anthropic").is_some() {
            all_models.extend(anthropic_known_models());
            log.debug(&format!(
                "anthropic: {} models (hardcoded)",
                anthropic_known_models().len()
            ));
        }

        // Sort by provider then name
        all_models.sort_by(|a, b| {
            a.provider.cmp(&b.provider).then(a.name.cmp(&b.name))
        });

        // Update cache
        let mut cache = self.cache.write().await;
        cache.entries = all_models.clone();
        cache.fetched_at = Some(std::time::Instant::now());

        log.info(&format!("catalog loaded: {} models total", all_models.len()));
        all_models
    }

    /// Invalidate the cache.
    pub async fn invalidate(&self) {
        let mut cache = self.cache.write().await;
        cache.fetched_at = None;
    }
}

/// Fetch models from OpenAI-compatible `/v1/models` endpoint.
async fn fetch_openai_models(config: &OpenClawConfig) -> Result<Vec<ModelCatalogEntry>, String> {
    let api_key = config
        .resolve_api_key("openai")
        .ok_or("no OpenAI API key")?;
    let base_url = config.resolve_base_url("openai");
    let url = format!("{}/models", base_url.trim_end_matches('/'));

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("http client: {e}"))?;

    let resp = client
        .get(&url)
        .header("Authorization", format!("Bearer {api_key}"))
        .send()
        .await
        .map_err(|e| format!("request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }

    let body: serde_json::Value = resp.json().await.map_err(|e| format!("parse: {e}"))?;
    let models = body["data"]
        .as_array()
        .ok_or("missing data array")?
        .iter()
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            Some(ModelCatalogEntry {
                name: id.clone(),
                id,
                provider: "openai".to_string(),
                context_window: None,
                reasoning: None,
                input: None,
            })
        })
        .collect();

    Ok(models)
}

/// Fetch models from Ollama `/api/tags` endpoint.
async fn fetch_ollama_models(config: &OpenClawConfig) -> Result<Vec<ModelCatalogEntry>, String> {
    let base_url = config.resolve_base_url("ollama");
    let url = format!("{}/api/tags", base_url.trim_end_matches('/'));

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("http client: {e}"))?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }

    let body: serde_json::Value = resp.json().await.map_err(|e| format!("parse: {e}"))?;
    let models = body["models"]
        .as_array()
        .ok_or("missing models array")?
        .iter()
        .filter_map(|m| {
            let name = m["name"].as_str()?.to_string();
            Some(ModelCatalogEntry {
                id: name.clone(),
                name,
                provider: "ollama".to_string(),
                context_window: None,
                reasoning: None,
                input: None,
            })
        })
        .collect();

    Ok(models)
}

/// Hardcoded Anthropic model list (Anthropic has no list API).
fn anthropic_known_models() -> Vec<ModelCatalogEntry> {
    let models = [
        ("claude-sonnet-4-20250514", "Claude Sonnet 4", 200_000, true),
        ("claude-opus-4-20250514", "Claude Opus 4", 200_000, true),
        ("claude-3-5-haiku-20241022", "Claude 3.5 Haiku", 200_000, false),
    ];

    models
        .iter()
        .map(|(id, name, ctx, reasoning)| ModelCatalogEntry {
            id: id.to_string(),
            name: name.to_string(),
            provider: "anthropic".to_string(),
            context_window: Some(*ctx),
            reasoning: Some(*reasoning),
            input: Some(vec!["text".to_string(), "image".to_string()]),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_entry_serde() {
        let entry = ModelCatalogEntry {
            id: "gpt-4.1".into(),
            name: "GPT-4.1".into(),
            provider: "openai".into(),
            context_window: Some(128_000),
            reasoning: None,
            input: Some(vec!["text".into(), "image".into()]),
        };
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(json["id"], "gpt-4.1");
        assert_eq!(json["contextWindow"], 128_000);
        assert!(json.get("reasoning").is_none());
        assert_eq!(json["input"][1], "image");
    }

    #[test]
    fn supports_vision() {
        let with_image = ModelCatalogEntry {
            id: "test".into(),
            name: "test".into(),
            provider: "test".into(),
            context_window: None,
            reasoning: None,
            input: Some(vec!["text".into(), "image".into()]),
        };
        assert!(with_image.supports_vision());

        let text_only = ModelCatalogEntry {
            id: "test".into(),
            name: "test".into(),
            provider: "test".into(),
            context_window: None,
            reasoning: None,
            input: Some(vec!["text".into()]),
        };
        assert!(!text_only.supports_vision());

        let no_input = ModelCatalogEntry {
            id: "test".into(),
            name: "test".into(),
            provider: "test".into(),
            context_window: None,
            reasoning: None,
            input: None,
        };
        assert!(!no_input.supports_vision());
    }

    #[test]
    fn anthropic_known_models_list() {
        let models = anthropic_known_models();
        assert!(models.len() >= 3);
        assert!(models.iter().all(|m| m.provider == "anthropic"));
        assert!(models.iter().any(|m| m.id.contains("sonnet")));
        assert!(models.iter().any(|m| m.id.contains("opus")));
        assert!(models.iter().any(|m| m.id.contains("haiku")));
    }

    #[tokio::test]
    async fn catalog_cache_invalidate() {
        let config = OpenClawConfig::default();
        let catalog = ModelCatalog::with_ttl(&config, Duration::from_secs(3600));

        // List will try to fetch but likely fail (no real providers)
        let models = catalog.list().await;
        // Should have fetched (even if empty)
        {
            let cache = catalog.cache.read().await;
            assert!(cache.fetched_at.is_some());
        }

        catalog.invalidate().await;
        {
            let cache = catalog.cache.read().await;
            assert!(cache.fetched_at.is_none());
        }
    }

    #[test]
    fn entry_deserialization() {
        let json = r#"{
            "id": "qwen3-235b-a22b",
            "name": "Qwen3 235B",
            "provider": "openai",
            "contextWindow": 131072
        }"#;
        let entry: ModelCatalogEntry = serde_json::from_str(json).unwrap();
        assert_eq!(entry.id, "qwen3-235b-a22b");
        assert_eq!(entry.context_window, Some(131072));
        assert!(!entry.supports_vision());
    }

    #[test]
    fn entries_sort_by_provider_then_name() {
        let mut entries = vec![
            ModelCatalogEntry {
                id: "b".into(), name: "B".into(), provider: "openai".into(),
                context_window: None, reasoning: None, input: None,
            },
            ModelCatalogEntry {
                id: "a".into(), name: "A".into(), provider: "ollama".into(),
                context_window: None, reasoning: None, input: None,
            },
            ModelCatalogEntry {
                id: "c".into(), name: "C".into(), provider: "anthropic".into(),
                context_window: None, reasoning: None, input: None,
            },
            ModelCatalogEntry {
                id: "a".into(), name: "A".into(), provider: "openai".into(),
                context_window: None, reasoning: None, input: None,
            },
        ];
        entries.sort_by(|a, b| a.provider.cmp(&b.provider).then(a.name.cmp(&b.name)));
        assert_eq!(entries[0].provider, "anthropic");
        assert_eq!(entries[1].provider, "ollama");
        assert_eq!(entries[2].name, "A");
        assert_eq!(entries[3].name, "B");
    }
}
