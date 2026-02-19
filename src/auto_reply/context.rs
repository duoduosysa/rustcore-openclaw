/// Inbound message context — matches TypeScript MsgContext in `src/auto-reply/templating.ts`.
/// Carries all metadata about an inbound message through the dispatch pipeline.

/// The full inbound message context.
/// Fields match TypeScript MsgContext + FinalizedMsgContext.
#[derive(Debug, Clone, Default)]
pub struct MsgContext {
    // Core message content
    pub body: String,
    pub body_for_agent: String,
    pub body_for_commands: String,
    pub raw_body: String,

    // Session
    pub session_key: String,
    pub agent_id: String,

    // Channel/provider info
    pub provider: String,
    pub surface: String,
    pub originating_channel: String,
    pub chat_type: String,

    // Sender identity
    pub sender_id: Option<String>,
    pub sender_name: Option<String>,
    pub sender_username: Option<String>,

    // Message metadata
    pub message_sid: String,
    pub command_authorized: bool,
    pub thread_id: Option<String>,
    pub group_id: Option<String>,
    pub account_id: Option<String>,

    // Timestamps
    pub timestamp: Option<u64>,

    // Attachments
    pub attachments: Vec<Attachment>,
    pub images: Vec<ImageContent>,

    // Directives parsed from input
    pub model_override: Option<String>,
    pub thinking_level: Option<String>,
    pub verbose_level: Option<String>,

    // Gateway client info
    pub gateway_client_scopes: Option<Vec<String>>,
}

/// An attachment sent with a message.
#[derive(Debug, Clone)]
pub struct Attachment {
    pub content_type: Option<String>,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
    pub content: Option<String>,
}

/// An image extracted from attachments for multi-modal LLM calls.
#[derive(Debug, Clone)]
pub struct ImageContent {
    pub data: String,
    pub mime_type: String,
}

impl MsgContext {
    /// Create a basic MsgContext for a webchat message.
    /// Matches the context construction in TypeScript chat.send handler.
    pub fn from_webchat(
        session_key: &str,
        message: &str,
        run_id: &str,
        sender_id: Option<&str>,
        sender_name: Option<&str>,
    ) -> Self {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        Self {
            body: message.to_string(),
            body_for_agent: message.to_string(),
            body_for_commands: message.to_string(),
            raw_body: message.to_string(),
            session_key: session_key.to_string(),
            agent_id: String::new(), // resolved later
            provider: "internal".to_string(),
            surface: "internal".to_string(),
            originating_channel: "internal".to_string(),
            chat_type: "direct".to_string(),
            sender_id: sender_id.map(|s| s.to_string()),
            sender_name: sender_name.map(|s| s.to_string()),
            sender_username: sender_name.map(|s| s.to_string()),
            message_sid: run_id.to_string(),
            command_authorized: true,
            timestamp: Some(now_ms),
            ..Default::default()
        }
    }

    /// Inject a timestamp prefix so the agent knows the current date/time.
    /// Matches TypeScript `injectTimestamp` in `src/gateway/server-methods/agent-timestamp.ts`.
    pub fn inject_timestamp(&mut self) {
        let now = chrono_now_formatted();
        let stamped = format!("[Current time: {now}]\n{}", self.body_for_agent);
        self.body_for_agent = stamped;
    }
}

/// Format current time as ISO-like string for timestamp injection.
fn chrono_now_formatted() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Simple UTC timestamp (no chrono dependency needed)
    let secs_per_day = 86400u64;
    let days = now / secs_per_day;
    let time_of_day = now % secs_per_day;
    let hours = time_of_day / 3600;
    let minutes = (time_of_day % 3600) / 60;
    let seconds = time_of_day % 60;

    // Approximate date calculation (good enough for AI context)
    let mut y = 1970i64;
    let mut remaining_days = days as i64;
    loop {
        let days_in_year = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 366 } else { 365 };
        if remaining_days < days_in_year {
            break;
        }
        remaining_days -= days_in_year;
        y += 1;
    }
    let months = [31, if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut m = 1u32;
    for &days_in_month in &months {
        if remaining_days < days_in_month {
            break;
        }
        remaining_days -= days_in_month;
        m += 1;
    }
    let d = remaining_days + 1;
    format!("{y:04}-{m:02}-{d:02}T{hours:02}:{minutes:02}:{seconds:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webchat_context_creation() {
        let ctx = MsgContext::from_webchat("session-1", "Hello", "run-1", Some("user-1"), Some("Alice"));
        assert_eq!(ctx.session_key, "session-1");
        assert_eq!(ctx.body, "Hello");
        assert_eq!(ctx.message_sid, "run-1");
        assert_eq!(ctx.provider, "internal");
        assert_eq!(ctx.chat_type, "direct");
        assert!(ctx.command_authorized);
        assert_eq!(ctx.sender_name, Some("Alice".to_string()));
    }

    #[test]
    fn timestamp_injection() {
        let mut ctx = MsgContext::from_webchat("s1", "What time is it?", "r1", None, None);
        ctx.inject_timestamp();
        assert!(ctx.body_for_agent.starts_with("[Current time:"));
        assert!(ctx.body_for_agent.contains("What time is it?"));
        // body unchanged
        assert_eq!(ctx.body, "What time is it?");
    }

    #[test]
    fn chrono_format() {
        let ts = chrono_now_formatted();
        assert!(ts.contains('T'));
        assert!(ts.ends_with('Z'));
        assert!(ts.starts_with("20")); // year 20xx
    }
}
