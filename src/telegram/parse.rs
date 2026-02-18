use crate::channels::dispatch::{build_inbound_message, InboundMessage};
use crate::telegram::api::{Message, Update};

/// Parse a Telegram Update into a standardized InboundMessage.
/// Matches TypeScript `src/telegram/parse.ts`.
pub fn parse_update(update: &Update) -> Option<InboundMessage> {
    let msg = update.message.as_ref()?;
    let text = msg.text.as_deref().unwrap_or("");

    // Skip empty messages (media-only handled separately)
    if text.is_empty() && msg.photo.is_none() && msg.document.is_none() {
        return None;
    }

    let sender = msg.from.as_ref()?;
    let sender_id = sender.id.to_string();
    let sender_name = build_sender_name(sender);

    let chat_type = match msg.chat.chat_type.as_str() {
        "private" => "direct",
        "group" | "supergroup" => "group",
        _ => "direct",
    };

    let chat_id = msg.chat.id.to_string();

    let mut inbound = build_inbound_message(
        "telegram",
        &sender_id,
        chat_type,
        text,
        Some(&chat_id),
        Some(&sender_name),
    );

    // Track reply-to for threading
    if let Some(reply) = &msg.reply_to_message {
        inbound.reply_to_message_id = Some(reply.message_id.to_string());
    }

    Some(inbound)
}

/// Check if a message is a bot command (starts with /).
pub fn is_command(text: &str) -> bool {
    text.trim_start().starts_with('/')
}

/// Parse a bot command into (command, args).
/// "/start hello" -> ("start", "hello")
pub fn parse_command(text: &str) -> Option<(&str, &str)> {
    let trimmed = text.trim_start();
    if !trimmed.starts_with('/') {
        return None;
    }
    let without_slash = &trimmed[1..];
    // Remove @bot_username suffix if present
    let cmd_part = without_slash.split_whitespace().next()?;
    let command = cmd_part.split('@').next()?;
    let args_start = trimmed.find(char::is_whitespace)
        .map(|i| i + 1)
        .unwrap_or(trimmed.len());
    let args = trimmed[args_start..].trim();
    Some((command, args))
}

fn build_sender_name(user: &crate::telegram::api::User) -> String {
    let mut name = user.first_name.clone();
    if let Some(last) = &user.last_name {
        name.push(' ');
        name.push_str(last);
    }
    name
}

/// Get the best photo file_id (largest resolution).
pub fn get_best_photo_file_id(msg: &Message) -> Option<&str> {
    msg.photo.as_ref()?
        .iter()
        .max_by_key(|p| p.width * p.height)
        .map(|p| p.file_id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telegram::api::*;

    fn make_update(text: &str, chat_type: &str) -> Update {
        Update {
            update_id: 1,
            message: Some(Message {
                message_id: 1,
                from: Some(User {
                    id: 42,
                    first_name: "Alice".into(),
                    last_name: Some("Smith".into()),
                    username: Some("alice".into()),
                }),
                chat: Chat {
                    id: 42,
                    chat_type: chat_type.into(),
                    title: None,
                },
                text: Some(text.into()),
                photo: None,
                document: None,
                reply_to_message: None,
            }),
        }
    }

    #[test]
    fn parse_private_message() {
        let update = make_update("Hello bot!", "private");
        let msg = parse_update(&update).unwrap();
        assert_eq!(msg.channel, "telegram");
        assert_eq!(msg.chat_type, "direct");
        assert_eq!(msg.text, "Hello bot!");
        assert_eq!(msg.sender_id, "42");
        assert_eq!(msg.sender_name, Some("Alice Smith".into()));
        assert!(msg.session_key.starts_with("telegram/direct/"));
    }

    #[test]
    fn parse_group_message() {
        let update = make_update("Hi all", "supergroup");
        let msg = parse_update(&update).unwrap();
        assert_eq!(msg.chat_type, "group");
        assert!(msg.session_key.starts_with("telegram/group/"));
    }

    #[test]
    fn parse_empty_message_returns_none() {
        let update = make_update("", "private");
        assert!(parse_update(&update).is_none());
    }

    #[test]
    fn is_command_detection() {
        assert!(is_command("/start"));
        assert!(is_command("/help foo"));
        assert!(!is_command("hello"));
        assert!(!is_command(""));
    }

    #[test]
    fn parse_command_basic() {
        let (cmd, args) = parse_command("/start hello world").unwrap();
        assert_eq!(cmd, "start");
        assert_eq!(args, "hello world");
    }

    #[test]
    fn parse_command_no_args() {
        let (cmd, args) = parse_command("/help").unwrap();
        assert_eq!(cmd, "help");
        assert_eq!(args, "");
    }

    #[test]
    fn parse_command_with_bot_mention() {
        let (cmd, _) = parse_command("/start@mybot hello").unwrap();
        assert_eq!(cmd, "start");
    }

    #[test]
    fn parse_command_not_a_command() {
        assert!(parse_command("not a command").is_none());
    }

    #[test]
    fn get_best_photo() {
        let msg = Message {
            message_id: 1,
            from: None,
            chat: Chat { id: 1, chat_type: "private".into(), title: None },
            text: None,
            photo: Some(vec![
                PhotoSize { file_id: "small".into(), width: 90, height: 90 },
                PhotoSize { file_id: "large".into(), width: 800, height: 600 },
                PhotoSize { file_id: "medium".into(), width: 320, height: 240 },
            ]),
            document: None,
            reply_to_message: None,
        };
        assert_eq!(get_best_photo_file_id(&msg), Some("large"));
    }
}
