//! Plugin discovery — scans extensions/ directories for WASM plugins.
//! Matches TypeScript `src/plugins/discovery.ts`.

use std::path::{Path, PathBuf};

use crate::logging::create_subsystem_logger;

use super::types::{PluginCandidate, PluginDiagnostic, PluginOrigin};

/// Result of plugin discovery.
pub struct DiscoveryResult {
    pub candidates: Vec<PluginCandidate>,
    pub diagnostics: Vec<PluginDiagnostic>,
}

/// Discover WASM plugins by scanning known directories.
///
/// Scans:
/// 1. `<workspace_dir>/extensions/*/` for `*.wasm` or `openclaw.plugin.json`
/// 2. `<extra_paths>` if specified
///
/// Matches TypeScript `discoverOpenClawPlugins` in `src/plugins/discovery.ts`.
pub fn discover_plugins(
    workspace_dir: Option<&str>,
    extra_paths: &[String],
) -> DiscoveryResult {
    let log = create_subsystem_logger("plugins/discovery");
    let mut candidates = Vec::new();
    let mut diagnostics = Vec::new();

    // Scan workspace extensions directory
    if let Some(ws) = workspace_dir {
        let extensions_dir = Path::new(ws).join("extensions");
        if extensions_dir.is_dir() {
            log.info(&format!("scanning {}", extensions_dir.display()));
            scan_extensions_dir(&extensions_dir, PluginOrigin::Extensions, &mut candidates, &mut diagnostics);
        }
    }

    // Scan default ~/.openclaw/extensions/
    if let Some(home) = dirs::home_dir() {
        let user_extensions = home.join(".openclaw").join("extensions");
        if user_extensions.is_dir() {
            log.info(&format!("scanning {}", user_extensions.display()));
            scan_extensions_dir(&user_extensions, PluginOrigin::Custom, &mut candidates, &mut diagnostics);
        }
    }

    // Scan extra paths
    for extra in extra_paths {
        let p = Path::new(extra);
        if p.is_dir() {
            scan_extensions_dir(p, PluginOrigin::Custom, &mut candidates, &mut diagnostics);
        } else if p.is_file() && p.extension().map(|e| e == "wasm").unwrap_or(false) {
            candidates.push(PluginCandidate {
                root_dir: p.parent().unwrap_or(p).to_string_lossy().to_string(),
                source: p.to_string_lossy().to_string(),
                origin: PluginOrigin::Custom,
            });
        }
    }

    log.info(&format!("discovered {} plugin candidate(s)", candidates.len()));
    DiscoveryResult { candidates, diagnostics }
}

/// Scan a directory containing plugin subdirectories.
fn scan_extensions_dir(
    dir: &Path,
    origin: PluginOrigin,
    candidates: &mut Vec<PluginCandidate>,
    diagnostics: &mut Vec<PluginDiagnostic>,
) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(err) => {
            diagnostics.push(PluginDiagnostic {
                level: "warn".into(),
                plugin_id: None,
                source: Some(dir.to_string_lossy().to_string()),
                message: format!("failed to read extensions dir: {err}"),
            });
            return;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }

        // Look for .wasm files in the plugin directory
        if let Some(wasm) = find_wasm_in_dir(&path) {
            candidates.push(PluginCandidate {
                root_dir: path.to_string_lossy().to_string(),
                source: wasm.to_string_lossy().to_string(),
                origin: origin.clone(),
            });
            continue;
        }

        // Look for openclaw.plugin.json manifest
        let manifest = path.join("openclaw.plugin.json");
        if manifest.is_file() {
            // Try to find .wasm in target/wasm32-wasip2/release/
            let target_wasm = find_wasm_in_target(&path);
            if let Some(wasm) = target_wasm {
                candidates.push(PluginCandidate {
                    root_dir: path.to_string_lossy().to_string(),
                    source: wasm.to_string_lossy().to_string(),
                    origin: origin.clone(),
                });
            } else {
                diagnostics.push(PluginDiagnostic {
                    level: "warn".into(),
                    plugin_id: None,
                    source: Some(path.to_string_lossy().to_string()),
                    message: "plugin manifest found but no .wasm binary; run `cargo component build --release --target wasm32-wasip2`".into(),
                });
            }
        }
    }
}

/// Find a .wasm file directly in a directory.
fn find_wasm_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().map(|e| e == "wasm").unwrap_or(false) {
            return Some(path);
        }
    }
    None
}

/// Find a .wasm file in the Cargo target directory.
fn find_wasm_in_target(plugin_dir: &Path) -> Option<PathBuf> {
    let release_dir = plugin_dir
        .join("target")
        .join("wasm32-wasip2")
        .join("release");
    if release_dir.is_dir() {
        return find_wasm_in_dir(&release_dir);
    }
    let debug_dir = plugin_dir
        .join("target")
        .join("wasm32-wasip2")
        .join("debug");
    if debug_dir.is_dir() {
        return find_wasm_in_dir(&debug_dir);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_empty_dir() {
        let result = discover_plugins(None, &[]);
        assert!(result.candidates.is_empty());
    }

    #[test]
    fn discover_with_tempdir() {
        let tmp = tempfile::tempdir().unwrap();
        let ext_dir = tmp.path().join("extensions");
        std::fs::create_dir(&ext_dir).unwrap();

        // Create a fake plugin with a .wasm file
        let plugin_dir = ext_dir.join("test-plugin");
        std::fs::create_dir(&plugin_dir).unwrap();
        std::fs::write(plugin_dir.join("test.wasm"), b"fake-wasm").unwrap();

        let result = discover_plugins(
            Some(&tmp.path().to_string_lossy()),
            &[],
        );
        assert_eq!(result.candidates.len(), 1);
        assert!(result.candidates[0].source.contains("test.wasm"));
        assert_eq!(result.candidates[0].origin, PluginOrigin::Extensions);
    }

    #[test]
    fn discover_manifest_without_wasm() {
        let tmp = tempfile::tempdir().unwrap();
        let ext_dir = tmp.path().join("extensions");
        std::fs::create_dir(&ext_dir).unwrap();

        let plugin_dir = ext_dir.join("no-wasm-plugin");
        std::fs::create_dir(&plugin_dir).unwrap();
        std::fs::write(plugin_dir.join("openclaw.plugin.json"), r#"{"id":"test"}"#).unwrap();

        let result = discover_plugins(
            Some(&tmp.path().to_string_lossy()),
            &[],
        );
        assert!(result.candidates.is_empty());
        assert!(!result.diagnostics.is_empty());
        assert!(result.diagnostics[0].message.contains("no .wasm binary"));
    }
}
