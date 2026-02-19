//! WS message logging — raw stream logger for debugging.
//! Matches TypeScript `src/gateway/ws-log.ts`.

use crate::logging::create_subsystem_logger;

/// Log level for WS messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsLogLevel {
    Off,
    Minimal,
    Full,
}

impl Default for WsLogLevel {
    fn default() -> Self {
        Self::Off
    }
}

/// WS message logger. When enabled, logs raw inbound/outbound frames.
#[derive(Default, Clone)]
pub struct WsLogger {
    level: WsLogLevel,
}

impl WsLogger {
    pub fn new(level: WsLogLevel) -> Self {
        Self { level }
    }

    pub fn is_enabled(&self) -> bool {
        self.level != WsLogLevel::Off
    }

    /// Log an inbound message (client → server).
    pub fn log_inbound(&self, conn_id: &str, text: &str) {
        if self.level == WsLogLevel::Off {
            return;
        }
        let log = create_subsystem_logger("ws-log");
        match self.level {
            WsLogLevel::Minimal => {
                let preview = if text.len() > 120 {
                    format!("{}...", &text[..120])
                } else {
                    text.to_string()
                };
                log.debug(&format!("← conn={conn_id} len={} {preview}", text.len()));
            }
            WsLogLevel::Full => {
                log.debug(&format!("← conn={conn_id} {text}"));
            }
            WsLogLevel::Off => {}
        }
    }

    /// Log an outbound message (server → client).
    pub fn log_outbound(&self, conn_id: &str, text: &str) {
        if self.level == WsLogLevel::Off {
            return;
        }
        let log = create_subsystem_logger("ws-log");
        match self.level {
            WsLogLevel::Minimal => {
                let preview = if text.len() > 120 {
                    format!("{}...", &text[..120])
                } else {
                    text.to_string()
                };
                log.debug(&format!("→ conn={conn_id} len={} {preview}", text.len()));
            }
            WsLogLevel::Full => {
                log.debug(&format!("→ conn={conn_id} {text}"));
            }
            WsLogLevel::Off => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_off() {
        let logger = WsLogger::default();
        assert!(!logger.is_enabled());
    }

    #[test]
    fn minimal_is_enabled() {
        let logger = WsLogger::new(WsLogLevel::Minimal);
        assert!(logger.is_enabled());
    }

    #[test]
    fn log_does_not_panic() {
        let logger = WsLogger::new(WsLogLevel::Full);
        logger.log_inbound("conn-1", r#"{"type":"req","id":"1","method":"health"}"#);
        logger.log_outbound("conn-1", r#"{"type":"res","id":"1","ok":true}"#);
    }
}
