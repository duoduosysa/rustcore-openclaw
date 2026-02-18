use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

/// A connected node (mobile/desktop device).
/// Matches TypeScript `src/gateway/node-registry.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeEntry {
    pub node_id: String,
    pub display_name: Option<String>,
    pub platform: Option<String>,
    pub version: Option<String>,
    pub connected_at_ms: u64,
    pub capabilities: Vec<String>,
    pub bins: Vec<String>,
}

/// Pairing request state. Matches TypeScript `src/pairing/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingRequest {
    pub request_id: String,
    pub node_id: String,
    pub display_name: Option<String>,
    pub status: String, // "pending" | "approved" | "rejected"
    pub created_at_ms: u64,
}

/// Registry for connected nodes and pairing requests.
#[derive(Default, Clone)]
pub struct NodeRegistry {
    nodes: Arc<RwLock<HashMap<String, NodeEntry>>>,
    pairing_requests: Arc<RwLock<HashMap<String, PairingRequest>>>,
}

impl NodeRegistry {
    /// Register a connected node.
    pub async fn register(&self, node: NodeEntry) {
        self.nodes.write().await.insert(node.node_id.clone(), node);
    }

    /// Unregister a disconnected node.
    pub async fn unregister(&self, node_id: &str) {
        self.nodes.write().await.remove(node_id);
    }

    /// List all connected nodes.
    pub async fn list_nodes(&self) -> Vec<NodeEntry> {
        self.nodes.read().await.values().cloned().collect()
    }

    /// Get a node by ID.
    pub async fn get_node(&self, node_id: &str) -> Option<NodeEntry> {
        self.nodes.read().await.get(node_id).cloned()
    }

    /// Count connected nodes.
    pub async fn node_count(&self) -> usize {
        self.nodes.read().await.len()
    }

    // --- Pairing ---

    /// Submit a pairing request.
    pub async fn submit_pairing_request(&self, request: PairingRequest) {
        self.pairing_requests.write().await.insert(request.request_id.clone(), request);
    }

    /// List pending pairing requests.
    pub async fn list_pairing_requests(&self) -> Vec<PairingRequest> {
        self.pairing_requests.read().await.values()
            .filter(|r| r.status == "pending")
            .cloned().collect()
    }

    /// Approve a pairing request.
    pub async fn approve_pairing(&self, request_id: &str) -> bool {
        let mut map = self.pairing_requests.write().await;
        if let Some(req) = map.get_mut(request_id) {
            req.status = "approved".to_string();
            true
        } else {
            false
        }
    }

    /// Reject a pairing request.
    pub async fn reject_pairing(&self, request_id: &str) -> bool {
        let mut map = self.pairing_requests.write().await;
        if let Some(req) = map.get_mut(request_id) {
            req.status = "rejected".to_string();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now_ms() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
    }

    #[tokio::test]
    async fn register_and_list_nodes() {
        let reg = NodeRegistry::default();
        reg.register(NodeEntry {
            node_id: "phone-1".into(), display_name: Some("iPhone".into()),
            platform: Some("ios".into()), version: Some("1.0".into()),
            connected_at_ms: now_ms(), capabilities: vec!["exec".into()], bins: vec![],
        }).await;
        assert_eq!(reg.node_count().await, 1);
        assert_eq!(reg.list_nodes().await[0].node_id, "phone-1");
    }

    #[tokio::test]
    async fn unregister_node() {
        let reg = NodeRegistry::default();
        reg.register(NodeEntry {
            node_id: "n1".into(), display_name: None, platform: None,
            version: None, connected_at_ms: 0, capabilities: vec![], bins: vec![],
        }).await;
        reg.unregister("n1").await;
        assert_eq!(reg.node_count().await, 0);
    }

    #[tokio::test]
    async fn pairing_flow() {
        let reg = NodeRegistry::default();
        reg.submit_pairing_request(PairingRequest {
            request_id: "pr-1".into(), node_id: "phone-2".into(),
            display_name: Some("Android".into()), status: "pending".into(),
            created_at_ms: now_ms(),
        }).await;

        let pending = reg.list_pairing_requests().await;
        assert_eq!(pending.len(), 1);

        assert!(reg.approve_pairing("pr-1").await);
        let pending = reg.list_pairing_requests().await;
        assert_eq!(pending.len(), 0); // No longer pending
    }

    #[tokio::test]
    async fn reject_pairing() {
        let reg = NodeRegistry::default();
        reg.submit_pairing_request(PairingRequest {
            request_id: "pr-2".into(), node_id: "n".into(),
            display_name: None, status: "pending".into(), created_at_ms: 0,
        }).await;
        assert!(reg.reject_pairing("pr-2").await);
        assert!(reg.list_pairing_requests().await.is_empty());
    }

    #[test]
    fn node_entry_serde() {
        let node = NodeEntry {
            node_id: "n1".into(), display_name: Some("Phone".into()),
            platform: Some("ios".into()), version: Some("2.0".into()),
            connected_at_ms: 1700000000000, capabilities: vec!["exec".into()],
            bins: vec!["rg".into(), "fd".into()],
        };
        let json = serde_json::to_value(&node).unwrap();
        assert_eq!(json["nodeId"], "n1");
        assert_eq!(json["displayName"], "Phone");
        assert_eq!(json["bins"][0], "rg");
    }
}
