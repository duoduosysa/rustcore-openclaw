use std::sync::Arc;

use tokio::sync::mpsc;

use crate::agent::scope::ModelRef;
use crate::llm::provider::{ChatDelta, ChatMessage, ChatOptions, ChatRole, LlmProvider};
use crate::logging::create_subsystem_logger;
use crate::server::chat_store::ChatSessionStore;

/// Agent runner — executes a single chat turn.
/// Matches TypeScript agent-runner-execution in `src/auto-reply/reply/agent-runner-execution.ts`.
/// Uses ChatSessionStore for session management (shared with the WS handler).
pub struct AgentRunner {
    pub chat_store: ChatSessionStore,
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

        // 1. Build messages list from session history
        let messages = self.build_messages(session_key).await;

        // 2. Call LLM
        let opts = ChatOptions {
            model: self.model_ref.model.clone(),
            ..Default::default()
        };

        log.debug(&format!(
            "calling {} with {} messages",
            self.model_ref,
            messages.len()
        ));

        let response = self
            .provider
            .chat(messages, opts)
            .await
            .map_err(|e| format!("LLM error: {e}"))?;

        // 3. Store assistant response in ChatSessionStore
        let cleaned = crate::auto_reply::directives::normalize_reply(
            &crate::auto_reply::directives::strip_thinking_tokens(&response.content),
        );
        if !cleaned.is_empty() {
            self.chat_store
                .append(
                    session_key,
                    crate::server::chat_store::ChatMessage::assistant(&cleaned),
                )
                .await;
        }

        log.debug(&format!(
            "response from {} ({} chars)",
            response.model,
            cleaned.len()
        ));

        Ok(AgentRunResult {
            content: cleaned,
            model: response.model,
        })
    }

    /// Run a streaming chat turn. Deltas are sent via the channel.
    /// Returns the full accumulated response text.
    pub async fn run_stream(
        &self,
        session_key: &str,
        delta_tx: mpsc::UnboundedSender<ChatDelta>,
    ) -> Result<String, String> {
        let log = create_subsystem_logger("agent/runner");

        // 1. Build messages from session history
        let messages = self.build_messages(session_key).await;
        let opts = ChatOptions {
            model: self.model_ref.model.clone(),
            ..Default::default()
        };

        log.info(&format!(
            "streaming from provider={} model={} messages={}",
            self.provider.name(),
            self.model_ref.model,
            messages.len()
        ));

        // 2. Collect streamed content while forwarding deltas
        let (collect_tx, mut collect_rx) = mpsc::unbounded_channel::<ChatDelta>();
        let forward_tx = delta_tx;
        let collect_task = tokio::spawn(async move {
            let mut full_content = String::new();
            while let Some(delta) = collect_rx.recv().await {
                full_content.push_str(&delta.content);
                let _ = forward_tx.send(delta);
            }
            full_content
        });

        // 3. Call LLM streaming via provider
        self.provider
            .chat_stream(messages, opts, collect_tx)
            .await
            .map_err(|e| format!("LLM stream error: {e}"))?;

        let full_content = collect_task.await.unwrap_or_default();

        // 4. Store assistant response (with thinking tokens stripped)
        let cleaned = crate::auto_reply::directives::normalize_reply(
            &crate::auto_reply::directives::strip_thinking_tokens(&full_content),
        );
        if !cleaned.is_empty() {
            self.chat_store
                .append(
                    session_key,
                    crate::server::chat_store::ChatMessage::assistant(&cleaned),
                )
                .await;
        }

        Ok(cleaned)
    }

    /// Build the full messages list: session history converted to LLM ChatMessage format.
    async fn build_messages(&self, session_key: &str) -> Vec<ChatMessage> {
        let mut messages = Vec::new();

        // System prompt (if set)
        if let Some(prompt) = &self.system_prompt {
            messages.push(ChatMessage {
                role: ChatRole::System,
                content: prompt.clone(),
                images: vec![],
            });
        }

        // Convert ChatSessionStore messages → LlmProvider ChatMessage
        let history = self.chat_store.get_messages(session_key).await;
        for m in &history {
            let role = match m.role.as_str() {
                "system" => ChatRole::System,
                "assistant" => ChatRole::Assistant,
                _ => ChatRole::User,
            };
            // Skip system messages from history (we already added our own)
            if role == ChatRole::System && self.system_prompt.is_some() {
                continue;
            }
            messages.push(ChatMessage {
                role,
                content: m.content.clone(),
                images: vec![],
            });
        }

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
        fn name(&self) -> &str {
            "mock"
        }

        fn chat(
            &self,
            _messages: Vec<ChatMessage>,
            _opts: ChatOptions,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                        Output = Result<
                            crate::llm::provider::ChatResponse,
                            crate::llm::provider::LlmError,
                        >,
                    > + Send
                    + '_,
            >,
        > {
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
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<(), crate::llm::provider::LlmError>>
                    + Send
                    + '_,
            >,
        > {
            let content = self.response.clone();
            Box::pin(async move {
                // Send content in chunks
                for ch in content.chars() {
                    let _ = tx.send(ChatDelta {
                        content: ch.to_string(),
                        done: false,
                        tool_calls: vec![],
                    });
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

    #[tokio::test]
    async fn agent_runner_non_streaming() {
        let store = ChatSessionStore::default();
        // Pre-add user message (as the WS handler does before calling runner)
        store
            .append(
                "test-session",
                crate::server::chat_store::ChatMessage::user("Hi"),
            )
            .await;

        let runner = AgentRunner {
            chat_store: store.clone(),
            provider: Arc::new(MockProvider {
                response: "Hello!".to_string(),
            }),
            model_ref: ModelRef::parse("mock/model").unwrap(),
            system_prompt: Some("Be helpful.".to_string()),
        };

        let result = runner.run("test-session", "Hi").await.unwrap();
        assert_eq!(result.content, "Hello!");
        assert_eq!(result.model, "mock-model");

        // Session should have 2 messages (user + assistant)
        let msgs = store.get_messages("test-session").await;
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[0].content, "Hi");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].content, "Hello!");
    }

    #[tokio::test]
    async fn agent_runner_streaming() {
        let store = ChatSessionStore::default();
        store
            .append("s1", crate::server::chat_store::ChatMessage::user("Hello"))
            .await;

        let runner = AgentRunner {
            chat_store: store.clone(),
            provider: Arc::new(MockProvider {
                response: "Hi!".to_string(),
            }),
            model_ref: ModelRef::parse("mock/model").unwrap(),
            system_prompt: None,
        };

        let (tx, mut rx) = mpsc::unbounded_channel();
        let content = runner.run_stream("s1", tx).await.unwrap();
        assert_eq!(content, "Hi!");

        // Should have received deltas
        let mut deltas = Vec::new();
        while let Ok(d) = rx.try_recv() {
            deltas.push(d);
        }
        assert!(deltas.len() >= 3); // H, i, !, done

        // Session should have user + assistant
        let msgs = store.get_messages("s1").await;
        assert_eq!(msgs.len(), 2);
    }

    #[tokio::test]
    async fn agent_runner_multi_turn() {
        let store = ChatSessionStore::default();
        let runner = AgentRunner {
            chat_store: store.clone(),
            provider: Arc::new(MockProvider {
                response: "Reply".to_string(),
            }),
            model_ref: ModelRef::parse("mock/model").unwrap(),
            system_prompt: Some("System".to_string()),
        };

        // Simulate WS handler: add user message then call runner
        store
            .append("s1", crate::server::chat_store::ChatMessage::user("Turn 1"))
            .await;
        runner.run("s1", "Turn 1").await.unwrap();
        store
            .append("s1", crate::server::chat_store::ChatMessage::user("Turn 2"))
            .await;
        runner.run("s1", "Turn 2").await.unwrap();

        let msgs = store.get_messages("s1").await;
        assert_eq!(msgs.len(), 4); // user1, assistant1, user2, assistant2
    }
}
