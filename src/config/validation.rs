//! Config validation — schema checks matching TypeScript zod validation.
//! Matches TypeScript `src/config/validation.ts`.

use crate::config::types::OpenClawConfig;

/// Validation error with field path and message.
#[derive(Debug, Clone)]
pub struct ValidationError {
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// Validate an OpenClawConfig, returning all validation errors.
/// Matches TS zod schema validation in `src/config/validation.ts`.
pub fn validate_config(config: &OpenClawConfig) -> Vec<ValidationError> {
    let mut errors = Vec::new();

    // Validate gateway port range
    let port = config.gateway_port();
    if port == 0 || port > 65535 {
        errors.push(ValidationError {
            path: "gateway.port".into(),
            message: format!("port must be 1-65535, got {port}"),
        });
    }

    // Validate auth config
    if let Some(gw) = &config.gateway {
        if let Some(auth) = &gw.auth {
            if let Some(mode) = &auth.mode {
                use crate::config::types::GatewayAuthMode;
                if *mode == GatewayAuthMode::Token {
                    if auth.token.as_ref().map_or(true, |t| t.trim().is_empty()) {
                        errors.push(ValidationError {
                            path: "gateway.auth.token".into(),
                            message: "token required when auth mode is 'token'".into(),
                        });
                    }
                }
            }
        }
    }

    // Validate agents list
    if let Some(agents) = &config.agents {
        if let Some(list) = &agents.list {
            let mut seen_ids = std::collections::HashSet::new();
            for (i, agent) in list.iter().enumerate() {
                if agent.id.trim().is_empty() {
                    errors.push(ValidationError {
                        path: format!("agents.list[{i}].id"),
                        message: "agent id cannot be empty".into(),
                    });
                } else if !seen_ids.insert(&agent.id) {
                    errors.push(ValidationError {
                        path: format!("agents.list[{i}].id"),
                        message: format!("duplicate agent id: {}", agent.id),
                    });
                }
            }
        }
    }

    errors
}

/// Check if config is valid (no errors).
pub fn is_valid_config(config: &OpenClawConfig) -> bool {
    validate_config(config).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let config = OpenClawConfig::default();
        assert!(is_valid_config(&config));
    }

    #[test]
    fn valid_config_with_agents() {
        let config = crate::config::loader::parse_config_str(
            r#"{
            gateway: { port: 18789 },
            agents: { list: [{ id: "main" }, { id: "coder" }] }
        }"#,
        )
        .unwrap();
        assert!(is_valid_config(&config));
    }

    #[test]
    fn duplicate_agent_ids() {
        let config = crate::config::loader::parse_config_str(
            r#"{
            agents: { list: [{ id: "main" }, { id: "main" }] }
        }"#,
        )
        .unwrap();
        let errors = validate_config(&config);
        assert!(!errors.is_empty());
        assert!(errors.iter().any(|e| e.message.contains("duplicate")));
    }
}
