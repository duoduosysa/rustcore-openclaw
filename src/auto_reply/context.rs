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
    /// Format: `[DOW YYYY-MM-DD HH:MM UTC] message`
    /// Example: `[Wed 2026-02-19 17:50 UTC] 今年的春晚好看吗？`
    pub fn inject_timestamp(&mut self) {
        self.inject_timestamp_with_tz(None);
    }

    /// Inject timestamp with optional timezone from config.
    /// 2.6: Reads `agents.defaults.timezone` to apply offset.
    pub fn inject_timestamp_with_tz(&mut self, timezone: Option<&str>) {
        if self.body_for_agent.trim().is_empty() {
            return;
        }
        // Skip if already has a timestamp envelope
        if self.body_for_agent.starts_with('[') && self.body_for_agent.contains("20") {
            return;
        }
        let ts = format_zoned_timestamp_with_tz(timezone);
        self.body_for_agent = format!("[{ts}] {}", self.body_for_agent);
    }
}

/// Format current time with optional timezone offset.
/// Matches TypeScript `formatZonedTimestamp` in `agent-timestamp.ts`.
fn format_zoned_timestamp_with_tz(timezone: Option<&str>) -> String {
    let now_utc = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let (offset_secs, tz_label) = resolve_tz_offset(timezone);
    let now = (now_utc as i64 + offset_secs) as u64;
    format_timestamp_inner(now, &tz_label)
}

/// Format current time as `DOW YYYY-MM-DD HH:MM UTC`.
/// Matches TypeScript `formatZonedTimestamp` + DOW prefix in `agent-timestamp.ts`.
fn format_zoned_timestamp() -> String {
    format_zoned_timestamp_with_tz(None)
}

/// Resolve timezone name to UTC offset in seconds and display label.
fn resolve_tz_offset(tz: Option<&str>) -> (i64, String) {
    match tz {
        None | Some("UTC") | Some("utc") => (0, "UTC".to_string()),
        Some(name) => {
            // Common timezone offsets
            let (offset_h, label) = match name {
                "Asia/Shanghai" | "Asia/Chongqing" | "Asia/Taipei" | "Asia/Hong_Kong" => (8, "CST"),
                "Asia/Tokyo" => (9, "JST"),
                "Asia/Seoul" => (9, "KST"),
                "Asia/Kolkata" | "Asia/Calcutta" => (5, "IST"), // +5:30 simplified
                "Asia/Singapore" => (8, "SGT"),
                "America/New_York" | "US/Eastern" => (-5, "EST"),
                "America/Chicago" | "US/Central" => (-6, "CST"),
                "America/Denver" | "US/Mountain" => (-7, "MST"),
                "America/Los_Angeles" | "US/Pacific" => (-8, "PST"),
                "Europe/London" => (0, "GMT"),
                "Europe/Paris" | "Europe/Berlin" => (1, "CET"),
                "Europe/Moscow" => (3, "MSK"),
                "Australia/Sydney" => (11, "AEDT"),
                _ => (0, "UTC"),
            };
            (offset_h * 3600, label.to_string())
        }
    }
}

fn format_timestamp_inner(now: u64, tz_label: &str) -> String {
    let secs_per_day = 86400u64;
    let days = now / secs_per_day;
    let time_of_day = now % secs_per_day;
    let hours = time_of_day / 3600;
    let minutes = (time_of_day % 3600) / 60;

    // Date calculation
    let mut y = 1970i64;
    let mut remaining_days = days as i64;
    loop {
        let days_in_year = if is_leap(y) { 366 } else { 365 };
        if remaining_days < days_in_year {
            break;
        }
        remaining_days -= days_in_year;
        y += 1;
    }
    let leap = is_leap(y);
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
    let mut m = 1u32;
    for &dm in &month_days {
        if remaining_days < dm {
            break;
        }
        remaining_days -= dm;
        m += 1;
    }
    let d = remaining_days + 1;

    // Day of week (Zeller-like: 1970-01-01 was Thursday)
    let dow_names = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let dow = dow_names[(days % 7) as usize];

    format!("{dow} {y:04}-{m:02}-{d:02} {hours:02}:{minutes:02} {tz_label}")
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webchat_context_creation() {
        let ctx =
            MsgContext::from_webchat("session-1", "Hello", "run-1", Some("user-1"), Some("Alice"));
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
        // Format: [DOW YYYY-MM-DD HH:MM UTC] message
        assert!(ctx.body_for_agent.starts_with("["));
        assert!(ctx.body_for_agent.contains("UTC]"));
        assert!(ctx.body_for_agent.contains("What time is it?"));
        // body unchanged (raw for UI display)
        assert_eq!(ctx.body, "What time is it?");
    }

    #[test]
    fn timestamp_format() {
        let ts = format_zoned_timestamp();
        // e.g. "Wed 2026-02-19 09:50 UTC"
        assert!(ts.contains("UTC"));
        assert!(ts.contains("20")); // year 20xx
        assert!(ts.len() > 20);
    }

    #[test]
    fn timestamp_no_double_stamp() {
        let mut ctx = MsgContext::from_webchat("s1", "hello", "r1", None, None);
        ctx.inject_timestamp();
        let first = ctx.body_for_agent.clone();
        ctx.inject_timestamp(); // second call should be no-op
        assert_eq!(ctx.body_for_agent, first);
    }
}
