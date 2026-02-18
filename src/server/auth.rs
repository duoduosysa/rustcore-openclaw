use std::net::IpAddr;

use crate::config::types::{GatewayAuthConfig, GatewayAuthMode, OpenClawConfig};

/// Result of gateway authentication attempt.
/// Matches TypeScript `GatewayAuthResult` in `src/gateway/auth.ts`.
#[derive(Debug, Clone)]
pub struct GatewayAuthResult {
    pub ok: bool,
    pub method: Option<String>,
    pub reason: Option<String>,
}

impl GatewayAuthResult {
    pub fn success(method: &str) -> Self {
        Self {
            ok: true,
            method: Some(method.to_string()),
            reason: None,
        }
    }

    pub fn failure(reason: &str) -> Self {
        Self {
            ok: false,
            method: None,
            reason: Some(reason.to_string()),
        }
    }
}

/// Resolve the effective auth config from the OpenClawConfig.
/// Matches TypeScript `resolveGatewayAuth` in `src/gateway/auth.ts`.
pub fn resolve_gateway_auth(config: &OpenClawConfig) -> ResolvedGatewayAuth {
    let auth = config
        .gateway
        .as_ref()
        .and_then(|g| g.auth.as_ref());

    match auth {
        Some(auth_cfg) => {
            let mode = auth_cfg.mode.clone().unwrap_or_else(|| {
                if auth_cfg.token.is_some() {
                    GatewayAuthMode::Token
                } else if auth_cfg.password.is_some() {
                    GatewayAuthMode::Password
                } else {
                    GatewayAuthMode::Token
                }
            });
            ResolvedGatewayAuth {
                mode,
                token: auth_cfg.token.clone(),
                password: auth_cfg.password.clone(),
                allow_tailscale: auth_cfg.allow_tailscale.unwrap_or(false),
            }
        }
        None => ResolvedGatewayAuth {
            mode: GatewayAuthMode::Token,
            token: None,
            password: None,
            allow_tailscale: false,
        },
    }
}

/// Resolved gateway auth configuration.
#[derive(Debug, Clone)]
pub struct ResolvedGatewayAuth {
    pub mode: GatewayAuthMode,
    pub token: Option<String>,
    pub password: Option<String>,
    pub allow_tailscale: bool,
}

/// Check if an IP address is a loopback address.
/// Matches TypeScript `isLoopbackAddress` in `src/gateway/net.ts`.
pub fn is_loopback_address(addr: &str) -> bool {
    if addr == "127.0.0.1" || addr == "::1" || addr == "localhost" {
        return true;
    }
    if let Ok(ip) = addr.parse::<IpAddr>() {
        return ip.is_loopback();
    }
    false
}

/// Authorize a gateway connect request.
/// Matches TypeScript `authorizeGatewayConnect` in `src/gateway/auth.ts`.
pub fn authorize_gateway_connect(
    auth: &ResolvedGatewayAuth,
    connect_token: Option<&str>,
    connect_password: Option<&str>,
    client_ip: Option<&str>,
) -> GatewayAuthResult {
    // Loopback connections are always allowed (local direct)
    if let Some(ip) = client_ip {
        if is_loopback_address(ip) {
            return GatewayAuthResult::success("loopback");
        }
    }

    match auth.mode {
        GatewayAuthMode::Token => {
            let Some(expected) = &auth.token else {
                return GatewayAuthResult::failure("token_missing_config");
            };
            let Some(provided) = connect_token else {
                return GatewayAuthResult::failure("token_missing");
            };
            if constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
                GatewayAuthResult::success("token")
            } else {
                GatewayAuthResult::failure("token_mismatch")
            }
        }
        GatewayAuthMode::Password => {
            let Some(expected) = &auth.password else {
                return GatewayAuthResult::failure("password_missing_config");
            };
            let Some(provided) = connect_password else {
                return GatewayAuthResult::failure("password_missing");
            };
            if constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
                GatewayAuthResult::success("password")
            } else {
                GatewayAuthResult::failure("password_mismatch")
            }
        }
        GatewayAuthMode::TrustedProxy => {
            // Trusted proxy auth requires additional header checks (Phase 2)
            GatewayAuthResult::failure("trusted_proxy_not_implemented")
        }
    }
}

/// Constant-time comparison to prevent timing attacks.
/// Matches TypeScript `safeEqualSecret` in `src/gateway/auth.ts`.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_detection() {
        assert!(is_loopback_address("127.0.0.1"));
        assert!(is_loopback_address("::1"));
        assert!(is_loopback_address("localhost"));
        assert!(!is_loopback_address("192.168.1.1"));
        assert!(!is_loopback_address("10.0.0.1"));
        assert!(!is_loopback_address("0.0.0.0"));
    }

    #[test]
    fn token_auth_success() {
        let auth = ResolvedGatewayAuth {
            mode: GatewayAuthMode::Token,
            token: Some("secret123".to_string()),
            password: None,
            allow_tailscale: false,
        };
        let result = authorize_gateway_connect(&auth, Some("secret123"), None, Some("10.0.0.1"));
        assert!(result.ok);
        assert_eq!(result.method.unwrap(), "token");
    }

    #[test]
    fn token_auth_failure() {
        let auth = ResolvedGatewayAuth {
            mode: GatewayAuthMode::Token,
            token: Some("secret123".to_string()),
            password: None,
            allow_tailscale: false,
        };
        let result = authorize_gateway_connect(&auth, Some("wrong"), None, Some("10.0.0.1"));
        assert!(!result.ok);
        assert_eq!(result.reason.unwrap(), "token_mismatch");
    }

    #[test]
    fn token_auth_missing() {
        let auth = ResolvedGatewayAuth {
            mode: GatewayAuthMode::Token,
            token: Some("secret123".to_string()),
            password: None,
            allow_tailscale: false,
        };
        let result = authorize_gateway_connect(&auth, None, None, Some("10.0.0.1"));
        assert!(!result.ok);
        assert_eq!(result.reason.unwrap(), "token_missing");
    }

    #[test]
    fn password_auth_success() {
        let auth = ResolvedGatewayAuth {
            mode: GatewayAuthMode::Password,
            token: None,
            password: Some("mypass".to_string()),
            allow_tailscale: false,
        };
        let result = authorize_gateway_connect(&auth, None, Some("mypass"), Some("10.0.0.1"));
        assert!(result.ok);
        assert_eq!(result.method.unwrap(), "password");
    }

    #[test]
    fn loopback_bypasses_auth() {
        let auth = ResolvedGatewayAuth {
            mode: GatewayAuthMode::Token,
            token: Some("secret".to_string()),
            password: None,
            allow_tailscale: false,
        };
        // No token provided, but loopback IP should bypass
        let result = authorize_gateway_connect(&auth, None, None, Some("127.0.0.1"));
        assert!(result.ok);
        assert_eq!(result.method.unwrap(), "loopback");
    }

    #[test]
    fn no_token_configured() {
        let auth = ResolvedGatewayAuth {
            mode: GatewayAuthMode::Token,
            token: None,
            password: None,
            allow_tailscale: false,
        };
        let result = authorize_gateway_connect(&auth, Some("anything"), None, Some("10.0.0.1"));
        assert!(!result.ok);
        assert_eq!(result.reason.unwrap(), "token_missing_config");
    }

    #[test]
    fn resolve_auth_from_config() {
        let json = r#"{"gateway":{"auth":{"mode":"token","token":"my-secret"}}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        let auth = resolve_gateway_auth(&cfg);
        assert_eq!(auth.mode, GatewayAuthMode::Token);
        assert_eq!(auth.token.unwrap(), "my-secret");
    }

    #[test]
    fn resolve_auth_infers_mode_from_token() {
        let json = r#"{"gateway":{"auth":{"token":"inferred"}}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        let auth = resolve_gateway_auth(&cfg);
        assert_eq!(auth.mode, GatewayAuthMode::Token);
    }

    #[test]
    fn resolve_auth_infers_mode_from_password() {
        let json = r#"{"gateway":{"auth":{"password":"secret"}}}"#;
        let cfg: OpenClawConfig = serde_json::from_str(json).unwrap();
        let auth = resolve_gateway_auth(&cfg);
        assert_eq!(auth.mode, GatewayAuthMode::Password);
    }

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq(b"hello", b"hello"));
        assert!(!constant_time_eq(b"hello", b"world"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }
}
