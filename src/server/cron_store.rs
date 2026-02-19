use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

/// Cron job matching TypeScript CronJobSchema.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronJob {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete_after_run: Option<bool>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub schedule: serde_json::Value,
    pub session_target: String,
    pub wake_mode: String,
    pub payload: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<serde_json::Value>,
    pub state: CronJobState,
}

/// Cron job state matching TypeScript CronJobStateSchema.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronJobState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_run_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consecutive_errors: Option<u64>,
}

/// Cron run log entry matching TypeScript CronRunLogEntrySchema.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronRunLogEntry {
    pub ts: u64,
    pub job_id: String,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// In-memory cron job store for cron.* RPC methods.
#[derive(Default, Clone)]
pub struct CronStore {
    jobs: Arc<RwLock<HashMap<String, CronJob>>>,
    run_log: Arc<RwLock<Vec<CronRunLogEntry>>>,
    next_id: Arc<RwLock<u64>>,
}

impl CronStore {
    pub async fn list(&self, include_disabled: bool) -> Vec<CronJob> {
        let map = self.jobs.read().await;
        let mut jobs: Vec<_> = map.values()
            .filter(|j| include_disabled || j.enabled)
            .cloned()
            .collect();
        jobs.sort_by(|a, b| a.created_at_ms.cmp(&b.created_at_ms));
        jobs
    }

    pub async fn get(&self, id: &str) -> Option<CronJob> {
        self.jobs.read().await.get(id).cloned()
    }

    pub async fn add(&self, params: &serde_json::Value) -> CronJob {
        let mut counter = self.next_id.write().await;
        *counter += 1;
        let id = format!("cron-{}", *counter);
        let now = now_ms();

        let job = CronJob {
            id: id.clone(),
            name: params.get("name").and_then(|v| v.as_str()).unwrap_or("unnamed").to_string(),
            agent_id: params.get("agentId").and_then(|v| v.as_str()).map(|s| s.to_string()),
            session_key: params.get("sessionKey").and_then(|v| v.as_str()).map(|s| s.to_string()),
            description: params.get("description").and_then(|v| v.as_str()).map(|s| s.to_string()),
            enabled: params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
            delete_after_run: params.get("deleteAfterRun").and_then(|v| v.as_bool()),
            created_at_ms: now,
            updated_at_ms: now,
            schedule: params.get("schedule").cloned().unwrap_or(serde_json::json!({"kind": "cron", "expr": "0 * * * *"})),
            session_target: params.get("sessionTarget").and_then(|v| v.as_str()).unwrap_or("main").to_string(),
            wake_mode: params.get("wakeMode").and_then(|v| v.as_str()).unwrap_or("now").to_string(),
            payload: params.get("payload").cloned().unwrap_or(serde_json::json!({"kind": "systemEvent", "text": "cron triggered"})),
            delivery: params.get("delivery").cloned(),
            state: CronJobState {
                next_run_at_ms: Some(now + 3600_000),
                ..Default::default()
            },
        };

        self.jobs.write().await.insert(id, job.clone());
        job
    }

    pub async fn update(&self, id: &str, patch: &serde_json::Value) -> Option<CronJob> {
        let mut map = self.jobs.write().await;
        let job = map.get_mut(id)?;
        if let Some(name) = patch.get("name").and_then(|v| v.as_str()) { job.name = name.to_string(); }
        if let Some(enabled) = patch.get("enabled").and_then(|v| v.as_bool()) { job.enabled = enabled; }
        if let Some(desc) = patch.get("description").and_then(|v| v.as_str()) { job.description = Some(desc.to_string()); }
        if let Some(schedule) = patch.get("schedule") { job.schedule = schedule.clone(); }
        if let Some(payload) = patch.get("payload") { job.payload = payload.clone(); }
        job.updated_at_ms = now_ms();
        Some(job.clone())
    }

    pub async fn remove(&self, id: &str) -> bool {
        self.jobs.write().await.remove(id).is_some()
    }

    pub async fn run(&self, id: &str) -> Option<CronRunLogEntry> {
        let mut map = self.jobs.write().await;
        let job = map.get_mut(id)?;
        let now = now_ms();
        job.state.last_run_at_ms = Some(now);
        job.state.last_status = Some("ok".to_string());
        job.state.last_duration_ms = Some(0);

        let entry = CronRunLogEntry {
            ts: now,
            job_id: id.to_string(),
            action: "finished".to_string(),
            status: Some("ok".to_string()),
            error: None,
            duration_ms: Some(0),
        };

        drop(map);
        self.run_log.write().await.push(entry.clone());
        Some(entry)
    }

    pub async fn get_runs(&self, job_id: &str, limit: usize) -> Vec<CronRunLogEntry> {
        let log = self.run_log.read().await;
        log.iter()
            .rev()
            .filter(|e| e.job_id == job_id)
            .take(limit)
            .cloned()
            .collect()
    }

    pub async fn job_count(&self) -> usize {
        self.jobs.read().await.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cron_crud() {
        let store = CronStore::default();
        assert_eq!(store.job_count().await, 0);

        let params = serde_json::json!({
            "name": "Daily reminder",
            "schedule": {"kind": "cron", "expr": "0 9 * * *"},
            "sessionTarget": "main",
            "wakeMode": "now",
            "payload": {"kind": "systemEvent", "text": "Good morning!"},
        });
        let job = store.add(&params).await;
        assert_eq!(job.name, "Daily reminder");
        assert!(job.enabled);
        assert_eq!(store.job_count().await, 1);

        // Update
        store.update(&job.id, &serde_json::json!({"name": "Updated reminder", "enabled": false})).await;
        let updated = store.get(&job.id).await.unwrap();
        assert_eq!(updated.name, "Updated reminder");
        assert!(!updated.enabled);

        // List (exclude disabled)
        assert_eq!(store.list(false).await.len(), 0);
        assert_eq!(store.list(true).await.len(), 1);

        // Remove
        assert!(store.remove(&job.id).await);
        assert_eq!(store.job_count().await, 0);
    }

    #[tokio::test]
    async fn cron_run_and_log() {
        let store = CronStore::default();
        let job = store.add(&serde_json::json!({"name": "test", "sessionTarget": "main", "wakeMode": "now", "payload": {"kind": "systemEvent", "text": "hi"}})).await;

        let entry = store.run(&job.id).await.unwrap();
        assert_eq!(entry.action, "finished");
        assert_eq!(entry.status, Some("ok".to_string()));

        let runs = store.get_runs(&job.id, 10).await;
        assert_eq!(runs.len(), 1);
    }

    #[test]
    fn cron_job_serialization() {
        let job = CronJob {
            id: "cron-1".to_string(),
            name: "test".to_string(),
            agent_id: None,
            session_key: None,
            description: None,
            enabled: true,
            delete_after_run: None,
            created_at_ms: 1000,
            updated_at_ms: 1000,
            schedule: serde_json::json!({"kind": "cron", "expr": "0 * * * *"}),
            session_target: "main".to_string(),
            wake_mode: "now".to_string(),
            payload: serde_json::json!({"kind": "systemEvent", "text": "hi"}),
            delivery: None,
            state: CronJobState::default(),
        };
        let json = serde_json::to_string(&job).unwrap();
        assert!(json.contains("\"id\":\"cron-1\""));
        assert!(json.contains("\"sessionTarget\":\"main\""));
        assert!(json.contains("\"wakeMode\":\"now\""));
    }
}
