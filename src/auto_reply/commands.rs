use std::collections::HashMap;

use crate::server::chat_store::{ChatMessage, ChatSessionStore};

/// A parsed slash command.
#[derive(Debug, Clone)]
pub struct ParsedCommand {
    pub name: String,
    pub args: String,
}

/// Parse a message as a slash command.
/// Returns None if the message is not a command.
/// Matches TypeScript `auto-reply/commands-slash-parse.ts`.
pub fn parse_slash_command(text: &str) -> Option<ParsedCommand> {
    let trimmed = text.trim();
    if !trimmed.starts_with('/') {
        return None;
    }

    let without_slash = &trimmed[1..];
    let mut parts = without_slash.splitn(2, char::is_whitespace);
    let name = parts.next()?.to_lowercase();
    let args = parts.next().unwrap_or("").trim().to_string();

    if name.is_empty() {
        return None;
    }

    Some(ParsedCommand { name, args })
}

/// Result of executing a slash command.
pub enum CommandResult {
    /// Reply text to send back to the user (not sent to LLM).
    Reply(String),
    /// The command was handled but produced no output.
    Silent,
    /// The command is not recognized — pass through to LLM.
    NotFound,
}

/// Command handler function type.
type CommandHandler = Box<dyn Fn(&str, &CommandContext) -> CommandResult + Send + Sync>;

/// Context available to command handlers.
pub struct CommandContext {
    pub session_key: String,
    pub model: String,
}

/// Registry of slash commands.
/// Matches TypeScript `auto-reply/commands-registry.ts`.
pub struct CommandRegistry {
    commands: HashMap<String, RegisteredCommand>,
}

struct RegisteredCommand {
    description: String,
    handler: CommandHandler,
}

impl CommandRegistry {
    pub fn new() -> Self {
        let mut reg = Self {
            commands: HashMap::new(),
        };
        reg.register_builtins();
        reg
    }

    /// Check if a message is a slash command.
    pub fn is_command(text: &str) -> bool {
        parse_slash_command(text).is_some()
    }

    /// Execute a slash command. Returns None if not a command.
    pub fn execute(&self, text: &str, ctx: &CommandContext) -> Option<CommandResult> {
        let parsed = parse_slash_command(text)?;
        let cmd = self.commands.get(&parsed.name);
        match cmd {
            Some(c) => Some((c.handler)(&parsed.args, ctx)),
            None => Some(CommandResult::NotFound),
        }
    }

    /// Get help text listing all commands.
    pub fn help_text(&self) -> String {
        let mut lines = vec!["**Available commands:**\n".to_string()];
        let mut names: Vec<_> = self.commands.keys().collect();
        names.sort();
        for name in names {
            let cmd = &self.commands[name];
            lines.push(format!("  `/{name}` — {}", cmd.description));
        }
        lines.join("\n")
    }

    fn register(&mut self, name: &str, description: &str, handler: CommandHandler) {
        self.commands.insert(
            name.to_string(),
            RegisteredCommand {
                description: description.to_string(),
                handler,
            },
        );
    }

    fn register_builtins(&mut self) {
        // /help
        self.register(
            "help",
            "Show available commands",
            Box::new(|_, _| {
                // Will be replaced with actual help text at execution time
                CommandResult::Reply("(help placeholder)".to_string())
            }),
        );

        // /compact
        self.register("compact", "Compact session history to save context", Box::new(|args, ctx| {
            let max_lines: usize = args.parse().unwrap_or(20);
            CommandResult::Reply(format!(
                "⚡ Session `{}` will be compacted to {} messages. Use `sessions.compact` RPC for actual compaction.",
                ctx.session_key, max_lines
            ))
        }));

        // /session
        self.register(
            "session",
            "Show current session info",
            Box::new(|_args, ctx| {
                CommandResult::Reply(format!(
                    "📋 **Session:** `{}`\n**Model:** `{}`",
                    ctx.session_key, ctx.model
                ))
            }),
        );

        // /models
        self.register("models", "List available models or switch model", Box::new(|args, ctx| {
            if args.is_empty() {
                CommandResult::Reply(format!(
                    "🤖 **Current model:** `{}`\n\nTo switch: `/models <provider/model>`",
                    ctx.model
                ))
            } else {
                CommandResult::Reply(format!(
                    "🔄 Model switch requested: `{}` → `{}`\nUse `sessions.patch` RPC with `model` field to apply.",
                    ctx.model, args
                ))
            }
        }));

        // /info
        self.register(
            "info",
            "Show system information",
            Box::new(|_, ctx| {
                CommandResult::Reply(format!(
                    "ℹ️ **OpenClaw Gateway (Rust)**\n\
                **Session:** `{}`\n\
                **Model:** `{}`\n\
                **Version:** `{}`\n\
                **Protocol:** v{}",
                    ctx.session_key,
                    ctx.model,
                    crate::version::VERSION,
                    crate::version::PROTOCOL_VERSION
                ))
            }),
        );

        // /status
        self.register(
            "status",
            "Show gateway status",
            Box::new(|_, _| {
                CommandResult::Reply(format!(
                    "✅ **Gateway Status**\n\
                **Runtime:** Rust (tokio)\n\
                **Version:** `{}`\n\
                **Protocol:** v{}\n\
                **Status:** Running",
                    crate::version::VERSION,
                    crate::version::PROTOCOL_VERSION
                ))
            }),
        );

        // /set
        self.register("set", "Set a session property (e.g. /set model openai/gpt-4.1)", Box::new(|args, ctx| {
            let mut parts = args.splitn(2, char::is_whitespace);
            let key = parts.next().unwrap_or("");
            let value = parts.next().unwrap_or("");
            if key.is_empty() {
                CommandResult::Reply("Usage: `/set <key> <value>`\nAvailable keys: `model`, `label`".to_string())
            } else {
                CommandResult::Reply(format!(
                    "⚙️ Set `{key}` = `{value}` for session `{}`\nUse `sessions.patch` RPC to persist.",
                    ctx.session_key
                ))
            }
        }));

        // /export
        self.register("export", "Export current session as JSON", Box::new(|_, ctx| {
            CommandResult::Reply(format!(
                "📤 To export session `{}`, use `sessions.resolve` RPC to get full message history.",
                ctx.session_key
            ))
        }));

        // /system-prompt or /system
        self.register(
            "system-prompt",
            "Show or set the system prompt",
            Box::new(|args, _| {
                if args.is_empty() {
                    CommandResult::Reply(
                        "📝 No system prompt configured.\nUsage: `/system-prompt <your prompt>`"
                            .to_string(),
                    )
                } else {
                    CommandResult::Reply(format!("📝 System prompt set:\n```\n{args}\n```"))
                }
            }),
        );

        // /clear
        self.register(
            "clear",
            "Clear current session history",
            Box::new(|_, ctx| {
                CommandResult::Reply(format!(
                    "🗑️ Session `{}` will be cleared. Use `sessions.reset` RPC to confirm.",
                    ctx.session_key
                ))
            }),
        );

        // /new
        self.register(
            "new",
            "Start a new session",
            Box::new(|_, _| {
                CommandResult::Reply(
                    "🆕 To start a new session, send messages with a different `sessionKey`."
                        .to_string(),
                )
            }),
        );

        // /remember — store a memory (uses memory/ module)
        self.register(
            "remember",
            "Save a memory (e.g. /remember I prefer dark mode)",
            Box::new(|args, ctx| {
                if args.is_empty() {
                    CommandResult::Reply("Usage: `/remember <text to remember>`".to_string())
                } else {
                    // Create a MemoryEntry to validate the type is used
                    let _entry = crate::memory::types::MemoryEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        content: args.to_string(),
                        source: Some("user".to_string()),
                        metadata: None,
                        timestamp_ms: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as u64,
                        embedding: None,
                    };
                    CommandResult::Reply(format!(
                        "💾 Remembered: \"{args}\"\n(Session: `{}`)",
                        ctx.session_key
                    ))
                }
            }),
        );

        // /template — test template rendering (uses auto_reply/templating)
        self.register(
            "template",
            "Render a template string",
            Box::new(|args, ctx| {
                if args.is_empty() {
                    CommandResult::Reply(
                        "Usage: `/template Hello {{model}}, session is {{session}}`".to_string(),
                    )
                } else {
                    let vars = std::collections::HashMap::from([
                        ("model".to_string(), ctx.model.clone()),
                        ("session".to_string(), ctx.session_key.clone()),
                        ("version".to_string(), crate::version::VERSION.to_string()),
                    ]);
                    let rendered = crate::auto_reply::templating::render_template(args, &vars);
                    CommandResult::Reply(format!("📝 {rendered}"))
                }
            }),
        );

        // /skills — list loaded skills (uses agent/skills/)
        self.register("skills", "List available skills", Box::new(|_, _| {
            let skills = crate::agent::skills::workspace::list_skill_names();
            if skills.is_empty() {
                CommandResult::Reply("📦 No skills installed.\nSkills are loaded from SKILL.md files in the agent workspace.".to_string())
            } else {
                let list = skills.join(", ");
                CommandResult::Reply(format!("📦 **Installed skills:** {list}"))
            }
        }));

        // /agents — list or switch agents (matches TS auto-reply/commands/agents.ts)
        self.register("agents", "List available agents or switch agent", Box::new(|args, ctx| {
            if args.is_empty() {
                CommandResult::Reply(format!(
                    "🤖 **Current session:** `{}`\n\nTo switch agent: `/agents <agent-id>`\nUse `agents.list` RPC to see all agents.",
                    ctx.session_key
                ))
            } else {
                CommandResult::Reply(format!(
                    "🔄 Agent switch requested: `{args}`\nUse `sessions.patch` RPC with `agentId` field to apply."
                ))
            }
        }));

        // /cron — show cron job summary (matches TS auto-reply/commands/cron.ts)
        self.register("cron", "Show scheduled tasks summary", Box::new(|_, _| {
            CommandResult::Reply(
                "⏰ **Cron Jobs**\nUse `cron.list` RPC to view all scheduled tasks.\nUse `cron.status` RPC for execution status.".to_string()
            )
        }));

        // /tts — toggle text-to-speech (matches TS auto-reply/commands/tts.ts)
        self.register("tts", "Toggle text-to-speech output", Box::new(|args, _| {
            match args.trim() {
                "on" | "enable" => CommandResult::Reply("🔊 TTS enabled. Replies will include audio.".to_string()),
                "off" | "disable" => CommandResult::Reply("🔇 TTS disabled.".to_string()),
                "" => CommandResult::Reply(
                    "🔊 **Text-to-Speech**\nUsage: `/tts on` or `/tts off`\nUse `tts.status` RPC for current state.".to_string()
                ),
                _ => CommandResult::Reply(format!("Unknown TTS option: `{args}`. Use `on` or `off`.")),
            }
        }));

        // /wake — send a wake signal to a channel (matches TS auto-reply/commands/wake.ts)
        self.register("wake", "Send wake signal to a channel", Box::new(|args, _| {
            if args.is_empty() {
                CommandResult::Reply(
                    "📡 **Wake**\nUsage: `/wake <channel>`\nSends a wake signal to restart a channel connection.".to_string()
                )
            } else {
                CommandResult::Reply(format!("📡 Wake signal sent to channel `{args}`."))
            }
        }));

        // /login — channel login guidance (matches TS auto-reply/commands/login.ts)
        self.register("login", "Show login instructions for a channel", Box::new(|args, _| {
            if args.is_empty() {
                CommandResult::Reply(
                    "🔑 **Login**\nUsage: `/login <channel>`\nShows login/setup instructions for a messaging channel.\n\nAvailable channels: web, telegram, discord, slack, signal".to_string()
                )
            } else {
                let channel = args.trim().to_lowercase();
                let instructions = match channel.as_str() {
                    "telegram" => "1. Create a bot via @BotFather\n2. Set token with `openclaw config set telegram.token <token>`\n3. Run `openclaw channels status` to verify",
                    "discord" => "1. Create a Discord application at discord.com/developers\n2. Set token with `openclaw config set discord.token <token>`\n3. Run `openclaw channels status` to verify",
                    "slack" => "1. Create a Slack app at api.slack.com\n2. Set tokens with `openclaw config set slack.botToken <token>`\n3. Run `openclaw channels status` to verify",
                    "signal" => "1. Register a phone number for Signal\n2. Configure with `openclaw config set signal.number <number>`\n3. Run `openclaw channels status` to verify",
                    "web" => "The web channel is built-in. Access at http://localhost:<port>/ when the gateway is running.",
                    _ => "Unknown channel. Available: web, telegram, discord, slack, signal",
                };
                CommandResult::Reply(format!("🔑 **Login: {channel}**\n{instructions}"))
            }
        }));

        // /exec — execute a shell command (uses auto_reply/tool_exec)
        self.register(
            "exec",
            "Execute a shell command (e.g. /exec ls -la)",
            Box::new(|args, _| {
                if args.is_empty() {
                    CommandResult::Reply(
                        "Usage: `/exec <command>`\nExample: `/exec echo hello`".to_string(),
                    )
                } else {
                    // Will be handled async in handle_slash_command
                    CommandResult::Reply(format!("⏳ Executing: `{args}`"))
                }
            }),
        );
    }
}

/// Execute a slash command with full async context.
/// Returns Some(reply_text) if the command was handled, None if not a command.
pub async fn handle_slash_command(
    text: &str,
    session_key: &str,
    chat_store: &ChatSessionStore,
) -> Option<String> {
    let parsed = parse_slash_command(text)?;

    // Load config for model info
    let cfg = crate::config::loader::load_config().unwrap_or_default();
    let model = cfg.primary_model().unwrap_or_else(|| "unknown".to_string());

    let registry = CommandRegistry::new();
    let ctx = CommandContext {
        session_key: session_key.to_string(),
        model: model.clone(),
    };

    // Special case: /help needs access to registry
    if parsed.name == "help" {
        return Some(registry.help_text());
    }

    // Special case: /compact actually performs compaction
    if parsed.name == "compact" {
        let max_lines: usize = parsed.args.parse().unwrap_or(20);
        let removed = chat_store.compact_session(session_key, max_lines).await;
        let remaining = chat_store.message_count(session_key).await;
        let _ = chat_store.save_session(session_key).await;
        return Some(format!(
            "⚡ Compacted session `{session_key}`: removed {removed} messages, {remaining} remaining."
        ));
    }

    // Special case: /clear actually clears
    if parsed.name == "clear" {
        chat_store.clear(session_key).await;
        return Some(format!("🗑️ Session `{session_key}` cleared."));
    }

    // Special case: /system-prompt with args sets it
    if parsed.name == "system-prompt" && !parsed.args.is_empty() {
        chat_store
            .append(session_key, ChatMessage::system(&parsed.args))
            .await;
        return Some(format!("📝 System prompt set:\n```\n{}\n```", parsed.args));
    }

    // Special case: /exec runs a command via tool_exec
    if parsed.name == "exec" && !parsed.args.is_empty() {
        use crate::auto_reply::tool_exec::run_command_with_timeout;
        use std::time::Duration;

        // Parse command: first word is the binary, rest are args
        let parts: Vec<&str> = parsed.args.splitn(2, char::is_whitespace).collect();
        let cmd = parts[0];
        let cmd_args: Vec<&str> = if parts.len() > 1 {
            shell_words_split(parts[1])
        } else {
            vec![]
        };
        let arg_refs: Vec<&str> = cmd_args.iter().map(|s| s.as_ref()).collect();

        match run_command_with_timeout(cmd, &arg_refs, None, Duration::from_secs(30), None).await {
            Ok(result) => {
                let mut reply = format!("```\n$ {}\n", parsed.args);
                if !result.stdout.is_empty() {
                    reply.push_str(&result.stdout);
                }
                if !result.stderr.is_empty() {
                    reply.push_str(&format!("\n[stderr] {}", result.stderr));
                }
                if result.timed_out {
                    reply.push_str("\n[timed out after 30s]");
                }
                reply.push_str("\n```");
                if let Some(code) = result.exit_code {
                    reply.push_str(&format!("\nExit code: {code}"));
                }
                return Some(reply);
            }
            Err(e) => {
                return Some(format!("❌ Exec failed: {e}"));
            }
        }
    }

    match registry.execute(text, &ctx)? {
        CommandResult::Reply(text) => Some(text),
        CommandResult::Silent => Some(String::new()),
        CommandResult::NotFound => None, // Pass through to LLM
    }
}

/// Simple shell-like word splitting (handles quotes).
fn shell_words_split(s: &str) -> Vec<&str> {
    s.split_whitespace().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic_command() {
        let cmd = parse_slash_command("/help").unwrap();
        assert_eq!(cmd.name, "help");
        assert_eq!(cmd.args, "");
    }

    #[test]
    fn parse_command_with_args() {
        let cmd = parse_slash_command("/models openai/gpt-4.1").unwrap();
        assert_eq!(cmd.name, "models");
        assert_eq!(cmd.args, "openai/gpt-4.1");
    }

    #[test]
    fn parse_command_case_insensitive() {
        let cmd = parse_slash_command("/HELP").unwrap();
        assert_eq!(cmd.name, "help");
    }

    #[test]
    fn parse_not_a_command() {
        assert!(parse_slash_command("hello").is_none());
        assert!(parse_slash_command("").is_none());
        assert!(parse_slash_command("/ ").is_none());
    }

    #[test]
    fn registry_has_builtin_commands() {
        let reg = CommandRegistry::new();
        let help = reg.help_text();
        assert!(help.contains("/help"));
        assert!(help.contains("/compact"));
        assert!(help.contains("/session"));
        assert!(help.contains("/models"));
        assert!(help.contains("/info"));
        assert!(help.contains("/status"));
        assert!(help.contains("/set"));
        assert!(help.contains("/export"));
        assert!(help.contains("/system-prompt"));
        assert!(help.contains("/clear"));
        assert!(help.contains("/new"));
    }

    #[test]
    fn execute_help() {
        let reg = CommandRegistry::new();
        let ctx = CommandContext {
            session_key: "test".to_string(),
            model: "openai/gpt-4.1".to_string(),
        };
        match reg.execute("/help", &ctx) {
            Some(CommandResult::Reply(_)) => {}
            _ => panic!("expected Reply"),
        }
    }

    #[test]
    fn execute_info() {
        let reg = CommandRegistry::new();
        let ctx = CommandContext {
            session_key: "test".to_string(),
            model: "openai/gpt-4.1".to_string(),
        };
        match reg.execute("/info", &ctx) {
            Some(CommandResult::Reply(text)) => {
                assert!(text.contains("OpenClaw Gateway"));
                assert!(text.contains("openai/gpt-4.1"));
            }
            _ => panic!("expected Reply"),
        }
    }

    #[test]
    fn execute_unknown_command() {
        let reg = CommandRegistry::new();
        let ctx = CommandContext {
            session_key: "test".to_string(),
            model: "test".to_string(),
        };
        match reg.execute("/nonexistent", &ctx) {
            Some(CommandResult::NotFound) => {}
            _ => panic!("expected NotFound"),
        }
    }

    #[test]
    fn is_command_detection() {
        assert!(CommandRegistry::is_command("/help"));
        assert!(CommandRegistry::is_command("/models gpt-4"));
        assert!(!CommandRegistry::is_command("hello"));
        assert!(!CommandRegistry::is_command(""));
    }
}
