use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::logging::create_subsystem_logger;

/// A configured webhook hook.
/// Matches TypeScript `src/hooks/loader.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookConfig {
    pub name: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_key: Option<String>,
    pub enabled: bool,
}

/// Hook registry for managing loaded hooks.
#[derive(Default, Clone)]
pub struct HookRegistry {
    hooks: HashMap<String, HookConfig>,
}

impl HookRegistry {
    /// Load hooks from config. Registers built-in hooks (wake, gmail).
    pub fn from_config(hooks_config: Option<&[HookConfig]>) -> Self {
        let mut registry = Self::default();

        // Built-in wake hook
        registry.hooks.insert("wake".to_string(), HookConfig {
            name: "wake".to_string(),
            path: "/hooks/wake".to_string(),
            secret: None,
            agent_id: None,
            session_key: None,
            enabled: true,
        });

        // Add user-configured hooks
        if let Some(configs) = hooks_config {
            for cfg in configs {
                registry.hooks.insert(cfg.name.clone(), cfg.clone());
            }
        }

        let log = create_subsystem_logger("hooks");
        log.debug(&format!("loaded {} hooks", registry.hooks.len()));

        registry
    }

    /// Get a hook by name.
    pub fn get(&self, name: &str) -> Option<&HookConfig> {
        self.hooks.get(name)
    }

    /// Get a hook by path (for HTTP routing).
    pub fn get_by_path(&self, path: &str) -> Option<&HookConfig> {
        self.hooks.values().find(|h| h.path == path && h.enabled)
    }

    /// List all registered hooks.
    pub fn list(&self) -> Vec<&HookConfig> {
        self.hooks.values().collect()
    }

    /// Count hooks.
    pub fn count(&self) -> usize {
        self.hooks.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_has_wake_hook() {
        let reg = HookRegistry::from_config(None);
        assert!(reg.get("wake").is_some());
        assert_eq!(reg.get("wake").unwrap().path, "/hooks/wake");
    }

    #[test]
    fn custom_hooks_loaded() {
        let hooks = vec![
            HookConfig {
                name: "gmail".into(), path: "/hooks/gmail".into(),
                secret: Some("abc".into()), agent_id: None,
                session_key: None, enabled: true,
            },
        ];
        let reg = HookRegistry::from_config(Some(&hooks));
        assert_eq!(reg.count(), 2); // wake + gmail
        assert!(reg.get("gmail").is_some());
    }

    #[test]
    fn get_by_path() {
        let reg = HookRegistry::from_config(None);
        let hook = reg.get_by_path("/hooks/wake");
        assert!(hook.is_some());
        assert_eq!(hook.unwrap().name, "wake");
    }

    #[test]
    fn get_by_path_nonexistent() {
        let reg = HookRegistry::from_config(None);
        assert!(reg.get_by_path("/hooks/nonexistent").is_none());
    }

    #[test]
    fn hook_config_serde() {
        let cfg = HookConfig {
            name: "test".into(), path: "/hooks/test".into(),
            secret: Some("secret".into()), agent_id: Some("main".into()),
            session_key: None, enabled: true,
        };
        let json = serde_json::to_value(&cfg).unwrap();
        assert_eq!(json["name"], "test");
        assert_eq!(json["agentId"], "main");
    }
}
