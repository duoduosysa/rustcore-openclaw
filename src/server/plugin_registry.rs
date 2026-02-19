//! Plugin registry — dynamic gateway method dispatch.
//! Matches TypeScript `src/plugins/registry.ts` + `src/gateway/server-plugins.ts`.
//!
//! Plugins can register custom RPC methods via `registerGatewayMethod`.
//! The gateway falls through to plugin handlers when no core handler matches.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

/// A plugin-registered gateway method handler.
/// Takes (params: Value) and returns (ok: bool, payload: Value, error: Option<Value>).
pub type PluginMethodHandler = Arc<
    dyn Fn(serde_json::Value) -> Pin<Box<dyn Future<Output = PluginMethodResult> + Send>>
        + Send
        + Sync,
>;

/// Result from a plugin method handler.
#[derive(Debug, Clone)]
pub struct PluginMethodResult {
    pub ok: bool,
    pub payload: Option<serde_json::Value>,
    pub error: Option<serde_json::Value>,
}

/// Diagnostic from plugin loading. Matches TS `PluginDiagnostic`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDiagnostic {
    pub level: String, // "error" | "warn" | "info"
    pub plugin_id: Option<String>,
    pub source: Option<String>,
    pub message: String,
}

/// Plugin record. Matches TS `PluginRecord`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRecord {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub source: String,
    pub enabled: bool,
    pub status: String, // "loaded" | "disabled" | "error"
    pub error: Option<String>,
    pub gateway_methods: Vec<String>,
    pub services: Vec<String>,
    pub tool_names: Vec<String>,
    pub hook_names: Vec<String>,
    pub commands: Vec<String>,
}

/// A plugin HTTP route registration.
pub struct PluginHttpRoute {
    pub plugin_id: String,
    pub path: String,
    pub handler: PluginMethodHandler,
}

/// A plugin service lifecycle callback.
pub type PluginServiceFn = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// A plugin service. Matches TS `OpenClawPluginService`.
pub struct PluginService {
    pub id: String,
    pub start: Option<PluginServiceFn>,
    pub stop: Option<PluginServiceFn>,
}

/// A plugin-registered tool handler.
/// Matches TS `registerTool` callback in `src/plugins/registry.ts`.
pub type PluginToolHandler = Arc<
    dyn Fn(serde_json::Value) -> Pin<Box<dyn Future<Output = PluginToolResult> + Send>>
        + Send
        + Sync,
>;

/// Result from a plugin tool execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginToolResult {
    pub ok: bool,
    pub output: Option<String>,
    pub error: Option<String>,
}

/// A registered tool definition.
#[derive(Clone)]
pub struct RegisteredTool {
    pub name: String,
    pub description: String,
    pub plugin_id: String,
    pub handler: PluginToolHandler,
}

/// Plugin registry — stores plugin records and dynamic gateway method handlers.
/// Matches TS `PluginRegistry` in `src/plugins/registry.ts`.
#[derive(Clone, Default)]
pub struct PluginRegistry {
    plugins: Arc<RwLock<Vec<PluginRecord>>>,
    gateway_handlers: Arc<RwLock<HashMap<String, PluginMethodHandler>>>,
    diagnostics: Arc<RwLock<Vec<PluginDiagnostic>>>,
    core_methods: Arc<RwLock<std::collections::HashSet<String>>>,
    http_routes: Arc<RwLock<Vec<PluginHttpRoute>>>,
    services: Arc<RwLock<Vec<PluginService>>>,
    tools: Arc<RwLock<HashMap<String, RegisteredTool>>>,
}

impl PluginRegistry {
    /// Set the core method names (prevents plugins from overriding them).
    pub async fn set_core_methods(&self, methods: Vec<String>) {
        let mut set = self.core_methods.write().await;
        set.clear();
        for m in methods {
            set.insert(m);
        }
    }

    /// Register a plugin gateway method handler.
    /// Matches TS `registerGatewayMethod`.
    pub async fn register_gateway_method(
        &self,
        plugin_id: &str,
        method: &str,
        handler: PluginMethodHandler,
    ) -> Result<(), String> {
        let trimmed = method.trim().to_string();
        if trimmed.is_empty() {
            return Err("empty method name".into());
        }
        let core = self.core_methods.read().await;
        if core.contains(&trimmed) {
            let msg = format!("gateway method already registered (core): {trimmed}");
            self.diagnostics.write().await.push(PluginDiagnostic {
                level: "error".into(),
                plugin_id: Some(plugin_id.into()),
                source: None,
                message: msg.clone(),
            });
            return Err(msg);
        }
        let mut handlers = self.gateway_handlers.write().await;
        if handlers.contains_key(&trimmed) {
            let msg = format!("gateway method already registered: {trimmed}");
            self.diagnostics.write().await.push(PluginDiagnostic {
                level: "error".into(),
                plugin_id: Some(plugin_id.into()),
                source: None,
                message: msg.clone(),
            });
            return Err(msg);
        }
        handlers.insert(trimmed, handler);
        Ok(())
    }

    /// Look up a plugin handler for a method.
    pub async fn get_handler(&self, method: &str) -> Option<PluginMethodHandler> {
        self.gateway_handlers.read().await.get(method).cloned()
    }

    /// List all plugin-registered method names.
    pub async fn list_methods(&self) -> Vec<String> {
        self.gateway_handlers.read().await.keys().cloned().collect()
    }

    /// Register a plugin record.
    pub async fn register_plugin(&self, record: PluginRecord) {
        self.plugins.write().await.push(record);
    }

    /// List all plugin records.
    pub async fn list_plugins(&self) -> Vec<PluginRecord> {
        self.plugins.read().await.clone()
    }

    /// Get diagnostics.
    pub async fn diagnostics(&self) -> Vec<PluginDiagnostic> {
        self.diagnostics.read().await.clone()
    }

    // ── HTTP handlers (3.9) ──

    /// Register a plugin HTTP route handler.
    pub async fn register_http_route(
        &self,
        plugin_id: &str,
        path: &str,
        handler: PluginMethodHandler,
    ) {
        let mut routes = self.http_routes.write().await;
        routes.push(PluginHttpRoute {
            plugin_id: plugin_id.to_string(),
            path: path.to_string(),
            handler,
        });
    }

    /// Find a plugin HTTP route handler for a path.
    pub async fn find_http_route(&self, path: &str) -> Option<PluginMethodHandler> {
        let routes = self.http_routes.read().await;
        routes
            .iter()
            .find(|r| path.starts_with(&r.path))
            .map(|r| r.handler.clone())
    }

    /// List registered HTTP route paths.
    pub async fn list_http_routes(&self) -> Vec<(String, String)> {
        self.http_routes
            .read()
            .await
            .iter()
            .map(|r| (r.plugin_id.clone(), r.path.clone()))
            .collect()
    }

    // ── Service lifecycle (3.10) ──

    /// Register a plugin service.
    pub async fn register_service(&self, service: PluginService) {
        self.services.write().await.push(service);
    }

    /// Start all registered plugin services.
    pub async fn start_services(&self) {
        let services = self.services.read().await;
        for svc in services.iter() {
            if let Some(ref start) = svc.start {
                start().await;
            }
        }
    }

    /// Stop all registered plugin services.
    pub async fn stop_services(&self) {
        let services = self.services.read().await;
        for svc in services.iter() {
            if let Some(ref stop) = svc.stop {
                stop().await;
            }
        }
    }

    /// List registered service IDs.
    pub async fn list_services(&self) -> Vec<String> {
        self.services
            .read()
            .await
            .iter()
            .map(|s| s.id.clone())
            .collect()
    }

    // ── Tool registration (4.7.1) ──

    /// Register a plugin tool for use in the tool_call loop.
    /// Matches TS `registerTool` in `src/plugins/registry.ts`.
    pub async fn register_tool(
        &self,
        plugin_id: &str,
        name: &str,
        description: &str,
        handler: PluginToolHandler,
    ) -> Result<(), String> {
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            return Err("empty tool name".into());
        }
        let mut tools = self.tools.write().await;
        if tools.contains_key(&trimmed) {
            return Err(format!("tool already registered: {trimmed}"));
        }
        tools.insert(
            trimmed.clone(),
            RegisteredTool {
                name: trimmed,
                description: description.to_string(),
                plugin_id: plugin_id.to_string(),
                handler,
            },
        );
        Ok(())
    }

    /// Get a registered tool by name.
    pub async fn get_tool(&self, name: &str) -> Option<RegisteredTool> {
        self.tools.read().await.get(name).cloned()
    }

    /// List all registered tool names.
    pub async fn list_tools(&self) -> Vec<String> {
        self.tools.read().await.keys().cloned().collect()
    }

    /// Execute a registered tool by name with given params.
    /// Returns None if tool not found.
    pub async fn execute_tool(
        &self,
        name: &str,
        params: serde_json::Value,
    ) -> Option<PluginToolResult> {
        let tool = self.tools.read().await.get(name).cloned()?;
        Some((tool.handler)(params).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn register_and_dispatch() {
        let reg = PluginRegistry::default();
        reg.set_core_methods(vec!["health".into()]).await;

        let handler: PluginMethodHandler = Arc::new(|_params| {
            Box::pin(async {
                PluginMethodResult {
                    ok: true,
                    payload: Some(serde_json::json!({"hello": "world"})),
                    error: None,
                }
            })
        });

        reg.register_gateway_method("test-plugin", "custom.method", handler)
            .await
            .unwrap();

        let h = reg.get_handler("custom.method").await;
        assert!(h.is_some());
        let result = h.unwrap()(serde_json::json!({})).await;
        assert!(result.ok);
        assert_eq!(result.payload.unwrap()["hello"], serde_json::json!("world"));

        // Unknown method
        assert!(reg.get_handler("unknown").await.is_none());
    }

    #[tokio::test]
    async fn prevent_core_override() {
        let reg = PluginRegistry::default();
        reg.set_core_methods(vec!["health".into()]).await;

        let handler: PluginMethodHandler = Arc::new(|_| {
            Box::pin(async {
                PluginMethodResult {
                    ok: true,
                    payload: None,
                    error: None,
                }
            })
        });

        let result = reg
            .register_gateway_method("bad-plugin", "health", handler)
            .await;
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("core"));
    }

    #[tokio::test]
    async fn prevent_duplicate() {
        let reg = PluginRegistry::default();
        let handler: PluginMethodHandler = Arc::new(|_| {
            Box::pin(async {
                PluginMethodResult {
                    ok: true,
                    payload: None,
                    error: None,
                }
            })
        });

        reg.register_gateway_method("plugin-a", "foo.bar", handler.clone())
            .await
            .unwrap();
        let result = reg
            .register_gateway_method("plugin-b", "foo.bar", handler)
            .await;
        assert!(result.is_err());

        let diags = reg.diagnostics().await;
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].level, "error");
    }
}
