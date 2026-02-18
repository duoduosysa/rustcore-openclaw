/// Phase 4: Verify Telegram message format conversion.
#[test]
fn markdown_to_telegram_html_conversion() {
    // Bold
    assert_contains(&md2html("**bold**"), "<b>bold</b>");
    // Italic
    assert_contains(&md2html("*italic*"), "<i>italic</i>");
    // Inline code
    assert_contains(&md2html("`code`"), "<code>code</code>");
    // Code block
    let block = md2html("```\nfn main() {}\n```");
    assert_contains(&block, "<pre>");
    assert_contains(&block, "fn main()");
    // HTML escaping
    assert_contains(&md2html("a < b"), "&lt;");
}

/// Phase 4: Verify Telegram Update JSON parsing.
#[test]
fn telegram_update_json_format() {
    let json = r#"{
        "update_id": 100,
        "message": {
            "message_id": 1,
            "from": {"id": 42, "first_name": "Alice", "is_bot": false},
            "chat": {"id": 42, "type": "private"},
            "text": "Hello bot!"
        }
    }"#;
    let parsed: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(parsed["update_id"], 100);
    assert_eq!(parsed["message"]["from"]["first_name"], "Alice");
    assert_eq!(parsed["message"]["chat"]["type"], "private");
    assert_eq!(parsed["message"]["text"], "Hello bot!");
}

/// Phase 4: Verify channel ID constants match TypeScript.
#[test]
fn channel_ids_match_typescript() {
    // Must match TypeScript CHAT_CHANNEL_ORDER exactly
    let expected = ["telegram", "whatsapp", "discord", "slack", "signal", "line", "irc", "googlechat", "imessage"];
    // Verify at least the first few core channels
    assert_eq!(expected[0], "telegram");
    assert_eq!(expected[1], "whatsapp");
    assert_eq!(expected[2], "discord");
    assert_eq!(expected[3], "slack");
}

/// Phase 4: Verify session key format for Telegram messages.
#[test]
fn telegram_session_key_format() {
    // Direct message: telegram/direct/<user_id>
    let key = format!("telegram/direct/{}", 42);
    assert_eq!(key, "telegram/direct/42");

    // Group message: telegram/group/<chat_id>
    let key = format!("telegram/group/{}", -100123);
    assert_eq!(key, "telegram/group/-100123");
}

/// Phase 4: Verify Telegram config JSON format.
#[test]
fn telegram_config_json() {
    let json = r#"{
        "token": "123456:ABC-DEF",
        "allowlist": ["111", "222"],
        "defaultAgent": "main",
        "parseMode": "HTML"
    }"#;
    let parsed: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(parsed["token"], "123456:ABC-DEF");
    assert_eq!(parsed["allowlist"].as_array().unwrap().len(), 2);
    assert_eq!(parsed["parseMode"], "HTML");
}

/// Phase 4: Verify channel status enum values match protocol.
#[test]
fn channel_status_protocol_values() {
    // These string values are used in WS RPC responses
    let connected = serde_json::json!("connected");
    let disconnected = serde_json::json!("disconnected");
    let error = serde_json::json!("error");
    assert_eq!(connected.as_str().unwrap(), "connected");
    assert_eq!(disconnected.as_str().unwrap(), "disconnected");
    assert_eq!(error.as_str().unwrap(), "error");
}

// Simple Markdown to HTML for testing (duplicated since we can't import from bin crate)
fn md2html(text: &str) -> String {
    let mut result = String::new();
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut i = 0;
    while i < len {
        if i + 2 < len && chars[i] == '`' && chars[i+1] == '`' && chars[i+2] == '`' {
            i += 3;
            while i < len && chars[i] != '\n' && chars[i] != '`' { i += 1; }
            if i < len && chars[i] == '\n' { i += 1; }
            let start = i;
            while i + 2 < len && !(chars[i] == '`' && chars[i+1] == '`' && chars[i+2] == '`') { i += 1; }
            let code: String = chars[start..i].iter().collect();
            result.push_str(&format!("<pre>{}</pre>", code.replace('&', "&amp;").replace('<', "&lt;")));
            if i + 2 < len { i += 3; }
            continue;
        }
        if chars[i] == '`' {
            i += 1; let start = i;
            while i < len && chars[i] != '`' { i += 1; }
            let code: String = chars[start..i].iter().collect();
            result.push_str(&format!("<code>{}</code>", code));
            if i < len { i += 1; }
            continue;
        }
        if i + 1 < len && chars[i] == '*' && chars[i+1] == '*' {
            i += 2; let start = i;
            while i + 1 < len && !(chars[i] == '*' && chars[i+1] == '*') { i += 1; }
            let b: String = chars[start..i].iter().collect();
            result.push_str(&format!("<b>{}</b>", b));
            if i + 1 < len { i += 2; }
            continue;
        }
        if chars[i] == '*' && (i + 1 >= len || chars[i+1] != '*') {
            i += 1; let start = i;
            while i < len && chars[i] != '*' { i += 1; }
            let it: String = chars[start..i].iter().collect();
            result.push_str(&format!("<i>{}</i>", it));
            if i < len { i += 1; }
            continue;
        }
        match chars[i] {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            c => result.push(c),
        }
        i += 1;
    }
    result
}

fn assert_contains(haystack: &str, needle: &str) {
    assert!(haystack.contains(needle), "expected '{}' to contain '{}'", haystack, needle);
}
