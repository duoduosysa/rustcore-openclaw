use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::llm::provider::{
    ChatDelta, ChatMessage, ChatOptions, ChatResponse, ChatRole, LlmError, LlmProvider,
};

/// Ollama HTTP API base URL default.
const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";

/// Ollama LLM provider.
/// Calls the Ollama HTTP API at `/api/chat`.
pub struct OllamaProvider {
    base_url: String,
    client: reqwest::Client,
}

impl OllamaProvider {
    pub fn new(base_url: Option<&str>) -> Self {
        Self {
            base_url: base_url
                .unwrap_or(DEFAULT_OLLAMA_URL)
                .trim_end_matches('/')
                .to_string(),
            client: reqwest::Client::new(),
        }
    }
}

/// Ollama /api/chat request body.
#[derive(Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    stream: bool,
}

#[derive(Serialize)]
struct OllamaMessage {
    role: String,
    content: String,
}

/// Ollama /api/chat response (non-streaming).
#[derive(Deserialize)]
struct OllamaChatResponse {
    message: Option<OllamaResponseMessage>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct OllamaResponseMessage {
    content: Option<String>,
}

/// Ollama streaming chunk.
#[derive(Deserialize)]
struct OllamaStreamChunk {
    message: Option<OllamaResponseMessage>,
    done: Option<bool>,
}

fn to_ollama_messages(messages: &[ChatMessage]) -> Vec<OllamaMessage> {
    messages
        .iter()
        .map(|m| OllamaMessage {
            role: match m.role {
                ChatRole::System => "system".to_string(),
                ChatRole::User => "user".to_string(),
                ChatRole::Assistant => "assistant".to_string(),
            },
            content: m.content.clone(),
        })
        .collect()
}

impl LlmProvider for OllamaProvider {
    fn name(&self) -> &str {
        "ollama"
    }

    fn chat(
        &self,
        messages: Vec<ChatMessage>,
        opts: ChatOptions,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ChatResponse, LlmError>> + Send + '_>,
    > {
        Box::pin(async move {
            let url = format!("{}/api/chat", self.base_url);
            let body = OllamaChatRequest {
                model: opts.model.clone(),
                messages: to_ollama_messages(&messages),
                stream: false,
            };

            let resp = self
                .client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| LlmError {
                    message: format!("ollama request failed: {e}"),
                    retryable: true,
                })?;

            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(LlmError {
                    message: format!("ollama error {status}: {text}"),
                    retryable: status.is_server_error(),
                });
            }

            let data: OllamaChatResponse = resp.json().await.map_err(|e| LlmError {
                message: format!("ollama response parse error: {e}"),
                retryable: false,
            })?;

            Ok(ChatResponse {
                content: data.message.and_then(|m| m.content).unwrap_or_default(),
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
            let url = format!("{}/api/chat", self.base_url);
            let body = OllamaChatRequest {
                model: opts.model,
                messages: to_ollama_messages(&messages),
                stream: true,
            };

            let resp = self
                .client
                .post(&url)
                .json(&body)
                .send()
                .await
                .map_err(|e| LlmError {
                    message: format!("ollama stream request failed: {e}"),
                    retryable: true,
                })?;

            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(LlmError {
                    message: format!("ollama stream error {status}: {text}"),
                    retryable: status.is_server_error(),
                });
            }

            use futures_util::StreamExt;
            let mut stream = resp.bytes_stream();
            let mut buffer = String::new();

            while let Some(chunk) = stream.next().await {
                let bytes = chunk.map_err(|e| LlmError {
                    message: format!("ollama stream read error: {e}"),
                    retryable: false,
                })?;

                buffer.push_str(&String::from_utf8_lossy(&bytes));

                // Ollama sends newline-delimited JSON
                while let Some(newline_pos) = buffer.find('\n') {
                    let line = buffer[..newline_pos].to_string();
                    buffer = buffer[newline_pos + 1..].to_string();

                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }

                    if let Ok(chunk) = serde_json::from_str::<OllamaStreamChunk>(line) {
                        let content = chunk.message.and_then(|m| m.content).unwrap_or_default();
                        let done = chunk.done.unwrap_or(false);

                        if !content.is_empty() || done {
                            let _ = tx.send(ChatDelta {
                                content,
                                done,
                                tool_calls: vec![],
                            });
                        }

                        if done {
                            return Ok(());
                        }
                    }
                }
            }

            // Signal done if stream ends without explicit done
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
    fn ollama_provider_name() {
        let provider = OllamaProvider::new(None);
        assert_eq!(provider.name(), "ollama");
    }

    #[test]
    fn ollama_default_url() {
        let provider = OllamaProvider::new(None);
        assert_eq!(provider.base_url, "http://127.0.0.1:11434");
    }

    #[test]
    fn ollama_custom_url() {
        let provider = OllamaProvider::new(Some("http://192.168.1.100:11434/"));
        assert_eq!(provider.base_url, "http://192.168.1.100:11434");
    }

    #[test]
    fn to_ollama_messages_conversion() {
        let msgs = vec![
            ChatMessage {
                role: ChatRole::System,
                content: "You are helpful.".to_string(),
            },
            ChatMessage {
                role: ChatRole::User,
                content: "Hello".to_string(),
            },
        ];
        let converted = to_ollama_messages(&msgs);
        assert_eq!(converted.len(), 2);
        assert_eq!(converted[0].role, "system");
        assert_eq!(converted[1].role, "user");
    }
}
