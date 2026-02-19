//! Config reload notification — subsystem refresh on config change.
//! Matches TypeScript `src/gateway/config-reload.ts` subscriber pattern.
//!
//! When ConfigWatcher detects a change, this module dispatches notifications
//! to registered subsystems (LLM provider, channels, plugins, etc.).

use std::sync::Arc;
use tokio::sync::watch;

use crate::config::types::OpenClawConfig;
use crate::logging::create_subsystem_logger;

/// Callback type for config change subscribers.
pub type ConfigChangeCallback = Box<dyn Fn(&OpenClawConfig) + Send + Sync>;

/// Config reload notifier — distributes config changes to subsystems.
/// Matches TS `startGatewayConfigReloader` in `src/gateway/config-reload.ts`.
pub struct ConfigReloadNotifier {
    subscribers: Vec<(String, ConfigChangeCallback)>,
}

impl ConfigReloadNotifier {
    pub fn new() -> Self {
        Self {
            subscribers: Vec::new(),
        }
    }

    /// Register a subsystem to be notified on config changes.
    pub fn subscribe(&mut self, name: &str, callback: ConfigChangeCallback) {
        self.subscribers.push((name.to_string(), callback));
    }

    /// Notify all subscribers of a config change.
    pub fn notify_all(&self, config: &OpenClawConfig) {
        let log = create_subsystem_logger("config/reload");
        for (name, callback) in &self.subscribers {
            log.debug(&format!("notifying subsystem: {name}"));
            callback(config);
        }
    }

    /// Start listening for config changes from a watch channel.
    /// Spawns a background task that calls `notify_all` on each change.
    pub fn start_listening(self, mut rx: watch::Receiver<Arc<OpenClawConfig>>) {
        let log = create_subsystem_logger("config/reload");
        let subscriber_count = self.subscribers.len();
        log.info(&format!(
            "config reload notifier started with {subscriber_count} subscribers"
        ));

        tokio::spawn(async move {
            while rx.changed().await.is_ok() {
                let config = rx.borrow().clone();
                self.notify_all(&config);
            }
        });
    }
}

impl Default for ConfigReloadNotifier {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn notify_all_calls_subscribers() {
        let count = Arc::new(AtomicU32::new(0));
        let count_clone = count.clone();

        let mut notifier = ConfigReloadNotifier::new();
        notifier.subscribe("test", Box::new(move |_| {
            count_clone.fetch_add(1, Ordering::SeqCst);
        }));

        let config = OpenClawConfig::default();
        notifier.notify_all(&config);
        assert_eq!(count.load(Ordering::SeqCst), 1);

        notifier.notify_all(&config);
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn multiple_subscribers() {
        let count = Arc::new(AtomicU32::new(0));

        let mut notifier = ConfigReloadNotifier::new();
        for i in 0..3 {
            let c = count.clone();
            notifier.subscribe(&format!("sub-{i}"), Box::new(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
            }));
        }

        notifier.notify_all(&OpenClawConfig::default());
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }
}
