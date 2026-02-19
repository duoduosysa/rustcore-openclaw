use serde::{Deserialize, Serialize};

/// Embedding provider trait.
/// Matches TypeScript `memory/embeddings.ts`.
#[async_trait::async_trait]
pub trait EmbeddingProvider: Send + Sync {
    /// Generate embeddings for a batch of texts.
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String>;

    /// Get the embedding dimension.
    fn dimension(&self) -> usize;

    /// Get the provider name.
    fn name(&self) -> &str;
}

/// OpenAI-compatible embedding provider.
/// Works with OpenAI, Azure OpenAI, and compatible APIs (e.g. DashScope).
/// Matches TypeScript `memory/embeddings-openai.ts`.
pub struct OpenAiEmbedding {
    client: reqwest::Client,
    api_key: String,
    base_url: String,
    model: String,
    dimension: usize,
}

impl OpenAiEmbedding {
    pub fn new(api_key: &str, base_url: &str, model: &str) -> Self {
        let dimension = match model {
            m if m.contains("text-embedding-3-large") => 3072,
            m if m.contains("text-embedding-3-small") => 1536,
            m if m.contains("text-embedding-ada") => 1536,
            _ => 1536,
        };
        Self {
            client: reqwest::Client::new(),
            api_key: api_key.to_string(),
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
            dimension,
        }
    }

    /// Create from config, falling back to env vars.
    pub fn from_config(config: &crate::config::types::OpenClawConfig) -> Option<Self> {
        let api_key = config.resolve_api_key("openai")?;
        let base_url = config.resolve_base_url("openai");
        Some(Self::new(
            &api_key,
            &base_url,
            "text-embedding-3-small",
        ))
    }
}

#[async_trait::async_trait]
impl EmbeddingProvider for OpenAiEmbedding {
    async fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        let body = serde_json::json!({
            "model": self.model,
            "input": texts,
        });

        let resp = self.client
            .post(&format!("{}/embeddings", self.base_url))
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("embedding request failed: {e}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("embedding error {status}: {body}"));
        }

        let result: EmbeddingResponse = resp.json().await
            .map_err(|e| format!("parse embedding response: {e}"))?;

        Ok(result.data.into_iter().map(|d| d.embedding).collect())
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn name(&self) -> &str {
        "openai"
    }
}

#[derive(Deserialize)]
struct EmbeddingResponse {
    data: Vec<EmbeddingData>,
}

#[derive(Deserialize)]
struct EmbeddingData {
    embedding: Vec<f32>,
}

/// Cosine similarity between two vectors.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    dot / (norm_a * norm_b)
}

/// Maximal Marginal Relevance (MMR) re-ranking.
/// Matches TypeScript `memory/mmr.ts`.
/// Balances relevance and diversity in search results.
pub fn mmr_rerank(
    query_embedding: &[f32],
    candidates: &[(Vec<f32>, usize)], // (embedding, original_index)
    lambda: f32,
    k: usize,
) -> Vec<usize> {
    if candidates.is_empty() || k == 0 {
        return vec![];
    }

    let mut selected: Vec<usize> = Vec::new();
    let mut remaining: Vec<usize> = (0..candidates.len()).collect();

    for _ in 0..k.min(candidates.len()) {
        let mut best_idx = 0;
        let mut best_score = f32::NEG_INFINITY;

        for (ri, &ci) in remaining.iter().enumerate() {
            let relevance = cosine_similarity(query_embedding, &candidates[ci].0);

            let max_sim_to_selected = selected.iter()
                .map(|&si| cosine_similarity(&candidates[ci].0, &candidates[si].0))
                .fold(f32::NEG_INFINITY, f32::max);

            let diversity = if selected.is_empty() { 0.0 } else { max_sim_to_selected };
            let mmr_score = lambda * relevance - (1.0 - lambda) * diversity;

            if mmr_score > best_score {
                best_score = mmr_score;
                best_idx = ri;
            }
        }

        let chosen = remaining.remove(best_idx);
        selected.push(chosen);
    }

    selected.into_iter().map(|i| candidates[i].1).collect()
}

/// Temporal decay factor for memory scoring.
/// Matches TypeScript `memory/temporal-decay.ts`.
/// Newer memories get higher scores.
pub fn temporal_decay(timestamp_ms: u64, now_ms: u64, half_life_days: f64) -> f64 {
    if timestamp_ms >= now_ms {
        return 1.0;
    }
    let age_ms = (now_ms - timestamp_ms) as f64;
    let half_life_ms = half_life_days * 24.0 * 3600.0 * 1000.0;
    (-age_ms * (2.0_f64.ln()) / half_life_ms).exp()
}

/// Hybrid search: combine FTS keyword results with vector similarity results.
/// Matches TypeScript `memory/hybrid.ts`.
pub fn hybrid_score(keyword_score: f64, vector_score: f64, keyword_weight: f64) -> f64 {
    keyword_weight * keyword_score + (1.0 - keyword_weight) * vector_score
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_sim_identical() {
        let a = vec![1.0, 0.0, 0.0];
        let b = vec![1.0, 0.0, 0.0];
        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn cosine_sim_orthogonal() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        assert!(cosine_similarity(&a, &b).abs() < 1e-6);
    }

    #[test]
    fn cosine_sim_opposite() {
        let a = vec![1.0, 0.0];
        let b = vec![-1.0, 0.0];
        assert!((cosine_similarity(&a, &b) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn mmr_basic() {
        let query = vec![1.0, 0.0, 0.0];
        let candidates = vec![
            (vec![0.9, 0.1, 0.0], 0),
            (vec![0.8, 0.2, 0.0], 1),
            (vec![0.0, 0.0, 1.0], 2), // diverse
        ];
        let selected = mmr_rerank(&query, &candidates, 0.5, 3);
        assert_eq!(selected.len(), 3);
        // First should be most relevant
        assert_eq!(selected[0], 0);
    }

    #[test]
    fn mmr_empty() {
        let query = vec![1.0];
        let selected = mmr_rerank(&query, &[], 0.5, 5);
        assert!(selected.is_empty());
    }

    #[test]
    fn temporal_decay_recent() {
        let now = 1708300000000u64;
        let recent = now - 3600_000; // 1 hour ago
        let decay = temporal_decay(recent, now, 7.0); // 7-day half-life
        assert!(decay > 0.99, "recent memory should have high decay: {decay}");
    }

    #[test]
    fn temporal_decay_old() {
        let now = 1708300000000u64;
        let old = now - 30 * 24 * 3600 * 1000; // 30 days ago
        let decay = temporal_decay(old, now, 7.0);
        assert!(decay < 0.1, "old memory should have low decay: {decay}");
    }

    #[test]
    fn temporal_decay_half_life() {
        let now = 1708300000000u64;
        let half_life_ms = 7 * 24 * 3600 * 1000; // exactly 7 days
        let at_half = now - half_life_ms;
        let decay = temporal_decay(at_half, now, 7.0);
        assert!((decay - 0.5).abs() < 0.01, "at half-life should be ~0.5: {decay}");
    }

    #[test]
    fn hybrid_score_balanced() {
        let score = hybrid_score(0.8, 0.6, 0.5);
        assert!((score - 0.7).abs() < 1e-6);
    }

    #[test]
    fn hybrid_score_keyword_only() {
        let score = hybrid_score(0.9, 0.1, 1.0);
        assert!((score - 0.9).abs() < 1e-6);
    }
}
