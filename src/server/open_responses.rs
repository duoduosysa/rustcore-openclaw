//! OpenResponses HTTP API stub.
//! Matches TypeScript `src/gateway/openresponses-http.ts` + `src/gateway/open-responses.schema.ts`.
//!
//! Implements `POST /v1/responses` — the OpenAI-compatible Responses API.
//! Currently a stub that validates requests and returns a minimal response.

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::server::auth::ResolvedGatewayAuth;

/// OpenResponses request body. Matches TS `CreateResponseBody`.
#[derive(Debug, Deserialize)]
pub struct CreateResponseBody {
    pub model: String,
    pub input: Value,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub tools: Option<Vec<Value>>,
    #[serde(default)]
    pub tool_choice: Option<Value>,
    #[serde(default)]
    pub stream: Option<bool>,
    #[serde(default)]
    pub max_output_tokens: Option<u64>,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub temperature: Option<f64>,
    #[serde(default)]
    pub top_p: Option<f64>,
}

/// Usage stats. Matches TS `Usage`.
#[derive(Debug, Clone, Serialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
}

/// Response resource. Matches TS `ResponseResource`.
#[derive(Debug, Clone, Serialize)]
pub struct ResponseResource {
    pub id: String,
    pub object: String,
    pub created_at: u64,
    pub status: String,
    pub model: String,
    pub output: Vec<Value>,
    pub usage: Usage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

/// Handle `POST /v1/responses`.
/// Matches TS `handleOpenResponsesHttpRequest`.
pub async fn handle_open_responses(
    method: Method,
    headers: HeaderMap,
    State(auth): State<ResolvedGatewayAuth>,
    body: Option<Json<CreateResponseBody>>,
) -> Response {
    // Method check
    if method != Method::POST {
        return (StatusCode::METHOD_NOT_ALLOWED, Json(json!({"error": {"message": "Method not allowed", "type": "invalid_request_error"}}))).into_response();
    }

    // Auth check
    let auth_header = headers.get("authorization").and_then(|v| v.to_str().ok());
    if !check_auth(&auth, auth_header) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": {"message": "Unauthorized", "type": "authentication_error"}})),
        )
            .into_response();
    }

    let body = match body {
        Some(Json(b)) => b,
        None => {
            return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": "Invalid request body", "type": "invalid_request_error"}}))).into_response();
        }
    };

    // Validate: model required
    if body.model.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": {"message": "model: Required", "type": "invalid_request_error"}})),
        )
            .into_response();
    }

    // Validate: must have user message in input
    let has_user_message = match &body.input {
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(items) => items.iter().any(|item| {
            item.get("type").and_then(|v| v.as_str()) == Some("message")
                && item.get("role").and_then(|v| v.as_str()) == Some("user")
        }),
        _ => false,
    };

    if !has_user_message {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": {"message": "Missing user message in `input`.", "type": "invalid_request_error"}}))).into_response();
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let response_id = format!("resp_{}", uuid::Uuid::new_v4());
    let output_item_id = format!("msg_{}", uuid::Uuid::new_v4());

    let stream = body.stream.unwrap_or(false);

    if stream {
        // SSE streaming stub
        let response_resource = json!({
            "id": response_id,
            "object": "response",
            "created_at": now,
            "status": "completed",
            "model": body.model,
            "output": [{
                "type": "message",
                "id": output_item_id,
                "role": "assistant",
                "content": [{"type": "output_text", "text": "OpenResponses streaming not yet implemented in Rust gateway."}],
                "status": "completed",
            }],
            "usage": {"input_tokens": 0, "output_tokens": 0, "total_tokens": 0},
        });

        let mut events = String::new();
        events.push_str(&format!(
            "event: response.created\ndata: {}\n\n",
            json!({"type": "response.created", "response": response_resource})
        ));
        events.push_str(&format!(
            "event: response.completed\ndata: {}\n\n",
            json!({"type": "response.completed", "response": response_resource})
        ));
        events.push_str("data: [DONE]\n\n");

        Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "text/event-stream")
            .header("cache-control", "no-cache")
            .body(Body::from(events))
            .unwrap()
    } else {
        // Non-streaming stub
        let response = ResponseResource {
            id: response_id,
            object: "response".into(),
            created_at: now,
            status: "completed".into(),
            model: body.model.clone(),
            output: vec![json!({
                "type": "message",
                "id": output_item_id,
                "role": "assistant",
                "content": [{"type": "output_text", "text": "OpenResponses not yet implemented in Rust gateway."}],
                "status": "completed",
            })],
            usage: Usage {
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
            },
            error: None,
        };
        (StatusCode::OK, Json(json!(response))).into_response()
    }
}

fn check_auth(auth: &ResolvedGatewayAuth, header: Option<&str>) -> bool {
    match &auth.token {
        Some(expected) => {
            let provided = header.and_then(|h| h.strip_prefix("Bearer ")).unwrap_or("");
            provided == expected
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_serializes() {
        let u = Usage {
            input_tokens: 3,
            output_tokens: 5,
            total_tokens: 8,
        };
        let v = serde_json::to_value(&u).unwrap();
        assert_eq!(v["input_tokens"], 3);
        assert_eq!(v["output_tokens"], 5);
        assert_eq!(v["total_tokens"], 8);
    }

    #[test]
    fn response_resource_serializes() {
        let r = ResponseResource {
            id: "resp_1".into(),
            object: "response".into(),
            created_at: 1234567890,
            status: "completed".into(),
            model: "openclaw".into(),
            output: vec![
                json!({"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "hi"}]}),
            ],
            usage: Usage {
                input_tokens: 1,
                output_tokens: 2,
                total_tokens: 3,
            },
            error: None,
        };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["object"], "response");
        assert_eq!(v["status"], "completed");
        assert!(v.get("error").is_none() || v["error"].is_null());
    }

    #[test]
    fn create_response_body_deserializes() {
        let json_str = r#"{"model":"openclaw","input":"hello"}"#;
        let body: CreateResponseBody = serde_json::from_str(json_str).unwrap();
        assert_eq!(body.model, "openclaw");
        assert_eq!(body.input, Value::String("hello".into()));
        assert!(body.stream.is_none());
    }
}
