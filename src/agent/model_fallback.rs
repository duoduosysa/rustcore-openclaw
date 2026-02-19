use std::sync::Arc;

use tokio::sync::mpsc;

use crate::agent::auth_profiles::AuthProfileStore;
use crate::agent::failover_error::{FailoverAction, classify_failover_reason};
use crate::agent::scope::ModelRef;
use crate::llm::provider::{
    ChatDelta, ChatMessage, ChatOptions, ChatResponse, LlmError, LlmProvider,
};
use crate::logging::create_subsystem_logger;

/// A fallback candidate (model ref + provider instance).
pub struct FallbackCandidate {
    pub model_ref: ModelRef,
    pub provider: Arc<dyn LlmProvider>,
    pub profile_id: Option<String>,
}

/// Run a chat request with model fallback.
/// Tries candidates in order; on failure, classifies the error and decides
/// whether to retry, switch, or abort.
/// Matches TypeScript `runWithModelFallback` in `src/agents/model-fallback.ts`.
pub async fn run_with_model_fallback(
    candidates: Vec<FallbackCandidate>,
    messages: Vec<ChatMessage>,
    auth_store: Option<&AuthProfileStore>,
) -> Result<(ChatResponse, usize), LlmError> {
    let log = create_subsystem_logger("agent/fallback");

    if candidates.is_empty() {
        return Err(LlmError {
            message: "no model candidates available".to_string(),
            retryable: false,
        });
    }

    let mut last_error: Option<LlmError> = None;

    for (idx, candidate) in candidates.iter().enumerate() {
        let model_str = candidate.model_ref.to_string();
        log.debug(&format!(
            "trying candidate {}/{}: {}",
            idx + 1,
            candidates.len(),
            model_str
        ));

        let opts = ChatOptions {
            model: candidate.model_ref.model.clone(),
            ..Default::default()
        };

        // First attempt
        match candidate
            .provider
            .chat(messages.clone(), opts.clone())
            .await
        {
            Ok(response) => {
                if idx > 0 {
                    log.info(&format!(
                        "fallback succeeded on candidate {} ({})",
                        idx + 1,
                        model_str
                    ));
                }
                return Ok((response, idx));
            }
            Err(err) => {
                let reason = classify_failover_reason(&err);
                log.warn(&format!(
                    "candidate {} ({}) failed: {} [{}]",
                    idx + 1,
                    model_str,
                    err.message,
                    reason.category
                ));

                match reason.action {
                    FailoverAction::NoRetry => {
                        // Fatal error — don't try other candidates
                        return Err(err);
                    }
                    FailoverAction::RetryOnceThenSwitch => {
                        // Retry once on the same candidate
                        log.debug(&format!("retrying candidate {} once", idx + 1));
                        match candidate.provider.chat(messages.clone(), opts).await {
                            Ok(response) => return Ok((response, idx)),
                            Err(retry_err) => {
                                log.warn(&format!(
                                    "retry on candidate {} failed: {}",
                                    idx + 1,
                                    retry_err.message
                                ));
                                // Apply cooldown if auth store available
                                if let (Some(store), Some(profile_id)) =
                                    (auth_store, &candidate.profile_id)
                                {
                                    store.set_cooldown(profile_id, &reason.category).await;
                                }
                                last_error = Some(retry_err);
                            }
                        }
                    }
                    FailoverAction::SwitchAndCooldown => {
                        // Apply cooldown and move to next
                        if let (Some(store), Some(profile_id)) = (auth_store, &candidate.profile_id)
                        {
                            store.set_cooldown(profile_id, &reason.category).await;
                        }
                        last_error = Some(err);
                    }
                    FailoverAction::SwitchNoCooldown => {
                        // Just move to next candidate
                        last_error = Some(err);
                    }
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| LlmError {
        message: "all candidates failed".to_string(),
        retryable: false,
    }))
}

/// Streaming variant of model fallback.
/// Returns the index of the candidate that succeeded.
pub async fn run_with_model_fallback_stream(
    candidates: Vec<FallbackCandidate>,
    messages: Vec<ChatMessage>,
    tx: mpsc::UnboundedSender<ChatDelta>,
    auth_store: Option<&AuthProfileStore>,
) -> Result<usize, LlmError> {
    let log = create_subsystem_logger("agent/fallback");

    if candidates.is_empty() {
        return Err(LlmError {
            message: "no model candidates available".to_string(),
            retryable: false,
        });
    }

    let mut last_error: Option<LlmError> = None;

    for (idx, candidate) in candidates.iter().enumerate() {
        let model_str = candidate.model_ref.to_string();
        let opts = ChatOptions {
            model: candidate.model_ref.model.clone(),
            ..Default::default()
        };

        match candidate
            .provider
            .chat_stream(messages.clone(), opts, tx.clone())
            .await
        {
            Ok(()) => {
                if idx > 0 {
                    log.info(&format!(
                        "fallback stream succeeded on candidate {}",
                        idx + 1
                    ));
                }
                return Ok(idx);
            }
            Err(err) => {
                let reason = classify_failover_reason(&err);
                log.warn(&format!(
                    "stream candidate {} ({}) failed: {} [{}]",
                    idx + 1,
                    model_str,
                    err.message,
                    reason.category
                ));

                if reason.action == FailoverAction::NoRetry {
                    return Err(err);
                }

                if reason.action == FailoverAction::SwitchAndCooldown {
                    if let (Some(store), Some(profile_id)) = (auth_store, &candidate.profile_id) {
                        store.set_cooldown(profile_id, &reason.category).await;
                    }
                }

                last_error = Some(err);
            }
        }
    }

    Err(last_error.unwrap_or_else(|| LlmError {
        message: "all stream candidates failed".to_string(),
        retryable: false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::provider::ChatRole;

    struct FailingProvider {
        name: String,
        error_msg: String,
        retryable: bool,
    }

    impl LlmProvider for FailingProvider {
        fn name(&self) -> &str {
            &self.name
        }
        fn chat(
            &self,
            _: Vec<ChatMessage>,
            _: ChatOptions,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<ChatResponse, LlmError>> + Send + '_>,
        > {
            let msg = self.error_msg.clone();
            let retryable = self.retryable;
            Box::pin(async move {
                Err(LlmError {
                    message: msg,
                    retryable,
                })
            })
        }
        fn chat_stream(
            &self,
            _: Vec<ChatMessage>,
            _: ChatOptions,
            _: mpsc::UnboundedSender<ChatDelta>,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), LlmError>> + Send + '_>>
        {
            let msg = self.error_msg.clone();
            let retryable = self.retryable;
            Box::pin(async move {
                Err(LlmError {
                    message: msg,
                    retryable,
                })
            })
        }
    }

    struct SuccessProvider;
    impl LlmProvider for SuccessProvider {
        fn name(&self) -> &str {
            "success"
        }
        fn chat(
            &self,
            _: Vec<ChatMessage>,
            _: ChatOptions,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<ChatResponse, LlmError>> + Send + '_>,
        > {
            Box::pin(async {
                Ok(ChatResponse {
                    content: "ok".into(),
                    model: "test".into(),
                })
            })
        }
        fn chat_stream(
            &self,
            _: Vec<ChatMessage>,
            _: ChatOptions,
            tx: mpsc::UnboundedSender<ChatDelta>,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), LlmError>> + Send + '_>>
        {
            Box::pin(async move {
                let _ = tx.send(ChatDelta {
                    content: "ok".into(),
                    done: true,
                    tool_calls: vec![],
                });
                Ok(())
            })
        }
    }

    fn msg(text: &str) -> Vec<ChatMessage> {
        vec![ChatMessage {
            role: ChatRole::User,
            content: text.to_string(),
            images: vec![],
        }]
    }

    #[tokio::test]
    async fn first_candidate_succeeds() {
        let candidates = vec![FallbackCandidate {
            model_ref: ModelRef::parse("test/model").unwrap(),
            provider: Arc::new(SuccessProvider),
            profile_id: None,
        }];
        let (resp, idx) = run_with_model_fallback(candidates, msg("hi"), None)
            .await
            .unwrap();
        assert_eq!(resp.content, "ok");
        assert_eq!(idx, 0);
    }

    #[tokio::test]
    async fn fallback_to_second_candidate() {
        let candidates = vec![
            FallbackCandidate {
                model_ref: ModelRef::parse("fail/model").unwrap(),
                provider: Arc::new(FailingProvider {
                    name: "fail".into(),
                    error_msg: "error 429: rate limited".into(),
                    retryable: true,
                }),
                profile_id: None,
            },
            FallbackCandidate {
                model_ref: ModelRef::parse("success/model").unwrap(),
                provider: Arc::new(SuccessProvider),
                profile_id: None,
            },
        ];
        let (resp, idx) = run_with_model_fallback(candidates, msg("hi"), None)
            .await
            .unwrap();
        assert_eq!(resp.content, "ok");
        assert_eq!(idx, 1); // Second candidate succeeded
    }

    #[tokio::test]
    async fn auth_error_stops_immediately() {
        let candidates = vec![
            FallbackCandidate {
                model_ref: ModelRef::parse("fail/m1").unwrap(),
                provider: Arc::new(FailingProvider {
                    name: "fail".into(),
                    error_msg: "error 401: unauthorized".into(),
                    retryable: false,
                }),
                profile_id: None,
            },
            FallbackCandidate {
                model_ref: ModelRef::parse("ok/m2").unwrap(),
                provider: Arc::new(SuccessProvider),
                profile_id: None,
            },
        ];
        let result = run_with_model_fallback(candidates, msg("hi"), None).await;
        assert!(result.is_err()); // Should NOT fall through to second candidate
    }

    #[tokio::test]
    async fn all_candidates_fail() {
        let candidates = vec![
            FallbackCandidate {
                model_ref: ModelRef::parse("f/m1").unwrap(),
                provider: Arc::new(FailingProvider {
                    name: "f1".into(),
                    error_msg: "error 500: server error".into(),
                    retryable: true,
                }),
                profile_id: None,
            },
            FallbackCandidate {
                model_ref: ModelRef::parse("f/m2").unwrap(),
                provider: Arc::new(FailingProvider {
                    name: "f2".into(),
                    error_msg: "error 500: server error".into(),
                    retryable: true,
                }),
                profile_id: None,
            },
        ];
        let result = run_with_model_fallback(candidates, msg("hi"), None).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn empty_candidates_returns_error() {
        let result = run_with_model_fallback(vec![], msg("hi"), None).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().message.contains("no model candidates"));
    }
}
