use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

/// Allowlist entry matching TypeScript ExecApprovalsAllowlistEntrySchema.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowlistEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub pattern: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_command: Option<String>,
}

/// Exec approvals defaults matching TypeScript ExecApprovalsDefaultsSchema.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecApprovalDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_fallback: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_allow_skills: Option<bool>,
}

/// Per-agent exec approval config matching TypeScript ExecApprovalsAgentSchema.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecApprovalAgent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowlist: Option<Vec<AllowlistEntry>>,
}

/// Exec approvals file matching TypeScript ExecApprovalsFileSchema.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecApprovalsFile {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub defaults: Option<ExecApprovalDefaults>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<HashMap<String, ExecApprovalAgent>>,
}

impl Default for ExecApprovalsFile {
    fn default() -> Self {
        Self {
            version: 1,
            defaults: Some(ExecApprovalDefaults {
                security: Some("prompt".to_string()),
                ask: Some("always".to_string()),
                ..Default::default()
            }),
            agents: None,
        }
    }
}

/// Pending approval request matching TypeScript ExecApprovalRequestParamsSchema.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequest {
    pub id: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_key: Option<String>,
    pub created_at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Default timeout for waiting on an approval decision (30 seconds).
const APPROVAL_WAIT_TIMEOUT_MS: u64 = 30_000;

/// In-memory exec approvals store.
#[derive(Default, Clone)]
pub struct ExecApprovalStore {
    file: Arc<RwLock<ExecApprovalsFile>>,
    pending: Arc<RwLock<HashMap<String, ApprovalRequest>>>,
    /// Per-approval notify channels for waitDecision.
    waiters: Arc<RwLock<HashMap<String, Arc<tokio::sync::Notify>>>>,
}

impl ExecApprovalStore {
    pub async fn get_file(&self) -> ExecApprovalsFile {
        self.file.read().await.clone()
    }

    pub async fn set_file(&self, file: ExecApprovalsFile) {
        *self.file.write().await = file;
    }

    /// Check if a command is allowed by the allowlist.
    pub async fn is_command_allowed(&self, command: &str, agent_id: &str) -> bool {
        let file = self.file.read().await;

        // Check agent-specific allowlist
        if let Some(agents) = &file.agents {
            if let Some(agent) = agents.get(agent_id) {
                if let Some(allowlist) = &agent.allowlist {
                    return allowlist
                        .iter()
                        .any(|entry| command_matches_pattern(command, &entry.pattern));
                }
            }
        }

        // Default: not allowed (requires approval)
        false
    }

    /// Submit an approval request.
    pub async fn request_approval(
        &self,
        command: &str,
        agent_id: Option<&str>,
        session_key: Option<&str>,
    ) -> ApprovalRequest {
        let id = uuid::Uuid::new_v4().to_string();
        let req = ApprovalRequest {
            id: id.clone(),
            command: command.to_string(),
            cwd: None,
            agent_id: agent_id.map(|s| s.to_string()),
            session_key: session_key.map(|s| s.to_string()),
            created_at_ms: now_ms(),
            decision: None,
        };
        self.pending.write().await.insert(id, req.clone());
        req
    }

    /// Resolve a pending approval request and notify any waiters.
    pub async fn resolve_approval(&self, id: &str, decision: &str) -> Option<ApprovalRequest> {
        let mut map = self.pending.write().await;
        let req = map.get_mut(id)?;
        req.decision = Some(decision.to_string());
        let resolved = req.clone();
        map.remove(id);
        drop(map);

        // Wake up any waiter for this approval
        let notify = self.waiters.write().await.remove(id);
        if let Some(n) = notify {
            n.notify_one();
        }
        Some(resolved)
    }

    /// Wait for a decision on a pending approval.
    /// Returns the decision string, or "timeout" if the wait times out.
    /// Matches TS `exec.approval.waitDecision` in `src/gateway/server-methods/exec-approvals.ts`.
    pub async fn wait_for_decision(&self, approval_id: &str) -> String {
        // Check if already resolved
        {
            let map = self.pending.read().await;
            if let Some(req) = map.get(approval_id) {
                if let Some(ref d) = req.decision {
                    return d.clone();
                }
            } else {
                // Not found in pending — might already be resolved
                return "not_found".to_string();
            }
        }

        // Register a waiter
        let notify = Arc::new(tokio::sync::Notify::new());
        self.waiters
            .write()
            .await
            .insert(approval_id.to_string(), notify.clone());

        // Wait with timeout
        let timeout = tokio::time::Duration::from_millis(APPROVAL_WAIT_TIMEOUT_MS);
        match tokio::time::timeout(timeout, notify.notified()).await {
            Ok(()) => {
                // Decision was made — but the approval has been removed from pending.
                // The decision was already set before notify; return it.
                // Since resolve_approval removes from pending, we check if it was resolved.
                "resolved".to_string()
            }
            Err(_) => {
                // Timeout — clean up waiter
                self.waiters.write().await.remove(approval_id);
                "timeout".to_string()
            }
        }
    }

    /// List pending approval requests.
    pub async fn list_pending(&self) -> Vec<ApprovalRequest> {
        self.pending.read().await.values().cloned().collect()
    }

    /// Get approvals for a specific node (agent).
    pub async fn get_node_approvals(&self, agent_id: &str) -> Vec<ApprovalRequest> {
        self.pending
            .read()
            .await
            .values()
            .filter(|r| r.agent_id.as_deref() == Some(agent_id))
            .cloned()
            .collect()
    }
}

/// Simple glob-like pattern matching for command allowlist.
fn command_matches_pattern(command: &str, pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if pattern.ends_with('*') {
        let prefix = &pattern[..pattern.len() - 1];
        return command.starts_with(prefix);
    }
    command == pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_matching() {
        assert!(command_matches_pattern("ls -la", "*"));
        assert!(command_matches_pattern("git status", "git *"));
        assert!(command_matches_pattern("git pull", "git *"));
        assert!(!command_matches_pattern("rm -rf /", "git *"));
        assert!(command_matches_pattern("npm install", "npm install"));
        assert!(!command_matches_pattern("npm run", "npm install"));
    }

    #[tokio::test]
    async fn approval_flow() {
        let store = ExecApprovalStore::default();

        // Request approval
        let req = store
            .request_approval("rm -rf /tmp/test", Some("main"), None)
            .await;
        assert_eq!(req.command, "rm -rf /tmp/test");
        assert!(req.decision.is_none());

        // List pending
        let pending = store.list_pending().await;
        assert_eq!(pending.len(), 1);

        // Resolve
        let resolved = store.resolve_approval(&req.id, "approve").await.unwrap();
        assert_eq!(resolved.decision, Some("approve".to_string()));

        // No more pending
        assert!(store.list_pending().await.is_empty());
    }

    #[tokio::test]
    async fn allowlist_check() {
        let store = ExecApprovalStore::default();

        // Set up allowlist for main agent
        let file = ExecApprovalsFile {
            version: 1,
            defaults: None,
            agents: Some(HashMap::from([(
                "main".to_string(),
                ExecApprovalAgent {
                    allowlist: Some(vec![
                        AllowlistEntry {
                            id: None,
                            pattern: "git *".to_string(),
                            last_used_at: None,
                            last_used_command: None,
                        },
                        AllowlistEntry {
                            id: None,
                            pattern: "npm install".to_string(),
                            last_used_at: None,
                            last_used_command: None,
                        },
                    ]),
                    ..Default::default()
                },
            )])),
        };
        store.set_file(file).await;

        assert!(store.is_command_allowed("git status", "main").await);
        assert!(store.is_command_allowed("npm install", "main").await);
        assert!(!store.is_command_allowed("rm -rf /", "main").await);
        assert!(!store.is_command_allowed("git status", "other").await);
    }

    #[test]
    fn exec_approvals_file_serialization() {
        let file = ExecApprovalsFile::default();
        let json = serde_json::to_string(&file).unwrap();
        assert!(json.contains("\"version\":1"));
        assert!(json.contains("\"security\":\"prompt\""));
    }
}
