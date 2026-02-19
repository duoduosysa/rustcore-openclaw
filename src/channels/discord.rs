//! Discord channel stub.
//! Matches TypeScript `src/discord/index.ts`.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::channels::plugin::{ChannelPlugin, ChannelStatus};

const STATUS_DISCONNECTED: u8 = 0;
const STATUS_CONNECTING: u8 = 1;
const STATUS_CONNECTED: u8 = 2;
const STATUS_ERROR: u8 = 3;

/// Discord channel plugin (stub).
pub struct DiscordChannel {
    status: AtomicU8,
    token: Option<String>,
}

impl DiscordChannel {
    pub fn new(token: Option<String>) -> Self {
        Self {
            status: AtomicU8::new(STATUS_DISCONNECTED),
            token,
        }
    }
}

impl ChannelPlugin for DiscordChannel {
    fn id(&self) -> &str {
        "discord"
    }

    fn label(&self) -> &str {
        "Discord"
    }

    fn start(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async {
            let token = match &self.token {
                Some(t) if !t.is_empty() => t.clone(),
                _ => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    return Err("discord token not configured".into());
                }
            };
            self.status.store(STATUS_CONNECTING, Ordering::SeqCst);
            // Validate token by calling GET /users/@me
            let client = reqwest::Client::new();
            match client
                .get("https://discord.com/api/v10/users/@me")
                .header("Authorization", format!("Bot {token}"))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    self.status.store(STATUS_CONNECTED, Ordering::SeqCst);
                    Ok(())
                }
                Ok(resp) => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    Err(format!("discord auth failed: HTTP {}", resp.status()))
                }
                Err(e) => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    Err(format!("discord connection failed: {e}"))
                }
            }
        })
    }

    fn stop(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async {
            self.status.store(STATUS_DISCONNECTED, Ordering::SeqCst);
            Ok(())
        })
    }

    fn status(&self) -> ChannelStatus {
        match self.status.load(Ordering::SeqCst) {
            STATUS_CONNECTED => ChannelStatus::Connected,
            STATUS_CONNECTING => ChannelStatus::Connecting,
            STATUS_ERROR => ChannelStatus::Error,
            _ => ChannelStatus::Disconnected,
        }
    }

    fn send_message(
        &self,
        chat_id: &str,
        text: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        let token = self.token.clone().unwrap_or_default();
        let channel_id = chat_id.to_string();
        let content = text.to_string();
        Box::pin(async move {
            if token.is_empty() {
                return Err("discord token not configured".into());
            }
            // Discord max message length is 2000 chars
            let chunks: Vec<&str> = content
                .as_bytes()
                .chunks(2000)
                .map(|c| std::str::from_utf8(c).unwrap_or(""))
                .collect();
            let client = reqwest::Client::new();
            for chunk in chunks {
                if chunk.is_empty() {
                    continue;
                }
                let resp = client
                    .post(&format!(
                        "https://discord.com/api/v10/channels/{channel_id}/messages"
                    ))
                    .header("Authorization", format!("Bot {token}"))
                    .header("Content-Type", "application/json")
                    .json(&serde_json::json!({"content": chunk}))
                    .send()
                    .await
                    .map_err(|e| format!("discord send error: {e}"))?;
                if !resp.status().is_success() {
                    let status = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    return Err(format!("discord send failed: HTTP {status} {body}"));
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn discord_channel_basics() {
        let ch = DiscordChannel::new(Some("test-token".into()));
        assert_eq!(ch.id(), "discord");
        assert_eq!(ch.label(), "Discord");
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
        // start() makes real HTTP call — only test stop here
        ch.stop().await.unwrap();
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
    }

    #[tokio::test]
    async fn discord_no_token() {
        let ch = DiscordChannel::new(None);
        assert!(ch.start().await.is_err());
        assert_eq!(ch.status(), ChannelStatus::Error);
    }
}
