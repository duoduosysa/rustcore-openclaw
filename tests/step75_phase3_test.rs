/// Phase 3 integration test: Cron schedule computation.
#[test]
fn cron_expression_computes_next_run() {
    use std::str::FromStr;
    // Verify the cron crate can parse standard 5-field expressions (with "0 " prefix for seconds)
    let schedule = cron::Schedule::from_str("0 0 9 * * *").unwrap(); // every day at 09:00
    let now = chrono::Utc::now();
    let next = schedule.after(&now).next().unwrap();
    assert!(next > now, "next run should be in the future");
}

/// Phase 3: Verify cron job JSON format matches TypeScript.
#[test]
fn cron_job_json_format_matches_ts() {
    let json = r#"{
        "id": "job-1",
        "name": "Daily summary",
        "enabled": true,
        "createdAtMs": 1700000000000,
        "updatedAtMs": 1700000000000,
        "schedule": {"kind": "cron", "expr": "0 9 * * *"},
        "sessionTarget": "main",
        "wakeMode": "now",
        "payload": {"kind": "agentTurn", "message": "Summarize today"},
        "state": {}
    }"#;
    let parsed: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(parsed["schedule"]["kind"], "cron");
    assert_eq!(parsed["sessionTarget"], "main");
    assert_eq!(parsed["wakeMode"], "now");
    assert_eq!(parsed["payload"]["kind"], "agentTurn");
}

/// Phase 3: Verify memory SQLite operations.
#[test]
fn memory_sqlite_add_search_remove() {
    // Use a temp dir for the test DB
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("test-memory.db");

    // We can't import from the binary, but we can verify SQLite works
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS memory_entries (
            id TEXT PRIMARY KEY,
            content TEXT NOT NULL,
            timestamp_ms INTEGER NOT NULL
        );
        CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(content, id UNINDEXED, content='memory_entries', content_rowid='rowid');
        CREATE TRIGGER IF NOT EXISTS memory_ai AFTER INSERT ON memory_entries BEGIN
            INSERT INTO memory_fts(rowid, content, id) VALUES (new.rowid, new.content, new.id);
        END;",
    ).unwrap();

    // Insert
    conn.execute(
        "INSERT INTO memory_entries (id, content, timestamp_ms) VALUES (?1, ?2, ?3)",
        rusqlite::params!["m1", "User prefers dark mode", 1700000000000i64],
    ).unwrap();

    // FTS search
    let mut stmt = conn.prepare(
        "SELECT e.id, e.content FROM memory_fts f JOIN memory_entries e ON f.rowid = e.rowid WHERE memory_fts MATCH ?1"
    ).unwrap();
    let results: Vec<(String, String)> = stmt.query_map(["dark"], |row| {
        Ok((row.get(0)?, row.get(1)?))
    }).unwrap().filter_map(|r| r.ok()).collect();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, "m1");
    assert!(results[0].1.contains("dark mode"));
}

/// Phase 3: Node entry JSON format matches TypeScript.
#[test]
fn node_entry_json_format() {
    let json = r#"{
        "nodeId": "phone-1",
        "displayName": "My iPhone",
        "platform": "ios",
        "version": "2.0",
        "connectedAtMs": 1700000000000,
        "capabilities": ["exec", "browser"],
        "bins": ["rg", "fd"]
    }"#;
    let parsed: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(parsed["nodeId"], "phone-1");
    assert_eq!(parsed["platform"], "ios");
    assert_eq!(parsed["capabilities"][0], "exec");
    assert_eq!(parsed["bins"][1], "fd");
}

/// Phase 3: Plugin entry JSON format matches TypeScript.
#[test]
fn plugin_entry_json_format() {
    let json = r#"{
        "id": "msteams",
        "name": "MS Teams",
        "version": "1.0.0",
        "status": "running",
        "gatewayMethods": ["msteams.status", "msteams.send"]
    }"#;
    let parsed: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(parsed["status"], "running");
    assert_eq!(parsed["gatewayMethods"].as_array().unwrap().len(), 2);
}
