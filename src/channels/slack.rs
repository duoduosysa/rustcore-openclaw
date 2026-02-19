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
            let token = match &self.token {
                Some(t) if !t.is_empty() => t.clone(),
                _ => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    return Err("slack token not configured".into());
                }
            };
            self.status.store(STATUS_CONNECTING, Ordering::SeqCst);
            // Validate token via auth.test
            let client = reqwest::Client::new();
            match client
                .post("https://slack.com/api/auth.test")
                .header("Authorization", format!("Bearer {token}"))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    let body: serde_json::Value = resp.json().await.unwrap_or_default();
                    if body.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                        self.status.store(STATUS_CONNECTED, Ordering::SeqCst);
                        Ok(())
                    } else {
                        self.status.store(STATUS_ERROR, Ordering::SeqCst);
                        Err(format!(
                            "slack auth failed: {}",
                            body.get("error")
                                .and_then(|v| v.as_str())
                                .unwrap_or("unknown")
                        ))
                    }
                }
                Ok(resp) => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    Err(format!("slack auth failed: HTTP {}", resp.status()))
                }
                Err(e) => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    Err(format!("slack connection failed: {e}"))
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
        let channel = chat_id.to_string();
        let content = text.to_string();
        Box::pin(async move {
            if token.is_empty() {
                return Err("slack token not configured".into());
            }
            let client = reqwest::Client::new();
            let resp = client
                .post("https://slack.com/api/chat.postMessage")
                .header("Authorization", format!("Bearer {token}"))
                .json(&serde_json::json!({"channel": channel, "text": content}))
                .send()
                .await
                .map_err(|e| format!("slack send error: {e}"))?;
            let body: serde_json::Value = resp.json().await.unwrap_or_default();
            if body.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                Ok(())
            } else {
                Err(format!(
                    "slack send failed: {}",
                    body.get("error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown")
                ))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn slack_channel_basics() {
        let ch = SlackChannel::new(Some("xoxb-test".into()));
        assert_eq!(ch.id(), "slack");
        assert_eq!(ch.label(), "Slack");
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
        // start() makes real HTTP call — only test stop here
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
