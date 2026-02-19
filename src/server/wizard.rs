//! Wizard subsystem — onboarding/setup wizard with step-by-step prompts.
//! Matches TypeScript `src/wizard/session.ts` + `src/gateway/server-methods/wizard.ts`.
//!
//! The wizard is a session-based state machine:
//! - `wizard.start` creates a new WizardSession and returns the first step
//! - `wizard.next` answers the current step and returns the next one
//! - `wizard.cancel` cancels the running wizard
//! - `wizard.status` checks the wizard session status

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

/// Wizard session status. Matches TS `WizardSessionStatus`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WizardStatus {
    Running,
    Done,
    Cancelled,
    Error,
}

/// A single wizard step (prompt). Matches TS `WizardStep`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WizardStep {
    pub id: String,
    #[serde(rename = "type")]
    pub step_type: String, // "text" | "select" | "confirm" | "password"
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<WizardOption>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_value: Option<serde_json::Value>,
}

/// A selection option in a wizard step. Matches TS `WizardOption`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WizardOption {
    pub value: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Result of wizard.next. Matches TS `WizardNextResult`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WizardNextResult {
    pub done: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<WizardStep>,
    pub status: WizardStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A wizard session. Matches TS `WizardSession`.
#[derive(Debug)]
pub struct WizardSession {
    status: WizardStatus,
    error: Option<String>,
    current_step: Option<WizardStep>,
    steps: Vec<WizardStep>,
    step_index: usize,
    answers: HashMap<String, serde_json::Value>,
}

impl WizardSession {
    /// Create a new wizard session with predefined steps.
    pub fn new(steps: Vec<WizardStep>) -> Self {
        let current = steps.first().cloned();
        Self {
            status: WizardStatus::Running,
            error: None,
            current_step: current,
            steps,
            step_index: 0,
            answers: HashMap::new(),
        }
    }

    /// Get the current status.
    pub fn get_status(&self) -> &WizardStatus {
        &self.status
    }

    /// Get the error message if any.
    pub fn get_error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Get the next step result. Matches TS `session.next()`.
    pub fn next(&mut self) -> WizardNextResult {
        if let Some(ref step) = self.current_step {
            return WizardNextResult {
                done: false,
                step: Some(step.clone()),
                status: self.status.clone(),
                error: None,
            };
        }
        WizardNextResult {
            done: true,
            step: None,
            status: self.status.clone(),
            error: self.error.clone(),
        }
    }

    /// Answer the current step and advance. Matches TS `session.answer()`.
    pub fn answer(&mut self, step_id: &str, value: serde_json::Value) -> Result<(), String> {
        if self.status != WizardStatus::Running {
            return Err("wizard not running".into());
        }
        let current = self
            .current_step
            .as_ref()
            .ok_or("no pending step")?;
        if current.id != step_id {
            return Err(format!("step id mismatch: expected {}, got {step_id}", current.id));
        }
        self.answers.insert(step_id.to_string(), value);
        self.step_index += 1;
        if self.step_index < self.steps.len() {
            self.current_step = Some(self.steps[self.step_index].clone());
        } else {
            self.current_step = None;
            self.status = WizardStatus::Done;
        }
        Ok(())
    }

    /// Cancel the session. Matches TS `session.cancel()`.
    pub fn cancel(&mut self) {
        if self.status != WizardStatus::Running {
            return;
        }
        self.status = WizardStatus::Cancelled;
        self.error = Some("cancelled".into());
        self.current_step = None;
    }

    /// Get collected answers.
    pub fn get_answers(&self) -> &HashMap<String, serde_json::Value> {
        &self.answers
    }
}

/// Wizard session tracker. Matches TS `createWizardSessionTracker`.
#[derive(Clone, Default)]
pub struct WizardSessionTracker {
    sessions: Arc<RwLock<HashMap<String, WizardSession>>>,
}

impl WizardSessionTracker {
    /// Start a new wizard session. Returns session ID + first step result.
    pub async fn start(&self, mode: &str) -> (String, WizardNextResult) {
        let session_id = uuid::Uuid::new_v4().to_string();

        // Build onboarding wizard steps based on mode
        let steps = build_onboarding_steps(mode);
        let mut session = WizardSession::new(steps);
        let result = session.next();

        let mut map = self.sessions.write().await;
        map.insert(session_id.clone(), session);

        (session_id, result)
    }

    /// Get a session's next result.
    pub async fn next(
        &self,
        session_id: &str,
        answer: Option<(&str, serde_json::Value)>,
    ) -> Result<WizardNextResult, String> {
        let mut map = self.sessions.write().await;
        let session = map
            .get_mut(session_id)
            .ok_or("wizard not found")?;

        if let Some((step_id, value)) = answer {
            session.answer(step_id, value)?;
        }

        let result = session.next();
        if result.done {
            map.remove(session_id);
        }
        Ok(result)
    }

    /// Cancel a session.
    pub async fn cancel(&self, session_id: &str) -> Result<WizardNextResult, String> {
        let mut map = self.sessions.write().await;
        let session = map
            .get_mut(session_id)
            .ok_or("wizard not found")?;
        session.cancel();
        let result = WizardNextResult {
            done: true,
            step: None,
            status: session.get_status().clone(),
            error: session.get_error().map(|s| s.to_string()),
        };
        map.remove(session_id);
        Ok(result)
    }

    /// Get session status.
    pub async fn status(&self, session_id: &str) -> Result<WizardNextResult, String> {
        let mut map = self.sessions.write().await;
        let session = map
            .get_mut(session_id)
            .ok_or("wizard not found")?;
        let status = session.get_status().clone();
        let error = session.get_error().map(|s| s.to_string());
        if status != WizardStatus::Running {
            map.remove(session_id);
        }
        Ok(WizardNextResult {
            done: status != WizardStatus::Running,
            step: None,
            status,
            error,
        })
    }

    /// Find a running wizard session.
    pub async fn find_running(&self) -> Option<String> {
        let map = self.sessions.read().await;
        for (id, session) in map.iter() {
            if *session.get_status() == WizardStatus::Running {
                return Some(id.clone());
            }
        }
        None
    }
}

/// Build onboarding wizard steps based on mode.
/// Matches TS `runOnboardingWizard` step sequence.
fn build_onboarding_steps(mode: &str) -> Vec<WizardStep> {
    let mut steps = Vec::new();

    // Step 1: Select LLM provider
    steps.push(WizardStep {
        id: uuid::Uuid::new_v4().to_string(),
        step_type: "select".into(),
        label: "Select your LLM provider".into(),
        description: Some("Choose the AI model provider you want to use.".into()),
        placeholder: None,
        options: Some(vec![
            WizardOption {
                value: "openai".into(),
                label: "OpenAI / Alibaba Cloud (Qwen)".into(),
                description: Some("GPT-4, Qwen, etc.".into()),
            },
            WizardOption {
                value: "anthropic".into(),
                label: "Anthropic".into(),
                description: Some("Claude models".into()),
            },
            WizardOption {
                value: "ollama".into(),
                label: "Ollama (Local)".into(),
                description: Some("Run models locally".into()),
            },
        ]),
        default_value: Some(serde_json::json!("openai")),
    });

    // Step 2: API key
    steps.push(WizardStep {
        id: uuid::Uuid::new_v4().to_string(),
        step_type: "password".into(),
        label: "Enter your API key".into(),
        description: Some("Your API key will be stored locally.".into()),
        placeholder: Some("sk-...".into()),
        options: None,
        default_value: None,
    });

    // Step 3: Select model
    steps.push(WizardStep {
        id: uuid::Uuid::new_v4().to_string(),
        step_type: "text".into(),
        label: "Enter the model name".into(),
        description: Some("e.g. gpt-4.1, qwen3-235b-a22b, claude-sonnet-4-20250514".into()),
        placeholder: Some("gpt-4.1".into()),
        options: None,
        default_value: Some(serde_json::json!("gpt-4.1")),
    });

    // Step 4: Confirm
    steps.push(WizardStep {
        id: uuid::Uuid::new_v4().to_string(),
        step_type: "confirm".into(),
        label: "Save configuration?".into(),
        description: Some("This will write to ~/.openclaw/config.json5".into()),
        placeholder: None,
        options: None,
        default_value: Some(serde_json::json!(true)),
    });

    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizard_session_lifecycle() {
        let steps = vec![
            WizardStep {
                id: "s1".into(),
                step_type: "text".into(),
                label: "Name?".into(),
                description: None,
                placeholder: None,
                options: None,
                default_value: None,
            },
            WizardStep {
                id: "s2".into(),
                step_type: "confirm".into(),
                label: "OK?".into(),
                description: None,
                placeholder: None,
                options: None,
                default_value: None,
            },
        ];
        let mut session = WizardSession::new(steps);

        // First next() returns step 1
        let r = session.next();
        assert!(!r.done);
        assert_eq!(r.step.as_ref().unwrap().id, "s1");
        assert_eq!(*session.get_status(), WizardStatus::Running);

        // Answer step 1
        session.answer("s1", serde_json::json!("Alice")).unwrap();

        // Next returns step 2
        let r = session.next();
        assert!(!r.done);
        assert_eq!(r.step.as_ref().unwrap().id, "s2");

        // Answer step 2
        session.answer("s2", serde_json::json!(true)).unwrap();

        // Done
        let r = session.next();
        assert!(r.done);
        assert_eq!(r.status, WizardStatus::Done);
        assert_eq!(session.get_answers().len(), 2);
    }

    #[test]
    fn wizard_cancel() {
        let steps = vec![WizardStep {
            id: "s1".into(),
            step_type: "text".into(),
            label: "Name?".into(),
            description: None,
            placeholder: None,
            options: None,
            default_value: None,
        }];
        let mut session = WizardSession::new(steps);
        session.cancel();
        assert_eq!(*session.get_status(), WizardStatus::Cancelled);
        let r = session.next();
        assert!(r.done);
        assert_eq!(r.error, Some("cancelled".into()));
    }

    #[test]
    fn wizard_answer_wrong_step() {
        let steps = vec![WizardStep {
            id: "s1".into(),
            step_type: "text".into(),
            label: "Name?".into(),
            description: None,
            placeholder: None,
            options: None,
            default_value: None,
        }];
        let mut session = WizardSession::new(steps);
        let err = session.answer("wrong", serde_json::json!("x")).unwrap_err();
        assert!(err.contains("mismatch"));
    }

    #[test]
    fn onboarding_steps_not_empty() {
        let steps = build_onboarding_steps("full");
        assert!(steps.len() >= 3);
    }

    #[tokio::test]
    async fn tracker_start_and_next() {
        let tracker = WizardSessionTracker::default();
        let (id, first) = tracker.start("full").await;
        assert!(!first.done);
        assert!(first.step.is_some());

        // Find running
        let running = tracker.find_running().await;
        assert_eq!(running, Some(id.clone()));

        // Cancel
        let result = tracker.cancel(&id).await.unwrap();
        assert!(result.done);
        assert_eq!(result.status, WizardStatus::Cancelled);
    }

    #[tokio::test]
    async fn tracker_not_found() {
        let tracker = WizardSessionTracker::default();
        assert!(tracker.status("nonexistent").await.is_err());
    }
}
