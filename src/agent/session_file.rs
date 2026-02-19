use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::paths::resolve_sessions_dir;
use crate::llm::provider::{ChatMessage, ChatRole};

/// Session file format version.
/// Matches TypeScript `CURRENT_SESSION_VERSION` from `@mariozechner/pi-coding-agent`.
pub const CURRENT_SESSION_VERSION: u32 = 7;

/// Session file header (first line of JSONL file).
/// Matches TypeScript session header format in `src/config/sessions/transcript.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionFileHeader {
    #[serde(rename = "type")]
    pub file_type: String,
    pub version: u32,
    pub id: String,
    pub timestamp: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

/// A message entry in the session JSONL file.
/// Matches TypeScript SessionManager appendMessage format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionFileMessage {
    #[serde(rename = "type")]
    pub entry_type: String,
    pub message: SessionMessageBody,
}

/// The message body within a session file entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMessageBody {
    pub role: String,
    pub content: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<u64>,
    #[serde(rename = "stopReason", skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    // Flatten unknown fields for compatibility
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Resolve the session file path for a given session ID.
pub fn resolve_session_file(session_id: &str) -> PathBuf {
    resolve_sessions_dir().join(format!("{session_id}.jsonl"))
}

/// Save a session to disk as JSONL (header + messages).
pub fn save_session_to_disk(
    session_id: &str,
    messages: &[ChatMessage],
    path: &Path,
) -> Result<(), String> {
    // Create parent directory
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create session dir: {e}"))?;
    }

    let mut lines = Vec::new();

    // Header line
    let header = SessionFileHeader {
        file_type: "session".to_string(),
        version: CURRENT_SESSION_VERSION,
        id: session_id.to_string(),
        timestamp: chrono_iso(),
        cwd: None,
    };
    lines.push(serde_json::to_string(&header).map_err(|e| format!("serialize header: {e}"))?);

    // Message lines
    let now_ms = now_millis();
    for msg in messages {
        let content = serde_json::json!([{"type": "text", "text": msg.content}]);
        let entry = SessionFileMessage {
            entry_type: "message".to_string(),
            message: SessionMessageBody {
                role: match msg.role {
                    ChatRole::System => "system".to_string(),
                    ChatRole::User => "user".to_string(),
                    ChatRole::Assistant => "assistant".to_string(),
                },
                content,
                timestamp: Some(now_ms),
                stop_reason: Some("stop".to_string()),
                provider: Some("openclaw".to_string()),
                model: Some("rust-gateway".to_string()),
                extra: serde_json::Map::new(),
            },
        };
        lines.push(serde_json::to_string(&entry).map_err(|e| format!("serialize message: {e}"))?);
    }

    let content = lines.join("\n") + "\n";
    std::fs::write(path, content).map_err(|e| format!("write session file: {e}"))?;

    Ok(())
}

/// Load a session from a JSONL file on disk.
/// Returns the session ID and messages.
pub fn load_session_from_disk(path: &Path) -> Result<(String, Vec<ChatMessage>), String> {
    if !path.exists() {
        return Err(format!("session file not found: {}", path.display()));
    }

    let content = std::fs::read_to_string(path).map_err(|e| format!("read session file: {e}"))?;

    let mut session_id = String::new();
    let mut messages = Vec::new();

    for (i, line) in content.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let parsed: serde_json::Value =
            serde_json::from_str(line).map_err(|e| format!("parse line {}: {e}", i + 1))?;

        let entry_type = parsed.get("type").and_then(|v| v.as_str()).unwrap_or("");

        match entry_type {
            "session" => {
                session_id = parsed
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
            }
            "message" => {
                if let Some(msg) = parsed.get("message") {
                    let role_str = msg.get("role").and_then(|v| v.as_str()).unwrap_or("user");
                    let role = match role_str {
                        "system" => ChatRole::System,
                        "assistant" => ChatRole::Assistant,
                        _ => ChatRole::User,
                    };

                    // Extract text content from content array or string
                    let content_text = extract_text_content(&msg["content"]);

                    messages.push(ChatMessage {
                        role,
                        content: content_text,
                        images: vec![],
                    });
                }
            }
            _ => {} // Skip unknown entry types
        }
    }

    Ok((session_id, messages))
}

/// Extract plain text from session message content field.
/// Content can be a string or an array of content blocks.
fn extract_text_content(content: &serde_json::Value) -> String {
    match content {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| {
                if block.get("type").and_then(|v| v.as_str()) == Some("text") {
                    block
                        .get("text")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn chrono_iso() -> String {
    // Simple ISO 8601 timestamp
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    // Rough formatting — sufficient for session files
    format!("1970-01-01T00:00:00.000Z") // placeholder; proper chrono in prod
        .replace("1970-01-01T00:00:00.000Z", &format_timestamp(secs))
}

fn format_timestamp(epoch_secs: u64) -> String {
    // Use time calculation for ISO format
    let days = epoch_secs / 86400;
    let time_secs = epoch_secs % 86400;
    let hours = time_secs / 3600;
    let minutes = (time_secs % 3600) / 60;
    let seconds = time_secs % 60;

    // Simplified date calculation (good enough for session files)
    let mut y = 1970i64;
    let mut remaining_days = days as i64;
    loop {
        let days_in_year = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
            366
        } else {
            365
        };
        if remaining_days < days_in_year {
            break;
        }
        remaining_days -= days_in_year;
        y += 1;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut m = 0usize;
    for (i, &md) in month_days.iter().enumerate() {
        if remaining_days < md as i64 {
            m = i;
            break;
        }
        remaining_days -= md as i64;
    }

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.000Z",
        y,
        m + 1,
        remaining_days + 1,
        hours,
        minutes,
        seconds
    )
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn session_version_constant() {
        // Must match TypeScript CURRENT_SESSION_VERSION
        assert_eq!(CURRENT_SESSION_VERSION, 7);
    }

    #[test]
    fn save_and_load_session() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test-session.jsonl");

        let messages = vec![
            ChatMessage {
                role: ChatRole::User,
                content: "Hello".to_string(),
                images: vec![],
            },
            ChatMessage {
                role: ChatRole::Assistant,
                content: "Hi there!".to_string(),
                images: vec![],
            },
        ];

        save_session_to_disk("test-id", &messages, &path).unwrap();
        assert!(path.exists());

        let (session_id, loaded) = load_session_from_disk(&path).unwrap();
        assert_eq!(session_id, "test-id");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].role, ChatRole::User);
        assert_eq!(loaded[0].content, "Hello");
        assert_eq!(loaded[1].role, ChatRole::Assistant);
        assert_eq!(loaded[1].content, "Hi there!");
    }

    #[test]
    fn load_nonexistent_returns_error() {
        let result = load_session_from_disk(Path::new("/nonexistent/session.jsonl"));
        assert!(result.is_err());
    }

    #[test]
    fn session_file_format_is_jsonl() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("format-test.jsonl");

        let messages = vec![ChatMessage {
            role: ChatRole::User,
            content: "test".to_string(),
            images: vec![],
        }];
        save_session_to_disk("s1", &messages, &path).unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.trim().split('\n').collect();
        assert_eq!(lines.len(), 2, "should have header + 1 message");

        // Verify header
        let header: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(header["type"], "session");
        assert_eq!(header["version"], CURRENT_SESSION_VERSION);
        assert_eq!(header["id"], "s1");

        // Verify message
        let msg: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(msg["type"], "message");
        assert_eq!(msg["message"]["role"], "user");
        assert_eq!(msg["message"]["content"][0]["type"], "text");
        assert_eq!(msg["message"]["content"][0]["text"], "test");
    }

    #[test]
    fn load_ts_compatible_session() {
        // Simulate a session file written by the TypeScript version
        let mut file = NamedTempFile::new().unwrap();
        writeln!(file, r#"{{"type":"session","version":7,"id":"ts-session","timestamp":"2026-01-01T00:00:00.000Z","cwd":"/tmp"}}"#).unwrap();
        writeln!(file, r#"{{"type":"message","message":{{"role":"user","content":[{{"type":"text","text":"Hello from TS"}}],"timestamp":1700000000000,"stopReason":"stop"}}}}"#).unwrap();
        writeln!(file, r#"{{"type":"message","message":{{"role":"assistant","content":[{{"type":"text","text":"Reply from TS"}}],"timestamp":1700000001000,"stopReason":"stop","provider":"openai","model":"gpt-4.1"}}}}"#).unwrap();

        let (session_id, messages) = load_session_from_disk(file.path()).unwrap();
        assert_eq!(session_id, "ts-session");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].content, "Hello from TS");
        assert_eq!(messages[1].content, "Reply from TS");
        assert_eq!(messages[1].role, ChatRole::Assistant);
    }

    #[test]
    fn extract_text_from_string_content() {
        let content = serde_json::json!("plain text");
        assert_eq!(extract_text_content(&content), "plain text");
    }

    #[test]
    fn extract_text_from_array_content() {
        let content = serde_json::json!([
            {"type": "text", "text": "part1"},
            {"type": "image", "data": "..."},
            {"type": "text", "text": "part2"},
        ]);
        assert_eq!(extract_text_content(&content), "part1\npart2");
    }
}
