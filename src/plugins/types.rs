//! Plugin type definitions matching TypeScript `src/plugins/types.ts`.

use serde::{Deserialize, Serialize};

/// Plugin metadata returned by `get_metadata()`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginMetadata {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// Channel registration from a plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginChannelRegistration {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub capabilities: ChannelCapabilities,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docs_path: Option<String>,
}

/// Channel capabilities — mirrors TS ChannelPlugin.capabilities.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChannelCapabilities {
    #[serde(default)]
    pub chat_types: Vec<String>,
    #[serde(default)]
    pub media: bool,
    #[serde(default)]
    pub reactions: bool,
    #[serde(default)]
    pub threads: bool,
    #[serde(default)]
    pub polls: bool,
    #[serde(default)]
    pub native_commands: bool,
    #[serde(default)]
    pub block_streaming: bool,
}

/// Tool registration from a plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginToolRegistration {
    pub name: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parameters: serde_json::Value,
}

/// Slash command registration from a plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCommandRegistration {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub accepts_args: bool,
}

/// LLM provider registration from a plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginProviderRegistration {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docs_path: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
}

/// Plugin diagnostic entry (warning/error during load).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDiagnostic {
    pub level: String, // "info", "warn", "error"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub message: String,
}

/// Discovery candidate — a potential plugin found on disk.
#[derive(Debug, Clone)]
pub struct PluginCandidate {
    pub root_dir: String,
    pub source: String,     // path to .wasm file or manifest
    pub origin: PluginOrigin,
}

/// Where a plugin was discovered from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PluginOrigin {
    Builtin,
    Workspace,
    Extensions,
    Custom,
}

/// HTTP request/response for plugin HTTP handlers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginHttpResponse {
    pub status: u16,
    #[serde(default)]
    pub headers: serde_json::Value,
    #[serde(default)]
    pub body: String,
    /// If set, the host should dispatch this as an inbound message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbound: Option<serde_json::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_metadata_serde() {
        let meta = PluginMetadata {
            id: "matrix".into(),
            name: "Matrix".into(),
            version: Some("0.1.0".into()),
            description: Some("Matrix channel".into()),
            kind: None,
        };
        let json = serde_json::to_value(&meta).unwrap();
        assert_eq!(json["id"], "matrix");
        assert_eq!(json["name"], "Matrix");
        assert!(json.get("kind").is_none());
    }

    #[test]
    fn channel_registration_serde() {
        let reg = PluginChannelRegistration {
            id: "zalo".into(),
            label: "Zalo".into(),
            capabilities: ChannelCapabilities {
                chat_types: vec!["direct".into()],
                media: true,
                block_streaming: true,
                ..Default::default()
            },
            docs_path: Some("/channels/zalo".into()),
        };
        let json = serde_json::to_value(&reg).unwrap();
        assert_eq!(json["id"], "zalo");
        assert!(json["capabilities"]["media"].as_bool().unwrap());
    }

    #[test]
    fn tool_registration_serde() {
        let tool = PluginToolRegistration {
            name: "voice_call".into(),
            label: "Voice Call".into(),
            description: "Make phone calls".into(),
            parameters: serde_json::json!({"type": "object"}),
        };
        let json = serde_json::to_value(&tool).unwrap();
        assert_eq!(json["name"], "voice_call");
    }
}
