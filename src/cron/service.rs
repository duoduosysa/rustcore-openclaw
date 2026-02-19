use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::RwLock;
use uuid::Uuid;

use crate::cron::types::*;
use crate::logging::create_subsystem_logger;

pub use crate::server::cron_store::CronStore as RuntimeCronStore;

/// Cron service — manages scheduled jobs.
/// Matches TypeScript `src/cron/service.ts`.
#[derive(Clone)]
pub struct CronService {
    jobs: Arc<RwLock<HashMap<String, CronJob>>>,
    run_log: Arc<RwLock<Vec<CronRunLogEntry>>>,
}

/// A log entry for a cron job execution.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronRunLogEntry {
    pub job_id: String,
    pub job_name: String,
    pub ran_at_ms: u64,
    pub duration_ms: u64,
    pub status: String,
    pub error: Option<String>,
    pub summary: Option<String>,
}

impl CronService {
    pub fn new() -> Self {
        Self {
            jobs: Arc::new(RwLock::new(HashMap::new())),
            run_log: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Load jobs from a CronStoreFile.
    pub async fn load_from_store(&self, store: CronStoreFile) {
        let mut map = self.jobs.write().await;
        for job in store.jobs {
            map.insert(job.id.clone(), job);
        }
    }

    /// Export all jobs as a CronStoreFile.
    pub async fn to_store_file(&self) -> CronStoreFile {
        let map = self.jobs.read().await;
        CronStoreFile {
            version: 1,
            jobs: map.values().cloned().collect(),
        }
    }

    // --- CRUD operations (Step 58) ---

    /// Add a new cron job. Returns the assigned ID.
    pub async fn add_job(&self, mut job: CronJob) -> String {
        if job.id.is_empty() {
            job.id = Uuid::new_v4().to_string();
        }
        let now = now_ms();
        job.created_at_ms = now;
        job.updated_at_ms = now;

        // Compute initial next_run_at
        if let Some(next) = compute_next_run_at(&job.schedule, now) {
            job.state.next_run_at_ms = Some(next);
        }

        let id = job.id.clone();
        self.jobs.write().await.insert(id.clone(), job);
        id
    }

    /// Update an existing job. Returns true if found.
    pub async fn update_job(
        &self,
        id: &str,
        name: Option<String>,
        enabled: Option<bool>,
        schedule: Option<CronSchedule>,
    ) -> bool {
        let mut map = self.jobs.write().await;
        let Some(job) = map.get_mut(id) else {
            return false;
        };
        job.updated_at_ms = now_ms();
        if let Some(n) = name {
            job.name = n;
        }
        if let Some(e) = enabled {
            job.enabled = e;
        }
        if let Some(s) = schedule {
            job.schedule = s;
            if let Some(next) = compute_next_run_at(&job.schedule, now_ms()) {
                job.state.next_run_at_ms = Some(next);
            }
        }
        true
    }

    /// Remove a job. Returns true if found.
    pub async fn remove_job(&self, id: &str) -> bool {
        self.jobs.write().await.remove(id).is_some()
    }

    /// List all jobs.
    pub async fn list_jobs(&self) -> Vec<CronJob> {
        self.jobs.read().await.values().cloned().collect()
    }

    /// Get a single job by ID.
    pub async fn get_job(&self, id: &str) -> Option<CronJob> {
        self.jobs.read().await.get(id).cloned()
    }

    /// Get the number of jobs.
    pub async fn job_count(&self) -> usize {
        self.jobs.read().await.len()
    }

    // --- Scheduling (Step 57) ---

    /// Find all jobs that are due to run now.
    pub async fn find_due_jobs(&self) -> Vec<CronJob> {
        let now = now_ms();
        let map = self.jobs.read().await;
        map.values()
            .filter(|j| j.enabled && j.state.next_run_at_ms.map(|t| t <= now).unwrap_or(false))
            .cloned()
            .collect()
    }

    /// Record a run result and update job state.
    pub async fn record_run(&self, job_id: &str, outcome: CronRunOutcome, duration_ms: u64) {
        let mut map = self.jobs.write().await;
        if let Some(job) = map.get_mut(job_id) {
            let now = now_ms();
            job.state.last_run_at_ms = Some(now);
            job.state.last_status = Some(outcome.status.clone());
            job.state.last_error = outcome.error.clone();
            job.state.last_duration_ms = Some(duration_ms);
            job.state.running_at_ms = None;

            if outcome.status == "ok" {
                job.state.consecutive_errors = Some(0);
            } else {
                let prev = job.state.consecutive_errors.unwrap_or(0);
                job.state.consecutive_errors = Some(prev + 1);
            }

            // Compute next run
            if let Some(next) = compute_next_run_at(&job.schedule, now) {
                job.state.next_run_at_ms = Some(next);
            }

            // Delete-after-run
            let should_delete = job.delete_after_run == Some(true);
            let job_name = job.name.clone();
            let job_id_owned = job_id.to_string();

            // Log the run
            drop(map);
            self.run_log.write().await.push(CronRunLogEntry {
                job_id: job_id_owned.clone(),
                job_name,
                ran_at_ms: now,
                duration_ms,
                status: outcome.status,
                error: outcome.error,
                summary: outcome.summary,
            });

            if should_delete {
                self.jobs.write().await.remove(&job_id_owned);
            }
        }
    }

    /// Get recent run log entries.
    pub async fn get_run_log(&self, limit: usize) -> Vec<CronRunLogEntry> {
        let log = self.run_log.read().await;
        let start = log.len().saturating_sub(limit);
        log[start..].to_vec()
    }

    /// Mark a job as currently running.
    pub async fn mark_running(&self, job_id: &str) {
        let mut map = self.jobs.write().await;
        if let Some(job) = map.get_mut(job_id) {
            job.state.running_at_ms = Some(now_ms());
        }
    }
}

// --- Time calculation (Step 59) ---

/// Compute the next run time for a schedule.
/// Matches TypeScript `computeJobNextRunAtMs` in `src/cron/service/jobs.ts`.
pub fn compute_next_run_at(schedule: &CronSchedule, after_ms: u64) -> Option<u64> {
    match schedule {
        CronSchedule::At { at } => {
            // ISO 8601 timestamp — parse and return if in the future
            // Simplified: just return None if we can't parse
            parse_iso_timestamp_ms(at).filter(|&t| t > after_ms)
        }
        CronSchedule::Every {
            every_ms,
            anchor_ms,
        } => {
            let anchor = anchor_ms.unwrap_or(0);
            if *every_ms == 0 {
                return None;
            }
            let elapsed = after_ms.saturating_sub(anchor);
            let periods = elapsed / every_ms + 1;
            Some(anchor + periods * every_ms)
        }
        CronSchedule::Cron { expr, .. } => {
            use std::str::FromStr;
            // cron crate expects 6-7 fields (sec min hour dom mon dow [year])
            // Standard 5-field cron needs "0 " prepended for seconds
            let schedule = cron::Schedule::from_str(expr)
                .ok()
                .or_else(|| cron::Schedule::from_str(&format!("0 {expr}")).ok())?;

            let after_secs = after_ms / 1000;
            let after_dt = chrono_from_epoch_secs(after_secs)?;
            let next = schedule.after(&after_dt).next()?;
            Some(next.timestamp() as u64 * 1000)
        }
    }
}

fn parse_iso_timestamp_ms(s: &str) -> Option<u64> {
    // Very simplified ISO 8601 parser — enough for "2026-03-01T09:00:00Z"
    let s = s.trim().trim_end_matches('Z');
    let parts: Vec<&str> = s.split('T').collect();
    if parts.len() != 2 {
        return None;
    }
    let date_parts: Vec<u64> = parts[0].split('-').filter_map(|p| p.parse().ok()).collect();
    let time_parts: Vec<u64> = parts[1].split(':').filter_map(|p| p.parse().ok()).collect();
    if date_parts.len() != 3 || time_parts.len() < 2 {
        return None;
    }
    // Very rough epoch calculation
    let y = date_parts[0];
    let m = date_parts[1];
    let d = date_parts[2];
    let h = time_parts[0];
    let min = time_parts[1];
    let sec = if time_parts.len() > 2 {
        time_parts[2]
    } else {
        0
    };
    // Approximate days since epoch
    let days = (y - 1970) * 365 + (y - 1969) / 4 + month_days(m, y % 4 == 0) + d - 1;
    Some((days * 86400 + h * 3600 + min * 60 + sec) * 1000)
}

fn month_days(month: u64, leap: bool) -> u64 {
    let days = [0, 0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let base = if month <= 12 { days[month as usize] } else { 0 };
    if leap && month > 2 { base + 1 } else { base }
}

fn chrono_from_epoch_secs(secs: u64) -> Option<chrono::DateTime<chrono::Utc>> {
    use chrono::{TimeZone, Utc};
    Utc.timestamp_opt(secs as i64, 0).single()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_job(name: &str) -> CronJob {
        CronJob {
            id: String::new(),
            agent_id: None,
            session_key: None,
            name: name.to_string(),
            description: None,
            enabled: true,
            delete_after_run: None,
            created_at_ms: 0,
            updated_at_ms: 0,
            schedule: CronSchedule::Every {
                every_ms: 60000,
                anchor_ms: None,
            },
            session_target: CronSessionTarget::Main,
            wake_mode: CronWakeMode::Now,
            payload: CronPayload::AgentTurn {
                message: "test".to_string(),
                model: None,
                thinking: None,
                timeout_seconds: None,
                deliver: None,
                channel: None,
                to: None,
            },
            delivery: None,
            state: CronJobState::default(),
        }
    }

    #[tokio::test]
    async fn add_and_list_jobs() {
        let svc = CronService::new();
        let id = svc.add_job(make_test_job("Job A")).await;
        assert!(!id.is_empty());
        assert_eq!(svc.job_count().await, 1);
        let jobs = svc.list_jobs().await;
        assert_eq!(jobs[0].name, "Job A");
    }

    #[tokio::test]
    async fn update_job() {
        let svc = CronService::new();
        let id = svc.add_job(make_test_job("Original")).await;
        assert!(
            svc.update_job(&id, Some("Updated".to_string()), None, None)
                .await
        );
        assert_eq!(svc.get_job(&id).await.unwrap().name, "Updated");
    }

    #[tokio::test]
    async fn remove_job() {
        let svc = CronService::new();
        let id = svc.add_job(make_test_job("ToRemove")).await;
        assert!(svc.remove_job(&id).await);
        assert_eq!(svc.job_count().await, 0);
        assert!(!svc.remove_job(&id).await);
    }

    #[tokio::test]
    async fn find_due_jobs() {
        let svc = CronService::new();
        let job = make_test_job("Due");
        let id1 = svc.add_job(job).await;
        // Manually set next_run_at to past (add_job computes it from schedule)
        svc.jobs
            .write()
            .await
            .get_mut(&id1)
            .unwrap()
            .state
            .next_run_at_ms = Some(1);

        let job2 = make_test_job("NotDue");
        let id2 = svc.add_job(job2).await;
        svc.jobs
            .write()
            .await
            .get_mut(&id2)
            .unwrap()
            .state
            .next_run_at_ms = Some(u64::MAX);

        let due = svc.find_due_jobs().await;
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].name, "Due");
    }

    #[tokio::test]
    async fn record_run_updates_state() {
        let svc = CronService::new();
        let id = svc.add_job(make_test_job("Tracked")).await;
        svc.record_run(
            &id,
            CronRunOutcome {
                status: "ok".to_string(),
                error: None,
                summary: Some("done".to_string()),
                session_id: None,
                session_key: None,
            },
            150,
        )
        .await;

        let job = svc.get_job(&id).await.unwrap();
        assert_eq!(job.state.last_status.as_deref(), Some("ok"));
        assert_eq!(job.state.last_duration_ms, Some(150));
        assert_eq!(job.state.consecutive_errors, Some(0));

        let log = svc.get_run_log(10).await;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].status, "ok");
    }

    #[tokio::test]
    async fn delete_after_run() {
        let svc = CronService::new();
        let mut job = make_test_job("OneShot");
        job.delete_after_run = Some(true);
        let id = svc.add_job(job).await;
        svc.record_run(
            &id,
            CronRunOutcome {
                status: "ok".to_string(),
                error: None,
                summary: None,
                session_id: None,
                session_key: None,
            },
            10,
        )
        .await;
        assert_eq!(svc.job_count().await, 0);
    }

    #[test]
    fn compute_next_every_schedule() {
        let schedule = CronSchedule::Every {
            every_ms: 60000,
            anchor_ms: None,
        };
        let next = compute_next_run_at(&schedule, 100000).unwrap();
        assert!(next > 100000);
        assert_eq!(next % 60000, 0);
    }

    #[test]
    fn compute_next_at_schedule() {
        let schedule = CronSchedule::At {
            at: "2099-01-01T00:00:00Z".to_string(),
        };
        let next = compute_next_run_at(&schedule, 0);
        assert!(next.is_some());
        assert!(next.unwrap() > 0);
    }

    #[test]
    fn compute_next_at_past_returns_none() {
        let schedule = CronSchedule::At {
            at: "2020-01-01T00:00:00Z".to_string(),
        };
        let next = compute_next_run_at(&schedule, now_ms());
        assert!(next.is_none());
    }

    #[tokio::test]
    async fn load_and_export_store() {
        let svc = CronService::new();
        svc.add_job(make_test_job("A")).await;
        svc.add_job(make_test_job("B")).await;

        let store = svc.to_store_file().await;
        assert_eq!(store.version, 1);
        assert_eq!(store.jobs.len(), 2);

        let svc2 = CronService::new();
        svc2.load_from_store(store).await;
        assert_eq!(svc2.job_count().await, 2);
    }
}
