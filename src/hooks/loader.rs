use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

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

/// Internal hook event type — matches TS `InternalHookEventType`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookEventType {
    Command,
    Session,
    Agent,
    Gateway,
    Message,
    Config,
    Channel,
    Custom,
}

/// Internal hook event — matches TS `InternalHookEvent`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InternalHookEvent {
    #[serde(rename = "type")]
    pub event_type: HookEventType,
    pub action: String,
    pub session_key: String,
    #[serde(default)]
    pub context: serde_json::Value,
    pub timestamp: u64,
    #[serde(default)]
    pub messages: Vec<String>,
}

impl InternalHookEvent {
    /// Create a hook event with common fields.
    /// Matches TS `createInternalHookEvent()`.
    pub fn new(event_type: HookEventType, action: &str, session_key: &str) -> Self {
        Self {
            event_type,
            action: action.to_string(),
            session_key: session_key.to_string(),
            context: serde_json::json!({}),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
            messages: Vec::new(),
        }
    }

    /// Create with additional context.
    pub fn with_context(mut self, ctx: serde_json::Value) -> Self {
        self.context = ctx;
        self
    }
}

/// Async hook handler function type.
pub type HookHandler =
    Arc<dyn Fn(InternalHookEvent) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Hook registry for managing loaded hooks and internal event handlers.
/// Matches TS `src/hooks/internal-hooks.ts` + `src/plugins/hook-runner-global.ts`.
#[derive(Default, Clone)]
pub struct HookRegistry {
    hooks: HashMap<String, HookConfig>,
    handlers: Arc<RwLock<HashMap<String, Vec<HookHandler>>>>,
}

impl HookRegistry {
    /// Load hooks from config. Registers built-in hooks (wake, gmail).
    pub fn from_config(hooks_config: Option<&[HookConfig]>) -> Self {
        let mut registry = Self {
            hooks: HashMap::new(),
            handlers: Arc::new(RwLock::new(HashMap::new())),
        };

        // Built-in wake hook
        registry.hooks.insert(
            "wake".to_string(),
            HookConfig {
                name: "wake".to_string(),
                path: "/hooks/wake".to_string(),
                secret: None,
                agent_id: None,
                session_key: None,
                enabled: true,
            },
        );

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

    /// Register an internal hook handler for an event key.
    /// Matches TS `registerInternalHook(eventKey, handler)`.
    ///
    /// `event_key` can be a general type (e.g. "command") or specific
    /// action (e.g. "command:new").
    pub async fn register_handler(&self, event_key: &str, handler: HookHandler) {
        let mut map = self.handlers.write().await;
        map.entry(event_key.to_string()).or_default().push(handler);
    }

    /// Check if any handlers are registered for an event key.
    pub async fn has_handlers(&self, event_key: &str) -> bool {
        let map = self.handlers.read().await;
        map.get(event_key).map(|v| !v.is_empty()).unwrap_or(false)
    }

    /// Get registered event keys (for debugging).
    pub async fn registered_event_keys(&self) -> Vec<String> {
        let map = self.handlers.read().await;
        map.keys().cloned().collect()
    }

    /// Count total registered handlers.
    pub async fn handler_count(&self) -> usize {
        let map = self.handlers.read().await;
        map.values().map(|v| v.len()).sum()
    }

    /// Clear all internal hook handlers (useful for testing).
    pub async fn clear_handlers(&self) {
        let mut map = self.handlers.write().await;
        map.clear();
    }

    /// Trigger an internal hook event.
    /// Calls all handlers registered for:
    /// 1. The general event type (e.g. "command")
    /// 2. The specific event:action combination (e.g. "command:new")
    ///
    /// Errors are caught and logged but don't prevent other handlers from running.
    /// Matches TS `triggerInternalHook(event)`.
    pub async fn trigger_hook(&self, event: InternalHookEvent) {
        let log = create_subsystem_logger("hooks");
        let type_key = serde_json::to_string(&event.event_type)
            .unwrap_or_default()
            .trim_matches('"')
            .to_string();
        let specific_key = format!("{}:{}", type_key, event.action);

        let map = self.handlers.read().await;
        let type_handlers = map.get(&type_key).cloned().unwrap_or_default();
        let specific_handlers = map.get(&specific_key).cloned().unwrap_or_default();
        drop(map);

        let all_handlers: Vec<HookHandler> =
            type_handlers.into_iter().chain(specific_handlers).collect();

        if all_handlers.is_empty() {
            return;
        }

        log.debug(&format!(
            "triggering hook {}:{} ({} handlers)",
            type_key,
            event.action,
            all_handlers.len()
        ));

        for handler in &all_handlers {
            let result = std::panic::AssertUnwindSafe((handler)(event.clone()));
            match tokio::spawn(async move { result.await }).await {
                Ok(()) => {}
                Err(e) => {
                    log.error(&format!(
                        "hook error [{}:{}]: {}",
                        type_key, event.action, e
                    ));
                }
            }
        }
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
        let hooks = vec![HookConfig {
            name: "gmail".into(),
            path: "/hooks/gmail".into(),
            secret: Some("abc".into()),
            agent_id: None,
            session_key: None,
            enabled: true,
        }];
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
            name: "test".into(),
            path: "/hooks/test".into(),
            secret: Some("secret".into()),
            agent_id: Some("main".into()),
            session_key: None,
            enabled: true,
        };
        let json = serde_json::to_value(&cfg).unwrap();
        assert_eq!(json["name"], "test");
        assert_eq!(json["agentId"], "main");
    }

    #[test]
    fn hook_event_serde() {
        let event = InternalHookEvent::new(HookEventType::Command, "new", "default");
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "command");
        assert_eq!(json["action"], "new");
        assert_eq!(json["sessionKey"], "default");
    }

    #[test]
    fn hook_event_with_context() {
        let event = InternalHookEvent::new(HookEventType::Session, "reset", "s1")
            .with_context(serde_json::json!({"reason": "user request"}));
        assert_eq!(event.context["reason"], "user request");
    }

    #[tokio::test]
    async fn register_and_trigger_handler() {
        let reg = HookRegistry::from_config(None);
        let counter = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let counter2 = counter.clone();

        reg.register_handler(
            "command",
            Arc::new(move |_event| {
                let c = counter2.clone();
                Box::pin(async move {
                    c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                })
            }),
        )
        .await;

        assert!(reg.has_handlers("command").await);
        assert!(!reg.has_handlers("session").await);
        assert_eq!(reg.handler_count().await, 1);

        let event = InternalHookEvent::new(HookEventType::Command, "new", "default");
        reg.trigger_hook(event).await;

        assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn specific_event_key_matching() {
        let reg = HookRegistry::from_config(None);
        let general_counter = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let specific_counter = Arc::new(std::sync::atomic::AtomicU32::new(0));

        let gc = general_counter.clone();
        reg.register_handler(
            "command",
            Arc::new(move |_| {
                let c = gc.clone();
                Box::pin(async move {
                    c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                })
            }),
        )
        .await;

        let sc = specific_counter.clone();
        reg.register_handler(
            "command:new",
            Arc::new(move |_| {
                let c = sc.clone();
                Box::pin(async move {
                    c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                })
            }),
        )
        .await;

        // Trigger "command:new" — should invoke both general and specific handlers
        let event = InternalHookEvent::new(HookEventType::Command, "new", "s1");
        reg.trigger_hook(event).await;
        assert_eq!(general_counter.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            specific_counter.load(std::sync::atomic::Ordering::SeqCst),
            1
        );

        // Trigger "command:reset" — should invoke only general handler
        let event2 = InternalHookEvent::new(HookEventType::Command, "reset", "s1");
        reg.trigger_hook(event2).await;
        assert_eq!(general_counter.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(
            specific_counter.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[tokio::test]
    async fn clear_handlers() {
        let reg = HookRegistry::from_config(None);
        let counter = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let c = counter.clone();
        reg.register_handler(
            "gateway",
            Arc::new(move |_| {
                let c = c.clone();
                Box::pin(async move {
                    c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                })
            }),
        )
        .await;

        assert_eq!(reg.handler_count().await, 1);
        reg.clear_handlers().await;
        assert_eq!(reg.handler_count().await, 0);

        // Trigger after clear — counter should not change
        let event = InternalHookEvent::new(HookEventType::Gateway, "start", "");
        reg.trigger_hook(event).await;
        assert_eq!(counter.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn registered_event_keys() {
        let reg = HookRegistry::from_config(None);
        reg.register_handler("command", Arc::new(|_| Box::pin(async {})))
            .await;
        reg.register_handler("session:reset", Arc::new(|_| Box::pin(async {})))
            .await;

        let mut keys = reg.registered_event_keys().await;
        keys.sort();
        assert_eq!(keys, vec!["command", "session:reset"]);
    }
}
