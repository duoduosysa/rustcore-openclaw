//! Channel health monitor — periodic polling of channel status.
//! Matches TypeScript `src/gateway/channel-health-monitor.ts`.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{RwLock, watch};

use crate::channels::manager::{ChannelManager, ChannelStatusEntry};
use crate::channels::plugin::ChannelStatus;
use crate::logging::create_subsystem_logger;

/// Default health check interval.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(30);

/// Channel health change event.
#[derive(Debug, Clone)]
pub struct ChannelHealthChange {
    pub channel_id: String,
    pub previous: ChannelStatus,
    pub current: ChannelStatus,
}

/// Channel health monitor — polls channels and emits change events.
pub struct ChannelHealthMonitor {
    pub change_rx: watch::Receiver<Option<ChannelHealthChange>>,
    cancel: watch::Sender<bool>,
}

impl ChannelHealthMonitor {
    /// Start monitoring channel health.
    pub fn start(manager: ChannelManager) -> Self {
        Self::start_with_interval(manager, DEFAULT_INTERVAL)
    }

    /// Start monitoring with a custom interval.
    pub fn start_with_interval(manager: ChannelManager, interval: Duration) -> Self {
        let (change_tx, change_rx) = watch::channel(None);
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let last_statuses: Arc<RwLock<Vec<ChannelStatusEntry>>> =
            Arc::new(RwLock::new(Vec::new()));

        let statuses = last_statuses.clone();
        tokio::spawn(async move {
            let log = create_subsystem_logger("channels/health");
            log.info(&format!(
                "health monitor started (interval={}s)",
                interval.as_secs()
            ));

            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = ticker.tick() => {}
                    _ = cancel_rx.changed() => {
                        log.debug("health monitor stopped");
                        break;
                    }
                }

                let current = manager.status().await;
                let mut prev = statuses.write().await;

                for entry in &current {
                    if let Some(old) = prev.iter().find(|p| p.id == entry.id) {
                        if old.status != entry.status {
                            log.info(&format!(
                                "channel {} status: {:?} → {:?}",
                                entry.id, old.status, entry.status
                            ));
                            let _ = change_tx.send(Some(ChannelHealthChange {
                                channel_id: entry.id.clone(),
                                previous: old.status.clone(),
                                current: entry.status.clone(),
                            }));
                        }
                    }
                }

                *prev = current;
            }
        });

        Self {
            change_rx,
            cancel: cancel_tx,
        }
    }

    /// Wait for the next health change event.
    pub async fn next_change(&mut self) -> Option<ChannelHealthChange> {
        if self.change_rx.changed().await.is_ok() {
            self.change_rx.borrow().clone()
        } else {
            None
        }
    }

    /// Stop the monitor.
    pub fn stop(&self) {
        let _ = self.cancel.send(true);
    }
}

impl Drop for ChannelHealthMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::plugin::ChannelPlugin;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct ToggleChannel {
        id: String,
        connected: Arc<AtomicBool>,
    }

    impl ChannelPlugin for ToggleChannel {
        fn id(&self) -> &str { &self.id }
        fn label(&self) -> &str { "Toggle" }
        fn start(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
            Box::pin(async { Ok(()) })
        }
        fn stop(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
            Box::pin(async { Ok(()) })
        }
        fn status(&self) -> ChannelStatus {
            if self.connected.load(Ordering::SeqCst) { ChannelStatus::Connected } else { ChannelStatus::Disconnected }
        }
        fn send_message(&self, _: &str, _: &str) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn detects_status_change() {
        let mgr = ChannelManager::default();
        let connected = Arc::new(AtomicBool::new(false));
        mgr.register(Arc::new(ToggleChannel {
            id: "test".into(),
            connected: connected.clone(),
        }))
        .await;

        let mut monitor = ChannelHealthMonitor::start_with_interval(
            mgr.clone(),
            Duration::from_millis(50),
        );

        // First tick captures initial state (disconnected)
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Toggle to connected
        connected.store(true, Ordering::SeqCst);

        // Wait for change detection
        let change = tokio::time::timeout(Duration::from_secs(2), monitor.next_change())
            .await
            .expect("should detect change")
            .expect("should have change event");

        assert_eq!(change.channel_id, "test");
        assert_eq!(change.previous, ChannelStatus::Disconnected);
        assert_eq!(change.current, ChannelStatus::Connected);

        monitor.stop();
    }

    #[tokio::test]
    async fn no_change_no_event() {
        let mgr = ChannelManager::default();
        let connected = Arc::new(AtomicBool::new(true));
        mgr.register(Arc::new(ToggleChannel {
            id: "stable".into(),
            connected,
        }))
        .await;

        let monitor = ChannelHealthMonitor::start_with_interval(
            mgr,
            Duration::from_millis(50),
        );

        // Wait several ticks — no change should happen
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(monitor.change_rx.borrow().is_none());
        monitor.stop();
    }
}
