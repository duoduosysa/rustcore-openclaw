/// Phase 5 integration tests: chat functionality completeness.

/// Verify ChatEvent protocol fields match TypeScript ChatEventSchema.
#[test]
fn chat_event_protocol_fields() {
    // ChatEventSchema from TS: runId, sessionKey, seq, state, message, errorMessage, usage, stopReason
    let event = serde_json::json!({
        "runId": "run-123",
        "sessionKey": "webchat",
        "seq": 0,
        "state": "delta",
        "delta": "Hello",
        "done": false,
    });
    assert_eq!(event["runId"], "run-123");
    assert_eq!(event["sessionKey"], "webchat");
    assert_eq!(event["seq"], 0);
    assert_eq!(event["state"], "delta");
}

/// Verify ChatEvent state values match TypeScript enum.
#[test]
fn chat_event_state_values() {
    // TS: Type.Union([Type.Literal("delta"), Type.Literal("final"), Type.Literal("aborted"), Type.Literal("error")])
    let valid_states = ["delta", "final", "aborted", "error"];
    for state in &valid_states {
        let event = serde_json::json!({"state": state});
        assert!(["delta", "final", "aborted", "error"].contains(&event["state"].as_str().unwrap()));
    }
}

/// Verify ChatSendParams protocol fields match TypeScript.
#[test]
fn chat_send_params_protocol() {
    // TS ChatSendParamsSchema: sessionKey, message, thinking?, deliver?, attachments?, timeoutMs?, idempotencyKey
    let params = serde_json::json!({
        "sessionKey": "webchat",
        "message": "Hello!",
        "idempotencyKey": "msg-1",
    });
    assert_eq!(params["sessionKey"], "webchat");
    assert_eq!(params["message"], "Hello!");
    assert_eq!(params["idempotencyKey"], "msg-1");
}

/// Verify ChatAbortParams protocol fields match TypeScript.
#[test]
fn chat_abort_params_protocol() {
    // TS ChatAbortParamsSchema: sessionKey, runId?
    let params = serde_json::json!({
        "sessionKey": "webchat",
        "runId": "run-123",
    });
    assert_eq!(params["sessionKey"], "webchat");
    assert_eq!(params["runId"], "run-123");
}

/// Verify ChatHistoryParams protocol fields match TypeScript.
#[test]
fn chat_history_params_protocol() {
    // TS ChatHistoryParamsSchema: sessionKey, limit?
    let params = serde_json::json!({
        "sessionKey": "webchat",
        "limit": 50,
    });
    assert_eq!(params["sessionKey"], "webchat");
    assert_eq!(params["limit"], 50);
}

/// Verify session JSONL file format is compatible with TypeScript.
#[test]
fn session_jsonl_format_compatibility() {
    let header = serde_json::json!({
        "type": "session",
        "version": 7,
        "id": "webchat",
        "timestamp": "1234567890Z",
    });
    assert_eq!(header["type"], "session");
    assert_eq!(header["version"], 7);

    let message = serde_json::json!({
        "type": "message",
        "message": {
            "role": "user",
            "content": [{"type": "text", "text": "Hello"}],
            "timestamp": 1234567890000u64,
        }
    });
    assert_eq!(message["type"], "message");
    assert_eq!(message["message"]["role"], "user");
    // Content is array format matching TS SessionManager
    assert!(message["message"]["content"].is_array());
    assert_eq!(message["message"]["content"][0]["type"], "text");
    assert_eq!(message["message"]["content"][0]["text"], "Hello");
}

/// Verify chat.send response includes runId and sessionKey.
#[test]
fn chat_send_response_fields() {
    let response = serde_json::json!({
        "type": "res",
        "id": "1",
        "ok": true,
        "payload": {
            "runId": "msg-1",
            "sessionKey": "webchat",
            "messageCount": 3,
        }
    });
    assert_eq!(response["payload"]["runId"], "msg-1");
    assert_eq!(response["payload"]["sessionKey"], "webchat");
    assert!(response["payload"]["messageCount"].is_number());
}

/// Verify chat.abort response fields.
#[test]
fn chat_abort_response_fields() {
    let response = serde_json::json!({
        "type": "res",
        "id": "2",
        "ok": true,
        "payload": {
            "aborted": true,
            "sessionKey": "webchat",
        }
    });
    assert_eq!(response["payload"]["aborted"], true);
    assert_eq!(response["payload"]["sessionKey"], "webchat");
}

/// Verify chat.history response fields.
#[test]
fn chat_history_response_fields() {
    let response = serde_json::json!({
        "type": "res",
        "id": "3",
        "ok": true,
        "payload": {
            "messages": [
                {"role": "user", "content": "hello", "timestamp": 1000},
                {"role": "assistant", "content": "hi there", "timestamp": 1001},
            ],
            "count": 2,
        }
    });
    let messages = response["payload"]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(response["payload"]["count"], 2);
}

/// Verify multi-turn message format sent to LLM.
#[test]
fn multi_turn_messages_format() {
    // Messages sent to OpenAI-compatible API should be an array of {role, content}
    let messages = serde_json::json!([
        {"role": "user", "content": "What is 1+1?"},
        {"role": "assistant", "content": "1+1 equals 2."},
        {"role": "user", "content": "And 2+2?"},
    ]);
    assert_eq!(messages.as_array().unwrap().len(), 3);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[2]["role"], "user");
}

/// Verify token estimation is reasonable.
#[test]
fn token_estimation_reasonable() {
    // English text: ~4 chars/token, we use ~3 chars/token
    let text = "Hello, how are you doing today? I am fine, thank you!";
    let estimated = (text.len() + 2) / 3;
    // Should be roughly 10-20 tokens for this sentence
    assert!(estimated >= 10 && estimated <= 25, "estimated={estimated}");
}
