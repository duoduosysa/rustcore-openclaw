use std::fmt;

use serde::{Deserialize, Serialize};

/// Gateway error codes matching TypeScript `ErrorCodes` in
/// `src/gateway/protocol/schema/error-codes.ts`.
///
/// These are the exact string values used in the WS protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    #[serde(rename = "NOT_LINKED")]
    NotLinked,
    #[serde(rename = "NOT_PAIRED")]
    NotPaired,
    #[serde(rename = "AGENT_TIMEOUT")]
    AgentTimeout,
    #[serde(rename = "INVALID_REQUEST")]
    InvalidRequest,
    #[serde(rename = "UNAVAILABLE")]
    Unavailable,
    #[serde(rename = "NOT_FOUND")]
    NotFound,
    #[serde(rename = "TIMEOUT")]
    Timeout,
    #[serde(rename = "RATE_LIMITED")]
    RateLimited,
    #[serde(rename = "UNAUTHORIZED")]
    Unauthorized,
    #[serde(rename = "PAIRING_REQUIRED")]
    PairingRequired,
    #[serde(rename = "DEVICE_REVOKED")]
    DeviceRevoked,
}

impl ErrorCode {
    /// Return the protocol string exactly matching TypeScript ErrorCodes values.
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::NotLinked => "NOT_LINKED",
            ErrorCode::NotPaired => "NOT_PAIRED",
            ErrorCode::AgentTimeout => "AGENT_TIMEOUT",
            ErrorCode::InvalidRequest => "INVALID_REQUEST",
            ErrorCode::Unavailable => "UNAVAILABLE",
            ErrorCode::NotFound => "NOT_FOUND",
            ErrorCode::Timeout => "TIMEOUT",
            ErrorCode::RateLimited => "RATE_LIMITED",
            ErrorCode::Unauthorized => "UNAUTHORIZED",
            ErrorCode::PairingRequired => "PAIRING_REQUIRED",
            ErrorCode::DeviceRevoked => "DEVICE_REVOKED",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Error shape matching TypeScript `ErrorShape` in
/// `src/gateway/protocol/schema/frames.ts` (ErrorShapeSchema).
///
/// Sent in WS response frames when `ok: false`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorShape {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retryable: Option<bool>,
    #[serde(rename = "retryAfterMs", skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

/// Create an ErrorShape, matching TypeScript `errorShape()` function in
/// `src/gateway/protocol/schema/error-codes.ts`.
pub fn error_shape(code: ErrorCode, message: &str) -> ErrorShape {
    ErrorShape {
        code: code.as_str().to_string(),
        message: message.to_string(),
        details: None,
        retryable: None,
        retry_after_ms: None,
    }
}

/// Create an ErrorShape with optional details.
pub fn error_shape_with_details(
    code: ErrorCode,
    message: &str,
    details: serde_json::Value,
) -> ErrorShape {
    ErrorShape {
        code: code.as_str().to_string(),
        message: message.to_string(),
        details: Some(details),
        retryable: None,
        retry_after_ms: None,
    }
}

/// Top-level gateway error type for internal use.
#[derive(Debug)]
pub enum GatewayError {
    Config(String),
    Auth(String),
    WebSocket(String),
    Llm(String),
    Session(String),
    Protocol(ErrorShape),
    Internal(String),
    Io(std::io::Error),
}

impl fmt::Display for GatewayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GatewayError::Config(msg) => write!(f, "config error: {msg}"),
            GatewayError::Auth(msg) => write!(f, "auth error: {msg}"),
            GatewayError::WebSocket(msg) => write!(f, "websocket error: {msg}"),
            GatewayError::Llm(msg) => write!(f, "llm error: {msg}"),
            GatewayError::Session(msg) => write!(f, "session error: {msg}"),
            GatewayError::Protocol(shape) => {
                write!(f, "protocol error: {} {}", shape.code, shape.message)
            }
            GatewayError::Internal(msg) => write!(f, "internal error: {msg}"),
            GatewayError::Io(err) => write!(f, "io error: {err}"),
        }
    }
}

impl std::error::Error for GatewayError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            GatewayError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for GatewayError {
    fn from(err: std::io::Error) -> Self {
        GatewayError::Io(err)
    }
}

/// Convenience Result alias for gateway operations.
pub type Result<T> = std::result::Result<T, GatewayError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_match_typescript() {
        assert_eq!(ErrorCode::NotLinked.as_str(), "NOT_LINKED");
        assert_eq!(ErrorCode::NotPaired.as_str(), "NOT_PAIRED");
        assert_eq!(ErrorCode::AgentTimeout.as_str(), "AGENT_TIMEOUT");
        assert_eq!(ErrorCode::InvalidRequest.as_str(), "INVALID_REQUEST");
        assert_eq!(ErrorCode::Unavailable.as_str(), "UNAVAILABLE");
        assert_eq!(ErrorCode::NotFound.as_str(), "NOT_FOUND");
        assert_eq!(ErrorCode::Timeout.as_str(), "TIMEOUT");
        assert_eq!(ErrorCode::RateLimited.as_str(), "RATE_LIMITED");
        assert_eq!(ErrorCode::Unauthorized.as_str(), "UNAUTHORIZED");
        assert_eq!(ErrorCode::PairingRequired.as_str(), "PAIRING_REQUIRED");
        assert_eq!(ErrorCode::DeviceRevoked.as_str(), "DEVICE_REVOKED");
    }

    #[test]
    fn error_shape_serializes_correctly() {
        let shape = error_shape(ErrorCode::InvalidRequest, "bad params");
        let json = serde_json::to_value(&shape).unwrap();
        assert_eq!(json["code"], "INVALID_REQUEST");
        assert_eq!(json["message"], "bad params");
        assert!(json.get("details").is_none());
        assert!(json.get("retryable").is_none());
        assert!(json.get("retryAfterMs").is_none());
    }

    #[test]
    fn error_shape_with_details_serializes() {
        let shape = error_shape_with_details(
            ErrorCode::InvalidRequest,
            "protocol mismatch",
            serde_json::json!({"expectedProtocol": 3}),
        );
        let json = serde_json::to_value(&shape).unwrap();
        assert_eq!(json["code"], "INVALID_REQUEST");
        assert_eq!(json["message"], "protocol mismatch");
        assert_eq!(json["details"]["expectedProtocol"], 3);
    }

    #[test]
    fn error_code_serde_roundtrip() {
        let code = ErrorCode::AgentTimeout;
        let json_str = serde_json::to_string(&code).unwrap();
        assert_eq!(json_str, "\"AGENT_TIMEOUT\"");
        let parsed: ErrorCode = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed, ErrorCode::AgentTimeout);
    }

    #[test]
    fn gateway_error_display() {
        let err = GatewayError::Config("missing token".into());
        assert_eq!(err.to_string(), "config error: missing token");

        let err = GatewayError::Protocol(error_shape(ErrorCode::Unavailable, "model down"));
        assert_eq!(err.to_string(), "protocol error: UNAVAILABLE model down");
    }

    #[test]
    fn gateway_error_is_error_trait() {
        let err: Box<dyn std::error::Error> = Box::new(GatewayError::Internal("test".into()));
        assert!(err.to_string().contains("internal error"));
    }
}
