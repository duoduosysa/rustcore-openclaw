//! Slack channel stub.
//! Matches TypeScript `src/slack/index.ts`.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::channels::plugin::{ChannelPlugin, ChannelStatus};

const STATUS_DISCONNECTED: u8 = 0;
const STATUS_CONNECTING: u8 = 1;
const STATUS_CONNECTED: u8 = 2;
const STATUS_ERROR: u8 = 3;

/// Slack channel plugin (stub).
pub struct SlackChannel {
    status: AtomicU8,
    token: Option<String>,
}

impl SlackChannel {
    pub fn new(token: Option<String>) -> Self {
        Self {
            status: AtomicU8::new(STATUS_DISCONNECTED),
            token,
        }
    }
}

impl ChannelPlugin for SlackChannel {
    fn id(&self) -> &str {
        "slack"
    }

    fn label(&self) -> &str {
        "Slack"
    }

    fn start(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async {
            if self.token.is_none() {
                self.status.store(STATUS_ERROR, Ordering::SeqCst);
                return Err("slack token not configured".into());
            }
            self.status.store(STATUS_CONNECTING, Ordering::SeqCst);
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
        Box::pin(async { Err("slack send not implemented".into()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn slack_stub_lifecycle() {
        let ch = SlackChannel::new(Some("xoxb-test".into()));
        assert_eq!(ch.id(), "slack");
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
        ch.start().await.unwrap();
        assert_eq!(ch.status(), ChannelStatus::Connected);
        ch.stop().await.unwrap();
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
    }

    #[tokio::test]
    async fn slack_no_token() {
        let ch = SlackChannel::new(None);
        assert!(ch.start().await.is_err());
        assert_eq!(ch.status(), ChannelStatus::Error);
    }
}
