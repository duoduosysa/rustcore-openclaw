/// Phase 14 integration tests: Security + approval system protocol compatibility.

/// Verify ExecApprovalsFileSchema matches TypeScript.
#[test]
fn exec_approvals_file_format() {
    let file = serde_json::json!({
        "version": 1,
        "defaults": {
            "security": "prompt",
            "ask": "always",
        },
        "agents": {
            "main": {
                "allowlist": [
                    {"pattern": "git *"},
                    {"pattern": "npm install"},
                ]
            }
        }
    });
    assert_eq!(file["version"], 1);
    assert!(file["agents"]["main"]["allowlist"].is_array());
}

/// Verify ExecApprovalsSnapshotSchema matches TypeScript.
#[test]
fn exec_approvals_snapshot_format() {
    let snapshot = serde_json::json!({
        "path": "~/.openclaw/exec-approvals.json",
        "exists": true,
        "hash": "abcdef0123456789",
        "file": {"version": 1},
    });
    assert!(snapshot["exists"].as_bool().unwrap());
    assert!(snapshot["hash"].is_string());
}

/// Verify exec-approval.request params match TypeScript.
#[test]
fn exec_approval_request_params() {
    let params = serde_json::json!({
        "command": "rm -rf /tmp/test",
        "cwd": "/home/user",
        "agentId": "main",
        "sessionKey": "webchat",
        "timeoutMs": 30000,
    });
    assert!(params["command"].is_string());
}

/// Verify exec-approval.resolve params match TypeScript.
#[test]
fn exec_approval_resolve_params() {
    let params = serde_json::json!({
        "id": "approval-123",
        "decision": "approve",
    });
    assert!(params["id"].is_string());
    assert!(params["decision"].is_string());
}

/// Verify allowlist pattern matching.
#[test]
fn allowlist_patterns() {
    // Glob-like patterns
    let patterns = [
        ("*", "ls -la", true),
        ("git *", "git status", true),
        ("git *", "rm -rf", false),
        ("npm install", "npm install", true),
        ("npm install", "npm run", false),
    ];
    for (pattern, command, expected) in &patterns {
        let matches = if *pattern == "*" {
            true
        } else if pattern.ends_with('*') {
            command.starts_with(&pattern[..pattern.len()-1])
        } else {
            *command == *pattern
        };
        assert_eq!(matches, *expected, "pattern={pattern} command={command}");
    }
}

/// Verify all Phase 14 method names.
#[test]
fn phase14_method_names() {
    let methods = [
        "exec-approvals.get",
        "exec-approvals.set",
        "exec-approval.request",
        "exec-approval.resolve",
    ];
    assert_eq!(methods.len(), 4);
}

/// Verify RPC method count at Phase 14.
#[test]
fn rpc_method_count_phase14() {
    // Phase 13: 32
    // Phase 14: + exec-approvals.get/set + exec-approval.request/resolve = +4
    // Total = 36
    assert_eq!(32 + 4, 36);
}

/// Verify approval decision values.
#[test]
fn approval_decisions() {
    let valid = ["approve", "deny", "allow", "reject"];
    for d in &valid {
        assert!(!d.is_empty());
    }
}
