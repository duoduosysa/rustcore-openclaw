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
/// MVP subset for Phase 1.
pub const GATEWAY_METHODS: &[&str] = &[
    "health",
    "chat.send",
    "chat.abort",
    "chat.history",
];

/// Gateway events list.
/// Matches TypeScript `GATEWAY_EVENTS` in `src/gateway/server-methods-list.ts`.
/// MVP subset for Phase 1.
pub const GATEWAY_EVENTS: &[&str] = &[
    "connect.challenge",
    "agent",
    "chat",
    "shutdown",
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
        let err = crate::error::error_shape(
            crate::error::ErrorCode::InvalidRequest,
            "bad params",
        );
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
    fn gateway_methods_include_chat() {
        assert!(GATEWAY_METHODS.contains(&"chat.send"));
        assert!(GATEWAY_METHODS.contains(&"chat.abort"));
        assert!(GATEWAY_METHODS.contains(&"chat.history"));
        assert!(GATEWAY_METHODS.contains(&"health"));
    }

    #[test]
    fn gateway_events_include_connect_challenge() {
        assert!(GATEWAY_EVENTS.contains(&"connect.challenge"));
        assert!(GATEWAY_EVENTS.contains(&"chat"));
        assert!(GATEWAY_EVENTS.contains(&"shutdown"));
    }
}
