//! iMessage channel stub.
//! Matches TypeScript `src/imessage/index.ts`.
//! macOS only — uses AppleScript for message delivery.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::channels::plugin::{ChannelPlugin, ChannelStatus};

const STATUS_DISCONNECTED: u8 = 0;
const STATUS_CONNECTED: u8 = 2;
const STATUS_ERROR: u8 = 3;

/// iMessage channel plugin.
/// Only functional on macOS; returns errors on other platforms.
pub struct IMessageChannel {
    status: AtomicU8,
}

impl IMessageChannel {
    pub fn new() -> Self {
        Self {
            status: AtomicU8::new(STATUS_DISCONNECTED),
        }
    }
}

impl ChannelPlugin for IMessageChannel {
    fn id(&self) -> &str {
        "imessage"
    }

    fn label(&self) -> &str {
        "iMessage"
    }

    fn start(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async {
            #[cfg(target_os = "macos")]
            {
                self.status.store(STATUS_CONNECTED, Ordering::SeqCst);
                Ok(())
            }
            #[cfg(not(target_os = "macos"))]
            {
                self.status.store(STATUS_ERROR, Ordering::SeqCst);
                Err("iMessage is only available on macOS".into())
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
        let recipient = chat_id.to_string();
        let message = text.to_string();
        Box::pin(async move {
            #[cfg(target_os = "macos")]
            {
                // Use osascript to send via Messages.app
                let script = format!(
                    r#"tell application "Messages"
                        set targetService to 1st service whose service type = iMessage
                        set targetBuddy to buddy "{recipient}" of targetService
                        send "{message}" to targetBuddy
                    end tell"#
                );
                let output = tokio::process::Command::new("osascript")
                    .arg("-e")
                    .arg(&script)
                    .output()
                    .await
                    .map_err(|e| format!("imessage osascript failed: {e}"))?;
                if output.status.success() {
                    Ok(())
                } else {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    Err(format!("imessage send failed: {stderr}"))
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (&recipient, &message);
                Err("iMessage is only available on macOS".into())
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn imessage_channel_basics() {
        let ch = IMessageChannel::new();
        assert_eq!(ch.id(), "imessage");
        assert_eq!(ch.label(), "iMessage");
        assert_eq!(ch.status(), ChannelStatus::Disconnected);
    }
}
