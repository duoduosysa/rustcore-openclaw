//! Legacy config migration — auto-upgrade old format configs.
//! Matches TypeScript `src/config/migration.ts`.

use serde_json::Value;

use crate::logging::create_subsystem_logger;

/// Migrate a legacy config JSON value to the current format.
/// Returns the migrated value and whether any changes were made.
pub fn migrate_config(mut config: Value) -> (Value, bool) {
    let log = create_subsystem_logger("config/migration");
    let mut changed = false;

    // Migration 1: Move top-level `model` into `agents.defaults.model`
    if let Some(model) = config.get("model").and_then(|v| v.as_str()).map(String::from) {
        log.info(&format!("migrating top-level model: {model}"));
        if config.get("agents").is_none() {
            config["agents"] = serde_json::json!({});
        }
        if config["agents"].get("defaults").is_none() {
            config["agents"]["defaults"] = serde_json::json!({});
        }
        if config["agents"]["defaults"].get("model").is_none() {
            config["agents"]["defaults"]["model"] = Value::String(model);
        }
        if let Some(obj) = config.as_object_mut() {
            obj.remove("model");
        }
        changed = true;
    }

    // Migration 2: Move top-level `token` into `gateway.auth.token`
    if let Some(token) = config.get("token").and_then(|v| v.as_str()).map(String::from) {
        log.info("migrating top-level token to gateway.auth.token");
        if config.get("gateway").is_none() {
            config["gateway"] = serde_json::json!({});
        }
        if config["gateway"].get("auth").is_none() {
            config["gateway"]["auth"] = serde_json::json!({});
        }
        if config["gateway"]["auth"].get("token").is_none() {
            config["gateway"]["auth"]["token"] = Value::String(token);
        }
        if let Some(obj) = config.as_object_mut() {
            obj.remove("token");
        }
        changed = true;
    }

    // Migration 3: Rename `provider` → `models.providers` (legacy flat format)
    if let Some(provider) = config.get("provider").cloned() {
        if provider.is_object() {
            log.info("migrating top-level provider to models.providers");
            if config.get("models").is_none() {
                config["models"] = serde_json::json!({});
            }
            if config["models"].get("providers").is_none() {
                config["models"]["providers"] = provider;
            }
            if let Some(obj) = config.as_object_mut() {
                obj.remove("provider");
            }
            changed = true;
        }
    }

    // Migration 4: Rename `port` → `gateway.port`
    if let Some(port) = config.get("port").and_then(|v| v.as_u64()) {
        log.info(&format!("migrating top-level port: {port}"));
        if config.get("gateway").is_none() {
            config["gateway"] = serde_json::json!({});
        }
        if config["gateway"].get("port").is_none() {
            config["gateway"]["port"] = Value::Number(port.into());
        }
        if let Some(obj) = config.as_object_mut() {
            obj.remove("port");
        }
        changed = true;
    }

    (config, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrate_top_level_model() {
        let config = serde_json::json!({ "model": "openai/gpt-4" });
        let (migrated, changed) = migrate_config(config);
        assert!(changed);
        assert_eq!(
            migrated["agents"]["defaults"]["model"],
            "openai/gpt-4"
        );
        assert!(migrated.get("model").is_none());
    }

    #[test]
    fn migrate_top_level_token() {
        let config = serde_json::json!({ "token": "my-secret" });
        let (migrated, changed) = migrate_config(config);
        assert!(changed);
        assert_eq!(migrated["gateway"]["auth"]["token"], "my-secret");
        assert!(migrated.get("token").is_none());
    }

    #[test]
    fn migrate_top_level_port() {
        let config = serde_json::json!({ "port": 9000 });
        let (migrated, changed) = migrate_config(config);
        assert!(changed);
        assert_eq!(migrated["gateway"]["port"], 9000);
    }

    #[test]
    fn no_migration_needed() {
        let config = serde_json::json!({
            "gateway": { "port": 18789 },
            "agents": { "defaults": { "model": "openai/gpt-4" } }
        });
        let (migrated, changed) = migrate_config(config.clone());
        assert!(!changed);
        assert_eq!(migrated, config);
    }

    #[test]
    fn migrate_provider() {
        let config = serde_json::json!({
            "provider": { "openai": { "apiKey": "sk-xxx" } }
        });
        let (migrated, changed) = migrate_config(config);
        assert!(changed);
        assert_eq!(
            migrated["models"]["providers"]["openai"]["apiKey"],
            "sk-xxx"
        );
    }
}
