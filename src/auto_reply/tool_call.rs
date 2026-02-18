use serde::{Deserialize, Serialize};

/// A parsed tool call from an LLM response.
/// Supports both OpenAI function_call format and Anthropic tool_use format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

/// Parse tool calls from an OpenAI-format response.
/// OpenAI uses `tool_calls: [{id, function: {name, arguments}}]`
pub fn parse_openai_tool_calls(response: &serde_json::Value) -> Vec<ToolCall> {
    let mut calls = Vec::new();

    let tool_calls = response.get("tool_calls")
        .or_else(|| {
            response.get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("message"))
                .and_then(|m| m.get("tool_calls"))
        });

    if let Some(serde_json::Value::Array(arr)) = tool_calls {
        for call in arr {
            let id = call.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let function = call.get("function");
            let name = function.and_then(|f| f.get("name")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let args_str = function.and_then(|f| f.get("arguments")).and_then(|v| v.as_str()).unwrap_or("{}");
            let arguments = serde_json::from_str(args_str).unwrap_or(serde_json::json!({}));

            if !name.is_empty() {
                calls.push(ToolCall { id, name, arguments });
            }
        }
    }

    calls
}

/// Parse tool calls from an Anthropic-format response.
/// Anthropic uses `content: [{type: "tool_use", id, name, input}]`
pub fn parse_anthropic_tool_calls(response: &serde_json::Value) -> Vec<ToolCall> {
    let mut calls = Vec::new();

    let content = response.get("content")
        .or_else(|| {
            response.get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("message"))
                .and_then(|m| m.get("content"))
        });

    if let Some(serde_json::Value::Array(arr)) = content {
        for block in arr {
            if block.get("type").and_then(|v| v.as_str()) == Some("tool_use") {
                let id = block.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let name = block.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let arguments = block.get("input").cloned().unwrap_or(serde_json::json!({}));

                if !name.is_empty() {
                    calls.push(ToolCall { id, name, arguments });
                }
            }
        }
    }

    calls
}

/// Auto-detect and parse tool calls from any LLM response format.
pub fn parse_tool_calls(response: &serde_json::Value) -> Vec<ToolCall> {
    // Try OpenAI format first
    let openai = parse_openai_tool_calls(response);
    if !openai.is_empty() {
        return openai;
    }
    // Try Anthropic format
    parse_anthropic_tool_calls(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_openai_tool_call() {
        let response = json!({
            "tool_calls": [{
                "id": "call_abc123",
                "function": {
                    "name": "web_search",
                    "arguments": "{\"query\": \"rust programming\"}"
                }
            }]
        });
        let calls = parse_openai_tool_calls(&response);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_abc123");
        assert_eq!(calls[0].name, "web_search");
        assert_eq!(calls[0].arguments["query"], "rust programming");
    }

    #[test]
    fn parse_openai_nested_format() {
        let response = json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "id": "call_1",
                        "function": {
                            "name": "run_command",
                            "arguments": "{\"command\": \"ls\"}"
                        }
                    }]
                }
            }]
        });
        let calls = parse_openai_tool_calls(&response);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "run_command");
    }

    #[test]
    fn parse_anthropic_tool_use() {
        let response = json!({
            "content": [
                {"type": "text", "text": "Let me search for that."},
                {
                    "type": "tool_use",
                    "id": "toolu_abc",
                    "name": "web_search",
                    "input": {"query": "rust async"}
                }
            ]
        });
        let calls = parse_anthropic_tool_calls(&response);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "toolu_abc");
        assert_eq!(calls[0].name, "web_search");
        assert_eq!(calls[0].arguments["query"], "rust async");
    }

    #[test]
    fn parse_multiple_tool_calls() {
        let response = json!({
            "tool_calls": [
                {"id": "c1", "function": {"name": "search", "arguments": "{}"}},
                {"id": "c2", "function": {"name": "read_file", "arguments": "{\"path\": \"/tmp/x\"}"}}
            ]
        });
        let calls = parse_openai_tool_calls(&response);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "search");
        assert_eq!(calls[1].name, "read_file");
    }

    #[test]
    fn auto_detect_openai() {
        let response = json!({"tool_calls": [{"id": "c1", "function": {"name": "test", "arguments": "{}"}}]});
        let calls = parse_tool_calls(&response);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "test");
    }

    #[test]
    fn auto_detect_anthropic() {
        let response = json!({"content": [{"type": "tool_use", "id": "t1", "name": "test", "input": {}}]});
        let calls = parse_tool_calls(&response);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "test");
    }

    #[test]
    fn no_tool_calls_returns_empty() {
        let response = json!({"content": "just text, no tools"});
        let calls = parse_tool_calls(&response);
        assert!(calls.is_empty());
    }
}
