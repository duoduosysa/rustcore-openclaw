//! Device pairing and token management subsystem.
//! Matches TypeScript `src/infra/device-pairing.ts` + `src/gateway/server-methods/devices.ts`.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn new_token() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Pending device pairing request. Matches TS `DevicePairingPendingRequest`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicePairingRequest {
    pub request_id: String,
    pub device_id: String,
    pub public_key: String,
    pub display_name: Option<String>,
    pub platform: Option<String>,
    pub client_id: Option<String>,
    pub client_mode: Option<String>,
    pub role: Option<String>,
    pub roles: Option<Vec<String>>,
    pub scopes: Option<Vec<String>>,
    pub remote_ip: Option<String>,
    pub silent: Option<bool>,
    pub is_repair: Option<bool>,
    pub ts: u64,
}

/// A device auth token. Matches TS `DeviceAuthToken`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceAuthToken {
    pub token: String,
    pub role: String,
    pub scopes: Vec<String>,
    pub created_at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotated_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revoked_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at_ms: Option<u64>,
}

/// Token summary (redacted — no raw token). Matches TS `DeviceAuthTokenSummary`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceAuthTokenSummary {
    pub role: String,
    pub scopes: Vec<String>,
    pub created_at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotated_at_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revoked_at_ms: Option<u64>,
}

/// Paired device. Matches TS `PairedDevice`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedDevice {
    pub device_id: String,
    pub public_key: String,
    pub display_name: Option<String>,
    pub platform: Option<String>,
    pub client_id: Option<String>,
    pub client_mode: Option<String>,
    pub role: Option<String>,
    pub roles: Option<Vec<String>>,
    pub scopes: Option<Vec<String>>,
    pub remote_ip: Option<String>,
    pub tokens: HashMap<String, DeviceAuthToken>,
    pub created_at_ms: u64,
    pub approved_at_ms: u64,
}

/// Redacted paired device (tokens summarized). For API responses.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactedPairedDevice {
    pub device_id: String,
    pub display_name: Option<String>,
    pub platform: Option<String>,
    pub role: Option<String>,
    pub roles: Option<Vec<String>>,
    pub scopes: Option<Vec<String>>,
    pub tokens: Vec<DeviceAuthTokenSummary>,
    pub created_at_ms: u64,
    pub approved_at_ms: u64,
}

fn redact_device(device: &PairedDevice) -> RedactedPairedDevice {
    let tokens: Vec<DeviceAuthTokenSummary> = device
        .tokens
        .values()
        .map(|t| DeviceAuthTokenSummary {
            role: t.role.clone(),
            scopes: t.scopes.clone(),
            created_at_ms: t.created_at_ms,
            rotated_at_ms: t.rotated_at_ms,
            revoked_at_ms: t.revoked_at_ms,
        })
        .collect();
    RedactedPairedDevice {
        device_id: device.device_id.clone(),
        display_name: device.display_name.clone(),
        platform: device.platform.clone(),
        role: device.role.clone(),
        roles: device.roles.clone(),
        scopes: device.scopes.clone(),
        tokens,
        created_at_ms: device.created_at_ms,
        approved_at_ms: device.approved_at_ms,
    }
}

/// Device pairing registry. Matches TS device-pairing state.
#[derive(Default, Clone)]
pub struct DeviceRegistry {
    pending: Arc<RwLock<HashMap<String, DevicePairingRequest>>>,
    paired: Arc<RwLock<HashMap<String, PairedDevice>>>,
}

impl DeviceRegistry {
    /// List pending + paired. Matches TS `listDevicePairing`.
    pub async fn list(&self) -> (Vec<DevicePairingRequest>, Vec<RedactedPairedDevice>) {
        let pending: Vec<DevicePairingRequest> =
            self.pending.read().await.values().cloned().collect();
        let paired: Vec<RedactedPairedDevice> = self
            .paired
            .read()
            .await
            .values()
            .map(|d| redact_device(d))
            .collect();
        (pending, paired)
    }

    /// Approve a pairing request. Matches TS `approveDevicePairing`.
    pub async fn approve(&self, request_id: &str) -> Option<(String, RedactedPairedDevice)> {
        let mut pending_map = self.pending.write().await;
        let req = pending_map.remove(request_id)?;
        let now = now_ms();
        let mut paired_map = self.paired.write().await;
        let existing = paired_map.get(&req.device_id);

        let mut tokens = existing
            .map(|e| e.tokens.clone())
            .unwrap_or_default();

        if let Some(ref role) = req.role {
            let role = role.trim().to_string();
            if !role.is_empty() {
                let scopes = req.scopes.clone().unwrap_or_default();
                let existing_token = tokens.get(&role);
                tokens.insert(
                    role.clone(),
                    DeviceAuthToken {
                        token: new_token(),
                        role: role.clone(),
                        scopes,
                        created_at_ms: existing_token
                            .map(|t| t.created_at_ms)
                            .unwrap_or(now),
                        rotated_at_ms: if existing_token.is_some() {
                            Some(now)
                        } else {
                            None
                        },
                        revoked_at_ms: None,
                        last_used_at_ms: existing_token.and_then(|t| t.last_used_at_ms),
                    },
                );
            }
        }

        let device = PairedDevice {
            device_id: req.device_id.clone(),
            public_key: req.public_key,
            display_name: req.display_name,
            platform: req.platform,
            client_id: req.client_id,
            client_mode: req.client_mode,
            role: req.role,
            roles: req.roles,
            scopes: req.scopes,
            remote_ip: req.remote_ip,
            tokens,
            created_at_ms: existing.map(|e| e.created_at_ms).unwrap_or(now),
            approved_at_ms: now,
        };
        let redacted = redact_device(&device);
        paired_map.insert(device.device_id.clone(), device);
        Some((request_id.to_string(), redacted))
    }

    /// Reject a pairing request. Matches TS `rejectDevicePairing`.
    pub async fn reject(&self, request_id: &str) -> Option<(String, String)> {
        let mut map = self.pending.write().await;
        let req = map.remove(request_id)?;
        Some((request_id.to_string(), req.device_id))
    }

    /// Rotate a device token. Matches TS `rotateDeviceToken`.
    pub async fn rotate_token(
        &self,
        device_id: &str,
        role: &str,
        scopes: Option<Vec<String>>,
    ) -> Option<DeviceAuthToken> {
        let mut map = self.paired.write().await;
        let device = map.get_mut(device_id)?;
        let now = now_ms();
        let existing = device.tokens.get(role);
        let new_scopes = scopes.unwrap_or_else(|| {
            existing.map(|t| t.scopes.clone()).unwrap_or_default()
        });
        let token = DeviceAuthToken {
            token: new_token(),
            role: role.to_string(),
            scopes: new_scopes,
            created_at_ms: existing.map(|t| t.created_at_ms).unwrap_or(now),
            rotated_at_ms: Some(now),
            revoked_at_ms: None,
            last_used_at_ms: existing.and_then(|t| t.last_used_at_ms),
        };
        device.tokens.insert(role.to_string(), token.clone());
        Some(token)
    }

    /// Revoke a device token. Matches TS `revokeDeviceToken`.
    pub async fn revoke_token(
        &self,
        device_id: &str,
        role: &str,
    ) -> Option<DeviceAuthToken> {
        let mut map = self.paired.write().await;
        let device = map.get_mut(device_id)?;
        let token = device.tokens.get_mut(role)?;
        token.revoked_at_ms = Some(now_ms());
        Some(token.clone())
    }

    /// Submit a pairing request (used by connect flow).
    pub async fn request_pairing(&self, req: DevicePairingRequest) -> (DevicePairingRequest, bool) {
        let mut map = self.pending.write().await;
        for existing in map.values() {
            if existing.device_id == req.device_id {
                return (existing.clone(), false);
            }
        }
        map.insert(req.request_id.clone(), req.clone());
        (req, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn device_pairing_flow() {
        let reg = DeviceRegistry::default();

        let req = DevicePairingRequest {
            request_id: "dr-1".into(),
            device_id: "dev-1".into(),
            public_key: "pk-1".into(),
            display_name: Some("My Phone".into()),
            platform: Some("ios".into()),
            client_id: None,
            client_mode: None,
            role: Some("operator".into()),
            roles: None,
            scopes: Some(vec!["operator.admin".into()]),
            remote_ip: None,
            silent: None,
            is_repair: None,
            ts: now_ms(),
        };
        let (_, created) = reg.request_pairing(req).await;
        assert!(created);

        let (pending, _) = reg.list().await;
        assert_eq!(pending.len(), 1);

        let (rid, device) = reg.approve("dr-1").await.unwrap();
        assert_eq!(rid, "dr-1");
        assert_eq!(device.device_id, "dev-1");
        assert!(!device.tokens.is_empty());

        let (pending, paired) = reg.list().await;
        assert_eq!(pending.len(), 0);
        assert_eq!(paired.len(), 1);
    }

    #[tokio::test]
    async fn reject_device() {
        let reg = DeviceRegistry::default();
        let req = DevicePairingRequest {
            request_id: "dr-2".into(),
            device_id: "dev-2".into(),
            public_key: "pk".into(),
            display_name: None,
            platform: None,
            client_id: None,
            client_mode: None,
            role: None,
            roles: None,
            scopes: None,
            remote_ip: None,
            silent: None,
            is_repair: None,
            ts: 0,
        };
        reg.request_pairing(req).await;
        let result = reg.reject("dr-2").await;
        assert!(result.is_some());
        let (pending, _) = reg.list().await;
        assert!(pending.is_empty());
    }

    #[tokio::test]
    async fn rotate_and_revoke_token() {
        let reg = DeviceRegistry::default();
        let req = DevicePairingRequest {
            request_id: "dr-3".into(),
            device_id: "dev-3".into(),
            public_key: "pk".into(),
            display_name: None,
            platform: None,
            client_id: None,
            client_mode: None,
            role: Some("node".into()),
            roles: None,
            scopes: Some(vec!["exec".into()]),
            remote_ip: None,
            silent: None,
            is_repair: None,
            ts: 0,
        };
        reg.request_pairing(req).await;
        reg.approve("dr-3").await;

        // Rotate
        let rotated = reg.rotate_token("dev-3", "node", None).await;
        assert!(rotated.is_some());
        let t = rotated.unwrap();
        assert_eq!(t.role, "node");
        assert!(t.rotated_at_ms.is_some());

        // Revoke
        let revoked = reg.revoke_token("dev-3", "node").await;
        assert!(revoked.is_some());
        assert!(revoked.unwrap().revoked_at_ms.is_some());

        // Unknown device
        assert!(reg.rotate_token("unknown", "node", None).await.is_none());
        assert!(reg.revoke_token("unknown", "node").await.is_none());
    }
}
