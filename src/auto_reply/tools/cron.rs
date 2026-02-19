use serde_json::json;
use std::future::Future;
/// Cron tool — matches `src/agents/tools/cron-tool.ts`.
/// Manages gateway cron jobs (status/list/add/update/remove).
use std::pin::Pin;

use super::common::{AgentTool, ToolExecContext, ToolResult};
use crate::cron::store::{load_cron_store, resolve_cron_store_path, save_cron_store};
use crate::cron::types::*;

pub struct CronTool;

impl AgentTool for CronTool {
    fn name(&self) -> &str {
        "cron"
    }
    fn label(&self) -> &str {
        "Cron"
    }
    fn description(&self) -> &str {
        "Manage Gateway cron jobs (status/list/add/update/remove). \
         Use action='status' to check scheduler, 'list' to list jobs, \
         'add' to create, 'update' to modify, 'remove' to delete."
    }

    fn parameters(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["status", "list", "add", "update", "remove"],
                    "description": "The cron action to perform"
                },
                "jobId": {
                    "type": "string",
                    "description": "Job ID (required for update/remove)"
                },
                "name": {
                    "type": "string",
                    "description": "Job name (for add)"
                },
                "enabled": {
                    "type": "boolean",
                    "description": "Enable/disable job (for update)"
                },
                "includeDisabled": {
                    "type": "boolean",
                    "description": "Include disabled jobs in list"
                }
            },
            "required": ["action"]
        })
    }

    fn execute<'a>(
        &'a self,
        args: serde_json::Value,
        _ctx: &'a ToolExecContext,
    ) -> Pin<Box<dyn Future<Output = ToolResult> + Send + 'a>> {
        Box::pin(async move {
            let action = args
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("status");
            let path = resolve_cron_store_path();

            match action {
                "status" => match load_cron_store(&path) {
                    Ok(store) => {
                        let enabled = store.jobs.iter().filter(|j| j.enabled).count();
                        ToolResult::json(&json!({
                            "running": true,
                            "jobCount": store.jobs.len(),
                            "enabledCount": enabled,
                        }))
                    }
                    Err(e) => ToolResult::json(&json!({
                        "running": false,
                        "error": format!("{e}"),
                    })),
                },
                "list" => {
                    let include_disabled = args
                        .get("includeDisabled")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    match load_cron_store(&path) {
                        Ok(store) => {
                            let jobs: Vec<&CronJob> = if include_disabled {
                                store.jobs.iter().collect()
                            } else {
                                store.jobs.iter().filter(|j| j.enabled).collect()
                            };
                            let items: Vec<serde_json::Value> = jobs
                                .iter()
                                .map(|j| {
                                    json!({
                                        "id": j.id,
                                        "name": j.name,
                                        "enabled": j.enabled,
                                    })
                                })
                                .collect();
                            ToolResult::json(&json!({ "jobs": items }))
                        }
                        Err(e) => ToolResult::error(&format!("cron list failed: {e}")),
                    }
                }
                "add" => {
                    let name = args
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("unnamed");
                    match load_cron_store(&path) {
                        Ok(mut store) => {
                            let now = ts_ms();
                            let id = format!("job_{now}");
                            let job = CronJob {
                                id: id.clone(),
                                agent_id: None,
                                session_key: None,
                                name: name.to_string(),
                                description: None,
                                enabled: true,
                                delete_after_run: None,
                                created_at_ms: now,
                                updated_at_ms: now,
                                schedule: CronSchedule::Every {
                                    every_ms: 3600000,
                                    anchor_ms: None,
                                },
                                session_target: CronSessionTarget::Main,
                                wake_mode: CronWakeMode::Now,
                                payload: CronPayload::SystemEvent {
                                    text: name.to_string(),
                                },
                                delivery: None,
                                state: CronJobState::default(),
                            };
                            store.jobs.push(job);
                            match save_cron_store(&path, &store) {
                                Ok(_) => ToolResult::json(&json!({ "ok": true, "jobId": id })),
                                Err(e) => ToolResult::error(&format!("cron add failed: {e}")),
                            }
                        }
                        Err(e) => ToolResult::error(&format!("cron store error: {e}")),
                    }
                }
                "update" => {
                    let job_id = args.get("jobId").and_then(|v| v.as_str()).unwrap_or("");
                    if job_id.is_empty() {
                        return ToolResult::error("jobId required for update");
                    }
                    match load_cron_store(&path) {
                        Ok(mut store) => {
                            if let Some(job) = store.jobs.iter_mut().find(|j| j.id == job_id) {
                                if let Some(e) = args.get("enabled").and_then(|v| v.as_bool()) {
                                    job.enabled = e;
                                }
                                if let Some(n) = args.get("name").and_then(|v| v.as_str()) {
                                    job.name = n.to_string();
                                }
                                job.updated_at_ms = ts_ms();
                                match save_cron_store(&path, &store) {
                                    Ok(_) => {
                                        ToolResult::json(&json!({ "ok": true, "jobId": job_id }))
                                    }
                                    Err(e) => ToolResult::error(&format!("cron save failed: {e}")),
                                }
                            } else {
                                ToolResult::error(&format!("job not found: {job_id}"))
                            }
                        }
                        Err(e) => ToolResult::error(&format!("cron store error: {e}")),
                    }
                }
                "remove" => {
                    let job_id = args.get("jobId").and_then(|v| v.as_str()).unwrap_or("");
                    if job_id.is_empty() {
                        return ToolResult::error("jobId required for remove");
                    }
                    match load_cron_store(&path) {
                        Ok(mut store) => {
                            let before = store.jobs.len();
                            store.jobs.retain(|j| j.id != job_id);
                            if store.jobs.len() == before {
                                return ToolResult::error(&format!("job not found: {job_id}"));
                            }
                            match save_cron_store(&path, &store) {
                                Ok(_) => {
                                    ToolResult::json(&json!({ "ok": true, "removed": job_id }))
                                }
                                Err(e) => ToolResult::error(&format!("cron save failed: {e}")),
                            }
                        }
                        Err(e) => ToolResult::error(&format!("cron store error: {e}")),
                    }
                }
                _ => ToolResult::error(&format!("unknown cron action: {action}")),
            }
        })
    }
}

fn ts_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
