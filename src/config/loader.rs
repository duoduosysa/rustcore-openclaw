use std::path::{Path, PathBuf};

use crate::config::types::OpenClawConfig;
use crate::error::GatewayError;

/// Default config file name, matching TypeScript config resolution.
const CONFIG_FILE_NAME: &str = "config.json5";

/// Resolve the OpenClaw state directory (~/.openclaw).
/// Matches TypeScript config path resolution.
/// Respects OPENCLAW_STATE_DIR env override.
pub fn resolve_state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("OPENCLAW_STATE_DIR") {
        return PathBuf::from(dir);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".openclaw")
}

/// Resolve the config file path.
/// Priority:
/// 1. OPENCLAW_CONFIG_PATH env override
/// 2. exe 同目录下的 config.json5（方便用户修改）
/// 3. ~/.openclaw/config.json5（默认）
pub fn resolve_config_path() -> PathBuf {
    if let Ok(path) = std::env::var("OPENCLAW_CONFIG_PATH") {
        return PathBuf::from(path);
    }
    // Check exe directory first — convenient for portable/single-folder deployments
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let local_config = exe_dir.join(CONFIG_FILE_NAME);
            if local_config.exists() {
                return local_config;
            }
        }
    }
    resolve_state_dir().join(CONFIG_FILE_NAME)
}

/// Load config from a JSON5 file path.
/// Returns default config if the file doesn't exist.
pub fn load_config_from_path(path: &Path) -> Result<OpenClawConfig, GatewayError> {
    if !path.exists() {
        return Ok(OpenClawConfig::default());
    }
    let content = std::fs::read_to_string(path).map_err(|e| {
        GatewayError::Config(format!(
            "failed to read config file {}: {e}",
            path.display()
        ))
    })?;
    parse_config_str(&content)
}

/// Parse a config string (JSON5 format) into OpenClawConfig.
pub fn parse_config_str(content: &str) -> Result<OpenClawConfig, GatewayError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Ok(OpenClawConfig::default());
    }
    json5::from_str::<OpenClawConfig>(trimmed)
        .map_err(|e| GatewayError::Config(format!("failed to parse config: {e}")))
}

/// Load the config from the default path (~/.openclaw/config.json5).
/// Matches TypeScript `loadConfig()` in `src/config/config.ts`.
pub fn load_config() -> Result<OpenClawConfig, GatewayError> {
    let path = resolve_config_path();
    load_config_from_path(&path)
}

/// Read the raw config file content as a string.
pub fn read_config_raw() -> Result<String, GatewayError> {
    let path = resolve_config_path();
    if !path.exists() {
        return Ok(String::new());
    }
    std::fs::read_to_string(&path).map_err(|e| GatewayError::Config(format!("read config: {e}")))
}

/// Write raw config content to the config file.
/// Validates the content is parseable before writing.
pub fn save_config_raw(content: &str) -> Result<(), GatewayError> {
    // Validate first
    parse_config_str(content)?;

    let path = resolve_config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| GatewayError::Config(format!("create config dir: {e}")))?;
    }
    std::fs::write(&path, content).map_err(|e| GatewayError::Config(format!("write config: {e}")))
}

/// Compute a simple hash of config content for optimistic concurrency (baseHash).
pub fn config_hash(content: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_empty_returns_default() {
        let cfg = parse_config_str("").unwrap();
        assert_eq!(cfg.gateway_port(), 18789);
    }

    #[test]
    fn parse_json5_with_comments() {
        let content = r#"
        {
            // Gateway settings
            gateway: {
                port: 9000,
                auth: {
                    mode: "token",
                    token: "my-secret-token",
                },
            },
            agents: {
                defaults: {
                    model: "ollama/qwen3-coder:32b",
                },
            },
        }
        "#;
        let cfg = parse_config_str(content).unwrap();
        assert_eq!(cfg.gateway_port(), 9000);
        let auth = cfg.gateway.unwrap().auth.unwrap();
        assert_eq!(auth.token.unwrap(), "my-secret-token");
        assert_eq!(
            cfg.agents
                .as_ref()
                .unwrap()
                .defaults
                .as_ref()
                .unwrap()
                .model
                .is_some(),
            true
        );
    }

    #[test]
    fn parse_json5_trailing_commas() {
        let content = r#"{
            gateway: { port: 18789, },
            agents: { list: [{ id: "main", },], },
        }"#;
        let cfg = parse_config_str(content).unwrap();
        assert_eq!(cfg.gateway_port(), 18789);
        assert_eq!(cfg.agents.unwrap().list.unwrap().len(), 1);
    }

    #[test]
    fn parse_standard_json() {
        let content =
            r#"{"gateway":{"port":18789},"agents":{"defaults":{"model":"openai/gpt-4.1"}}}"#;
        let cfg = parse_config_str(content).unwrap();
        assert_eq!(cfg.gateway_port(), 18789);
        assert_eq!(cfg.primary_model().unwrap(), "openai/gpt-4.1");
    }

    #[test]
    fn parse_invalid_json5_returns_error() {
        let result = parse_config_str("not valid json5 {{{");
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.to_string().contains("failed to parse config"));
    }

    #[test]
    fn load_nonexistent_returns_default() {
        let cfg = load_config_from_path(Path::new("/nonexistent/path/config.json5")).unwrap();
        assert_eq!(cfg.gateway_port(), 18789);
    }

    #[test]
    fn resolve_state_dir_default() {
        // Without env override, should be in home dir
        // SAFETY: test-only; no other threads depend on this env var.
        unsafe { std::env::remove_var("OPENCLAW_STATE_DIR") };
        let dir = resolve_state_dir();
        assert!(dir.to_string_lossy().contains(".openclaw"));
    }
}
