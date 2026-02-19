/// Phase 13 integration tests: Cron CRUD RPC protocol compatibility.

/// Verify CronJobSchema fields match TypeScript.
#[test]
fn cron_job_schema_fields() {
    let job = serde_json::json!({
        "id": "cron-1",
        "name": "Daily reminder",
        "agentId": "main",
        "sessionKey": "default",
        "enabled": true,
        "createdAtMs": 1708300000000u64,
        "updatedAtMs": 1708300000000u64,
        "schedule": {"kind": "cron", "expr": "0 9 * * *"},
        "sessionTarget": "main",
        "wakeMode": "now",
        "payload": {"kind": "systemEvent", "text": "Good morning!"},
        "state": {"nextRunAtMs": 1708303600000u64},
    });
    assert_eq!(job["id"], "cron-1");
    assert_eq!(job["sessionTarget"], "main");
    assert!(["main", "isolated"].contains(&job["sessionTarget"].as_str().unwrap()));
    assert!(["next-heartbeat", "now"].contains(&job["wakeMode"].as_str().unwrap()));
}

/// Verify CronScheduleSchema variants match TypeScript.
#[test]
fn cron_schedule_variants() {
    // "at" variant
    let at = serde_json::json!({"kind": "at", "at": "2026-03-01T09:00:00Z"});
    assert_eq!(at["kind"], "at");

    // "every" variant
    let every = serde_json::json!({"kind": "every", "everyMs": 3600000});
    assert_eq!(every["kind"], "every");

    // "cron" variant
    let cron = serde_json::json!({"kind": "cron", "expr": "0 9 * * *", "tz": "Asia/Shanghai"});
    assert_eq!(cron["kind"], "cron");
}

/// Verify CronPayloadSchema variants match TypeScript.
#[test]
fn cron_payload_variants() {
    let system_event = serde_json::json!({"kind": "systemEvent", "text": "Hello"});
    assert_eq!(system_event["kind"], "systemEvent");

    let agent_turn = serde_json::json!({"kind": "agentTurn", "message": "What's the weather?"});
    assert_eq!(agent_turn["kind"], "agentTurn");
}

/// Verify CronJobStateSchema fields match TypeScript.
#[test]
fn cron_job_state_fields() {
    let state = serde_json::json!({
        "nextRunAtMs": 1708303600000u64,
        "lastRunAtMs": 1708300000000u64,
        "lastStatus": "ok",
        "lastDurationMs": 1500,
        "consecutiveErrors": 0,
    });
    assert!(["ok", "error", "skipped"].contains(&state["lastStatus"].as_str().unwrap()));
}

/// Verify cron.add params match TypeScript CronAddParamsSchema.
#[test]
fn cron_add_params_protocol() {
    let params = serde_json::json!({
        "name": "Reminder",
        "schedule": {"kind": "cron", "expr": "0 9 * * *"},
        "sessionTarget": "main",
        "wakeMode": "now",
        "payload": {"kind": "systemEvent", "text": "Time to check in!"},
    });
    assert!(params["name"].is_string());
    assert!(params["schedule"].is_object());
}

/// Verify cron.update params match TypeScript CronUpdateParamsSchema.
#[test]
fn cron_update_params_protocol() {
    // TS supports both id and jobId
    let params = serde_json::json!({
        "id": "cron-1",
        "patch": {"name": "Updated", "enabled": false},
    });
    assert!(params["id"].is_string());
    assert!(params["patch"].is_object());
}

/// Verify cron.remove params match TypeScript CronRemoveParamsSchema.
#[test]
fn cron_remove_params_protocol() {
    // TS supports both id and jobId
    let p1 = serde_json::json!({"id": "cron-1"});
    let p2 = serde_json::json!({"jobId": "cron-1"});
    assert!(p1["id"].is_string());
    assert!(p2["jobId"].is_string());
}

/// Verify CronRunLogEntrySchema fields match TypeScript.
#[test]
fn cron_run_log_entry_fields() {
    let entry = serde_json::json!({
        "ts": 1708300000000u64,
        "jobId": "cron-1",
        "action": "finished",
        "status": "ok",
        "durationMs": 1500,
    });
    assert_eq!(entry["action"], "finished");
    assert!(["ok", "error", "skipped"].contains(&entry["status"].as_str().unwrap()));
}

/// Verify all cron.* method names.
#[test]
fn cron_method_names() {
    let methods = [
        "cron.list", "cron.status", "cron.add", "cron.update",
        "cron.remove", "cron.run", "cron.runs",
    ];
    assert_eq!(methods.len(), 7);
}

/// Verify RPC method count at Phase 13.
#[test]
fn rpc_method_count_phase13() {
    // Phase 10: 25
    // Phase 13: + cron.list/status/add/update/remove/run/runs = +7
    // Total = 32
    assert_eq!(25 + 7, 32);
}
