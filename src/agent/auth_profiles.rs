use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::RwLock;

use crate::agent::scope::ModelRef;

/// An authentication profile for an LLM provider.
/// Matches TypeScript auth profile concept in `src/agents/auth-profiles.ts`.
#[derive(Debug, Clone)]
pub struct AuthProfile {
    pub id: String,
    pub provider: String,
    pub api_key: String,
    pub base_url: Option<String>,
    pub priority: u32,
}

/// Cooldown state for a profile that has failed.
#[derive(Debug, Clone)]
struct CooldownEntry {
    until: Instant,
    reason: String,
}

/// Store for managing multiple auth profiles per provider.
/// Supports priority ordering, cooldown tracking, and rotation.
/// Matches TypeScript `ensureAuthProfileStore` in `src/agents/auth-profiles.ts`.
#[derive(Clone)]
pub struct AuthProfileStore {
    profiles: Arc<RwLock<Vec<AuthProfile>>>,
    cooldowns: Arc<RwLock<HashMap<String, CooldownEntry>>>,
    cooldown_duration: Duration,
}

impl AuthProfileStore {
    pub fn new(cooldown_duration: Duration) -> Self {
        Self {
            profiles: Arc::new(RwLock::new(Vec::new())),
            cooldowns: Arc::new(RwLock::new(HashMap::new())),
            cooldown_duration,
        }
    }

    /// Default cooldown of 5 minutes.
    pub fn with_default_cooldown() -> Self {
        Self::new(Duration::from_secs(300))
    }

    /// Add a profile.
    pub async fn add_profile(&self, profile: AuthProfile) {
        let mut profiles = self.profiles.write().await;
        profiles.push(profile);
        profiles.sort_by_key(|p| p.priority);
    }

    /// Build profiles from environment variables.
    /// Checks OPENAI_API_KEY, ANTHROPIC_API_KEY, etc.
    pub async fn load_from_env(&self) {
        if let Ok(key) = std::env::var("OPENAI_API_KEY") {
            let base_url = std::env::var("OPENAI_BASE_URL").ok();
            self.add_profile(AuthProfile {
                id: "openai-default".to_string(),
                provider: "openai".to_string(),
                api_key: key,
                base_url,
                priority: 0,
            }).await;
        }
        if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
            let base_url = std::env::var("ANTHROPIC_BASE_URL").ok();
            self.add_profile(AuthProfile {
                id: "anthropic-default".to_string(),
                provider: "anthropic".to_string(),
                api_key: key,
                base_url,
                priority: 0,
            }).await;
        }
    }

    /// Get available profiles for a provider, excluding those in cooldown.
    /// Matches TypeScript `resolveAuthProfileOrder`.
    pub async fn resolve_profile_order(&self, provider: &str) -> Vec<AuthProfile> {
        let profiles = self.profiles.read().await;
        let cooldowns = self.cooldowns.read().await;
        let now = Instant::now();

        profiles
            .iter()
            .filter(|p| p.provider == provider)
            .filter(|p| {
                if let Some(cd) = cooldowns.get(&p.id) {
                    now >= cd.until // Only include if cooldown expired
                } else {
                    true
                }
            })
            .cloned()
            .collect()
    }

    /// Put a profile into cooldown.
    pub async fn set_cooldown(&self, profile_id: &str, reason: &str) {
        let mut cooldowns = self.cooldowns.write().await;
        cooldowns.insert(
            profile_id.to_string(),
            CooldownEntry {
                until: Instant::now() + self.cooldown_duration,
                reason: reason.to_string(),
            },
        );
    }

    /// Check if a profile is in cooldown.
    /// Matches TypeScript `isProfileInCooldown`.
    pub async fn is_in_cooldown(&self, profile_id: &str) -> bool {
        let cooldowns = self.cooldowns.read().await;
        if let Some(cd) = cooldowns.get(profile_id) {
            Instant::now() < cd.until
        } else {
            false
        }
    }

    /// Check if we should probe the primary profile during cooldown.
    /// Returns true ~10% of the time to allow recovery detection.
    /// Matches TypeScript `shouldProbePrimaryDuringCooldown`.
    pub fn should_probe_primary(&self) -> bool {
        // Simple probabilistic probe: ~10% chance
        let r: u8 = rand_byte();
        r < 26 // ~10% of 256
    }

    /// Clear all cooldowns (useful for testing).
    pub async fn clear_cooldowns(&self) {
        self.cooldowns.write().await.clear();
    }

    /// Get the number of registered profiles.
    pub async fn profile_count(&self) -> usize {
        self.profiles.read().await.len()
    }
}

fn rand_byte() -> u8 {
    // Simple non-crypto random using system time
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (t.subsec_nanos() % 256) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn add_and_resolve_profiles() {
        let store = AuthProfileStore::with_default_cooldown();
        store.add_profile(AuthProfile {
            id: "p1".into(), provider: "openai".into(),
            api_key: "key1".into(), base_url: None, priority: 1,
        }).await;
        store.add_profile(AuthProfile {
            id: "p2".into(), provider: "openai".into(),
            api_key: "key2".into(), base_url: None, priority: 0,
        }).await;

        let order = store.resolve_profile_order("openai").await;
        assert_eq!(order.len(), 2);
        assert_eq!(order[0].id, "p2"); // Lower priority number = higher priority
        assert_eq!(order[1].id, "p1");
    }

    #[tokio::test]
    async fn cooldown_excludes_profile() {
        let store = AuthProfileStore::new(Duration::from_secs(60));
        store.add_profile(AuthProfile {
            id: "p1".into(), provider: "openai".into(),
            api_key: "key1".into(), base_url: None, priority: 0,
        }).await;
        store.add_profile(AuthProfile {
            id: "p2".into(), provider: "openai".into(),
            api_key: "key2".into(), base_url: None, priority: 1,
        }).await;

        store.set_cooldown("p1", "rate_limited").await;
        assert!(store.is_in_cooldown("p1").await);
        assert!(!store.is_in_cooldown("p2").await);

        let order = store.resolve_profile_order("openai").await;
        assert_eq!(order.len(), 1);
        assert_eq!(order[0].id, "p2");
    }

    #[tokio::test]
    async fn cooldown_expires() {
        let store = AuthProfileStore::new(Duration::from_millis(50));
        store.add_profile(AuthProfile {
            id: "p1".into(), provider: "test".into(),
            api_key: "k".into(), base_url: None, priority: 0,
        }).await;

        store.set_cooldown("p1", "test").await;
        assert!(store.is_in_cooldown("p1").await);

        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(!store.is_in_cooldown("p1").await);

        let order = store.resolve_profile_order("test").await;
        assert_eq!(order.len(), 1);
    }

    #[tokio::test]
    async fn different_providers_isolated() {
        let store = AuthProfileStore::with_default_cooldown();
        store.add_profile(AuthProfile {
            id: "o1".into(), provider: "openai".into(),
            api_key: "k".into(), base_url: None, priority: 0,
        }).await;
        store.add_profile(AuthProfile {
            id: "a1".into(), provider: "anthropic".into(),
            api_key: "k".into(), base_url: None, priority: 0,
        }).await;

        assert_eq!(store.resolve_profile_order("openai").await.len(), 1);
        assert_eq!(store.resolve_profile_order("anthropic").await.len(), 1);
        assert_eq!(store.resolve_profile_order("ollama").await.len(), 0);
    }

    #[tokio::test]
    async fn clear_cooldowns_works() {
        let store = AuthProfileStore::new(Duration::from_secs(600));
        store.add_profile(AuthProfile {
            id: "p1".into(), provider: "test".into(),
            api_key: "k".into(), base_url: None, priority: 0,
        }).await;
        store.set_cooldown("p1", "test").await;
        assert!(store.is_in_cooldown("p1").await);

        store.clear_cooldowns().await;
        assert!(!store.is_in_cooldown("p1").await);
    }
}
