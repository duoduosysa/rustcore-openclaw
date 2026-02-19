//! Tailscale integration — CLI-based status detection and exposure.
//! Matches TypeScript `src/gateway/server-tailscale.ts` + `src/infra/tailscale.ts`.

use serde::{Deserialize, Serialize};

use crate::logging::create_subsystem_logger;

/// Tailscale exposure mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TailscaleMode {
    Off,
    Serve,
    Funnel,
}

impl Default for TailscaleMode {
    fn default() -> Self {
        Self::Off
    }
}

/// Tailscale status from `tailscale status --json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct TailscaleStatus {
    #[serde(default)]
    pub backend_state: String,
    #[serde(default, rename = "Self")]
    pub self_node: Option<TailscaleSelfNode>,
    #[serde(default, rename = "TailscaleIPs")]
    pub tailscale_ips: Vec<String>,
}

/// Self node info from Tailscale status.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct TailscaleSelfNode {
    #[serde(default, rename = "DNSName")]
    pub dns_name: String,
    #[serde(default, rename = "TailscaleIPs")]
    pub tailscale_ips: Vec<String>,
    #[serde(default)]
    pub online: bool,
    #[serde(default, rename = "HostName")]
    pub host_name: String,
}

/// Get Tailscale status by calling `tailscale status --json`.
pub async fn get_tailscale_status() -> Result<TailscaleStatus, String> {
    let output = tokio::process::Command::new("tailscale")
        .args(["status", "--json"])
        .output()
        .await
        .map_err(|e| format!("tailscale not found: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("tailscale status failed: {stderr}"));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    // Parse JSON, handling noisy output (extra lines before/after JSON)
    let json_str = extract_json_object(&stdout)
        .ok_or_else(|| "no JSON object in tailscale output".to_string())?;

    serde_json::from_str(json_str).map_err(|e| format!("parse tailscale status: {e}"))
}

/// Get Tailscale hostname (e.g. "machine.tailnet-name.ts.net").
pub async fn get_tailnet_hostname() -> Result<String, String> {
    let status = get_tailscale_status().await?;
    let self_node = status
        .self_node
        .ok_or_else(|| "no self node in tailscale status".to_string())?;
    let dns = self_node.dns_name.trim_end_matches('.').to_string();
    if dns.is_empty() {
        return Err("empty DNS name".to_string());
    }
    Ok(dns)
}

/// Get Tailscale IPv4 address (100.x.y.z).
pub async fn get_tailscale_ipv4() -> Result<String, String> {
    let status = get_tailscale_status().await?;
    let ips = status
        .self_node
        .map(|n| n.tailscale_ips)
        .or(Some(status.tailscale_ips))
        .unwrap_or_default();
    ips.iter()
        .find(|ip| ip.starts_with("100."))
        .cloned()
        .ok_or_else(|| "no Tailscale IPv4 address found".to_string())
}

/// Enable `tailscale serve` to expose a local port via HTTPS on the tailnet.
pub async fn enable_tailscale_serve(port: u16) -> Result<(), String> {
    run_tailscale_cmd(&["serve", "--bg", &format!("http://127.0.0.1:{port}")]).await
}

/// Disable `tailscale serve`.
pub async fn disable_tailscale_serve() -> Result<(), String> {
    run_tailscale_cmd(&["serve", "--bg", "off"]).await
}

/// Enable `tailscale funnel` to expose a local port publicly.
pub async fn enable_tailscale_funnel(port: u16) -> Result<(), String> {
    run_tailscale_cmd(&["funnel", "--bg", &format!("http://127.0.0.1:{port}")]).await
}

/// Disable `tailscale funnel`.
pub async fn disable_tailscale_funnel() -> Result<(), String> {
    run_tailscale_cmd(&["funnel", "--bg", "off"]).await
}

/// Start Tailscale exposure based on mode.
/// Returns a cleanup function (as a boxed future) if `reset_on_exit` is true.
/// Matches TS `startGatewayTailscaleExposure()`.
pub async fn start_tailscale_exposure(
    mode: &TailscaleMode,
    port: u16,
    reset_on_exit: bool,
) -> Option<TailscaleCleanup> {
    let log = create_subsystem_logger("tailscale");

    if *mode == TailscaleMode::Off {
        return None;
    }

    let result = match mode {
        TailscaleMode::Serve => enable_tailscale_serve(port).await,
        TailscaleMode::Funnel => enable_tailscale_funnel(port).await,
        TailscaleMode::Off => unreachable!(),
    };

    match result {
        Ok(()) => {
            match get_tailnet_hostname().await {
                Ok(host) => log.info(&format!("{mode:?} enabled: https://{host}/")),
                Err(_) => log.info(&format!("{mode:?} enabled")),
            }
        }
        Err(e) => {
            log.warn(&format!("{mode:?} failed: {e}"));
        }
    }

    if reset_on_exit {
        Some(TailscaleCleanup {
            mode: mode.clone(),
        })
    } else {
        None
    }
}

/// Handle for cleaning up Tailscale exposure on shutdown.
pub struct TailscaleCleanup {
    mode: TailscaleMode,
}

impl TailscaleCleanup {
    /// Disable the Tailscale exposure.
    pub async fn cleanup(&self) {
        let log = create_subsystem_logger("tailscale");
        let result = match self.mode {
            TailscaleMode::Serve => disable_tailscale_serve().await,
            TailscaleMode::Funnel => disable_tailscale_funnel().await,
            TailscaleMode::Off => Ok(()),
        };
        if let Err(e) = result {
            log.warn(&format!("{:?} cleanup failed: {e}", self.mode));
        }
    }
}

/// Run a tailscale CLI command.
async fn run_tailscale_cmd(args: &[&str]) -> Result<(), String> {
    let output = tokio::process::Command::new("tailscale")
        .args(args)
        .output()
        .await
        .map_err(|e| format!("tailscale: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("tailscale {}: {stderr}", args.join(" ")));
    }
    Ok(())
}

/// Extract the first JSON object from potentially noisy output.
fn extract_json_object(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end > start {
        Some(&trimmed[start..=end])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_tailscale_status_json() {
        let json = r#"{
            "BackendState": "Running",
            "Self": {
                "DNSName": "pi-zero.tail12345.ts.net.",
                "TailscaleIPs": ["100.64.1.2", "fd7a:115c:a1e0::1"],
                "Online": true,
                "HostName": "pi-zero"
            },
            "TailscaleIPs": ["100.64.1.2"]
        }"#;
        let status: TailscaleStatus = serde_json::from_str(json).unwrap();
        assert_eq!(status.backend_state, "Running");
        let self_node = status.self_node.unwrap();
        assert_eq!(self_node.host_name, "pi-zero");
        assert!(self_node.dns_name.contains("ts.net"));
        assert_eq!(self_node.tailscale_ips[0], "100.64.1.2");
    }

    #[test]
    fn parse_minimal_status() {
        let json = r#"{"BackendState": "Stopped"}"#;
        let status: TailscaleStatus = serde_json::from_str(json).unwrap();
        assert_eq!(status.backend_state, "Stopped");
        assert!(status.self_node.is_none());
    }

    #[test]
    fn extract_json_from_noisy_output() {
        let noisy = "some warning\n{\"BackendState\":\"Running\"}\nsome trailing";
        let extracted = extract_json_object(noisy).unwrap();
        assert_eq!(extracted, r#"{"BackendState":"Running"}"#);
    }

    #[test]
    fn extract_json_no_json() {
        assert!(extract_json_object("no json here").is_none());
    }

    #[test]
    fn tailscale_mode_default() {
        assert_eq!(TailscaleMode::default(), TailscaleMode::Off);
    }

    #[test]
    fn tailscale_mode_serde() {
        let json = serde_json::to_string(&TailscaleMode::Funnel).unwrap();
        assert_eq!(json, r#""funnel""#);
        let mode: TailscaleMode = serde_json::from_str(r#""serve""#).unwrap();
        assert_eq!(mode, TailscaleMode::Serve);
    }

    #[test]
    fn dns_name_trailing_dot_stripped() {
        let json = r#"{
            "BackendState": "Running",
            "Self": {
                "DNSName": "host.tailnet.ts.net.",
                "TailscaleIPs": ["100.64.1.1"],
                "Online": true,
                "HostName": "host"
            }
        }"#;
        let status: TailscaleStatus = serde_json::from_str(json).unwrap();
        let dns = status
            .self_node
            .unwrap()
            .dns_name
            .trim_end_matches('.')
            .to_string();
        assert_eq!(dns, "host.tailnet.ts.net");
    }
}
