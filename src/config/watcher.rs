//! Config file hot-reload watcher.
//! Matches TypeScript `src/gateway/config-reload.ts`.
//!
//! Polls the config file for changes (mtime + hash) and broadcasts
//! the new config via a `tokio::sync::watch` channel.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use crate::config::loader::{config_hash, load_config_from_path, resolve_config_path};
use crate::config::types::OpenClawConfig;
use crate::logging::create_subsystem_logger;

/// Default poll interval for config file changes.
const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Config watcher that monitors the config file and broadcasts changes.
#[derive(Clone)]
pub struct ConfigWatcher {
    /// Receive config updates. `.borrow()` returns the latest config.
    pub rx: watch::Receiver<Arc<OpenClawConfig>>,
    cancel: tokio::sync::watch::Sender<bool>,
}

impl ConfigWatcher {
    /// Start watching the config file at the default path.
    pub fn start(initial_config: OpenClawConfig) -> Self {
        Self::start_with_path(resolve_config_path(), initial_config, DEFAULT_POLL_INTERVAL)
    }

    /// Start watching a specific config file path.
    pub fn start_with_path(
        path: PathBuf,
        initial_config: OpenClawConfig,
        poll_interval: Duration,
    ) -> Self {
        let (config_tx, config_rx) = watch::channel(Arc::new(initial_config));
        let (cancel_tx, mut cancel_rx) = watch::channel(false);

        tokio::spawn(async move {
            let log = create_subsystem_logger("config/watcher");
            let mut last_hash = file_hash(&path);
            let mut last_mtime = file_mtime(&path);

            log.info(&format!(
                "watching config file: {}",
                path.display()
            ));

            let mut interval = tokio::time::interval(poll_interval);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = interval.tick() => {}
                    _ = cancel_rx.changed() => {
                        log.debug("config watcher stopped");
                        break;
                    }
                }

                // Quick check: mtime changed?
                let current_mtime = file_mtime(&path);
                if current_mtime == last_mtime {
                    continue;
                }
                last_mtime = current_mtime;

                // Full check: content hash changed?
                let current_hash = file_hash(&path);
                if current_hash == last_hash {
                    continue;
                }
                last_hash = current_hash;

                // Reload config
                match load_config_from_path(&path) {
                    Ok(new_config) => {
                        log.info("config file changed, reloading");
                        let _ = config_tx.send(Arc::new(new_config));
                    }
                    Err(e) => {
                        log.warn(&format!("config reload failed: {e}"));
                    }
                }
            }
        });

        Self {
            rx: config_rx,
            cancel: cancel_tx,
        }
    }

    /// Get the current config.
    pub fn current(&self) -> Arc<OpenClawConfig> {
        self.rx.borrow().clone()
    }

    /// Wait for the next config change.
    pub async fn changed(&mut self) -> Option<Arc<OpenClawConfig>> {
        if self.rx.changed().await.is_ok() {
            Some(self.rx.borrow().clone())
        } else {
            None
        }
    }

    /// Stop the watcher.
    pub fn stop(&self) {
        let _ = self.cancel.send(true);
    }
}

impl Drop for ConfigWatcher {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Get file modification time as millis since epoch, or 0 if unavailable.
fn file_mtime(path: &PathBuf) -> u64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Get content hash of the config file, or empty string if unavailable.
fn file_hash(path: &PathBuf) -> String {
    std::fs::read_to_string(path)
        .map(|content| config_hash(&content))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[tokio::test]
    async fn watcher_returns_initial_config() {
        let config = OpenClawConfig::default();
        let watcher = ConfigWatcher::start_with_path(
            PathBuf::from("/nonexistent/config.json5"),
            config,
            Duration::from_millis(50),
        );
        let current = watcher.current();
        assert_eq!(current.gateway_port(), 18789);
        watcher.stop();
    }

    #[tokio::test]
    async fn watcher_detects_file_change() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let path = tmp.path().to_path_buf();

        // Write initial config
        std::fs::write(&path, r#"{ gateway: { port: 18789 } }"#).unwrap();

        let config = OpenClawConfig::default();
        let watcher = ConfigWatcher::start_with_path(
            path.clone(),
            config,
            Duration::from_millis(50),
        );
        let mut rx = watcher.rx.clone();

        // Wait a bit, then write new config
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Ensure mtime changes (some filesystems have 1s resolution)
        std::thread::sleep(Duration::from_millis(50));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(b"{ gateway: { port: 9999 } }").unwrap();
        file.flush().unwrap();
        drop(file);

        // Wait for the watcher to pick it up
        let timeout = tokio::time::timeout(Duration::from_secs(2), rx.changed()).await;
        assert!(timeout.is_ok(), "watcher should detect change");

        let new_config = rx.borrow().clone();
        assert_eq!(new_config.gateway_port(), 9999);
        watcher.stop();
    }

    #[tokio::test]
    async fn watcher_ignores_invalid_config() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let path = tmp.path().to_path_buf();

        std::fs::write(&path, r#"{ gateway: { port: 18789 } }"#).unwrap();

        let config = OpenClawConfig::default();
        let watcher = ConfigWatcher::start_with_path(
            path.clone(),
            config,
            Duration::from_millis(50),
        );

        tokio::time::sleep(Duration::from_millis(100)).await;

        // Write invalid content
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(&path, "not valid json5 {{{").unwrap();

        // Wait a bit — config should still be the original
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(watcher.current().gateway_port(), 18789);
        watcher.stop();
    }

    #[test]
    fn file_hash_nonexistent() {
        let h = file_hash(&PathBuf::from("/nonexistent"));
        assert!(h.is_empty());
    }

    #[test]
    fn file_mtime_nonexistent() {
        assert_eq!(file_mtime(&PathBuf::from("/nonexistent")), 0);
    }
}
