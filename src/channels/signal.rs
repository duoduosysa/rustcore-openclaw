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
            if self.phone.is_none() {
                self.status.store(STATUS_ERROR, Ordering::SeqCst);
                return Err("signal phone number not configured".into());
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
        Box::pin(async { Err("signal send not implemented".into()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn signal_stub_lifecycle() {
        let ch = SignalChannel::new(Some("+15551234567".into()));
        assert_eq!(ch.id(), "signal");
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
        ch.start().await.unwrap();
        assert_eq!(ch.status(), ChannelStatus::Connected);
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
