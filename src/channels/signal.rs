//! Signal channel stub.
//! Matches TypeScript `src/signal/index.ts`.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::channels::plugin::{ChannelPlugin, ChannelStatus};

const STATUS_DISCONNECTED: u8 = 0;
const STATUS_CONNECTING: u8 = 1;
const STATUS_CONNECTED: u8 = 2;
const STATUS_ERROR: u8 = 3;

/// Signal channel plugin (stub).
pub struct SignalChannel {
    status: AtomicU8,
    phone: Option<String>,
}

impl SignalChannel {
    pub fn new(phone: Option<String>) -> Self {
        Self {
            status: AtomicU8::new(STATUS_DISCONNECTED),
            phone,
        }
    }
}

impl ChannelPlugin for SignalChannel {
    fn id(&self) -> &str {
        "signal"
    }

    fn label(&self) -> &str {
        "Signal"
    }

    fn start(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async {
            let phone = match &self.phone {
                Some(p) if !p.is_empty() => p.clone(),
                _ => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    return Err("signal phone number not configured".into());
                }
            };
            self.status.store(STATUS_CONNECTING, Ordering::SeqCst);
            // Check signal-cli JSON-RPC availability (default port 8080)
            let client = reqwest::Client::new();
            let rpc_url = std::env::var("SIGNAL_CLI_RPC_URL")
                .unwrap_or_else(|_| "http://localhost:8080/api/v1/rpc".to_string());
            match client
                .post(&rpc_url)
                .json(&serde_json::json!({
                    "jsonrpc": "2.0", "method": "listAccounts", "id": 1
                }))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    self.status.store(STATUS_CONNECTED, Ordering::SeqCst);
                    Ok(())
                }
                Ok(resp) => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    Err(format!("signal-cli RPC failed: HTTP {}", resp.status()))
                }
                Err(e) => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    Err(format!("signal-cli not reachable: {e}"))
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
        let phone = self.phone.clone().unwrap_or_default();
        let recipient = chat_id.to_string();
        let message = text.to_string();
        Box::pin(async move {
            if phone.is_empty() {
                return Err("signal phone not configured".into());
            }
            let rpc_url = std::env::var("SIGNAL_CLI_RPC_URL")
                .unwrap_or_else(|_| "http://localhost:8080/api/v1/rpc".to_string());
            let client = reqwest::Client::new();
            let resp = client
                .post(&rpc_url)
                .json(&serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": "send",
                    "params": {
                        "account": phone,
                        "recipient": [recipient],
                        "message": message,
                    },
                    "id": 1
                }))
                .send()
                .await
                .map_err(|e| format!("signal send error: {e}"))?;
            if resp.status().is_success() {
                Ok(())
            } else {
                let body = resp.text().await.unwrap_or_default();
                Err(format!("signal send failed: {body}"))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn signal_channel_basics() {
        let ch = SignalChannel::new(Some("+15551234567".into()));
        assert_eq!(ch.id(), "signal");
        assert_eq!(ch.label(), "Signal");
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
        // start() makes real HTTP call to signal-cli — only test stop here
        ch.stop().await.unwrap();
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
    }

    #[tokio::test]
    async fn signal_no_phone() {
        let ch = SignalChannel::new(None);
        assert!(ch.start().await.is_err());
        assert_eq!(ch.status(), ChannelStatus::Error);
    }
}
