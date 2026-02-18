use crate::llm::provider::LlmError;

/// Failover action to take after an LLM error.
/// Matches TypeScript `classifyFailoverReason` in `src/agents/failover-error.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailoverAction {
    /// Switch to next candidate immediately + put current in cooldown.
    SwitchAndCooldown,
    /// Retry once on the same candidate, then switch.
    RetryOnceThenSwitch,
    /// Do not retry or switch — fatal error.
    NoRetry,
    /// Switch to next candidate without cooldown (transient error).
    SwitchNoCooldown,
}

/// Classified failover reason.
#[derive(Debug, Clone)]
pub struct FailoverReason {
    pub action: FailoverAction,
    pub category: &'static str,
    pub message: String,
}

/// Classify an LLM error into a failover action.
/// Matches TypeScript `resolveFailoverReasonFromError` + `classifyFailoverReason`
/// in `src/agents/failover-error.ts`.
pub fn classify_failover_reason(error: &LlmError) -> FailoverReason {
    let msg = error.message.to_lowercase();

    // Rate limit (429) → switch + cooldown
    if msg.contains("429") || msg.contains("rate limit") || msg.contains("rate_limit") {
        return FailoverReason {
            action: FailoverAction::SwitchAndCooldown,
            category: "rate_limited",
            message: error.message.clone(),
        };
    }

    // Auth errors (401, 403) → no retry (bad key)
    if msg.contains("401") || msg.contains("403") || msg.contains("unauthorized") || msg.contains("forbidden") || msg.contains("auth") {
        return FailoverReason {
            action: FailoverAction::NoRetry,
            category: "auth_error",
            message: error.message.clone(),
        };
    }

    // Billing / quota exceeded → switch + cooldown
    if msg.contains("402") || msg.contains("quota") || msg.contains("billing") || msg.contains("insufficient") {
        return FailoverReason {
            action: FailoverAction::SwitchAndCooldown,
            category: "billing",
            message: error.message.clone(),
        };
    }

    // Model not found (404) → switch without cooldown
    if msg.contains("404") || msg.contains("not found") || msg.contains("model_not_found") {
        return FailoverReason {
            action: FailoverAction::SwitchNoCooldown,
            category: "model_not_found",
            message: error.message.clone(),
        };
    }

    // Server errors (500, 502, 503) → retry once then switch
    if msg.contains("500") || msg.contains("502") || msg.contains("503") || msg.contains("server error") || msg.contains("internal") {
        return FailoverReason {
            action: FailoverAction::RetryOnceThenSwitch,
            category: "server_error",
            message: error.message.clone(),
        };
    }

    // Connection/timeout errors → retry once then switch
    if msg.contains("timeout") || msg.contains("timed out") || msg.contains("connection") || msg.contains("network") {
        return FailoverReason {
            action: FailoverAction::RetryOnceThenSwitch,
            category: "connection_error",
            message: error.message.clone(),
        };
    }

    // Overloaded → switch + cooldown
    if msg.contains("overloaded") || msg.contains("529") {
        return FailoverReason {
            action: FailoverAction::SwitchAndCooldown,
            category: "overloaded",
            message: error.message.clone(),
        };
    }

    // Default: if error is marked retryable, retry once; otherwise switch
    if error.retryable {
        FailoverReason {
            action: FailoverAction::RetryOnceThenSwitch,
            category: "unknown_retryable",
            message: error.message.clone(),
        }
    } else {
        FailoverReason {
            action: FailoverAction::SwitchNoCooldown,
            category: "unknown",
            message: error.message.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(msg: &str, retryable: bool) -> LlmError {
        LlmError { message: msg.to_string(), retryable }
    }

    #[test]
    fn rate_limit_triggers_switch_and_cooldown() {
        let reason = classify_failover_reason(&err("openai error 429: rate limited", true));
        assert_eq!(reason.action, FailoverAction::SwitchAndCooldown);
        assert_eq!(reason.category, "rate_limited");
    }

    #[test]
    fn auth_error_no_retry() {
        let reason = classify_failover_reason(&err("openai error 401: unauthorized", false));
        assert_eq!(reason.action, FailoverAction::NoRetry);
        assert_eq!(reason.category, "auth_error");
    }

    #[test]
    fn billing_error_switch_cooldown() {
        let reason = classify_failover_reason(&err("anthropic error 402: billing quota exceeded", false));
        assert_eq!(reason.action, FailoverAction::SwitchAndCooldown);
        assert_eq!(reason.category, "billing");
    }

    #[test]
    fn model_not_found_switch_no_cooldown() {
        let reason = classify_failover_reason(&err("ollama error 404: model not found", false));
        assert_eq!(reason.action, FailoverAction::SwitchNoCooldown);
        assert_eq!(reason.category, "model_not_found");
    }

    #[test]
    fn server_error_retry_then_switch() {
        let reason = classify_failover_reason(&err("openai error 500: internal server error", true));
        assert_eq!(reason.action, FailoverAction::RetryOnceThenSwitch);
        assert_eq!(reason.category, "server_error");
    }

    #[test]
    fn timeout_error_retry_then_switch() {
        let reason = classify_failover_reason(&err("ollama request timed out", true));
        assert_eq!(reason.action, FailoverAction::RetryOnceThenSwitch);
        assert_eq!(reason.category, "connection_error");
    }

    #[test]
    fn overloaded_switch_cooldown() {
        let reason = classify_failover_reason(&err("anthropic error 529: overloaded", true));
        assert_eq!(reason.action, FailoverAction::SwitchAndCooldown);
        assert_eq!(reason.category, "overloaded");
    }

    #[test]
    fn unknown_retryable_retries() {
        let reason = classify_failover_reason(&err("something weird happened", true));
        assert_eq!(reason.action, FailoverAction::RetryOnceThenSwitch);
        assert_eq!(reason.category, "unknown_retryable");
    }

    #[test]
    fn unknown_non_retryable_switches() {
        let reason = classify_failover_reason(&err("something weird happened", false));
        assert_eq!(reason.action, FailoverAction::SwitchNoCooldown);
        assert_eq!(reason.category, "unknown");
    }
}
