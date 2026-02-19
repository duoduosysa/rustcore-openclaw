//! Auth rate limiting — IP-based connection/authentication throttling.
//! Matches TypeScript `src/gateway/auth-rate-limit.ts`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::RwLock;

use crate::logging::create_subsystem_logger;

/// Default rate limit configuration.
const DEFAULT_WINDOW: Duration = Duration::from_secs(60);
const DEFAULT_MAX_ATTEMPTS: u32 = 10;
const DEFAULT_BLOCK_DURATION: Duration = Duration::from_secs(300);

/// Rate limit configuration.
/// Matches TypeScript `RateLimitConfig` in `src/gateway/auth-rate-limit.ts`.
#[derive(Debug, Clone)]
pub struct RateLimitConfig {
    pub window: Duration,
    pub max_attempts: u32,
    pub block_duration: Duration,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            window: DEFAULT_WINDOW,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            block_duration: DEFAULT_BLOCK_DURATION,
        }
    }
}

/// Per-IP tracking entry.
#[derive(Debug, Clone)]
struct IpEntry {
    attempts: Vec<Instant>,
    blocked_until: Option<Instant>,
}

/// Auth rate limiter — tracks failed auth attempts per IP.
/// Matches TypeScript `createAuthRateLimiter` in `src/gateway/auth-rate-limit.ts`.
#[derive(Clone)]
pub struct AuthRateLimiter {
    config: RateLimitConfig,
    entries: Arc<RwLock<HashMap<String, IpEntry>>>,
}

/// Rate limit check result.
#[derive(Debug, Clone, PartialEq)]
pub enum RateLimitResult {
    Allowed,
    Blocked { retry_after_ms: u64 },
}

impl AuthRateLimiter {
    /// Create a new rate limiter with default config.
    pub fn new() -> Self {
        Self::with_config(RateLimitConfig::default())
    }

    /// Create with custom config.
    pub fn with_config(config: RateLimitConfig) -> Self {
        Self {
            config,
            entries: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Check if an IP is allowed to attempt authentication.
    /// Returns `Allowed` or `Blocked` with retry-after duration.
    pub async fn check(&self, ip: &str) -> RateLimitResult {
        let mut entries = self.entries.write().await;
        let now = Instant::now();

        let entry = entries.entry(ip.to_string()).or_insert(IpEntry {
            attempts: Vec::new(),
            blocked_until: None,
        });

        // Check if blocked
        if let Some(blocked_until) = entry.blocked_until {
            if now < blocked_until {
                let remaining = blocked_until.duration_since(now);
                return RateLimitResult::Blocked {
                    retry_after_ms: remaining.as_millis() as u64,
                };
            }
            // Block expired, reset
            entry.blocked_until = None;
            entry.attempts.clear();
        }

        // Prune old attempts outside the window
        let window_start = now - self.config.window;
        entry.attempts.retain(|t| *t > window_start);

        RateLimitResult::Allowed
    }

    /// Record a failed authentication attempt for an IP.
    /// May trigger a block if max attempts exceeded.
    pub async fn record_failure(&self, ip: &str) {
        let mut entries = self.entries.write().await;
        let now = Instant::now();
        let log = create_subsystem_logger("rate-limit");

        let entry = entries.entry(ip.to_string()).or_insert(IpEntry {
            attempts: Vec::new(),
            blocked_until: None,
        });

        entry.attempts.push(now);

        // Prune old attempts outside the window
        let window_start = now - self.config.window;
        entry.attempts.retain(|t| *t > window_start);

        if entry.attempts.len() as u32 >= self.config.max_attempts {
            entry.blocked_until = Some(now + self.config.block_duration);
            log.warn(&format!(
                "IP {} blocked for {}s after {} failed auth attempts",
                ip,
                self.config.block_duration.as_secs(),
                entry.attempts.len()
            ));
        }
    }

    /// Record a successful authentication (resets the failure counter).
    pub async fn record_success(&self, ip: &str) {
        let mut entries = self.entries.write().await;
        entries.remove(ip);
    }

    /// Clean up expired entries (call periodically from maintenance timer).
    pub async fn cleanup(&self) {
        let mut entries = self.entries.write().await;
        let now = Instant::now();
        let window_start = now - self.config.window;
        entries.retain(|_, entry| {
            // Keep if still blocked
            if let Some(blocked_until) = entry.blocked_until {
                if now < blocked_until {
                    return true;
                }
                entry.blocked_until = None;
            }
            // Prune old attempts
            entry.attempts.retain(|t| *t > window_start);
            !entry.attempts.is_empty()
        });
    }
}

impl Default for AuthRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn allows_under_limit() {
        let limiter = AuthRateLimiter::new();
        assert_eq!(limiter.check("1.2.3.4").await, RateLimitResult::Allowed);
    }

    #[tokio::test]
    async fn blocks_after_max_attempts() {
        let limiter = AuthRateLimiter::with_config(RateLimitConfig {
            window: Duration::from_secs(60),
            max_attempts: 3,
            block_duration: Duration::from_secs(300),
        });

        let ip = "10.0.0.1";
        limiter.record_failure(ip).await;
        limiter.record_failure(ip).await;
        assert_eq!(limiter.check(ip).await, RateLimitResult::Allowed);

        limiter.record_failure(ip).await; // 3rd failure = block
        match limiter.check(ip).await {
            RateLimitResult::Blocked { retry_after_ms } => {
                assert!(retry_after_ms > 0);
                assert!(retry_after_ms <= 300_000);
            }
            _ => panic!("should be blocked"),
        }
    }

    #[tokio::test]
    async fn success_resets_counter() {
        let limiter = AuthRateLimiter::with_config(RateLimitConfig {
            window: Duration::from_secs(60),
            max_attempts: 3,
            block_duration: Duration::from_secs(300),
        });

        let ip = "10.0.0.2";
        limiter.record_failure(ip).await;
        limiter.record_failure(ip).await;
        limiter.record_success(ip).await;

        // After success reset, 2 more failures should still be under limit
        limiter.record_failure(ip).await;
        limiter.record_failure(ip).await;
        assert_eq!(limiter.check(ip).await, RateLimitResult::Allowed);
    }

    #[tokio::test]
    async fn different_ips_independent() {
        let limiter = AuthRateLimiter::with_config(RateLimitConfig {
            window: Duration::from_secs(60),
            max_attempts: 2,
            block_duration: Duration::from_secs(300),
        });

        limiter.record_failure("a").await;
        limiter.record_failure("a").await; // blocked
        assert!(matches!(
            limiter.check("a").await,
            RateLimitResult::Blocked { .. }
        ));
        assert_eq!(limiter.check("b").await, RateLimitResult::Allowed);
    }

    #[tokio::test]
    async fn cleanup_removes_expired() {
        let limiter = AuthRateLimiter::with_config(RateLimitConfig {
            window: Duration::from_millis(1),
            max_attempts: 100,
            block_duration: Duration::from_millis(1),
        });

        limiter.record_failure("x").await;
        tokio::time::sleep(Duration::from_millis(10)).await;
        limiter.cleanup().await;

        let entries = limiter.entries.read().await;
        assert!(entries.is_empty());
    }

    #[test]
    fn default_config() {
        let cfg = RateLimitConfig::default();
        assert_eq!(cfg.window, Duration::from_secs(60));
        assert_eq!(cfg.max_attempts, 10);
        assert_eq!(cfg.block_duration, Duration::from_secs(300));
    }
}
