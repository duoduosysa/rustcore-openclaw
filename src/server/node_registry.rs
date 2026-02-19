//! Node registry and pairing subsystem.
//! Matches TypeScript `src/gateway/node-registry.ts` + `src/infra/node-pairing.ts`.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

// ── Connected node entry ──

/// A connected node (mobile/desktop device).
/// Matches TypeScript `NodeRegistryEntry` in `src/gateway/node-registry.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeEntry {
    pub node_id: String,
    pub display_name: Option<String>,
    pub platform: Option<String>,
    pub version: Option<String>,
    pub core_version: Option<String>,
    pub ui_version: Option<String>,
    pub device_family: Option<String>,
    pub model_identifier: Option<String>,
    pub remote_ip: Option<String>,
    pub caps: Vec<String>,
    pub commands: Vec<String>,
    pub bins: Vec<String>,
    pub path_env: Option<String>,
    pub permissions: Option<serde_json::Value>,
    pub connected_at_ms: u64,
}

// ── Pairing request (pending) ──

/// Pending pairing request. Matches TS `NodePairingPendingRequest`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingRequest {
    pub request_id: String,
    pub node_id: String,
    pub display_name: Option<String>,
    pub platform: Option<String>,
    pub version: Option<String>,
    pub core_version: Option<String>,
    pub ui_version: Option<String>,
    pub device_family: Option<String>,
    pub model_identifier: Option<String>,
    pub caps: Option<Vec<String>>,
    pub commands: Option<Vec<String>>,
    pub remote_ip: Option<String>,
    pub silent: Option<bool>,
    pub is_repair: bool,
    pub ts: u64,
}

/// Paired node (approved). Matches TS `NodePairingPairedNode`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedNode {
    pub node_id: String,
    pub token: String,
    pub display_name: Option<String>,
    pub platform: Option<String>,
    pub version: Option<String>,
    pub core_version: Option<String>,
    pub ui_version: Option<String>,
    pub device_family: Option<String>,
    pub model_identifier: Option<String>,
    pub caps: Option<Vec<String>>,
    pub commands: Option<Vec<String>>,
    pub remote_ip: Option<String>,
    pub permissions: Option<serde_json::Value>,
    pub created_at_ms: u64,
    pub approved_at_ms: u64,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn new_token() -> String {
    uuid::Uuid::new_v4().to_string()
}

// ── Registry ──

/// Registry for connected nodes and pairing state.
/// Matches TypeScript `NodeRegistry` + `node-pairing.ts` state.
#[derive(Default, Clone)]
pub struct NodeRegistry {
    connected: Arc<RwLock<HashMap<String, NodeEntry>>>,
    pending: Arc<RwLock<HashMap<String, PairingRequest>>>,
    paired: Arc<RwLock<HashMap<String, PairedNode>>>,
}

impl NodeRegistry {
    // ── Connected nodes ──

    pub async fn register(&self, node: NodeEntry) {
        self.connected
            .write()
            .await
            .insert(node.node_id.clone(), node);
    }

    pub async fn unregister(&self, node_id: &str) {
        self.connected.write().await.remove(node_id);
    }

    pub async fn list_connected(&self) -> Vec<NodeEntry> {
        self.connected.read().await.values().cloned().collect()
    }

    pub async fn get_node(&self, node_id: &str) -> Option<NodeEntry> {
        self.connected.read().await.get(node_id).cloned()
    }

    pub async fn node_count(&self) -> usize {
        self.connected.read().await.len()
    }

    // ── Pairing: request ──

    /// Submit a pairing request. Matches TS `requestNodePairing`.
    pub async fn request_pairing(&self, req: PairingRequest) -> (PairingRequest, bool) {
        let mut map = self.pending.write().await;
        // Check for existing pending request with same nodeId
        for existing in map.values() {
            if existing.node_id == req.node_id {
                return (existing.clone(), false);
            }
        }
        let created = true;
        map.insert(req.request_id.clone(), req.clone());
        (req, created)
    }

    /// List pending pairing requests. Matches TS `listNodePairing`.
    pub async fn list_pairing(&self) -> (Vec<PairingRequest>, Vec<PairedNode>) {
        let pending: Vec<PairingRequest> = self.pending.read().await.values().cloned().collect();
        let paired: Vec<PairedNode> = self.paired.read().await.values().cloned().collect();
        (pending, paired)
    }

    /// Approve a pairing request. Matches TS `approveNodePairing`.
    pub async fn approve_pairing(&self, request_id: &str) -> Option<PairedNode> {
        let mut pending_map = self.pending.write().await;
        let req = pending_map.remove(request_id)?;
        let now = now_ms();
        let mut paired_map = self.paired.write().await;
        let existing = paired_map.get(&req.node_id);
        let node = PairedNode {
            node_id: req.node_id.clone(),
            token: new_token(),
            display_name: req.display_name,
            platform: req.platform,
            version: req.version,
            core_version: req.core_version,
            ui_version: req.ui_version,
            device_family: req.device_family,
            model_identifier: req.model_identifier,
            caps: req.caps,
            commands: req.commands,
            remote_ip: req.remote_ip,
            permissions: None,
            created_at_ms: existing.map(|e| e.created_at_ms).unwrap_or(now),
            approved_at_ms: now,
        };
        paired_map.insert(node.node_id.clone(), node.clone());
        Some(node)
    }

    /// Reject a pairing request. Matches TS `rejectNodePairing`.
    pub async fn reject_pairing(&self, request_id: &str) -> Option<(String, String)> {
        let mut map = self.pending.write().await;
        let req = map.remove(request_id)?;
        Some((request_id.to_string(), req.node_id))
    }

    /// Verify a node token. Matches TS `verifyNodeToken`.
    pub async fn verify_token(&self, node_id: &str, token: &str) -> Option<PairedNode> {
        let map = self.paired.read().await;
        let node = map.get(node_id)?;
        if node.token == token {
            Some(node.clone())
        } else {
            None
        }
    }

    /// Rename a paired node. Matches TS `renamePairedNode`.
    pub async fn rename_node(&self, node_id: &str, display_name: &str) -> Option<PairedNode> {
        let trimmed = display_name.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut map = self.paired.write().await;
        let node = map.get_mut(node_id)?;
        node.display_name = Some(trimmed.to_string());
        Some(node.clone())
    }

    /// Get a paired node by ID.
    pub async fn get_paired(&self, node_id: &str) -> Option<PairedNode> {
        self.paired.read().await.get(node_id).cloned()
    }

    /// List all paired nodes.
    pub async fn list_paired(&self) -> Vec<PairedNode> {
        self.paired.read().await.values().cloned().collect()
    }

    // ── Invoke (stub — real invocation routes through node WS) ──

    /// Invoke a command on a connected node. Stub matching TS `nodeRegistry.invoke`.
    pub async fn invoke(
        &self,
        node_id: &str,
        command: &str,
        _params: Option<serde_json::Value>,
        _timeout_ms: Option<u64>,
    ) -> Result<serde_json::Value, String> {
        let nodes = self.connected.read().await;
        if !nodes.contains_key(node_id) {
            return Err("node not connected".into());
        }
        // Stub: real implementation would send over node WS channel
        Ok(serde_json::json!({
            "ok": true,
            "nodeId": node_id,
            "command": command,
            "payload": null,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn register_and_list_nodes() {
        let reg = NodeRegistry::default();
        reg.register(NodeEntry {
            node_id: "phone-1".into(),
            display_name: Some("iPhone".into()),
            platform: Some("ios".into()),
            version: Some("1.0".into()),
            core_version: None,
            ui_version: None,
            device_family: Some("iPhone".into()),
            model_identifier: None,
            remote_ip: None,
            caps: vec!["exec".into()],
            commands: vec![],
            bins: vec![],
            path_env: None,
            permissions: None,
            connected_at_ms: now_ms(),
        })
        .await;
        assert_eq!(reg.node_count().await, 1);
        assert_eq!(reg.list_connected().await[0].node_id, "phone-1");
    }

    #[tokio::test]
    async fn unregister_node() {
        let reg = NodeRegistry::default();
        reg.register(NodeEntry {
            node_id: "n1".into(),
            display_name: None,
            platform: None,
            version: None,
            core_version: None,
            ui_version: None,
            device_family: None,
            model_identifier: None,
            remote_ip: None,
            caps: vec![],
            commands: vec![],
            bins: vec![],
            path_env: None,
            permissions: None,
            connected_at_ms: 0,
        })
        .await;
        reg.unregister("n1").await;
        assert_eq!(reg.node_count().await, 0);
    }

    #[tokio::test]
    async fn pairing_flow() {
        let reg = NodeRegistry::default();
        let req = PairingRequest {
            request_id: "pr-1".into(),
            node_id: "phone-2".into(),
            display_name: Some("Android".into()),
            platform: Some("android".into()),
            version: None,
            core_version: None,
            ui_version: None,
            device_family: None,
            model_identifier: None,
            caps: None,
            commands: None,
            remote_ip: None,
            silent: None,
            is_repair: false,
            ts: now_ms(),
        };
        let (_, created) = reg.request_pairing(req).await;
        assert!(created);

        let (pending, _) = reg.list_pairing().await;
        assert_eq!(pending.len(), 1);

        let approved = reg.approve_pairing("pr-1").await;
        assert!(approved.is_some());
        let node = approved.unwrap();
        assert_eq!(node.node_id, "phone-2");
        assert!(!node.token.is_empty());

        let (pending, paired) = reg.list_pairing().await;
        assert_eq!(pending.len(), 0);
        assert_eq!(paired.len(), 1);
    }

    #[tokio::test]
    async fn reject_pairing() {
        let reg = NodeRegistry::default();
        let req = PairingRequest {
            request_id: "pr-2".into(),
            node_id: "n".into(),
            display_name: None,
            platform: None,
            version: None,
            core_version: None,
            ui_version: None,
            device_family: None,
            model_identifier: None,
            caps: None,
            commands: None,
            remote_ip: None,
            silent: None,
            is_repair: false,
            ts: 0,
        };
        reg.request_pairing(req).await;
        let result = reg.reject_pairing("pr-2").await;
        assert!(result.is_some());
        let (pending, _) = reg.list_pairing().await;
        assert!(pending.is_empty());
    }

    #[tokio::test]
    async fn verify_token() {
        let reg = NodeRegistry::default();
        let req = PairingRequest {
            request_id: "pr-3".into(),
            node_id: "n3".into(),
            display_name: None,
            platform: None,
            version: None,
            core_version: None,
            ui_version: None,
            device_family: None,
            model_identifier: None,
            caps: None,
            commands: None,
            remote_ip: None,
            silent: None,
            is_repair: false,
            ts: 0,
        };
        reg.request_pairing(req).await;
        let node = reg.approve_pairing("pr-3").await.unwrap();

        // Valid token
        assert!(reg.verify_token("n3", &node.token).await.is_some());
        // Invalid token
        assert!(reg.verify_token("n3", "bad-token").await.is_none());
        // Unknown node
        assert!(reg.verify_token("unknown", &node.token).await.is_none());
    }

    #[tokio::test]
    async fn rename_node() {
        let reg = NodeRegistry::default();
        let req = PairingRequest {
            request_id: "pr-4".into(),
            node_id: "n4".into(),
            display_name: Some("Old Name".into()),
            platform: None,
            version: None,
            core_version: None,
            ui_version: None,
            device_family: None,
            model_identifier: None,
            caps: None,
            commands: None,
            remote_ip: None,
            silent: None,
            is_repair: false,
            ts: 0,
        };
        reg.request_pairing(req).await;
        reg.approve_pairing("pr-4").await;

        let result = reg.rename_node("n4", "New Name").await;
        assert!(result.is_some());
        assert_eq!(result.unwrap().display_name.as_deref(), Some("New Name"));

        // Empty name fails
        assert!(reg.rename_node("n4", "  ").await.is_none());
        // Unknown node fails
        assert!(reg.rename_node("unknown", "Name").await.is_none());
    }

    #[tokio::test]
    async fn duplicate_pairing_request() {
        let reg = NodeRegistry::default();
        let req = PairingRequest {
            request_id: "pr-5".into(),
            node_id: "n5".into(),
            display_name: None,
            platform: None,
            version: None,
            core_version: None,
            ui_version: None,
            device_family: None,
            model_identifier: None,
            caps: None,
            commands: None,
            remote_ip: None,
            silent: None,
            is_repair: false,
            ts: 0,
        };
        let (_, created1) = reg.request_pairing(req).await;
        assert!(created1);

        let req2 = PairingRequest {
            request_id: "pr-5b".into(),
            node_id: "n5".into(),
            display_name: None,
            platform: None,
            version: None,
            core_version: None,
            ui_version: None,
            device_family: None,
            model_identifier: None,
            caps: None,
            commands: None,
            remote_ip: None,
            silent: None,
            is_repair: false,
            ts: 0,
        };
        let (_, created2) = reg.request_pairing(req2).await;
        assert!(!created2); // Duplicate
    }

    #[test]
    fn node_entry_serde() {
        let node = NodeEntry {
            node_id: "n1".into(),
            display_name: Some("Phone".into()),
            platform: Some("ios".into()),
            version: Some("2.0".into()),
            core_version: None,
            ui_version: None,
            device_family: None,
            model_identifier: None,
            remote_ip: None,
            caps: vec!["exec".into()],
            commands: vec!["shell".into()],
            bins: vec!["rg".into(), "fd".into()],
            path_env: None,
            permissions: None,
            connected_at_ms: 1700000000000,
        };
        let json = serde_json::to_value(&node).unwrap();
        assert_eq!(json["nodeId"], "n1");
        assert_eq!(json["displayName"], "Phone");
        assert_eq!(json["bins"][0], "rg");
        assert_eq!(json["commands"][0], "shell");
    }
}
