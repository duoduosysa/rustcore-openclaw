//! RPC method authorization — scope-based access control.
//! Matches TypeScript `authorizeGatewayMethod()` in `src/gateway/server-methods.ts`.

use std::collections::HashSet;
use std::sync::LazyLock;

use crate::error::{ErrorCode, ErrorShape, error_shape};

// ── Scope constants ──

pub const ADMIN_SCOPE: &str = "operator.admin";
pub const READ_SCOPE: &str = "operator.read";
pub const WRITE_SCOPE: &str = "operator.write";
pub const APPROVALS_SCOPE: &str = "operator.approvals";
pub const PAIRING_SCOPE: &str = "operator.pairing";

// ── Method sets ──

static APPROVAL_METHODS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    HashSet::from([
        "exec.approval.request",
        "exec.approval.waitDecision",
        "exec.approval.resolve",
    ])
});

static NODE_ROLE_METHODS: LazyLock<HashSet<&str>> =
    LazyLock::new(|| HashSet::from(["node.invoke.result", "node.event", "skills.bins"]));

static PAIRING_METHODS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    HashSet::from([
        "node.pair.request",
        "node.pair.list",
        "node.pair.approve",
        "node.pair.reject",
        "node.pair.verify",
        "device.pair.list",
        "device.pair.approve",
        "device.pair.reject",
        "device.token.rotate",
        "device.token.revoke",
        "node.rename",
    ])
});

static READ_METHODS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    HashSet::from([
        "health",
        "logs.tail",
        "channels.status",
        "status",
        "usage.status",
        "usage.cost",
        "tts.status",
        "tts.providers",
        "models.list",
        "agents.list",
        "agent.identity.get",
        "skills.status",
        "voicewake.get",
        "sessions.list",
        "sessions.preview",
        "cron.list",
        "cron.status",
        "cron.runs",
        "system-presence",
        "last-heartbeat",
        "node.list",
        "node.describe",
        "chat.history",
        "config.get",
        "talk.config",
    ])
});

static WRITE_METHODS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    HashSet::from([
        "send",
        "agent",
        "agent.wait",
        "wake",
        "talk.mode",
        "tts.enable",
        "tts.disable",
        "tts.convert",
        "tts.setProvider",
        "voicewake.set",
        "node.invoke",
        "chat.send",
        "chat.abort",
        "browser.request",
    ])
});

const ADMIN_METHOD_PREFIXES: &[&str] = &["exec.approvals."];

/// Methods that require admin scope if not in any other set.
fn is_admin_only_method(method: &str) -> bool {
    method.starts_with("config.")
        || method.starts_with("wizard.")
        || method.starts_with("update.")
        || method == "channels.logout"
        || method == "agents.create"
        || method == "agents.update"
        || method == "agents.delete"
        || method == "skills.install"
        || method == "skills.update"
        || method == "cron.add"
        || method == "cron.update"
        || method == "cron.remove"
        || method == "cron.run"
        || method == "sessions.patch"
        || method == "sessions.reset"
        || method == "sessions.delete"
        || method == "sessions.compact"
}

/// Connected client info for authorization.
#[derive(Debug, Clone)]
pub struct ClientConnect {
    pub role: String,
    pub scopes: Vec<String>,
}

impl Default for ClientConnect {
    fn default() -> Self {
        Self {
            role: "operator".to_string(),
            scopes: vec![ADMIN_SCOPE.to_string()],
        }
    }
}

/// Authorize a Gateway RPC method call.
/// Returns `None` if authorized, or `Some(error_json)` if rejected.
///
/// Matches TypeScript `authorizeGatewayMethod()` exactly.
pub fn authorize_method(method: &str, client: &ClientConnect) -> Option<ErrorShape> {
    let role = &client.role;
    let scopes = &client.scopes;

    // Node-role methods: only accessible by "node" role
    if NODE_ROLE_METHODS.contains(method) {
        if role == "node" {
            return None; // Allowed
        }
        return Some(error_shape(
            ErrorCode::InvalidRequest,
            &format!("unauthorized role: {role}"),
        ));
    }

    // Non-operator, non-node roles are rejected
    if role == "node" || role != "operator" {
        return Some(error_shape(
            ErrorCode::InvalidRequest,
            &format!("unauthorized role: {role}"),
        ));
    }

    // Admin scope bypasses all checks
    if scopes.iter().any(|s| s == ADMIN_SCOPE) {
        return None;
    }

    // Approval methods require approvals scope
    if APPROVAL_METHODS.contains(method) {
        if !scopes.iter().any(|s| s == APPROVALS_SCOPE) {
            return Some(error_shape(
                ErrorCode::InvalidRequest,
                "missing scope: operator.approvals",
            ));
        }
        return None;
    }

    // Pairing methods require pairing scope
    if PAIRING_METHODS.contains(method) {
        if !scopes.iter().any(|s| s == PAIRING_SCOPE) {
            return Some(error_shape(
                ErrorCode::InvalidRequest,
                "missing scope: operator.pairing",
            ));
        }
        return None;
    }

    // Read methods require read or write scope
    if READ_METHODS.contains(method) {
        if !scopes.iter().any(|s| s == READ_SCOPE || s == WRITE_SCOPE) {
            return Some(error_shape(
                ErrorCode::InvalidRequest,
                "missing scope: operator.read",
            ));
        }
        return None;
    }

    // Write methods require write scope
    if WRITE_METHODS.contains(method) {
        if !scopes.iter().any(|s| s == WRITE_SCOPE) {
            return Some(error_shape(
                ErrorCode::InvalidRequest,
                "missing scope: operator.write",
            ));
        }
        return None;
    }

    // Admin prefix methods
    if ADMIN_METHOD_PREFIXES.iter().any(|p| method.starts_with(p)) {
        return Some(error_shape(
            ErrorCode::InvalidRequest,
            "missing scope: operator.admin",
        ));
    }

    // Known admin-only methods
    if is_admin_only_method(method) {
        return Some(error_shape(
            ErrorCode::InvalidRequest,
            "missing scope: operator.admin",
        ));
    }

    // Default: require admin scope for unknown methods
    Some(error_shape(
        ErrorCode::InvalidRequest,
        "missing scope: operator.admin",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admin_client() -> ClientConnect {
        ClientConnect {
            role: "operator".into(),
            scopes: vec![ADMIN_SCOPE.into()],
        }
    }

    fn read_client() -> ClientConnect {
        ClientConnect {
            role: "operator".into(),
            scopes: vec![READ_SCOPE.into()],
        }
    }

    fn write_client() -> ClientConnect {
        ClientConnect {
            role: "operator".into(),
            scopes: vec![WRITE_SCOPE.into()],
        }
    }

    fn approvals_client() -> ClientConnect {
        ClientConnect {
            role: "operator".into(),
            scopes: vec![APPROVALS_SCOPE.into()],
        }
    }

    fn pairing_client() -> ClientConnect {
        ClientConnect {
            role: "operator".into(),
            scopes: vec![PAIRING_SCOPE.into()],
        }
    }

    fn node_client() -> ClientConnect {
        ClientConnect {
            role: "node".into(),
            scopes: vec![],
        }
    }

    fn no_scope_client() -> ClientConnect {
        ClientConnect {
            role: "operator".into(),
            scopes: vec![],
        }
    }

    #[test]
    fn admin_bypasses_all() {
        let c = admin_client();
        assert!(authorize_method("health", &c).is_none());
        assert!(authorize_method("chat.send", &c).is_none());
        assert!(authorize_method("config.set", &c).is_none());
        assert!(authorize_method("exec.approvals.get", &c).is_none());
        assert!(authorize_method("node.pair.list", &c).is_none());
        assert!(authorize_method("unknown.method", &c).is_none());
    }

    #[test]
    fn read_scope() {
        let c = read_client();
        assert!(authorize_method("health", &c).is_none());
        assert!(authorize_method("models.list", &c).is_none());
        assert!(authorize_method("sessions.list", &c).is_none());
        assert!(authorize_method("chat.history", &c).is_none());

        // Read cannot write
        assert!(authorize_method("chat.send", &c).is_some());
        // Read cannot admin
        assert!(authorize_method("config.set", &c).is_some());
    }

    #[test]
    fn write_scope() {
        let c = write_client();
        assert!(authorize_method("chat.send", &c).is_none());
        assert!(authorize_method("chat.abort", &c).is_none());
        // Write also grants read
        assert!(authorize_method("health", &c).is_none());
        assert!(authorize_method("models.list", &c).is_none());

        // Write cannot admin
        assert!(authorize_method("config.set", &c).is_some());
    }

    #[test]
    fn approvals_scope() {
        let c = approvals_client();
        assert!(authorize_method("exec.approval.request", &c).is_none());
        assert!(authorize_method("exec.approval.resolve", &c).is_none());

        // Cannot read/write
        assert!(authorize_method("health", &c).is_some());
        assert!(authorize_method("chat.send", &c).is_some());
    }

    #[test]
    fn pairing_scope() {
        let c = pairing_client();
        assert!(authorize_method("node.pair.list", &c).is_none());
        assert!(authorize_method("device.pair.approve", &c).is_none());

        // Cannot read/write
        assert!(authorize_method("health", &c).is_some());
    }

    #[test]
    fn node_role() {
        let c = node_client();
        assert!(authorize_method("node.invoke.result", &c).is_none());
        assert!(authorize_method("skills.bins", &c).is_none());

        // Node cannot use operator methods
        assert!(authorize_method("health", &c).is_some());
        assert!(authorize_method("chat.send", &c).is_some());
    }

    #[test]
    fn no_scopes_rejects_everything() {
        let c = no_scope_client();
        assert!(authorize_method("health", &c).is_some());
        assert!(authorize_method("chat.send", &c).is_some());
        assert!(authorize_method("config.set", &c).is_some());
    }

    #[test]
    fn admin_only_methods() {
        let c = read_client();
        assert!(authorize_method("config.set", &c).is_some());
        assert!(authorize_method("config.schema", &c).is_some());
        assert!(authorize_method("agents.create", &c).is_some());
        assert!(authorize_method("cron.add", &c).is_some());
        assert!(authorize_method("sessions.delete", &c).is_some());
    }

    #[test]
    fn default_client_is_admin() {
        let c = ClientConnect::default();
        assert_eq!(c.role, "operator");
        assert!(c.scopes.contains(&ADMIN_SCOPE.to_string()));
        assert!(authorize_method("config.set", &c).is_none());
    }
}
