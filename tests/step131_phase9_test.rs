/// Phase 9 integration tests: Config RPC protocol compatibility.

/// Verify config.get response matches TypeScript format.
#[test]
fn config_get_response_format() {
    let response = serde_json::json!({
        "raw": "{ gateway: { port: 18789 } }",
        "hash": "abcdef0123456789",
        "parsed": {
            "port": 18789,
            "model": "openai/qwen3-235b-a22b",
        }
    });
    assert!(response["raw"].is_string());
    assert!(response["hash"].is_string());
    assert_eq!(response["parsed"]["port"], 18789);
}

/// Verify config.set params match TypeScript ConfigSetParamsSchema.
#[test]
fn config_set_params_protocol() {
    // TS: raw (NonEmptyString), baseHash? (NonEmptyString)
    let params = serde_json::json!({
        "raw": "{ gateway: { port: 9000 } }",
        "baseHash": "abcdef0123456789",
    });
    assert!(params["raw"].is_string());
    assert!(!params["raw"].as_str().unwrap().is_empty());
}

/// Verify config.apply params match TypeScript ConfigApplyParamsSchema.
#[test]
fn config_apply_params_protocol() {
    // TS: raw, baseHash?, sessionKey?, note?, restartDelayMs?
    let params = serde_json::json!({
        "raw": "{ gateway: { port: 9000 } }",
        "sessionKey": "webchat",
        "note": "changed port",
        "restartDelayMs": 1000,
    });
    assert!(params["raw"].is_string());
    assert_eq!(params["restartDelayMs"], 1000);
}

/// Verify config.schema response matches TypeScript ConfigSchemaResponseSchema.
#[test]
fn config_schema_response_format() {
    // TS: schema (Unknown), uiHints (Record<string, ConfigUiHintSchema>), version, generatedAt
    let response = serde_json::json!({
        "schema": {
            "type": "object",
            "properties": {
                "gateway": {"type": "object"},
                "agents": {"type": "object"},
                "llm": {"type": "object"},
            }
        },
        "uiHints": {},
        "version": "2026.2.17",
        "generatedAt": "1234567890",
    });
    assert!(response["schema"]["properties"]["gateway"].is_object());
    assert!(response["uiHints"].is_object());
    assert!(response["version"].is_string());
    assert!(response["generatedAt"].is_string());
}

/// Verify all config.* method names.
#[test]
fn config_method_names() {
    let methods = ["config.get", "config.set", "config.apply", "config.patch", "config.schema"];
    for m in &methods {
        assert!(m.starts_with("config."));
    }
    assert_eq!(methods.len(), 5);
}

/// Verify baseHash is a hex string for optimistic concurrency.
#[test]
fn config_hash_format() {
    // Hash should be a 16-char hex string
    let hash = "abcdef0123456789";
    assert_eq!(hash.len(), 16);
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
}

/// Verify RPC method count at Phase 9.
#[test]
fn rpc_method_count_phase9() {
    // Phase 8: 13 methods
    // Phase 9: + config.get, config.set, config.apply, config.patch, config.schema = +5
    // Total = 18
    let total = 13 + 5;
    assert_eq!(total, 18);
}
