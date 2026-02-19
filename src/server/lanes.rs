//! Server lanes — per-channel concurrency control.
//! Matches TypeScript `src/gateway/server-lanes.ts`.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{RwLock, Semaphore};

/// Default concurrency per lane.
const DEFAULT_CONCURRENCY: usize = 1;

/// Lane concurrency controller.
/// Each session_key gets its own semaphore to limit parallel agent runs.
/// Matches TS `applyGatewayLaneConcurrency`.
#[derive(Clone)]
pub struct LaneController {
    lanes: Arc<RwLock<HashMap<String, Arc<Semaphore>>>>,
    default_concurrency: usize,
}

impl Default for LaneController {
    fn default() -> Self {
        Self {
            lanes: Arc::new(RwLock::new(HashMap::new())),
            default_concurrency: DEFAULT_CONCURRENCY,
        }
    }
}

impl LaneController {
    pub fn with_concurrency(concurrency: usize) -> Self {
        Self {
            lanes: Arc::new(RwLock::new(HashMap::new())),
            default_concurrency: concurrency.max(1),
        }
    }

    /// Acquire a lane permit for a session key.
    /// Returns a guard that releases the permit on drop.
    pub async fn acquire(&self, session_key: &str) -> tokio::sync::OwnedSemaphorePermit {
        let sem = {
            let mut map = self.lanes.write().await;
            map.entry(session_key.to_string())
                .or_insert_with(|| Arc::new(Semaphore::new(self.default_concurrency)))
                .clone()
        };
        sem.acquire_owned().await.expect("semaphore closed")
    }

    /// Get number of active lanes.
    pub async fn active_lanes(&self) -> usize {
        self.lanes.read().await.len()
    }

    /// Remove idle lane entries (no waiters).
    pub async fn prune_idle(&self) {
        let mut map = self.lanes.write().await;
        map.retain(|_, sem| sem.available_permits() < self.default_concurrency);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lane_concurrency() {
        let ctrl = LaneController::with_concurrency(2);

        let _p1 = ctrl.acquire("session-a").await;
        let _p2 = ctrl.acquire("session-a").await;
        assert_eq!(ctrl.active_lanes().await, 1);

        // Third acquire would block (concurrency=2), so we test with try
        let sem = {
            let map = ctrl.lanes.read().await;
            map.get("session-a").unwrap().clone()
        };
        assert_eq!(sem.available_permits(), 0);
    }

    #[tokio::test]
    async fn lane_release() {
        let ctrl = LaneController::with_concurrency(1);
        {
            let _p = ctrl.acquire("session-b").await;
        }
        // After drop, permit is released
        let _p2 = ctrl.acquire("session-b").await;
    }
}
