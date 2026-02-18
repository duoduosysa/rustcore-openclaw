use serde::{Deserialize, Serialize};

/// Cron schedule type matching TypeScript `CronSchedule` in `src/cron/types.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum CronSchedule {
    #[serde(rename = "at")]
    At { at: String },
    #[serde(rename = "every")]
    Every {
        #[serde(rename = "everyMs")]
        every_ms: u64,
        #[serde(rename = "anchorMs", skip_serializing_if = "Option::is_none")]
        anchor_ms: Option<u64>,
    },
    #[serde(rename = "cron")]
    Cron {
        expr: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        tz: Option<String>,
        #[serde(rename = "staggerMs", skip_serializing_if = "Option::is_none")]
        stagger_ms: Option<u64>,
    },
}

/// Cron session target. Matches TypeScript `CronSessionTarget`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CronSessionTarget {
    Main,
    Isolated,
}

/// Cron wake mode. Matches TypeScript `CronWakeMode`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CronWakeMode {
    NextHeartbeat,
    Now,
}

/// Cron delivery mode. Matches TypeScript `CronDeliveryMode`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CronDeliveryMode {
    None,
    Announce,
    Webhook,
}

/// Cron delivery config. Matches TypeScript `CronDelivery`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronDelivery {
    pub mode: CronDeliveryMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best_effort: Option<bool>,
}

/// Cron payload. Matches TypeScript `CronPayload`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum CronPayload {
    #[serde(rename = "systemEvent")]
    SystemEvent { text: String },
    #[serde(rename = "agentTurn")]
    AgentTurn {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        thinking: Option<String>,
        #[serde(rename = "timeoutSeconds", skip_serializing_if = "Option::is_none")]
        timeout_seconds: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        deliver: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        to: Option<String>,
    },
}

/// Cron job state. Matches TypeScript `CronJobState`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronJobState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_run_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consecutive_errors: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedule_error_count: Option<u32>,
}

/// Cron job. Matches TypeScript `CronJob` in `src/cron/types.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronJob {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_key: Option<String>,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete_after_run: Option<bool>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub schedule: CronSchedule,
    pub session_target: CronSessionTarget,
    pub wake_mode: CronWakeMode,
    pub payload: CronPayload,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<CronDelivery>,
    pub state: CronJobState,
}

/// Cron store file. Matches TypeScript `CronStoreFile`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronStoreFile {
    pub version: u32,
    pub jobs: Vec<CronJob>,
}

impl CronStoreFile {
    pub fn new() -> Self {
        Self { version: 1, jobs: Vec::new() }
    }
}

/// Cron run outcome. Matches TypeScript `CronRunOutcome`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CronRunOutcome {
    pub status: String, // "ok" | "error" | "skipped"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_schedule_serde_cron_expr() {
        let schedule = CronSchedule::Cron {
            expr: "0 9 * * *".to_string(),
            tz: Some("UTC".to_string()),
            stagger_ms: None,
        };
        let json = serde_json::to_value(&schedule).unwrap();
        assert_eq!(json["kind"], "cron");
        assert_eq!(json["expr"], "0 9 * * *");
        assert_eq!(json["tz"], "UTC");
    }

    #[test]
    fn cron_schedule_serde_every() {
        let schedule = CronSchedule::Every { every_ms: 60000, anchor_ms: None };
        let json = serde_json::to_value(&schedule).unwrap();
        assert_eq!(json["kind"], "every");
        assert_eq!(json["everyMs"], 60000);
    }

    #[test]
    fn cron_schedule_serde_at() {
        let schedule = CronSchedule::At { at: "2026-03-01T09:00:00Z".to_string() };
        let json = serde_json::to_value(&schedule).unwrap();
        assert_eq!(json["kind"], "at");
        assert_eq!(json["at"], "2026-03-01T09:00:00Z");
    }

    #[test]
    fn cron_job_serde_roundtrip() {
        let job = CronJob {
            id: "job-1".to_string(),
            agent_id: Some("main".to_string()),
            session_key: None,
            name: "Daily summary".to_string(),
            description: Some("Summarize the day".to_string()),
            enabled: true,
            delete_after_run: None,
            created_at_ms: 1700000000000,
            updated_at_ms: 1700000000000,
            schedule: CronSchedule::Cron { expr: "0 9 * * *".to_string(), tz: None, stagger_ms: None },
            session_target: CronSessionTarget::Main,
            wake_mode: CronWakeMode::Now,
            payload: CronPayload::AgentTurn {
                message: "Summarize today".to_string(),
                model: None, thinking: None, timeout_seconds: None,
                deliver: None, channel: None, to: None,
            },
            delivery: None,
            state: CronJobState::default(),
        };
        let json_str = serde_json::to_string(&job).unwrap();
        let parsed: CronJob = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed.id, "job-1");
        assert_eq!(parsed.name, "Daily summary");
        assert!(parsed.enabled);
    }

    #[test]
    fn cron_store_file_format() {
        let store = CronStoreFile {
            version: 1,
            jobs: vec![],
        };
        let json = serde_json::to_value(&store).unwrap();
        assert_eq!(json["version"], 1);
        assert_eq!(json["jobs"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn cron_payload_system_event() {
        let payload = CronPayload::SystemEvent { text: "heartbeat".to_string() };
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["kind"], "systemEvent");
        assert_eq!(json["text"], "heartbeat");
    }

    #[test]
    fn cron_session_target_serde() {
        assert_eq!(serde_json::to_string(&CronSessionTarget::Main).unwrap(), "\"main\"");
        assert_eq!(serde_json::to_string(&CronSessionTarget::Isolated).unwrap(), "\"isolated\"");
    }

    #[test]
    fn cron_wake_mode_serde() {
        assert_eq!(serde_json::to_string(&CronWakeMode::NextHeartbeat).unwrap(), "\"next-heartbeat\"");
        assert_eq!(serde_json::to_string(&CronWakeMode::Now).unwrap(), "\"now\"");
    }
}
