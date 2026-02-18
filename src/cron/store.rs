use std::path::{Path, PathBuf};

use crate::config::loader::resolve_state_dir;
use crate::cron::types::CronStoreFile;

/// Default cron store file path.
pub fn resolve_cron_store_path() -> PathBuf {
    resolve_state_dir().join("cron.json")
}

/// Save the cron store to disk.
pub fn save_cron_store(path: &Path, store: &CronStoreFile) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(store).map_err(|e| format!("serialize: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("write: {e}"))?;
    Ok(())
}

/// Load the cron store from disk. Returns empty store if file doesn't exist.
pub fn load_cron_store(path: &Path) -> Result<CronStoreFile, String> {
    if !path.exists() {
        return Ok(CronStoreFile::new());
    }
    let content = std::fs::read_to_string(path).map_err(|e| format!("read: {e}"))?;
    serde_json::from_str(&content).map_err(|e| format!("parse: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cron::types::*;

    #[test]
    fn save_and_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cron.json");

        let store = CronStoreFile {
            version: 1,
            jobs: vec![CronJob {
                id: "j1".into(), agent_id: None, session_key: None,
                name: "Test".into(), description: None, enabled: true,
                delete_after_run: None, created_at_ms: 1000, updated_at_ms: 1000,
                schedule: CronSchedule::Every { every_ms: 60000, anchor_ms: None },
                session_target: CronSessionTarget::Main,
                wake_mode: CronWakeMode::Now,
                payload: CronPayload::SystemEvent { text: "ping".into() },
                delivery: None,
                state: CronJobState::default(),
            }],
        };

        save_cron_store(&path, &store).unwrap();
        let loaded = load_cron_store(&path).unwrap();
        assert_eq!(loaded.version, 1);
        assert_eq!(loaded.jobs.len(), 1);
        assert_eq!(loaded.jobs[0].name, "Test");
    }

    #[test]
    fn load_nonexistent_returns_empty() {
        let store = load_cron_store(Path::new("/nonexistent/cron.json")).unwrap();
        assert_eq!(store.jobs.len(), 0);
    }

    #[test]
    fn store_path_under_state_dir() {
        let path = resolve_cron_store_path();
        assert!(path.to_string_lossy().contains(".openclaw"));
        assert!(path.to_string_lossy().contains("cron.json"));
    }
}
