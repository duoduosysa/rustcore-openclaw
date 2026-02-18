use std::collections::HashMap;

/// Replace template variables in a message string.
/// Supports `{variable_name}` syntax.
/// Matches TypeScript `src/auto-reply/templating.ts`.
pub fn render_template(template: &str, vars: &HashMap<String, String>) -> String {
    let mut result = template.to_string();
    for (key, value) in vars {
        result = result.replace(&format!("{{{key}}}"), value);
    }
    result
}

/// Build a reply prefix for a channel.
/// Matches TypeScript `createReplyPrefixOptions` in `src/channels/reply-prefix.ts`.
pub fn build_reply_prefix(agent_name: Option<&str>, channel: Option<&str>) -> String {
    match (agent_name, channel) {
        (Some(name), _) if !name.is_empty() => format!("[{name}] "),
        _ => String::new(),
    }
}

/// Standard template variables available for message formatting.
pub fn build_standard_vars(
    agent_name: Option<&str>,
    agent_id: Option<&str>,
    model: Option<&str>,
) -> HashMap<String, String> {
    let mut vars = HashMap::new();
    if let Some(name) = agent_name {
        vars.insert("agent_name".to_string(), name.to_string());
    }
    if let Some(id) = agent_id {
        vars.insert("agent_id".to_string(), id.to_string());
    }
    if let Some(m) = model {
        vars.insert("model".to_string(), m.to_string());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    vars.insert("timestamp".to_string(), now.to_string());
    vars
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_template_basic() {
        let mut vars = HashMap::new();
        vars.insert("name".to_string(), "Alice".to_string());
        vars.insert("greeting".to_string(), "Hello".to_string());
        let result = render_template("{greeting}, {name}!", &vars);
        assert_eq!(result, "Hello, Alice!");
    }

    #[test]
    fn render_template_no_vars() {
        let result = render_template("plain text", &HashMap::new());
        assert_eq!(result, "plain text");
    }

    #[test]
    fn render_template_missing_var() {
        let result = render_template("Hello {unknown}!", &HashMap::new());
        assert_eq!(result, "Hello {unknown}!");
    }

    #[test]
    fn reply_prefix_with_name() {
        assert_eq!(build_reply_prefix(Some("Main"), None), "[Main] ");
    }

    #[test]
    fn reply_prefix_no_name() {
        assert_eq!(build_reply_prefix(None, None), "");
        assert_eq!(build_reply_prefix(Some(""), None), "");
    }

    #[test]
    fn standard_vars_populated() {
        let vars = build_standard_vars(Some("Bot"), Some("main"), Some("gpt-4"));
        assert_eq!(vars.get("agent_name").unwrap(), "Bot");
        assert_eq!(vars.get("agent_id").unwrap(), "main");
        assert_eq!(vars.get("model").unwrap(), "gpt-4");
        assert!(vars.contains_key("timestamp"));
    }
}
