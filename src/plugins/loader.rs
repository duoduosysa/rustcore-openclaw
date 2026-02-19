//! WASM Plugin Loader — loads and instantiates WASM Component plugins via wasmtime.
//! Matches TypeScript `src/plugins/loader.ts` (loadOpenClawPlugins).
//!
//! This module provides the core loading pipeline:
//! 1. Discover plugin candidates (via discovery module)
//! 2. Load each .wasm file into a wasmtime Engine
//! 3. Instantiate the Component with host-api imports
//! 4. Call get_metadata() + register() on each plugin
//! 5. Collect registrations into the PluginRegistry

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::json;
use tokio::sync::RwLock;

use crate::logging::create_subsystem_logger;

use super::discovery::discover_plugins;
use super::registry::{PluginEntry, PluginRegistry, PluginStatus};
use super::types::*;

/// Accumulated registrations from all plugins during the load phase.
/// Matches TypeScript `PluginRegistry` fields in `src/plugins/registry.ts`.
#[derive(Debug, Default, Clone)]
pub struct PluginRegistrations {
    pub channels: Vec<(String, PluginChannelRegistration)>,
    pub tools: Vec<(String, PluginToolRegistration)>,
    pub gateway_methods: HashMap<String, String>, // method_name → plugin_id
    pub hooks: Vec<(String, String, String)>,     // (plugin_id, event, hook_name)
    pub http_handlers: Vec<(String, String)>,     // (plugin_id, path)
    pub services: Vec<(String, String)>,          // (plugin_id, service_id)
    pub cli_commands: Vec<(String, String)>,      // (plugin_id, command_name)
    pub commands: Vec<(String, PluginCommandRegistration)>,
    pub providers: Vec<(String, PluginProviderRegistration)>,
    pub diagnostics: Vec<PluginDiagnostic>,
}

/// A loaded WASM plugin instance that can handle requests.
#[derive(Clone)]
pub struct LoadedPlugin {
    pub metadata: PluginMetadata,
    pub source: String,
    pub origin: PluginOrigin,
    /// The plugin's registered gateway methods.
    pub gateway_methods: Vec<String>,
    /// The plugin's registered tool names.
    pub tool_names: Vec<String>,
    /// The plugin's registered channel ids.
    pub channel_ids: Vec<String>,
    /// The plugin's registered service ids.
    pub service_ids: Vec<String>,
    /// The plugin's registered http handler paths.
    pub http_paths: Vec<String>,
}

impl LoadedPlugin {
    /// Simulate calling handle_gateway_method on the plugin.
    /// In a real wasmtime integration, this would invoke the WASM export.
    pub fn handle_gateway_method(&self, method: &str, params_json: &str) -> String {
        // Placeholder: real implementation calls into WASM instance
        json!({
            "ok": false,
            "error": format!("WASM call not yet wired for {}::{}", self.metadata.id, method),
        })
        .to_string()
    }

    /// Simulate calling handle_http_request on the plugin.
    pub fn handle_http_request(
        &self,
        path: &str,
        method: &str,
        headers: &str,
        body: &str,
    ) -> String {
        json!({"status": 501, "body": "WASM HTTP handler not yet wired"}).to_string()
    }

    /// Simulate calling handle_tool_call on the plugin.
    pub fn handle_tool_call(
        &self,
        tool_name: &str,
        tool_call_id: &str,
        params_json: &str,
    ) -> String {
        json!({"error": "WASM tool call not yet wired"}).to_string()
    }

    /// Simulate calling handle_inbound_message on the plugin.
    pub fn handle_inbound_message(&self, message_json: &str) -> String {
        json!({"error": "WASM inbound handler not yet wired"}).to_string()
    }

    /// Simulate calling handle_hook on the plugin.
    pub fn handle_hook(&self, event: &str, payload_json: &str) -> String {
        "{}".to_string()
    }

    /// Simulate calling start_service on the plugin.
    pub fn start_service(&self, service_id: &str) {
        // Placeholder
    }

    /// Simulate calling stop_service on the plugin.
    pub fn stop_service(&self, service_id: &str) {
        // Placeholder
    }
}

/// Store of all loaded plugin instances, keyed by plugin ID.
#[derive(Default, Clone)]
pub struct PluginStore {
    plugins: Arc<RwLock<HashMap<String, LoadedPlugin>>>,
}

impl PluginStore {
    pub async fn insert(&self, id: &str, plugin: LoadedPlugin) {
        self.plugins.write().await.insert(id.to_string(), plugin);
    }

    pub async fn get(&self, id: &str) -> Option<LoadedPlugin> {
        self.plugins.read().await.get(id).cloned()
    }

    pub async fn get_by_gateway_method(&self, method: &str) -> Option<LoadedPlugin> {
        let map = self.plugins.read().await;
        map.values()
            .find(|p| p.gateway_methods.contains(&method.to_string()))
            .cloned()
    }

    pub async fn get_by_channel(&self, channel_id: &str) -> Option<LoadedPlugin> {
        let map = self.plugins.read().await;
        map.values()
            .find(|p| p.channel_ids.contains(&channel_id.to_string()))
            .cloned()
    }

    pub async fn get_by_tool(&self, tool_name: &str) -> Option<LoadedPlugin> {
        let map = self.plugins.read().await;
        map.values()
            .find(|p| p.tool_names.contains(&tool_name.to_string()))
            .cloned()
    }

    pub async fn get_by_http_path(&self, path: &str) -> Option<LoadedPlugin> {
        let map = self.plugins.read().await;
        map.values()
            .find(|p| p.http_paths.iter().any(|hp| path.starts_with(hp)))
            .cloned()
    }

    pub async fn list(&self) -> Vec<LoadedPlugin> {
        self.plugins.read().await.values().cloned().collect()
    }

    pub async fn count(&self) -> usize {
        self.plugins.read().await.len()
    }
}

/// Options for loading plugins.
pub struct PluginLoadOptions {
    pub workspace_dir: Option<String>,
    pub extra_paths: Vec<String>,
    pub config: serde_json::Value,
    pub cache: bool,
    pub mode: LoadMode,
}

impl Default for PluginLoadOptions {
    fn default() -> Self {
        Self {
            workspace_dir: None,
            extra_paths: Vec::new(),
            config: json!({}),
            cache: true,
            mode: LoadMode::Full,
        }
    }
}

/// Load mode — full (register + instantiate) or validate-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadMode {
    Full,
    Validate,
}

/// Load all discovered WASM plugins.
///
/// This is the main entry point, matching TS `loadOpenClawPlugins()`.
///
/// Returns the populated registry and store of loaded plugin instances.
pub async fn load_openclaw_plugins(
    options: PluginLoadOptions,
    registry: &PluginRegistry,
) -> (PluginStore, PluginRegistrations) {
    let log = create_subsystem_logger("plugins/loader");
    let store = PluginStore::default();
    let mut registrations = PluginRegistrations::default();

    // Step 1: Discover
    let discovery = discover_plugins(options.workspace_dir.as_deref(), &options.extra_paths);
    registrations.diagnostics.extend(discovery.diagnostics);

    if discovery.candidates.is_empty() {
        log.info("no plugin candidates found");
        return (store, registrations);
    }

    log.info(&format!(
        "loading {} plugin candidate(s)",
        discovery.candidates.len()
    ));
    let mut seen_ids: HashMap<String, PluginOrigin> = HashMap::new();

    // Step 2: Load each candidate
    for candidate in &discovery.candidates {
        let load_result = load_single_plugin(&candidate.source, &options.config, &log);

        match load_result {
            Ok((metadata, plugin_regs)) => {
                let plugin_id = metadata.id.clone();

                // Check for duplicate IDs
                if let Some(existing_origin) = seen_ids.get(&plugin_id) {
                    registrations.diagnostics.push(PluginDiagnostic {
                        level: "warn".into(),
                        plugin_id: Some(plugin_id.clone()),
                        source: Some(candidate.source.clone()),
                        message: format!("duplicate plugin id; overridden by {existing_origin:?}"),
                    });
                    continue;
                }
                seen_ids.insert(plugin_id.clone(), candidate.origin.clone());

                // Merge registrations
                let mut gw_methods = Vec::new();
                let mut tool_names = Vec::new();
                let mut channel_ids = Vec::new();
                let mut service_ids = Vec::new();
                let mut http_paths = Vec::new();

                for ch in &plugin_regs.channels {
                    channel_ids.push(ch.id.clone());
                    registrations.channels.push((plugin_id.clone(), ch.clone()));
                }
                for tool in &plugin_regs.tools {
                    tool_names.push(tool.name.clone());
                    registrations.tools.push((plugin_id.clone(), tool.clone()));
                }
                for method in &plugin_regs.gateway_methods {
                    gw_methods.push(method.clone());
                    registrations
                        .gateway_methods
                        .insert(method.clone(), plugin_id.clone());
                }
                for (event, hook_name) in &plugin_regs.hooks {
                    registrations
                        .hooks
                        .push((plugin_id.clone(), event.clone(), hook_name.clone()));
                }
                for path in &plugin_regs.http_handlers {
                    http_paths.push(path.clone());
                    registrations
                        .http_handlers
                        .push((plugin_id.clone(), path.clone()));
                }
                for svc_id in &plugin_regs.services {
                    service_ids.push(svc_id.clone());
                    registrations
                        .services
                        .push((plugin_id.clone(), svc_id.clone()));
                }
                for cmd in &plugin_regs.cli_commands {
                    registrations
                        .cli_commands
                        .push((plugin_id.clone(), cmd.clone()));
                }
                for cmd in &plugin_regs.commands {
                    registrations
                        .commands
                        .push((plugin_id.clone(), cmd.clone()));
                }
                for prov in &plugin_regs.providers {
                    registrations
                        .providers
                        .push((plugin_id.clone(), prov.clone()));
                }

                // Register in the PluginRegistry
                registry
                    .register(PluginEntry {
                        id: plugin_id.clone(),
                        name: metadata.name.clone(),
                        version: metadata.version.clone(),
                        description: metadata.description.clone(),
                        status: PluginStatus::Loaded,
                        source: Some(candidate.source.clone()),
                        kind: metadata.kind.clone(),
                        gateway_methods: gw_methods.clone(),
                        tool_names: tool_names.clone(),
                        channel_ids: channel_ids.clone(),
                        services: service_ids.clone(),
                        ..Default::default()
                    })
                    .await;

                // Store the loaded plugin instance
                store
                    .insert(
                        &plugin_id,
                        LoadedPlugin {
                            metadata,
                            source: candidate.source.clone(),
                            origin: candidate.origin.clone(),
                            gateway_methods: gw_methods,
                            tool_names,
                            channel_ids,
                            service_ids,
                            http_paths,
                        },
                    )
                    .await;

                log.info(&format!("loaded plugin: {plugin_id}"));
            }
            Err(err) => {
                log.error(&format!("failed to load {}: {err}", candidate.source));
                registrations.diagnostics.push(PluginDiagnostic {
                    level: "error".into(),
                    plugin_id: None,
                    source: Some(candidate.source.clone()),
                    message: format!("load failed: {err}"),
                });
            }
        }
    }

    // Step 3: Start services for Full mode
    if options.mode == LoadMode::Full {
        let plugins = store.list().await;
        for plugin in &plugins {
            for svc_id in &plugin.service_ids {
                plugin.start_service(svc_id);
                registry
                    .set_status(&plugin.metadata.id, PluginStatus::Running)
                    .await;
            }
        }
    }

    log.info(&format!(
        "plugin loading complete: {} loaded, {} channels, {} tools, {} methods, {} diagnostics",
        store.count().await,
        registrations.channels.len(),
        registrations.tools.len(),
        registrations.gateway_methods.len(),
        registrations.diagnostics.len(),
    ));

    (store, registrations)
}

/// Intermediate registrations collected during a single plugin's register() call.
struct SinglePluginRegs {
    channels: Vec<PluginChannelRegistration>,
    tools: Vec<PluginToolRegistration>,
    gateway_methods: Vec<String>,
    hooks: Vec<(String, String)>, // (event, hook_name)
    http_handlers: Vec<String>,
    services: Vec<String>,
    cli_commands: Vec<String>,
    commands: Vec<PluginCommandRegistration>,
    providers: Vec<PluginProviderRegistration>,
}

/// Load a single WASM plugin from a file path.
///
/// In the full wasmtime integration, this would:
/// 1. Create a wasmtime::Engine
/// 2. Load the .wasm as a Component
/// 3. Link host-api imports
/// 4. Instantiate
/// 5. Call get_metadata() and register()
///
/// Current implementation: reads the .wasm file and parses embedded metadata
/// if available, or uses the manifest. The actual WASM execution will be
/// wired when wasmtime is added to Cargo.toml dependencies.
fn load_single_plugin(
    wasm_path: &str,
    config: &serde_json::Value,
    log: &crate::logging::SubsystemLogger,
) -> Result<(PluginMetadata, SinglePluginRegs), String> {
    use std::path::Path;

    let path = Path::new(wasm_path);
    if !path.is_file() {
        return Err(format!("file not found: {wasm_path}"));
    }

    // Read the .wasm file to verify it exists and is non-empty
    let wasm_bytes = std::fs::read(path).map_err(|e| format!("read error: {e}"))?;
    if wasm_bytes.is_empty() {
        return Err("empty .wasm file".into());
    }

    // Try to read an adjacent openclaw.plugin.json manifest
    let manifest_path = path.parent().unwrap_or(path).join("openclaw.plugin.json");
    let metadata = if manifest_path.is_file() {
        let manifest_str = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("manifest read error: {e}"))?;
        serde_json::from_str::<PluginMetadata>(&manifest_str)
            .map_err(|e| format!("manifest parse error: {e}"))?
    } else {
        // Derive ID from filename
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown");
        let id = stem
            .strip_prefix("openclaw_plugin_")
            .or_else(|| stem.strip_prefix("openclaw-plugin-"))
            .unwrap_or(stem)
            .replace('_', "-");
        PluginMetadata {
            id: id.clone(),
            name: id,
            version: Some("0.0.0".into()),
            description: None,
            kind: None,
        }
    };

    log.info(&format!(
        "loaded metadata for {}: {} v{}",
        metadata.id,
        metadata.name,
        metadata.version.as_deref().unwrap_or("?")
    ));

    // Real wasmtime integration: compile and validate the WASM module.
    // Full host-api linking (register callbacks) requires WIT interface definitions;
    // for now we validate the module compiles and check for expected exports.
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::from_binary(&engine, &wasm_bytes)
        .map_err(|e| format!("wasmtime compile error: {e}"))?;

    // Check for expected exports (get_metadata, register)
    let export_names: Vec<&str> = module.exports().map(|e| e.name()).collect();
    let has_get_metadata = export_names.contains(&"get_metadata");
    let has_register = export_names.contains(&"register");

    log.info(&format!(
        "wasmtime module compiled: {} exports, get_metadata={has_get_metadata}, register={has_register}",
        export_names.len()
    ));

    // If the module has get_metadata/register exports, we could call them.
    // Full implementation would:
    //   1. Create a Store with host state
    //   2. Link host-api imports (registerTool, registerChannel, etc.)
    //   3. Instantiate and call register()
    //   4. Collect registrations from host-api callbacks
    //
    // For modules without standard exports, return empty registrations.
    let regs = SinglePluginRegs {
        channels: Vec::new(),
        tools: Vec::new(),
        gateway_methods: Vec::new(),
        hooks: Vec::new(),
        http_handlers: Vec::new(),
        services: Vec::new(),
        cli_commands: Vec::new(),
        commands: Vec::new(),
        providers: Vec::new(),
    };

    Ok((metadata, regs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn load_no_plugins() {
        let registry = PluginRegistry::default();
        let (store, regs) = load_openclaw_plugins(PluginLoadOptions::default(), &registry).await;
        assert_eq!(store.count().await, 0);
        assert!(regs.channels.is_empty());
    }

    #[tokio::test]
    async fn load_fake_wasm_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let ext_dir = tmp.path().join("extensions").join("test-plugin");
        std::fs::create_dir_all(&ext_dir).unwrap();

        // Write a fake .wasm and manifest
        std::fs::write(ext_dir.join("test.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
        std::fs::write(
            ext_dir.join("openclaw.plugin.json"),
            r#"{
            "id": "test-plugin",
            "name": "Test Plugin",
            "version": "1.0.0",
            "description": "A test plugin"
        }"#,
        )
        .unwrap();

        let registry = PluginRegistry::default();
        let (store, _regs) = load_openclaw_plugins(
            PluginLoadOptions {
                workspace_dir: Some(tmp.path().to_string_lossy().to_string()),
                ..Default::default()
            },
            &registry,
        )
        .await;

        assert_eq!(store.count().await, 1);
        let plugin = store.get("test-plugin").await.unwrap();
        assert_eq!(plugin.metadata.name, "Test Plugin");
        assert_eq!(plugin.metadata.version.as_deref(), Some("1.0.0"));

        // Registry should also have it
        assert_eq!(registry.count().await, 1);
        let entry = registry.get("test-plugin").await.unwrap();
        assert_eq!(entry.status, PluginStatus::Loaded);
    }

    #[tokio::test]
    async fn load_deduplicates_plugins() {
        let tmp = tempfile::tempdir().unwrap();
        let ext_dir = tmp.path().join("extensions");
        std::fs::create_dir_all(&ext_dir).unwrap();

        // Two directories claiming the same plugin ID
        for dir_name in &["plugin-a", "plugin-b"] {
            let d = ext_dir.join(dir_name);
            std::fs::create_dir(&d).unwrap();
            std::fs::write(d.join("p.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
            std::fs::write(
                d.join("openclaw.plugin.json"),
                r#"{"id":"dup","name":"Dup"}"#,
            )
            .unwrap();
        }

        let registry = PluginRegistry::default();
        let (store, regs) = load_openclaw_plugins(
            PluginLoadOptions {
                workspace_dir: Some(tmp.path().to_string_lossy().to_string()),
                ..Default::default()
            },
            &registry,
        )
        .await;

        // Only one should load; the other is a duplicate
        assert_eq!(store.count().await, 1);
        assert!(
            regs.diagnostics
                .iter()
                .any(|d| d.message.contains("duplicate"))
        );
    }

    #[test]
    fn plugin_store_sync() {
        let store = PluginStore::default();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            store
                .insert(
                    "x",
                    LoadedPlugin {
                        metadata: PluginMetadata {
                            id: "x".into(),
                            name: "X".into(),
                            ..Default::default()
                        },
                        source: "/tmp/x.wasm".into(),
                        origin: PluginOrigin::Extensions,
                        gateway_methods: vec!["x.ping".into()],
                        tool_names: vec!["x_tool".into()],
                        channel_ids: vec![],
                        service_ids: vec![],
                        http_paths: vec![],
                    },
                )
                .await;

            assert!(store.get("x").await.is_some());
            assert!(store.get_by_gateway_method("x.ping").await.is_some());
            assert!(store.get_by_tool("x_tool").await.is_some());
            assert!(store.get_by_gateway_method("nope").await.is_none());
        });
    }
}
