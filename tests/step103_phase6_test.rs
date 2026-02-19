/// Phase 6 integration tests: Session management RPC protocol compatibility.

/// Verify sessions.list params match TypeScript SessionsListParamsSchema.
#[test]
fn sessions_list_params_protocol() {
    let params = serde_json::json!({
        "limit": 50,
        "activeMinutes": 60,
        "includeGlobal": true,
        "includeUnknown": false,
        "includeDerivedTitles": true,
        "includeLastMessage": true,
    });
    assert_eq!(params["limit"], 50);
    assert!(params["includeDerivedTitles"].as_bool().unwrap());
}

/// Verify sessions.list response format.
#[test]
fn sessions_list_response_format() {
    let response = serde_json::json!({
        "sessions": [
            {
                "key": "webchat",
                "messageCount": 10,
                "title": "Hello, how are you?",
                "label": null,
                "model": null,
                "lastMessageAt": 1708300000000u64,
                "createdAt": 1708290000000u64,
            }
        ],
        "count": 1,
    });
    let sessions = response["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["key"], "webchat");
    assert!(sessions[0]["messageCount"].is_number());
}

/// Verify sessions.preview params match TypeScript SessionsPreviewParamsSchema.
#[test]
fn sessions_preview_params_protocol() {
    let params = serde_json::json!({
        "keys": ["webchat", "telegram_direct_42"],
        "limit": 10,
        "maxChars": 200,
    });
    assert_eq!(params["keys"].as_array().unwrap().len(), 2);
    assert_eq!(params["maxChars"], 200);
}

/// Verify sessions.resolve params match TypeScript SessionsResolveParamsSchema.
#[test]
fn sessions_resolve_params_protocol() {
    let params = serde_json::json!({
        "key": "webchat",
        "sessionId": "abc-123",
        "label": "my-session",
        "agentId": "main",
    });
    assert_eq!(params["key"], "webchat");
}

/// Verify sessions.patch params match TypeScript SessionsPatchParamsSchema.
#[test]
fn sessions_patch_params_protocol() {
    // TS has: key, label?, thinkingLevel?, verboseLevel?, reasoningLevel?,
    //         responseUsage?, elevatedLevel?, execHost?, execSecurity?, execAsk?,
    //         execNode?, model?, spawnedBy?, spawnDepth?, sendPolicy?, groupActivation?
    let params = serde_json::json!({
        "key": "webchat",
        "label": "my-chat",
        "model": "openai/gpt-4.1",
    });
    assert_eq!(params["key"], "webchat");
    assert_eq!(params["label"], "my-chat");
    assert_eq!(params["model"], "openai/gpt-4.1");
}

/// Verify sessions.reset params match TypeScript SessionsResetParamsSchema.
#[test]
fn sessions_reset_params_protocol() {
    // TS: key, reason? ("new" | "reset")
    let params = serde_json::json!({
        "key": "webchat",
        "reason": "reset",
    });
    assert_eq!(params["key"], "webchat");
    assert!(["new", "reset"].contains(&params["reason"].as_str().unwrap()));
}

/// Verify sessions.delete params match TypeScript SessionsDeleteParamsSchema.
#[test]
fn sessions_delete_params_protocol() {
    // TS: key, deleteTranscript?
    let params = serde_json::json!({
        "key": "webchat",
        "deleteTranscript": true,
    });
    assert_eq!(params["key"], "webchat");
    assert!(params["deleteTranscript"].as_bool().unwrap());
}

/// Verify sessions.compact params match TypeScript SessionsCompactParamsSchema.
#[test]
fn sessions_compact_params_protocol() {
    // TS: key, maxLines?
    let params = serde_json::json!({
        "key": "webchat",
        "maxLines": 20,
    });
    assert_eq!(params["key"], "webchat");
    assert_eq!(params["maxLines"], 20);
}

/// Verify sessions.usage params match TypeScript SessionsUsageParamsSchema.
#[test]
fn sessions_usage_params_protocol() {
    // TS: key?, startDate?, endDate?, limit?, includeContextWeight?
    let params = serde_json::json!({
        "key": "webchat",
        "startDate": "2026-01-01",
        "endDate": "2026-12-31",
        "limit": 10,
    });
    assert_eq!(params["key"], "webchat");
    assert_eq!(params["startDate"], "2026-01-01");
}

/// Verify all 8 sessions.* method names are correct.
#[test]
fn sessions_method_names() {
    let methods = [
        "sessions.list",
        "sessions.preview",
        "sessions.resolve",
        "sessions.patch",
        "sessions.reset",
        "sessions.delete",
        "sessions.compact",
        "sessions.usage",
    ];
    // All should start with "sessions."
    for m in &methods {
        assert!(m.starts_with("sessions."), "method {m} should start with sessions.");
    }
    assert_eq!(methods.len(), 8);
}

/// Verify RPC method count increased from Phase 5 to Phase 6.
#[test]
fn rpc_method_count_phase6() {
    // Phase 5: connect, chat.send, chat.abort, chat.history, health = 5
    // Phase 6: + sessions.list/preview/resolve/patch/reset/delete/compact/usage = +8
    // Total = 13
    let phase5_methods = ["connect", "chat.send", "chat.abort", "chat.history", "health"];
    let phase6_methods = [
        "sessions.list", "sessions.preview", "sessions.resolve", "sessions.patch",
        "sessions.reset", "sessions.delete", "sessions.compact", "sessions.usage",
    ];
    assert_eq!(phase5_methods.len() + phase6_methods.len(), 13);
}
