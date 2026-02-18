use std::fmt;

use tracing::{debug, error, info, trace, warn};
use tracing_subscriber::EnvFilter;

/// Log levels matching TypeScript `ALLOWED_LOG_LEVELS` in `src/logging/levels.ts`.
/// Order: silent(highest) > fatal > error > warn > info > debug > trace(lowest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Trace = 0,
    Debug = 1,
    Info = 2,
    Warn = 3,
    Error = 4,
    Fatal = 5,
    Silent = 6,
}

impl LogLevel {
    /// Parse from string, matching TypeScript `normalizeLogLevel`.
    pub fn from_str_or(s: &str, fallback: LogLevel) -> LogLevel {
        match s.trim().to_lowercase().as_str() {
            "trace" => LogLevel::Trace,
            "debug" => LogLevel::Debug,
            "info" => LogLevel::Info,
            "warn" => LogLevel::Warn,
            "error" => LogLevel::Error,
            "fatal" => LogLevel::Fatal,
            "silent" => LogLevel::Silent,
            _ => fallback,
        }
    }

    /// All allowed log level names, matching TypeScript `ALLOWED_LOG_LEVELS`.
    pub const ALLOWED: &[&str] = &["silent", "fatal", "error", "warn", "info", "debug", "trace"];
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LogLevel::Trace => write!(f, "trace"),
            LogLevel::Debug => write!(f, "debug"),
            LogLevel::Info => write!(f, "info"),
            LogLevel::Warn => write!(f, "warn"),
            LogLevel::Error => write!(f, "error"),
            LogLevel::Fatal => write!(f, "fatal"),
            LogLevel::Silent => write!(f, "silent"),
        }
    }
}

/// Subsystem logger matching TypeScript `SubsystemLogger` in `src/logging/subsystem.ts`.
///
/// Each subsystem has a name (e.g. "gateway", "gateway/ws", "agent/embedded")
/// and provides leveled logging methods: trace, debug, info, warn, error, fatal.
/// Child loggers are created with `child("name")`, producing "parent/name".
#[derive(Clone)]
pub struct SubsystemLogger {
    subsystem: String,
}

impl SubsystemLogger {
    /// The subsystem name (e.g. "gateway", "gateway/ws").
    pub fn subsystem(&self) -> &str {
        &self.subsystem
    }

    pub fn trace(&self, message: &str) {
        trace!(subsystem = %self.subsystem, "{}", message);
    }

    pub fn debug(&self, message: &str) {
        debug!(subsystem = %self.subsystem, "{}", message);
    }

    pub fn info(&self, message: &str) {
        info!(subsystem = %self.subsystem, "{}", message);
    }

    pub fn warn(&self, message: &str) {
        warn!(subsystem = %self.subsystem, "{}", message);
    }

    pub fn error(&self, message: &str) {
        error!(subsystem = %self.subsystem, "{}", message);
    }

    pub fn fatal(&self, message: &str) {
        error!(subsystem = %self.subsystem, level = "fatal", "{}", message);
    }

    /// Create a child logger with "parent/name" subsystem path,
    /// matching TypeScript `child: (name) => createSubsystemLogger(\`${subsystem}/${name}\`)`.
    pub fn child(&self, name: &str) -> SubsystemLogger {
        create_subsystem_logger(&format!("{}/{}", self.subsystem, name))
    }
}

/// Create a subsystem logger, matching TypeScript `createSubsystemLogger(subsystem)`.
pub fn create_subsystem_logger(subsystem: &str) -> SubsystemLogger {
    SubsystemLogger {
        subsystem: subsystem.to_string(),
    }
}

/// Initialize the global tracing subscriber.
/// Supports `RUST_LOG` env filter (default: info).
/// Call this once at startup.
pub fn init_logging() {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_level_from_str() {
        assert_eq!(LogLevel::from_str_or("info", LogLevel::Info), LogLevel::Info);
        assert_eq!(LogLevel::from_str_or("DEBUG", LogLevel::Info), LogLevel::Debug);
        assert_eq!(LogLevel::from_str_or("  Trace  ", LogLevel::Info), LogLevel::Trace);
        assert_eq!(LogLevel::from_str_or("fatal", LogLevel::Info), LogLevel::Fatal);
        assert_eq!(LogLevel::from_str_or("silent", LogLevel::Info), LogLevel::Silent);
        assert_eq!(LogLevel::from_str_or("unknown", LogLevel::Warn), LogLevel::Warn);
        assert_eq!(LogLevel::from_str_or("", LogLevel::Info), LogLevel::Info);
    }

    #[test]
    fn log_level_ordering() {
        assert!(LogLevel::Trace < LogLevel::Debug);
        assert!(LogLevel::Debug < LogLevel::Info);
        assert!(LogLevel::Info < LogLevel::Warn);
        assert!(LogLevel::Warn < LogLevel::Error);
        assert!(LogLevel::Error < LogLevel::Fatal);
        assert!(LogLevel::Fatal < LogLevel::Silent);
    }

    #[test]
    fn log_level_display() {
        assert_eq!(LogLevel::Info.to_string(), "info");
        assert_eq!(LogLevel::Fatal.to_string(), "fatal");
        assert_eq!(LogLevel::Silent.to_string(), "silent");
    }

    #[test]
    fn allowed_log_levels_match_typescript() {
        // Must match TypeScript ALLOWED_LOG_LEVELS exactly:
        // ["silent", "fatal", "error", "warn", "info", "debug", "trace"]
        assert_eq!(
            LogLevel::ALLOWED,
            &["silent", "fatal", "error", "warn", "info", "debug", "trace"]
        );
    }

    #[test]
    fn subsystem_logger_creation() {
        let log = create_subsystem_logger("gateway");
        assert_eq!(log.subsystem(), "gateway");
    }

    #[test]
    fn subsystem_logger_child() {
        let log = create_subsystem_logger("gateway");
        let child = log.child("ws");
        assert_eq!(child.subsystem(), "gateway/ws");

        let grandchild = child.child("connection");
        assert_eq!(grandchild.subsystem(), "gateway/ws/connection");
    }
}
