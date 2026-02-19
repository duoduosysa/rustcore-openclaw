use serde::{Deserialize, Serialize};

/// WS frame types matching TypeScript protocol in
/// `src/gateway/protocol/schema/frames.ts`.

/// Request frame: client → server.
/// `{ type: "req", id: string, method: string, params?: unknown }`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestFrame {
    #[serde(rename = "type")]
    pub frame_type: String,
    pub id: String,
    pub method: String,
    pub params: Option<serde_json::Value>,
}

/// Response frame: server → client.
/// `{ type: "res", id: string, ok: boolean, payload?: unknown, error?: ErrorShape }`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponseFrame {
    #[serde(rename = "type")]
    pub frame_type: String,
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<crate::error::ErrorShape>,
}

impl ResponseFrame {
    pub fn success(id: &str, payload: serde_json::Value) -> Self {
        Self {
            frame_type: "res".to_string(),
            id: id.to_string(),
            ok: true,
            payload: Some(payload),
            error: None,
        }
    }

    pub fn error(id: &str, error: crate::error::ErrorShape) -> Self {
        Self {
            frame_type: "res".to_string(),
            id: id.to_string(),
            ok: false,
            payload: None,
            error: Some(error),
        }
    }
}

/// Event frame: server → client (unsolicited).
/// `{ type: "event", event: string, payload?: unknown }`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventFrame {
    #[serde(rename = "type")]
    pub frame_type: String,
    pub event: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
}

impl EventFrame {
    pub fn new(event: &str, payload: serde_json::Value) -> Self {
        Self {
            frame_type: "event".to_string(),
            event: event.to_string(),
            payload: Some(payload),
        }
    }
}

/// Gateway methods list — the methods supported by this gateway.
/// Matches TypeScript `BASE_METHODS` in `src/gateway/server-methods-list.ts`.
pub const GATEWAY_METHODS: &[&str] = &[
    "health",
    "chat.send",
    "chat.abort",
    "chat.history",
    "sessions.list",
    "sessions.preview",
    "sessions.resolve",
    "sessions.patch",
    "sessions.reset",
    "sessions.delete",
    "sessions.compact",
    "sessions.usage",
    "config.get",
    "config.set",
    "config.apply",
    "config.patch",
    "config.schema",
    "agents.list",
    "agents.create",
    "agents.update",
    "agents.delete",
    "models.list",
    "skills.status",
    "skills.bins",
    "cron.list",
    "cron.status",
    "cron.add",
    "cron.update",
    "cron.remove",
    "cron.run",
    "cron.runs",
    "exec.approvals.get",
    "exec.approvals.set",
    "exec.approval.request",
    "exec.approval.resolve",
    "connect.challenge",
    "channels.status",
    "channels.logout",
    "logs.tail",
    "usage.status",
    "usage.cost",
    "agents.files.list",
    "agents.files.get",
    "agents.files.set",
    "agents.identity.get",
    "tts.status",
    "tts.enable",
    "tts.disable",
    "tts.convert",
    "tts.setProvider",
    "tts.providers",
    "wizard.start",
    "wizard.next",
    "wizard.cancel",
    "wizard.status",
    "node.pair.request",
    "node.pair.list",
    "node.pair.approve",
    "node.pair.reject",
    "node.pair.verify",
    "node.rename",
    "node.list",
    "node.describe",
    "node.invoke",
    "node.invoke.result",
    "node.event",
    "device.pair.list",
    "device.pair.approve",
    "device.pair.reject",
    "device.token.rotate",
    "device.token.revoke",
    "talk.config",
    "talk.mode",
    "browser.request",
    "voicewake.get",
    "voicewake.set",
    "update.run",
    "send",
    "agent",
    "agent.wait",
    "wake",
    "last-heartbeat",
    "set-heartbeats",
    "system-presence",
    "system-event",
    "skills.install",
    "skills.update",
    "exec.approval.waitDecision",
    "exec.approvals.node.get",
    "exec.approvals.node.set",
    "sessions.resolve",
];

/// Gateway events list.
/// Matches TypeScript `GATEWAY_EVENTS` in `src/gateway/server-methods-list.ts`.
pub const GATEWAY_EVENTS: &[&str] = &[
    "connect.challenge",
    "agent",
    "chat",
    "presence",
    "tick",
    "talk.mode",
    "shutdown",
    "health",
    "heartbeat",
    "cron",
    "node.pair.requested",
    "node.pair.resolved",
    "node.invoke.request",
    "device.pair.requested",
    "device.pair.resolved",
    "voicewake.changed",
    "exec.approval.requested",
    "exec.approval.resolved",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_frame_serde() {
        let frame = RequestFrame {
            frame_type: "req".to_string(),
            id: "abc-123".to_string(),
            method: "chat.send".to_string(),
            params: Some(serde_json::json!({"message": "hello"})),
        };
        let json = serde_json::to_value(&frame).unwrap();
        assert_eq!(json["type"], "req");
        assert_eq!(json["method"], "chat.send");
        assert_eq!(json["params"]["message"], "hello");

        // Roundtrip
        let parsed: RequestFrame = serde_json::from_value(json).unwrap();
        assert_eq!(parsed.method, "chat.send");
    }

    #[test]
    fn response_frame_success() {
        let frame = ResponseFrame::success("req-1", serde_json::json!({"ok": true}));
        let json = serde_json::to_value(&frame).unwrap();
        assert_eq!(json["type"], "res");
        assert_eq!(json["ok"], true);
        assert_eq!(json["id"], "req-1");
        assert!(json.get("error").is_none());
    }

    #[test]
    fn response_frame_error() {
        let err = crate::error::error_shape(crate::error::ErrorCode::InvalidRequest, "bad params");
        let frame = ResponseFrame::error("req-2", err);
        let json = serde_json::to_value(&frame).unwrap();
        assert_eq!(json["ok"], false);
        assert_eq!(json["error"]["code"], "INVALID_REQUEST");
        assert_eq!(json["error"]["message"], "bad params");
    }

    #[test]
    fn event_frame_connect_challenge() {
        let frame = EventFrame::new(
            "connect.challenge",
            serde_json::json!({"nonce": "abc", "ts": 1234567890}),
        );
        let json = serde_json::to_value(&frame).unwrap();
        assert_eq!(json["type"], "event");
        assert_eq!(json["event"], "connect.challenge");
        assert_eq!(json["payload"]["nonce"], "abc");
    }

    #[test]
    fn gateway_methods_complete() {
        assert!(GATEWAY_METHODS.contains(&"chat.send"));
        assert!(GATEWAY_METHODS.contains(&"chat.abort"));
        assert!(GATEWAY_METHODS.contains(&"chat.history"));
        assert!(GATEWAY_METHODS.contains(&"health"));
        assert!(GATEWAY_METHODS.contains(&"sessions.list"));
        assert!(GATEWAY_METHODS.contains(&"sessions.compact"));
        assert!(GATEWAY_METHODS.contains(&"config.get"));
        assert!(GATEWAY_METHODS.contains(&"config.set"));
        assert!(GATEWAY_METHODS.contains(&"config.schema"));
        assert!(GATEWAY_METHODS.contains(&"agents.list"));
        assert!(GATEWAY_METHODS.contains(&"agents.delete"));
        assert!(GATEWAY_METHODS.contains(&"models.list"));
        assert!(GATEWAY_METHODS.contains(&"skills.status"));
        assert!(GATEWAY_METHODS.contains(&"cron.list"));
        assert!(GATEWAY_METHODS.contains(&"cron.runs"));
        assert!(GATEWAY_METHODS.contains(&"exec.approvals.get"));
        assert!(GATEWAY_METHODS.contains(&"exec.approval.request"));
        assert!(GATEWAY_METHODS.contains(&"channels.status"));
        assert!(GATEWAY_METHODS.contains(&"usage.status"));
        assert!(GATEWAY_METHODS.contains(&"agents.files.list"));
        assert!(GATEWAY_METHODS.contains(&"tts.status"));
        assert!(GATEWAY_METHODS.contains(&"tts.providers"));
        assert!(GATEWAY_METHODS.contains(&"wizard.start"));
        assert!(GATEWAY_METHODS.contains(&"wizard.status"));
        assert!(GATEWAY_METHODS.contains(&"node.pair.request"));
        assert!(GATEWAY_METHODS.contains(&"node.list"));
        assert!(GATEWAY_METHODS.contains(&"node.invoke"));
        assert!(GATEWAY_METHODS.contains(&"node.event"));
        assert!(GATEWAY_METHODS.contains(&"device.pair.list"));
        assert!(GATEWAY_METHODS.contains(&"device.token.revoke"));
        assert!(GATEWAY_METHODS.contains(&"talk.config"));
        assert!(GATEWAY_METHODS.contains(&"talk.mode"));
        assert!(GATEWAY_METHODS.contains(&"browser.request"));
        assert!(GATEWAY_METHODS.contains(&"voicewake.get"));
        assert!(GATEWAY_METHODS.contains(&"voicewake.set"));
        assert!(GATEWAY_METHODS.contains(&"update.run"));
        assert!(GATEWAY_METHODS.contains(&"send"));
        assert!(GATEWAY_METHODS.contains(&"agent"));
        assert!(GATEWAY_METHODS.contains(&"agent.wait"));
        assert!(GATEWAY_METHODS.contains(&"wake"));
        assert!(GATEWAY_METHODS.contains(&"last-heartbeat"));
        assert!(GATEWAY_METHODS.contains(&"system-presence"));
        assert!(GATEWAY_METHODS.contains(&"skills.install"));
        assert!(GATEWAY_METHODS.contains(&"exec.approval.waitDecision"));
        assert!(GATEWAY_METHODS.contains(&"sessions.resolve"));
        assert_eq!(GATEWAY_METHODS.len(), 91);
    }

    #[test]
    fn gateway_events_complete() {
        assert!(GATEWAY_EVENTS.contains(&"connect.challenge"));
        assert!(GATEWAY_EVENTS.contains(&"chat"));
        assert!(GATEWAY_EVENTS.contains(&"shutdown"));
        assert!(GATEWAY_EVENTS.contains(&"presence"));
        assert!(GATEWAY_EVENTS.contains(&"tick"));
        assert!(GATEWAY_EVENTS.contains(&"health"));
        assert!(GATEWAY_EVENTS.contains(&"heartbeat"));
        assert!(GATEWAY_EVENTS.contains(&"cron"));
        assert!(GATEWAY_EVENTS.contains(&"exec.approval.requested"));
        assert!(GATEWAY_EVENTS.contains(&"exec.approval.resolved"));
        assert_eq!(GATEWAY_EVENTS.len(), 18);
    }
}
