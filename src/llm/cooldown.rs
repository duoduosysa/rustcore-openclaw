//! Model cooldown tracker — prevents rapid retries to failing models.
//! Matches TypeScript `src/agents/model-fallback.ts` cooldown logic.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::RwLock;

/// Default cooldown duration after a model failure.
const DEFAULT_COOLDOWN: Duration = Duration::from_secs(60);

/// Model cooldown tracker.
/// When a model fails, it enters a cooldown period during which it's skipped
/// in favor of fallback models.
#[derive(Clone, Default)]
pub struct ModelCooldownTracker {
    entries: Arc<RwLock<HashMap<String, Instant>>>,
    cooldown: Duration,
}

impl ModelCooldownTracker {
    pub fn new() -> Self {
        Self {
            entries: Arc::new(RwLock::new(HashMap::new())),
            cooldown: DEFAULT_COOLDOWN,
        }
    }

    pub fn with_cooldown(cooldown: Duration) -> Self {
        Self {
            entries: Arc::new(RwLock::new(HashMap::new())),
            cooldown,
        }
    }

    /// Record a failure for a model (starts cooldown).
    pub async fn record_failure(&self, model_key: &str) {
        let mut map = self.entries.write().await;
        map.insert(model_key.to_string(), Instant::now());
    }

    /// Check if a model is currently in cooldown.
    pub async fn is_cooling_down(&self, model_key: &str) -> bool {
        let map = self.entries.read().await;
        match map.get(model_key) {
            Some(failed_at) => failed_at.elapsed() < self.cooldown,
            None => false,
        }
    }

    /// Record success for a model (clears cooldown).
    pub async fn record_success(&self, model_key: &str) {
        let mut map = self.entries.write().await;
        map.remove(model_key);
    }

    /// Clean up expired cooldowns.
    pub async fn cleanup(&self) {
        let mut map = self.entries.write().await;
        let cooldown = self.cooldown;
        map.retain(|_, failed_at| failed_at.elapsed() < cooldown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn no_cooldown_initially() {
        let tracker = ModelCooldownTracker::new();
        assert!(!tracker.is_cooling_down("openai/gpt-4").await);
    }

    #[tokio::test]
    async fn cooldown_after_failure() {
        let tracker = ModelCooldownTracker::with_cooldown(Duration::from_secs(60));
        tracker.record_failure("openai/gpt-4").await;
        assert!(tracker.is_cooling_down("openai/gpt-4").await);
        assert!(!tracker.is_cooling_down("anthropic/claude").await);
    }

    #[tokio::test]
    async fn success_clears_cooldown() {
        let tracker = ModelCooldownTracker::with_cooldown(Duration::from_secs(60));
        tracker.record_failure("m1").await;
        assert!(tracker.is_cooling_down("m1").await);
        tracker.record_success("m1").await;
        assert!(!tracker.is_cooling_down("m1").await);
    }

    #[tokio::test]
    async fn cooldown_expires() {
        let tracker = ModelCooldownTracker::with_cooldown(Duration::from_millis(5));
        tracker.record_failure("m1").await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(!tracker.is_cooling_down("m1").await);
    }

    #[tokio::test]
    async fn cleanup_removes_expired() {
        let tracker = ModelCooldownTracker::with_cooldown(Duration::from_millis(1));
        tracker.record_failure("a").await;
        tracker.record_failure("b").await;
        tokio::time::sleep(Duration::from_millis(5)).await;
        tracker.cleanup().await;
        let map = tracker.entries.read().await;
        assert!(map.is_empty());
    }
}
