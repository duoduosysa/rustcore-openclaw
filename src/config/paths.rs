use std::path::PathBuf;

use crate::config::loader::resolve_state_dir;

/// Resolve the sessions directory (~/.openclaw/sessions/).
/// Matches TypeScript `resolveSessionFilePath` in `src/config/sessions.ts`.
pub fn resolve_sessions_dir() -> PathBuf {
    resolve_state_dir().join("sessions")
}

/// Resolve a session file path for a given session key.
/// Session files are stored as `~/.openclaw/sessions/<key>.json`.
/// Matches TypeScript session path resolution.
pub fn resolve_session_file_path(session_key: &str) -> PathBuf {
    resolve_sessions_dir().join(format!("{session_key}.json"))
}

/// Resolve the agent workspace directory.
/// Defaults to ~/.openclaw/agent-workspace/ unless overridden in config.
pub fn resolve_agent_workspace_dir(workspace_override: Option<&str>) -> PathBuf {
    if let Some(ws) = workspace_override {
        return PathBuf::from(ws);
    }
    resolve_state_dir().join("agent-workspace")
}

/// Resolve the credentials directory (~/.openclaw/credentials/).
/// Matches TypeScript web provider credentials path.
pub fn resolve_credentials_dir() -> PathBuf {
    resolve_state_dir().join("credentials")
}

/// Resolve the skills directory (~/.openclaw/skills/).
pub fn resolve_skills_dir() -> PathBuf {
    resolve_state_dir().join("skills")
}

/// Resolve the logs directory (~/.openclaw/logs/).
pub fn resolve_logs_dir() -> PathBuf {
    resolve_state_dir().join("logs")
}

/// Resolve the agents directory (~/.openclaw/agents/).
/// Matches TypeScript agent workspace paths.
pub fn resolve_agents_dir() -> PathBuf {
    resolve_state_dir().join("agents")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_dir_under_state_dir() {
        let dir = resolve_sessions_dir();
        assert!(dir.to_string_lossy().contains(".openclaw"));
        assert!(dir.to_string_lossy().ends_with("sessions"));
    }

    #[test]
    fn session_file_path_format() {
        let path = resolve_session_file_path("telegram/user-12345");
        let s = path.to_string_lossy();
        assert!(s.contains("sessions"));
        assert!(
            s.ends_with("telegram/user-12345.json") || s.ends_with("telegram\\user-12345.json")
        );
    }

    #[test]
    fn agent_workspace_default() {
        let dir = resolve_agent_workspace_dir(None);
        assert!(dir.to_string_lossy().contains("agent-workspace"));
    }

    #[test]
    fn agent_workspace_override() {
        let dir = resolve_agent_workspace_dir(Some("/custom/workspace"));
        assert_eq!(dir, PathBuf::from("/custom/workspace"));
    }

    #[test]
    fn credentials_dir_path() {
        let dir = resolve_credentials_dir();
        assert!(dir.to_string_lossy().contains("credentials"));
    }

    #[test]
    fn skills_dir_path() {
        let dir = resolve_skills_dir();
        assert!(dir.to_string_lossy().contains("skills"));
    }

    #[test]
    fn logs_dir_path() {
        let dir = resolve_logs_dir();
        assert!(dir.to_string_lossy().contains("logs"));
    }
}
