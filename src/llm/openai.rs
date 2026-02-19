use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::llm::provider::{
    ChatDelta, ChatMessage, ChatOptions, ChatResponse, ChatRole, LlmError, LlmProvider,
    ToolCallDelta,
};

const DEFAULT_OPENAI_URL: &str = "https://api.openai.com/v1";

/// OpenAI-compatible LLM provider.
/// Works with OpenAI, Azure OpenAI, and any OpenAI-compatible API.
pub struct OpenAiProvider {
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl OpenAiProvider {
    pub fn new(api_key: &str, base_url: Option<&str>) -> Self {
        Self {
            base_url: base_url
                .unwrap_or(DEFAULT_OPENAI_URL)
                .trim_end_matches('/')
                .to_string(),
            api_key: api_key.to_string(),
            client: reqwest::Client::new(),
        }
    }
}

#[derive(Serialize)]
struct OpenAiRequest {
    model: String,
    messages: Vec<OpenAiMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<serde_json::Value>>,
}

#[derive(Serialize)]
struct OpenAiMessage {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct OpenAiResponse {
    choices: Vec<OpenAiChoice>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct OpenAiChoice {
    message: Option<OpenAiRespMessage>,
    delta: Option<OpenAiRespMessage>,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct OpenAiRespMessage {
    content: Option<String>,
    tool_calls: Option<Vec<OpenAiToolCallDelta>>,
}

#[derive(Deserialize)]
struct OpenAiToolCallDelta {
    index: Option<usize>,
    id: Option<String>,
    function: Option<OpenAiToolCallFunction>,
}

#[derive(Deserialize)]
struct OpenAiToolCallFunction {
    name: Option<String>,
    arguments: Option<String>,
}

fn to_openai_messages(messages: &[ChatMessage]) -> Vec<OpenAiMessage> {
    messages
        .iter()
        .map(|m| OpenAiMessage {
            role: match m.role {
                ChatRole::System => "system".to_string(),
                ChatRole::User => "user".to_string(),
                ChatRole::Assistant => "assistant".to_string(),
            },
            content: m.content.clone(),
        })
        .collect()
}

impl LlmProvider for OpenAiProvider {
    fn name(&self) -> &str {
        "openai"
    }

    fn chat(
        &self,
        messages: Vec<ChatMessage>,
        opts: ChatOptions,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ChatResponse, LlmError>> + Send + '_>,
    > {
        Box::pin(async move {
            let url = format!("{}/chat/completions", self.base_url);
            let body = OpenAiRequest {
                model: opts.model.clone(),
                messages: to_openai_messages(&messages),
                temperature: opts.temperature,
                max_tokens: opts.max_tokens,
                stream: false,
                tools: opts.tools.clone(),
            };

            let resp = self
                .client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&body)
                .send()
                .await
                .map_err(|e| LlmError {
                    message: format!("openai request failed: {e}"),
                    retryable: true,
                })?;

            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(LlmError {
                    message: format!("openai error {status}: {text}"),
                    retryable: status.as_u16() == 429 || status.is_server_error(),
                });
            }

            let data: OpenAiResponse = resp.json().await.map_err(|e| LlmError {
                message: format!("openai parse error: {e}"),
                retryable: false,
            })?;

            let content = data
                .choices
                .first()
                .and_then(|c| c.message.as_ref())
                .and_then(|m| m.content.clone())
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
            let url = format!("{}/chat/completions", self.base_url);
            let body = OpenAiRequest {
                model: opts.model,
                messages: to_openai_messages(&messages),
                temperature: opts.temperature,
                max_tokens: opts.max_tokens,
                stream: true,
                tools: opts.tools,
            };

            let resp = self
                .client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&body)
                .send()
                .await
                .map_err(|e| LlmError {
                    message: format!("openai stream failed: {e}"),
                    retryable: true,
                })?;

            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(LlmError {
                    message: format!("openai stream error {status}: {text}"),
                    retryable: status.as_u16() == 429 || status.is_server_error(),
                });
            }

            // SSE parsing
            use futures_util::StreamExt;
            let mut stream = resp.bytes_stream();
            let mut buffer = String::new();

            while let Some(chunk) = stream.next().await {
                let bytes = chunk.map_err(|e| LlmError {
                    message: format!("openai stream read error: {e}"),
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
                    if data == "[DONE]" {
                        let _ = tx.send(ChatDelta {
                            content: String::new(),
                            done: true,
                            tool_calls: vec![],
                        });
                        return Ok(());
                    }

                    if let Ok(resp) = serde_json::from_str::<OpenAiResponse>(data) {
                        if let Some(choice) = resp.choices.first() {
                            let content = choice
                                .delta
                                .as_ref()
                                .and_then(|d| d.content.clone())
                                .unwrap_or_default();
                            let done = choice.finish_reason.is_some();

                            // Extract tool_calls from delta (OpenAI streaming format)
                            let tc_deltas: Vec<ToolCallDelta> = choice
                                .delta
                                .as_ref()
                                .and_then(|d| d.tool_calls.as_ref())
                                .map(|tcs| {
                                    tcs.iter()
                                        .map(|tc| ToolCallDelta {
                                            index: tc.index.unwrap_or(0),
                                            id: tc.id.clone().unwrap_or_default(),
                                            name: tc
                                                .function
                                                .as_ref()
                                                .and_then(|f| f.name.clone())
                                                .unwrap_or_default(),
                                            arguments: tc
                                                .function
                                                .as_ref()
                                                .and_then(|f| f.arguments.clone())
                                                .unwrap_or_default(),
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();

                            if !content.is_empty() || done || !tc_deltas.is_empty() {
                                let _ = tx.send(ChatDelta {
                                    content,
                                    done,
                                    tool_calls: tc_deltas,
                                });
                            }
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
    fn openai_provider_name() {
        let p = OpenAiProvider::new("sk-test", None);
        assert_eq!(p.name(), "openai");
        assert_eq!(p.base_url, "https://api.openai.com/v1");
    }

    #[test]
    fn openai_custom_base_url() {
        let p = OpenAiProvider::new("key", Some("https://my-proxy.com/v1/"));
        assert_eq!(p.base_url, "https://my-proxy.com/v1");
    }

    #[test]
    fn openai_message_conversion() {
        let msgs = vec![
            ChatMessage {
                role: ChatRole::System,
                content: "Be helpful".to_string(),
            },
            ChatMessage {
                role: ChatRole::User,
                content: "Hi".to_string(),
            },
        ];
        let converted = to_openai_messages(&msgs);
        assert_eq!(converted[0].role, "system");
        assert_eq!(converted[1].role, "user");
    }
}
