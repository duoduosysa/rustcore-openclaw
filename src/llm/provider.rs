use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

/// Role in a chat message, matching OpenAI/Anthropic/Ollama conventions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

/// A single chat message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    /// Base64-encoded images for multi-modal models.
    /// Matches TypeScript content parts `{ type: "image_url", image_url: { url } }`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImagePart>,
}

impl ChatMessage {
    /// Create a text-only chat message (no images).
    pub fn text(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            images: vec![],
        }
    }
}

/// An image part for multi-modal chat messages.
/// Matches OpenAI vision API content parts format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImagePart {
    /// Base64 data URL (e.g. "data:image/png;base64,...")
    pub url: String,
    /// MIME type (e.g. "image/png", "image/jpeg")
    pub mime_type: String,
}

/// Options for a chat completion request.
#[derive(Debug, Clone, Default)]
pub struct ChatOptions {
    pub model: String,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    /// Tool/function definitions for function calling (OpenAI format).
    pub tools: Option<Vec<serde_json::Value>>,
}

/// A streaming tool call delta (accumulated across chunks).
#[derive(Debug, Clone, Default)]
pub struct ToolCallDelta {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// A streaming delta from the LLM.
#[derive(Debug, Clone)]
pub struct ChatDelta {
    pub content: String,
    pub done: bool,
    /// Tool calls detected in this delta (OpenAI streaming format).
    pub tool_calls: Vec<ToolCallDelta>,
}

/// Complete (non-streaming) chat response.
#[derive(Debug, Clone)]
pub struct ChatResponse {
    pub content: String,
    pub model: String,
}

/// Error from an LLM provider.
#[derive(Debug)]
pub struct LlmError {
    pub message: String,
    pub retryable: bool,
}

impl std::fmt::Display for LlmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for LlmError {}

/// The core LLM provider trait.
/// Each provider (Ollama, OpenAI, Anthropic) implements this.
pub trait LlmProvider: Send + Sync {
    /// Provider name (e.g. "ollama", "openai", "anthropic").
    fn name(&self) -> &str;

    /// Send a chat completion request (non-streaming).
    fn chat(
        &self,
        messages: Vec<ChatMessage>,
        opts: ChatOptions,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ChatResponse, LlmError>> + Send + '_>,
    >;

    /// Send a streaming chat completion request.
    /// Deltas are sent through the provided channel.
    fn chat_stream(
        &self,
        messages: Vec<ChatMessage>,
        opts: ChatOptions,
        tx: mpsc::UnboundedSender<ChatDelta>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), LlmError>> + Send + '_>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_role_serde() {
        assert_eq!(
            serde_json::to_string(&ChatRole::System).unwrap(),
            "\"system\""
        );
        assert_eq!(serde_json::to_string(&ChatRole::User).unwrap(), "\"user\"");
        assert_eq!(
            serde_json::to_string(&ChatRole::Assistant).unwrap(),
            "\"assistant\""
        );

        let parsed: ChatRole = serde_json::from_str("\"user\"").unwrap();
        assert_eq!(parsed, ChatRole::User);
    }

    #[test]
    fn chat_message_serde() {
        let msg = ChatMessage::text(ChatRole::User, "hello");
        let json = serde_json::to_value(&msg).unwrap();
        assert_eq!(json["role"], "user");
        assert_eq!(json["content"], "hello");
    }

    #[test]
    fn chat_options_default() {
        let opts = ChatOptions::default();
        assert!(opts.model.is_empty());
        assert!(opts.temperature.is_none());
        assert!(opts.max_tokens.is_none());
    }

    #[test]
    fn llm_error_display() {
        let err = LlmError {
            message: "rate limited".to_string(),
            retryable: true,
        };
        assert_eq!(err.to_string(), "rate limited");
        assert!(err.retryable);
    }
}
