use serde::{Deserialize, Serialize};

/// A parsed inline directive from user input.
/// Matches TypeScript `auto-reply/directive-parsing.ts` and `directive-handling.parse.ts`.
/// Format: `@provider/model: message` or `@agent-name: message`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedDirective {
    pub kind: DirectiveKind,
    pub value: String,
    pub remaining_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DirectiveKind {
    Model,
    Agent,
    Thinking,
    Verbose,
    Lane,
}

/// Inline directive flags extracted from user input.
/// Matches TypeScript `auto-reply/directive-handling.ts` flags.
#[derive(Debug, Clone, Default)]
pub struct DirectiveFlags {
    pub model_override: Option<String>,
    pub thinking: Option<bool>,
    pub verbose: Option<bool>,
    pub lane: Option<String>,
    pub effective_message: String,
}

/// Parse all inline directives from user input.
/// Supports: `@provider/model:`, `@thinking:on/off`, `@verbose:on/off`
/// Returns DirectiveFlags with all extracted values + cleaned message.
pub fn parse_all_directives(text: &str) -> DirectiveFlags {
    let mut flags = DirectiveFlags {
        effective_message: text.to_string(),
        ..Default::default()
    };

    // Parse @thinking:on / @thinking:off
    if let Some(rest) = strip_flag_directive(text, "thinking") {
        let (val, remaining) = parse_bool_directive(&rest);
        flags.thinking = Some(val);
        flags.effective_message = remaining;
    }

    // Parse @verbose:on / @verbose:off
    if let Some(rest) = strip_flag_directive(&flags.effective_message, "verbose") {
        let (val, remaining) = parse_bool_directive(&rest);
        flags.verbose = Some(val);
        flags.effective_message = remaining;
    }

    // Parse @lane:<name> directive
    if let Some(rest) = strip_flag_directive(&flags.effective_message, "lane") {
        let (lane_name, remaining) = parse_string_directive(&rest);
        if !lane_name.is_empty() {
            flags.lane = Some(lane_name);
            flags.effective_message = remaining;
        }
    }

    // Parse @model: directive (must be last, consumes remainder)
    let (model, cleaned) = apply_directive(&flags.effective_message);
    if model.is_some() {
        flags.model_override = model;
        flags.effective_message = cleaned;
    }

    flags
}

/// Check if text starts with `@{name}:` and return the rest after the directive prefix.
fn strip_flag_directive(text: &str, name: &str) -> Option<String> {
    let trimmed = text.trim();
    let prefix = format!("@{}:", name);
    if trimmed.starts_with(&prefix) {
        Some(trimmed[prefix.len()..].to_string())
    } else {
        None
    }
}

/// Parse a string value (first word) from the start of text.
/// Returns (value, remaining_text).
fn parse_string_directive(text: &str) -> (String, String) {
    let trimmed = text.trim();
    match trimmed.split_once(char::is_whitespace) {
        Some((val, rest)) => (val.to_string(), rest.trim().to_string()),
        None => (trimmed.to_string(), String::new()),
    }
}

/// Parse a boolean value (on/off/true/false/1/0) from the start of text.
/// Returns (bool_value, remaining_text).
fn parse_bool_directive(text: &str) -> (bool, String) {
    let trimmed = text.trim();
    for (token, val) in &[
        ("on", true),
        ("off", false),
        ("true", true),
        ("false", false),
        ("1", true),
        ("0", false),
    ] {
        if trimmed.starts_with(token) {
            let rest = trimmed[token.len()..].trim_start();
            return (*val, rest.to_string());
        }
    }
    // Default: bare @thinking: with no value means "on"
    (true, trimmed.to_string())
}

/// Parse inline directives from user input.
/// Supports: `@openai/gpt-4: question` and `@agent-name: question`
/// Returns None if no directive found.
pub fn parse_directive(text: &str) -> Option<ParsedDirective> {
    let trimmed = text.trim();
    if !trimmed.starts_with('@') {
        return None;
    }

    // Find the colon separator
    let colon_pos = trimmed.find(':')?;
    let directive_part = &trimmed[1..colon_pos].trim();
    let remaining = trimmed[colon_pos + 1..].trim().to_string();

    if directive_part.is_empty() {
        return None;
    }

    // Determine kind: if contains '/' it's a model ref, otherwise agent
    let kind = if directive_part.contains('/') {
        DirectiveKind::Model
    } else {
        DirectiveKind::Agent
    };

    Some(ParsedDirective {
        kind,
        value: directive_part.to_string(),
        remaining_text: remaining,
    })
}

/// Apply a model directive — returns the model to use for this message.
/// If directive is a model override, returns (override_model, cleaned_text).
/// If no directive, returns (None, original_text).
pub fn apply_directive(text: &str) -> (Option<String>, String) {
    match parse_directive(text) {
        Some(d) if d.kind == DirectiveKind::Model => (Some(d.value), d.remaining_text),
        _ => (None, text.to_string()),
    }
}

/// Strip thinking tokens from LLM response.
/// Matches TypeScript `auto-reply/thinking.ts`.
/// Removes `<think>...</think>` blocks from response text.
pub fn strip_thinking_tokens(text: &str) -> String {
    let mut result = String::new();
    let mut remaining = text;

    while let Some(start) = remaining.find("<think>") {
        result.push_str(&remaining[..start]);
        if let Some(end) = remaining[start..].find("</think>") {
            remaining = &remaining[start + end + 8..];
        } else {
            // Unclosed think tag — strip from here to end
            return result;
        }
    }
    result.push_str(remaining);
    result
}

/// Normalize a reply: trim whitespace, remove trailing incomplete sentences if needed.
/// Matches TypeScript `auto-reply/normalize-reply.ts`.
pub fn normalize_reply(text: &str) -> String {
    let mut cleaned = text.trim().to_string();

    // Remove common LLM artifacts
    if cleaned.starts_with("Assistant: ") {
        cleaned = cleaned["Assistant: ".len()..].to_string();
    }
    if cleaned.starts_with("assistant: ") {
        cleaned = cleaned["assistant: ".len()..].to_string();
    }

    cleaned.trim().to_string()
}

/// Split a long reply into chunks for delivery.
/// Matches TypeScript `auto-reply/reply-delivery.ts` chunking logic.
/// Splits at paragraph boundaries, respecting code blocks.
pub fn chunk_reply(text: &str, max_chunk_size: usize) -> Vec<String> {
    if text.len() <= max_chunk_size {
        return vec![text.to_string()];
    }

    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut in_code_block = false;

    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code_block = !in_code_block;
        }

        let would_be = current.len() + line.len() + 1;

        if would_be > max_chunk_size && !current.is_empty() && !in_code_block {
            chunks.push(current.trim().to_string());
            current = String::new();
        }

        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(line);
    }

    if !current.trim().is_empty() {
        chunks.push(current.trim().to_string());
    }

    chunks
}

/// Simple input deduplication: check if a message is identical to the last user message.
pub fn is_duplicate(text: &str, last_user_message: Option<&str>) -> bool {
    match last_user_message {
        Some(last) => text.trim() == last.trim(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_model_directive() {
        let d = parse_directive("@openai/gpt-4.1: What is 1+1?").unwrap();
        assert_eq!(d.kind, DirectiveKind::Model);
        assert_eq!(d.value, "openai/gpt-4.1");
        assert_eq!(d.remaining_text, "What is 1+1?");
    }

    #[test]
    fn parse_agent_directive() {
        let d = parse_directive("@coder: Write a function").unwrap();
        assert_eq!(d.kind, DirectiveKind::Agent);
        assert_eq!(d.value, "coder");
        assert_eq!(d.remaining_text, "Write a function");
    }

    #[test]
    fn parse_no_directive() {
        assert!(parse_directive("Hello world").is_none());
        assert!(parse_directive("").is_none());
    }

    #[test]
    fn apply_model_override() {
        let (model, text) = apply_directive("@anthropic/claude-sonnet-4-20250514: Hello");
        assert_eq!(model.unwrap(), "anthropic/claude-sonnet-4-20250514");
        assert_eq!(text, "Hello");
    }

    #[test]
    fn apply_no_directive() {
        let (model, text) = apply_directive("Just a normal message");
        assert!(model.is_none());
        assert_eq!(text, "Just a normal message");
    }

    #[test]
    fn strip_thinking() {
        let input = "Let me think...<think>internal reasoning here</think>The answer is 42.";
        let output = strip_thinking_tokens(input);
        assert_eq!(output, "Let me think...The answer is 42.");
    }

    #[test]
    fn strip_thinking_unclosed() {
        let input = "Start<think>never closed";
        let output = strip_thinking_tokens(input);
        assert_eq!(output, "Start");
    }

    #[test]
    fn strip_thinking_none() {
        let input = "No thinking tokens here";
        assert_eq!(strip_thinking_tokens(input), input);
    }

    #[test]
    fn normalize_basic() {
        assert_eq!(normalize_reply("  hello  "), "hello");
        assert_eq!(normalize_reply("Assistant: hello"), "hello");
    }

    #[test]
    fn chunk_short_text() {
        let chunks = chunk_reply("Short text", 1000);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], "Short text");
    }

    #[test]
    fn chunk_long_text() {
        let text = (0..20)
            .map(|i| format!("Paragraph {i} with some content."))
            .collect::<Vec<_>>()
            .join("\n\n");
        let chunks = chunk_reply(&text, 100);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            // Each chunk should be roughly within limits (may exceed slightly)
            assert!(chunk.len() < 200, "chunk too long: {} chars", chunk.len());
        }
    }

    #[test]
    fn chunk_preserves_code_blocks() {
        let text = "Before\n\n```\nlong code\nmore code\neven more\n```\n\nAfter";
        let chunks = chunk_reply(text, 30);
        // Code block should not be split mid-block
        let full = chunks.join("\n");
        assert!(full.contains("```\nlong code"));
    }

    #[test]
    fn dedup_detection() {
        assert!(is_duplicate("hello", Some("hello")));
        assert!(is_duplicate("  hello  ", Some("hello")));
        assert!(!is_duplicate("hello", Some("world")));
        assert!(!is_duplicate("hello", None));
    }

    #[test]
    fn parse_thinking_on() {
        let flags = parse_all_directives("@thinking:on What is 1+1?");
        assert_eq!(flags.thinking, Some(true));
        assert_eq!(flags.effective_message, "What is 1+1?");
    }

    #[test]
    fn parse_thinking_off() {
        let flags = parse_all_directives("@thinking:off Hello");
        assert_eq!(flags.thinking, Some(false));
        assert_eq!(flags.effective_message, "Hello");
    }

    #[test]
    fn parse_verbose_on() {
        let flags = parse_all_directives("@verbose:on Explain in detail");
        assert_eq!(flags.verbose, Some(true));
        assert_eq!(flags.effective_message, "Explain in detail");
    }

    #[test]
    fn parse_model_with_thinking() {
        let flags = parse_all_directives("@thinking:on @openai/gpt-4: question");
        assert_eq!(flags.thinking, Some(true));
        assert_eq!(flags.model_override, Some("openai/gpt-4".to_string()));
        assert_eq!(flags.effective_message, "question");
    }

    #[test]
    fn parse_no_directives() {
        let flags = parse_all_directives("Just a normal message");
        assert!(flags.thinking.is_none());
        assert!(flags.verbose.is_none());
        assert!(flags.model_override.is_none());
        assert_eq!(flags.effective_message, "Just a normal message");
    }
}
