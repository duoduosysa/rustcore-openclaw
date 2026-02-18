use std::path::Path;

// Integration test: load a real JSON5 config fixture and verify structure via serde_json::Value.
// Type-level config parsing is tested via unit tests inside the crate.

#[test]
fn test_fixture_config_file_is_valid_json5() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test-config.json5");
    let content = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));

    // Verify it parses as valid JSON5 -> serde_json::Value
    let value: serde_json::Value =
        json5::from_str(&content).unwrap_or_else(|e| panic!("invalid JSON5: {e}"));

    // Verify key structure matches OpenClaw config
    assert!(value.get("gateway").is_some(), "missing gateway key");
    assert!(value.get("agents").is_some(), "missing agents key");

    let gw = &value["gateway"];
    assert_eq!(gw["port"], 18789);
    assert_eq!(gw["bind"], "loopback");
    assert_eq!(gw["auth"]["mode"], "token");
    assert_eq!(gw["auth"]["token"], "test-secret-token");

    let agents = &value["agents"];
    assert_eq!(
        agents["defaults"]["model"]["primary"],
        "ollama/qwen3-coder:32b"
    );

    let fallbacks = agents["defaults"]["model"]["fallbacks"].as_array().unwrap();
    assert_eq!(fallbacks.len(), 2);
    assert_eq!(fallbacks[0], "openai/gpt-4.1");
    assert_eq!(fallbacks[1], "anthropic/claude-sonnet-4-20250514");

    let list = agents["list"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["id"], "main");
    assert_eq!(list[0]["default"], true);
    assert_eq!(list[1]["id"], "helper");
    assert_eq!(list[1]["model"], "ollama/llama3");
}
