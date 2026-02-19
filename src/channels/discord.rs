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
            if self.token.is_none() {
                self.status.store(STATUS_ERROR, Ordering::SeqCst);
                return Err("discord token not configured".into());
            }
            self.status.store(STATUS_CONNECTING, Ordering::SeqCst);
            // Stub: actual Discord gateway connection not implemented
            self.status.store(STATUS_CONNECTED, Ordering::SeqCst);
            Ok(())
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
        _chat_id: &str,
        _text: &str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async { Err("discord send not implemented".into()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn discord_stub_lifecycle() {
        let ch = DiscordChannel::new(Some("test-token".into()));
        assert_eq!(ch.id(), "discord");
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
        ch.start().await.unwrap();
        assert_eq!(ch.status(), ChannelStatus::Connected);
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
