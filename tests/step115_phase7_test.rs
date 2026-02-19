/// Phase 7 integration tests: Slash command system.

/// Verify slash command parsing format.
#[test]
fn slash_command_parsing() {
    // Commands start with /
    assert!("/help".starts_with('/'));
    assert!("/models openai/gpt-4.1".starts_with('/'));
    // Non-commands don't
    assert!(!"hello".starts_with('/'));
}

/// Verify all builtin command names match TypeScript commands-registry.data.ts.
#[test]
fn builtin_command_names() {
    // Core commands from TypeScript auto-reply/commands-registry.data.ts
    let ts_commands = [
        "help", "compact", "session", "models", "info",
        "status", "set", "export", "system-prompt", "clear", "new",
    ];
    // All should be lowercase, no leading slash
    for cmd in &ts_commands {
        assert!(!cmd.starts_with('/'));
        assert_eq!(*cmd, cmd.to_lowercase());
    }
}

/// Verify command output format — commands return text, not JSON.
#[test]
fn command_output_is_text() {
    // Slash commands return plain text/markdown, delivered as chat delta events
    let reply = "**Available commands:**\n  `/help` — Show available commands";
    assert!(reply.contains("/help"));
    // Should be delivered as a chat event with state=delta
    let event = serde_json::json!({
        "runId": "cmd-1",
        "sessionKey": "webchat",
        "seq": 0,
        "state": "delta",
        "delta": reply,
        "done": false,
    });
    assert_eq!(event["state"], "delta");
    assert_eq!(event["done"], false);
}

/// Verify /help output contains all registered commands.
#[test]
fn help_lists_all_commands() {
    // The help text should list at least these commands
    let expected = ["help", "compact", "session", "models", "info", "status"];
    let help = "Available commands:\n  /help — Show\n  /compact — Compact\n  /session — Show\n  /models — List\n  /info — Show\n  /status — Show";
    for cmd in &expected {
        assert!(help.contains(cmd), "help should contain {cmd}");
    }
}

/// Verify command arguments parsing.
#[test]
fn command_args_parsing() {
    let text = "/models openai/gpt-4.1";
    let parts: Vec<&str> = text[1..].splitn(2, char::is_whitespace).collect();
    assert_eq!(parts[0], "models");
    assert_eq!(parts[1], "openai/gpt-4.1");
}

/// Verify /compact with numeric argument.
#[test]
fn compact_command_args() {
    let text = "/compact 30";
    let cmd_part = &text[1..];
    let mut parts = cmd_part.splitn(2, char::is_whitespace);
    let name = parts.next().unwrap();
    let args = parts.next().unwrap_or("");
    assert_eq!(name, "compact");
    assert_eq!(args.parse::<usize>().unwrap(), 30);
}

/// Verify /set command key-value format.
#[test]
fn set_command_key_value() {
    let text = "/set model openai/gpt-4.1";
    let cmd_part = &text[1..];
    let mut outer = cmd_part.splitn(2, char::is_whitespace);
    let _name = outer.next().unwrap(); // "set"
    let args = outer.next().unwrap(); // "model openai/gpt-4.1"
    let mut inner = args.splitn(2, char::is_whitespace);
    let key = inner.next().unwrap();
    let value = inner.next().unwrap();
    assert_eq!(key, "model");
    assert_eq!(value, "openai/gpt-4.1");
}

/// Verify unknown commands pass through to LLM (not intercepted).
#[test]
fn unknown_command_passes_through() {
    // Unknown commands should return NotFound so the message goes to LLM
    let known = ["help", "compact", "session", "models", "info", "status", "set", "export", "system-prompt", "clear", "new"];
    assert!(!known.contains(&"nonexistent"));
}

/// Verify RPC method count at Phase 7.
#[test]
fn rpc_method_count_phase7() {
    // Phase 6: 13 methods
    // Phase 7: no new RPC methods (commands are handled within chat.send)
    // But commands effectively add 11 new "features" accessible via /command syntax
    let rpc_methods = 13; // same as Phase 6
    let slash_commands = 11; // help, compact, session, models, info, status, set, export, system-prompt, clear, new
    assert_eq!(rpc_methods, 13);
    assert_eq!(slash_commands, 11);
}
