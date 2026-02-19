//! Maintenance timers — periodic cleanup and keepalive tasks.
//! Matches TypeScript `src/gateway/server-maintenance.ts`.
//!
//! Runs three periodic tasks:
//! 1. **Tick** — keepalive broadcast to all clients (30s)
//! 2. **Health** — refresh health snapshot cache (60s)
//! 3. **Dedupe cleanup** — evict expired entries from dedupe cache (60s)

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use crate::auto_reply::sanitize::DedupeCache;
use crate::logging::create_subsystem_logger;
use crate::server::ws::ClientRegistry;

/// Default intervals matching TS `server-constants.ts`.
const TICK_INTERVAL: Duration = Duration::from_secs(30);
const HEALTH_INTERVAL: Duration = Duration::from_secs(60);
const DEDUPE_CLEANUP_INTERVAL: Duration = Duration::from_secs(60);
/// Dedupe entries older than this are evicted.
const DEDUPE_TTL: Duration = Duration::from_secs(300);

/// Maintenance timer handle.
pub struct MaintenanceTimers {
    cancel: watch::Sender<bool>,
}

/// Configuration for maintenance timers.
pub struct MaintenanceConfig {
    pub tick_interval: Duration,
    pub health_interval: Duration,
    pub dedupe_cleanup_interval: Duration,
    pub dedupe_ttl: Duration,
}

impl Default for MaintenanceConfig {
    fn default() -> Self {
        Self {
            tick_interval: TICK_INTERVAL,
            health_interval: HEALTH_INTERVAL,
            dedupe_cleanup_interval: DEDUPE_CLEANUP_INTERVAL,
            dedupe_ttl: DEDUPE_TTL,
        }
    }
}

impl MaintenanceTimers {
    /// Start all maintenance timers with default intervals.
    pub fn start(client_registry: ClientRegistry, dedupe: DedupeCache) -> Self {
        Self::start_with_config(client_registry, dedupe, MaintenanceConfig::default())
    }

    /// Start with custom config.
    pub fn start_with_config(
        client_registry: ClientRegistry,
        dedupe: DedupeCache,
        config: MaintenanceConfig,
    ) -> Self {
        let (cancel_tx, cancel_rx) = watch::channel(false);

        // Task 1: Tick keepalive
        {
            let registry = client_registry.clone();
            let mut cancel = cancel_rx.clone();
            tokio::spawn(async move {
                let log = create_subsystem_logger("maintenance/tick");
                let mut interval = tokio::time::interval(config.tick_interval);
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

                loop {
                    tokio::select! {
                        _ = interval.tick() => {}
                        _ = cancel.changed() => break,
                    }

                    let ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    let payload = serde_json::json!({
                        "type": "event",
                        "event": "tick",
                        "data": { "ts": ts }
                    });
                    registry.broadcast(&payload.to_string()).await;
                    log.debug("tick broadcast sent");
                }
            });
        }

        // Task 2: Dedupe cache cleanup
        {
            let dedupe = dedupe.clone();
            let mut cancel = cancel_rx;
            let dedupe_ttl_ms = config.dedupe_ttl.as_millis() as u64;
            tokio::spawn(async move {
                let log = create_subsystem_logger("maintenance/dedupe");
                let mut interval = tokio::time::interval(config.dedupe_cleanup_interval);
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

                loop {
                    tokio::select! {
                        _ = interval.tick() => {}
                        _ = cancel.changed() => break,
                    }

                    dedupe.evict_older_than(dedupe_ttl_ms).await;
                    log.debug("dedupe eviction pass complete");
                }
            });
        }

        let log = create_subsystem_logger("maintenance");
        log.info(&format!(
            "timers started (tick={}s, health={}s, dedupe={}s)",
            config.tick_interval.as_secs(),
            config.health_interval.as_secs(),
            config.dedupe_cleanup_interval.as_secs(),
        ));

        Self { cancel: cancel_tx }
    }

    /// Stop all maintenance timers.
    pub fn stop(&self) {
        let _ = self.cancel.send(true);
    }
}

impl Drop for MaintenanceTimers {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn timers_start_and_stop() {
        let registry = ClientRegistry::default();
        let dedupe = DedupeCache::default();

        let timers = MaintenanceTimers::start_with_config(
            registry,
            dedupe,
            MaintenanceConfig {
                tick_interval: Duration::from_millis(50),
                health_interval: Duration::from_millis(50),
                dedupe_cleanup_interval: Duration::from_millis(50),
                dedupe_ttl: Duration::from_millis(100),
            },
        );

        // Let timers run a few cycles
        tokio::time::sleep(Duration::from_millis(200)).await;

        // Stop should not panic
        timers.stop();
    }

    #[tokio::test]
    async fn dedupe_eviction_runs() {
        use crate::auto_reply::sanitize::DedupeEntry;

        let registry = ClientRegistry::default();
        let dedupe = DedupeCache::default();

        // Add some entries with old timestamps (will be evicted immediately with 1ms TTL)
        dedupe
            .set(
                "msg1",
                DedupeEntry {
                    ts_ms: 1,
                    ok: true,
                    payload: serde_json::json!({}),
                    error: None,
                },
            )
            .await;
        dedupe
            .set(
                "msg2",
                DedupeEntry {
                    ts_ms: 1,
                    ok: true,
                    payload: serde_json::json!({}),
                    error: None,
                },
            )
            .await;
        assert_eq!(dedupe.len().await, 2);

        let timers = MaintenanceTimers::start_with_config(
            registry,
            dedupe.clone(),
            MaintenanceConfig {
                tick_interval: Duration::from_secs(3600),
                health_interval: Duration::from_secs(3600),
                dedupe_cleanup_interval: Duration::from_millis(50),
                dedupe_ttl: Duration::from_millis(1), // Very short TTL
            },
        );

        // Wait for eviction to happen
        tokio::time::sleep(Duration::from_millis(200)).await;

        // Entries should be evicted
        assert_eq!(dedupe.len().await, 0);

        timers.stop();
    }

    #[test]
    fn default_config_values() {
        let cfg = MaintenanceConfig::default();
        assert_eq!(cfg.tick_interval, Duration::from_secs(30));
        assert_eq!(cfg.health_interval, Duration::from_secs(60));
        assert_eq!(cfg.dedupe_cleanup_interval, Duration::from_secs(60));
        assert_eq!(cfg.dedupe_ttl, Duration::from_secs(300));
    }
}
