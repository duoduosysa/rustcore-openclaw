use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::llm::provider::{
    ChatDelta, ChatMessage, ChatOptions, ChatResponse, ChatRole, LlmError, LlmProvider,
};

const DEFAULT_ANTHROPIC_URL: &str = "https://api.anthropic.com";
const ANTHROPIC_API_VERSION: &str = "2023-06-01";

/// Anthropic Messages API provider.
pub struct AnthropicProvider {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(api_key: &str, base_url: Option<&str>) -> Self {
        Self {
            base_url: base_url
                .unwrap_or(DEFAULT_ANTHROPIC_URL)
                .trim_end_matches('/')
                .to_string(),
            api_key: api_key.to_string(),
            client: reqwest::Client::new(),
        }
    }
}

#[derive(Serialize)]
struct AnthropicRequest {
    model: String,
    messages: Vec<AnthropicMessage>,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    stream: bool,
}

#[derive(Serialize)]
struct AnthropicMessage {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct AnthropicResponse {
    content: Option<Vec<AnthropicContent>>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicContent {
    text: Option<String>,
}

#[derive(Deserialize)]
struct AnthropicStreamEvent {
    #[serde(rename = "type")]
    event_type: Option<String>,
    delta: Option<AnthropicStreamDelta>,
}

#[derive(Deserialize)]
struct AnthropicStreamDelta {
    text: Option<String>,
}

fn split_system_messages(messages: &[ChatMessage]) -> (Option<String>, Vec<AnthropicMessage>) {
    let mut system = None;
    let mut msgs = Vec::new();

    for m in messages {
        match m.role {
            ChatRole::System => {
                system = Some(m.content.clone());
            }
            ChatRole::User => {
                msgs.push(AnthropicMessage {
                    role: "user".to_string(),
                    content: m.content.clone(),
                });
            }
            ChatRole::Assistant => {
                msgs.push(AnthropicMessage {
                    role: "assistant".to_string(),
                    content: m.content.clone(),
                });
            }
        }
    }

    (system, msgs)
}

impl LlmProvider for AnthropicProvider {
    fn name(&self) -> &str {
        "anthropic"
    }

    fn chat(
        &self,
        messages: Vec<ChatMessage>,
        opts: ChatOptions,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ChatResponse, LlmError>> + Send + '_>,
    > {
        Box::pin(async move {
            let url = format!("{}/v1/messages", self.base_url);
            let (system, msgs) = split_system_messages(&messages);
            let body = AnthropicRequest {
                model: opts.model.clone(),
                messages: msgs,
                max_tokens: opts.max_tokens.unwrap_or(4096),
                system,
                stream: false,
            };

            let resp = self
                .client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", ANTHROPIC_API_VERSION)
                .header("content-type", "application/json")
                .json(&body)
                .send()
                .await
                .map_err(|e| LlmError {
                    message: format!("anthropic request failed: {e}"),
                    retryable: true,
                })?;

            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(LlmError {
                    message: format!("anthropic error {status}: {text}"),
                    retryable: status.as_u16() == 429 || status.is_server_error(),
                });
            }

            let data: AnthropicResponse = resp.json().await.map_err(|e| LlmError {
                message: format!("anthropic parse error: {e}"),
                retryable: false,
            })?;

            let content = data
                .content
                .and_then(|c| c.into_iter().find_map(|block| block.text))
                .unwrap_or_default();

            Ok(ChatResponse {
                content,
                model: data.model.unwrap_or(opts.model),
            })
        })
    }

    fn chat_stream(
        &self,
        messages: Vec<ChatMessage>,
        opts: ChatOptions,
        tx: mpsc::UnboundedSender<ChatDelta>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), LlmError>> + Send + '_>>
    {
        Box::pin(async move {
            let url = format!("{}/v1/messages", self.base_url);
            let (system, msgs) = split_system_messages(&messages);
            let body = AnthropicRequest {
                model: opts.model,
                messages: msgs,
                max_tokens: opts.max_tokens.unwrap_or(4096),
                system,
                stream: true,
            };

            let resp = self
                .client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", ANTHROPIC_API_VERSION)
                .header("content-type", "application/json")
                .json(&body)
                .send()
                .await
                .map_err(|e| LlmError {
                    message: format!("anthropic stream failed: {e}"),
                    retryable: true,
                })?;

            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(LlmError {
                    message: format!("anthropic stream error {status}: {text}"),
                    retryable: status.as_u16() == 429 || status.is_server_error(),
                });
            }

            use futures_util::StreamExt;
            let mut stream = resp.bytes_stream();
            let mut buffer = String::new();

            while let Some(chunk) = stream.next().await {
                let bytes = chunk.map_err(|e| LlmError {
                    message: format!("anthropic stream read error: {e}"),
                    retryable: false,
                })?;
                buffer.push_str(&String::from_utf8_lossy(&bytes));

                while let Some(newline_pos) = buffer.find('\n') {
                    let line = buffer[..newline_pos].to_string();
                    buffer = buffer[newline_pos + 1..].to_string();

                    let line = line.trim();
                    if line.is_empty() || !line.starts_with("data: ") {
                        continue;
                    }

                    let data = &line[6..];
                    if let Ok(event) = serde_json::from_str::<AnthropicStreamEvent>(data) {
                        match event.event_type.as_deref() {
                            Some("content_block_delta") => {
                                let text = event.delta.and_then(|d| d.text).unwrap_or_default();
                                if !text.is_empty() {
                                    let _ = tx.send(ChatDelta {
                                        content: text,
                                        done: false,
                                        tool_calls: vec![],
                                    });
                                }
                            }
                            Some("message_stop") => {
                                let _ = tx.send(ChatDelta {
                                    content: String::new(),
                                    done: true,
                                    tool_calls: vec![],
                                });
                                return Ok(());
                            }
                            _ => {}
                        }
                    }
                }
            }

            let _ = tx.send(ChatDelta {
                content: String::new(),
                done: true,
                tool_calls: vec![],
            });
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anthropic_provider_name() {
        let p = AnthropicProvider::new("sk-ant-test", None);
        assert_eq!(p.name(), "anthropic");
    }

    #[test]
    fn anthropic_default_url() {
        let p = AnthropicProvider::new("key", None);
        assert_eq!(p.base_url, "https://api.anthropic.com");
    }

    #[test]
    fn split_system_messages_works() {
        let msgs = vec![
            ChatMessage {
                role: ChatRole::System,
                content: "Be concise".to_string(),
            },
            ChatMessage {
                role: ChatRole::User,
                content: "Hi".to_string(),
            },
            ChatMessage {
                role: ChatRole::Assistant,
                content: "Hello!".to_string(),
            },
        ];
        let (system, converted) = split_system_messages(&msgs);
        assert_eq!(system.unwrap(), "Be concise");
        assert_eq!(converted.len(), 2);
        assert_eq!(converted[0].role, "user");
        assert_eq!(converted[1].role, "assistant");
    }
}
