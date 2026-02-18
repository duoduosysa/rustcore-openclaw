use std::sync::Arc;

use tokio::sync::mpsc;

use crate::agent::scope::ModelRef;
use crate::agent::session::SessionStore;
use crate::llm::provider::{ChatDelta, ChatMessage, ChatOptions, ChatRole, LlmProvider};
use crate::logging::create_subsystem_logger;

/// Agent runner — executes a single chat turn.
/// Matches TypeScript agent-runner-execution in `src/auto-reply/reply/agent-runner-execution.ts`.
pub struct AgentRunner {
    pub session_store: SessionStore,
    pub provider: Arc<dyn LlmProvider>,
    pub model_ref: ModelRef,
    pub system_prompt: Option<String>,
}

/// Result of an agent run.
pub struct AgentRunResult {
    pub content: String,
    pub model: String,
}

impl AgentRunner {
    /// Run a single chat turn (non-streaming).
    pub async fn run(
        &self,
        session_key: &str,
        user_message: &str,
    ) -> Result<AgentRunResult, String> {
        let log = create_subsystem_logger("agent/runner");

        // 1. Append user message to session
        self.session_store
            .append_message(
                session_key,
                ChatMessage {
                    role: ChatRole::User,
                    content: user_message.to_string(),
                },
            )
            .await;

        // 2. Build messages list (system prompt + history)
        let messages = self.build_messages(session_key).await;

        // 3. Call LLM
        let opts = ChatOptions {
            model: self.model_ref.model.clone(),
            ..Default::default()
        };

        log.debug(&format!(
            "calling {} with {} messages",
            self.model_ref.to_string(),
            messages.len()
        ));

        let response = self.provider.chat(messages, opts).await.map_err(|e| {
            format!("LLM error: {e}")
        })?;

        // 4. Append assistant response to session
        self.session_store
            .append_message(
                session_key,
                ChatMessage {
                    role: ChatRole::Assistant,
                    content: response.content.clone(),
                },
            )
            .await;

        log.debug(&format!(
            "response from {} ({} chars)",
            response.model,
            response.content.len()
        ));

        Ok(AgentRunResult {
            content: response.content,
            model: response.model,
        })
    }

    /// Run a streaming chat turn. Deltas are sent via the channel.
    pub async fn run_stream(
        &self,
        session_key: &str,
        user_message: &str,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
    ) -> Result<String, String> {
        let log = create_subsystem_logger("agent/runner");

        // 1. Append user message
        self.session_store
            .append_message(
                session_key,
                ChatMessage {
                    role: ChatRole::User,
                    content: user_message.to_string(),
                },
            )
            .await;

        // 2. Build messages
        let messages = self.build_messages(session_key).await;
        let opts = ChatOptions {
            model: self.model_ref.model.clone(),
            ..Default::default()
        };

        log.debug(&format!(
            "streaming from {} with {} messages",
            self.model_ref.to_string(),
            messages.len()
        ));

        // 3. Collect streamed content
        let (collect_tx, mut collect_rx) = mpsc::unbounded_channel::<ChatDelta>();

        // Forward deltas to both the caller and our collector
        let forward_tx = delta_tx.clone();
        let collect_task = tokio::spawn(async move {
            let mut full_content = String::new();
            while let Some(delta) = collect_rx.recv().await {
                full_content.push_str(&delta.content);
                let _ = forward_tx.send(delta);
            }
            full_content
        });

        // 4. Call LLM streaming
        self.provider
            .chat_stream(messages, opts, collect_tx)
            .await
            .map_err(|e| format!("LLM stream error: {e}"))?;

        let full_content = collect_task.await.unwrap_or_default();

        // 5. Append assistant response
        self.session_store
            .append_message(
                session_key,
                ChatMessage {
                    role: ChatRole::Assistant,
                    content: full_content.clone(),
                },
            )
            .await;

        Ok(full_content)
    }

    /// Build the full messages list: system prompt + session history.
    async fn build_messages(&self, session_key: &str) -> Vec<ChatMessage> {
        let mut messages = Vec::new();

        // System prompt
        if let Some(prompt) = &self.system_prompt {
            messages.push(ChatMessage {
                role: ChatRole::System,
                content: prompt.clone(),
            });
        }

        // Session history
        let history = self.session_store.get_messages(session_key).await;
        messages.extend(history);

        messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Mock LLM provider for testing
    struct MockProvider {
        response: String,
    }

    impl LlmProvider for MockProvider {
        fn name(&self) -> &str { "mock" }

        fn chat(
            &self,
            _messages: Vec<ChatMessage>,
            _opts: ChatOptions,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<crate::llm::provider::ChatResponse, crate::llm::provider::LlmError>> + Send + '_>> {
            let content = self.response.clone();
            Box::pin(async move {
                Ok(crate::llm::provider::ChatResponse {
                    content,
                    model: "mock-model".to_string(),
                })
            })
        }

        fn chat_stream(
            &self,
            _messages: Vec<ChatMessage>,
            _opts: ChatOptions,
            tx: mpsc::UnboundedSender<ChatDelta>,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), crate::llm::provider::LlmError>> + Send + '_>> {
            let content = self.response.clone();
            Box::pin(async move {
                // Send content in chunks
                for ch in content.chars() {
                    let _ = tx.send(ChatDelta {
                        content: ch.to_string(),
                        done: false,
                    });
                }
                let _ = tx.send(ChatDelta { content: String::new(), done: true });
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn agent_runner_non_streaming() {
        let store = SessionStore::default();
        let runner = AgentRunner {
            session_store: store.clone(),
            provider: Arc::new(MockProvider { response: "Hello!".to_string() }),
            model_ref: ModelRef::parse("mock/model").unwrap(),
            system_prompt: Some("Be helpful.".to_string()),
        };

        let result = runner.run("test-session", "Hi").await.unwrap();
        assert_eq!(result.content, "Hello!");
        assert_eq!(result.model, "mock-model");

        // Session should have 2 messages (user + assistant)
        let msgs = store.get_messages("test-session").await;
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, ChatRole::User);
        assert_eq!(msgs[0].content, "Hi");
        assert_eq!(msgs[1].role, ChatRole::Assistant);
        assert_eq!(msgs[1].content, "Hello!");
    }

    #[tokio::test]
    async fn agent_runner_streaming() {
        let store = SessionStore::default();
        let runner = AgentRunner {
            session_store: store.clone(),
            provider: Arc::new(MockProvider { response: "Hi!".to_string() }),
            model_ref: ModelRef::parse("mock/model").unwrap(),
            system_prompt: None,
        };

        let (tx, mut rx) = mpsc::unbounded_channel();
        let content = runner.run_stream("s1", "Hello", tx).await.unwrap();
        assert_eq!(content, "Hi!");

        // Should have received deltas
        let mut deltas = Vec::new();
        while let Ok(d) = rx.try_recv() {
            deltas.push(d);
        }
        assert!(deltas.len() >= 3); // H, i, !, done

        // Session should have history
        let msgs = store.get_messages("s1").await;
        assert_eq!(msgs.len(), 2);
    }

    #[tokio::test]
    async fn agent_runner_multi_turn() {
        let store = SessionStore::default();
        let runner = AgentRunner {
            session_store: store.clone(),
            provider: Arc::new(MockProvider { response: "Reply".to_string() }),
            model_ref: ModelRef::parse("mock/model").unwrap(),
            system_prompt: Some("System".to_string()),
        };

        runner.run("s1", "Turn 1").await.unwrap();
        runner.run("s1", "Turn 2").await.unwrap();

        let msgs = store.get_messages("s1").await;
        assert_eq!(msgs.len(), 4); // user1, assistant1, user2, assistant2
    }
}
