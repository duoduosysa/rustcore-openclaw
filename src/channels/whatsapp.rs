//! WhatsApp channel stub.
//! Matches TypeScript `src/web/index.ts` (WhatsApp Web via Puppeteer/CDP).
//! Full implementation requires browser automation; this provides the HTTP Cloud API path.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::channels::plugin::{ChannelPlugin, ChannelStatus};

const STATUS_DISCONNECTED: u8 = 0;
const STATUS_CONNECTED: u8 = 2;
const STATUS_ERROR: u8 = 3;

/// WhatsApp channel plugin.
/// Supports WhatsApp Cloud API for sending messages.
pub struct WhatsAppChannel {
    status: AtomicU8,
    token: Option<String>,
    phone_number_id: Option<String>,
}

impl WhatsAppChannel {
    pub fn new(token: Option<String>, phone_number_id: Option<String>) -> Self {
        Self {
            status: AtomicU8::new(STATUS_DISCONNECTED),
            token,
            phone_number_id,
        }
    }
}

impl ChannelPlugin for WhatsAppChannel {
    fn id(&self) -> &str {
        "whatsapp"
    }

    fn label(&self) -> &str {
        "WhatsApp"
    }

    fn start(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async {
            match (&self.token, &self.phone_number_id) {
                (Some(t), Some(p)) if !t.is_empty() && !p.is_empty() => {
                    self.status.store(STATUS_CONNECTED, Ordering::SeqCst);
                    Ok(())
                }
                _ => {
                    self.status.store(STATUS_ERROR, Ordering::SeqCst);
                    Err("whatsapp token and phone_number_id required".into())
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
        let phone_id = self.phone_number_id.clone().unwrap_or_default();
        let to = chat_id.to_string();
        let body = text.to_string();
        Box::pin(async move {
            if token.is_empty() || phone_id.is_empty() {
                return Err("whatsapp not configured".into());
            }
            // WhatsApp Cloud API
            let client = reqwest::Client::new();
            let resp = client
                .post(&format!(
                    "https://graph.facebook.com/v18.0/{phone_id}/messages"
                ))
                .header("Authorization", format!("Bearer {token}"))
                .json(&serde_json::json!({
                    "messaging_product": "whatsapp",
                    "to": to,
                    "type": "text",
                    "text": { "body": body }
                }))
                .send()
                .await
                .map_err(|e| format!("whatsapp send error: {e}"))?;
            if resp.status().is_success() {
                Ok(())
            } else {
                let status = resp.status();
                let err_body = resp.text().await.unwrap_or_default();
                Err(format!("whatsapp send failed: HTTP {status} {err_body}"))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn whatsapp_channel_basics() {
        let ch = WhatsAppChannel::new(None, None);
        assert_eq!(ch.id(), "whatsapp");
        assert_eq!(ch.label(), "WhatsApp");
        assert!(ch.start().await.is_err());
    }

    #[tokio::test]
    async fn whatsapp_with_config() {
        let ch = WhatsAppChannel::new(Some("token".into()), Some("phone-id".into()));
        ch.start().await.unwrap();
        assert_eq!(ch.status(), ChannelStatus::Connected);
    }
}
