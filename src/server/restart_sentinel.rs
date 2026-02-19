//! Restart sentinel — graceful restart via signal.
//! Matches TypeScript `src/infra/restart-sentinel.ts`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::logging::create_subsystem_logger;

/// Restart sentinel state.
#[derive(Clone)]
pub struct RestartSentinel {
    restart_requested: Arc<AtomicBool>,
}

impl Default for RestartSentinel {
    fn default() -> Self {
        Self {
            restart_requested: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl RestartSentinel {
    /// Request a graceful restart.
    pub fn request_restart(&self, reason: &str) {
        let log = create_subsystem_logger("restart");
        log.info(&format!("restart requested: {reason}"));
        self.restart_requested.store(true, Ordering::SeqCst);
    }

    /// Check if restart was requested.
    pub fn is_restart_requested(&self) -> bool {
        self.restart_requested.load(Ordering::SeqCst)
    }

    /// Clear restart flag.
    pub fn clear(&self) {
        self.restart_requested.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_lifecycle() {
        let sentinel = RestartSentinel::default();
        assert!(!sentinel.is_restart_requested());
        sentinel.request_restart("update");
        assert!(sentinel.is_restart_requested());
        sentinel.clear();
        assert!(!sentinel.is_restart_requested());
    }
}
