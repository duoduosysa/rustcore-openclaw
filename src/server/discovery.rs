//! LAN gateway discovery — UDP multicast beacon + responder.
//! Matches TypeScript `src/gateway/server-discovery-runtime.ts` + `src/infra/bonjour-discovery.ts`.
//!
//! Two discovery mechanisms:
//! 1. **UDP beacon** — broadcasts gateway info on a multicast group periodically.
//! 2. **mDNS/Bonjour** — shells out to `dns-sd` (macOS) or `avahi-publish` (Linux).

use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::logging::create_subsystem_logger;
use crate::version;

/// Multicast group for OpenClaw gateway discovery.
const MULTICAST_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 79, 67); // "OC" in ASCII
/// Default multicast port.
const MULTICAST_PORT: u16 = 18790;
/// Default beacon broadcast interval.
const DEFAULT_BEACON_INTERVAL: Duration = Duration::from_secs(10);

/// Discovery beacon payload — broadcast on multicast.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryBeacon {
    pub service: String,
    pub version: String,
    pub port: u16,
    pub protocol: u32,
    pub machine_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_fingerprint: Option<String>,
    pub timestamp: u64,
}

impl DiscoveryBeacon {
    pub fn new(port: u16, machine_name: &str) -> Self {
        Self {
            service: "openclaw-gateway".to_string(),
            version: version::VERSION.to_string(),
            port,
            protocol: version::PROTOCOL_VERSION,
            machine_name: machine_name.to_string(),
            tls_enabled: None,
            tls_fingerprint: None,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        }
    }
}

/// Discovery service handle.
pub struct DiscoveryService {
    cancel: watch::Sender<bool>,
}

impl DiscoveryService {
    /// Start the UDP multicast discovery beacon.
    pub async fn start(port: u16, machine_name: &str) -> Result<Self, String> {
        Self::start_with_options(port, machine_name, DEFAULT_BEACON_INTERVAL).await
    }

    /// Start with custom interval.
    pub async fn start_with_options(
        port: u16,
        machine_name: &str,
        interval: Duration,
    ) -> Result<Self, String> {
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let beacon = DiscoveryBeacon::new(port, machine_name);

        // Try to bind UDP socket for multicast
        let socket = tokio::net::UdpSocket::bind("0.0.0.0:0")
            .await
            .map_err(|e| format!("bind discovery socket: {e}"))?;

        let multicast_addr = SocketAddrV4::new(MULTICAST_GROUP, MULTICAST_PORT);

        tokio::spawn(async move {
            let log = create_subsystem_logger("discovery");
            log.info(&format!(
                "discovery beacon started (multicast={}:{}, interval={}s)",
                MULTICAST_GROUP,
                MULTICAST_PORT,
                interval.as_secs()
            ));

            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = ticker.tick() => {}
                    _ = cancel_rx.changed() => {
                        log.debug("discovery beacon stopped");
                        break;
                    }
                }

                let mut current_beacon = beacon.clone();
                current_beacon.timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);

                match serde_json::to_vec(&current_beacon) {
                    Ok(data) => {
                        if let Err(e) = socket.send_to(&data, multicast_addr).await {
                            log.debug(&format!("beacon send failed: {e}"));
                        }
                    }
                    Err(e) => {
                        log.warn(&format!("beacon serialize failed: {e}"));
                    }
                }
            }
        });

        Ok(Self { cancel: cancel_tx })
    }

    /// Stop the discovery service.
    pub fn stop(&self) {
        let _ = self.cancel.send(true);
    }

    /// Start a listener for discovery beacons on the network.
    /// Returns received beacons via a channel.
    pub async fn start_listener() -> Result<DiscoveryListener, String> {
        let socket = tokio::net::UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, MULTICAST_PORT))
            .await
            .map_err(|e| format!("bind listener: {e}"))?;

        socket
            .join_multicast_v4(MULTICAST_GROUP, Ipv4Addr::UNSPECIFIED)
            .map_err(|e| format!("join multicast: {e}"))?;

        let (tx, rx) = tokio::sync::mpsc::channel(32);
        let (cancel_tx, mut cancel_rx) = watch::channel(false);

        tokio::spawn(async move {
            let log = create_subsystem_logger("discovery/listener");
            let mut buf = vec![0u8; 4096];

            loop {
                tokio::select! {
                    result = socket.recv_from(&mut buf) => {
                        match result {
                            Ok((len, addr)) => {
                                if let Ok(beacon) = serde_json::from_slice::<DiscoveryBeacon>(&buf[..len]) {
                                    log.debug(&format!(
                                        "discovered {} v{} at {}:{}",
                                        beacon.machine_name, beacon.version, addr.ip(), beacon.port
                                    ));
                                    let _ = tx.send((beacon, addr.ip().to_string())).await;
                                }
                            }
                            Err(e) => {
                                log.debug(&format!("listener recv error: {e}"));
                            }
                        }
                    }
                    _ = cancel_rx.changed() => {
                        break;
                    }
                }
            }
        });

        Ok(DiscoveryListener {
            rx,
            cancel: cancel_tx,
        })
    }
}

impl Drop for DiscoveryService {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Listener for discovery beacons from other gateways.
pub struct DiscoveryListener {
    pub rx: tokio::sync::mpsc::Receiver<(DiscoveryBeacon, String)>,
    cancel: watch::Sender<bool>,
}

impl DiscoveryListener {
    /// Receive the next discovered beacon.
    pub async fn recv(&mut self) -> Option<(DiscoveryBeacon, String)> {
        self.rx.recv().await
    }

    /// Stop listening.
    pub fn stop(&self) {
        let _ = self.cancel.send(true);
    }
}

/// Start mDNS/Bonjour advertisement via system tools.
/// Returns a handle to stop the advertisement.
///
/// - macOS: `dns-sd -R "name" _openclaw._tcp local <port>`
/// - Linux: `avahi-publish -s "name" _openclaw._tcp <port>`
pub async fn start_mdns_advertiser(
    instance_name: &str,
    port: u16,
) -> Result<MdnsAdvertiser, String> {
    let log = create_subsystem_logger("discovery/mdns");

    let (cmd, args) = if cfg!(target_os = "macos") {
        (
            "dns-sd",
            vec![
                "-R".to_string(),
                instance_name.to_string(),
                "_openclaw._tcp".to_string(),
                "local".to_string(),
                port.to_string(),
            ],
        )
    } else if cfg!(target_os = "linux") {
        (
            "avahi-publish",
            vec![
                "-s".to_string(),
                instance_name.to_string(),
                "_openclaw._tcp".to_string(),
                port.to_string(),
            ],
        )
    } else {
        return Err("mDNS not supported on this platform".to_string());
    };

    let child = tokio::process::Command::new(cmd)
        .args(&args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn {cmd}: {e}"))?;

    log.info(&format!("mDNS advertiser started: {instance_name} on port {port}"));

    Ok(MdnsAdvertiser { child })
}

/// Handle for an mDNS/Bonjour advertisement process.
pub struct MdnsAdvertiser {
    child: tokio::process::Child,
}

impl MdnsAdvertiser {
    /// Stop the mDNS advertisement.
    pub fn stop(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for MdnsAdvertiser {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacon_serialization() {
        let beacon = DiscoveryBeacon::new(18789, "test-machine");
        let json = serde_json::to_value(&beacon).unwrap();
        assert_eq!(json["service"], "openclaw-gateway");
        assert_eq!(json["port"], 18789);
        assert_eq!(json["machineName"], "test-machine");
        assert!(json["version"].as_str().is_some());
    }

    #[test]
    fn beacon_deserialization() {
        let json = r#"{
            "service": "openclaw-gateway",
            "version": "2026.2.17",
            "port": 18789,
            "protocol": 3,
            "machineName": "pi-zero",
            "timestamp": 1700000000000
        }"#;
        let beacon: DiscoveryBeacon = serde_json::from_str(json).unwrap();
        assert_eq!(beacon.port, 18789);
        assert_eq!(beacon.machine_name, "pi-zero");
        assert_eq!(beacon.protocol, 3);
    }

    #[test]
    fn beacon_with_tls() {
        let mut beacon = DiscoveryBeacon::new(18789, "secure-gw");
        beacon.tls_enabled = Some(true);
        beacon.tls_fingerprint = Some("sha256:abc123".into());
        let json = serde_json::to_string(&beacon).unwrap();
        assert!(json.contains("tlsEnabled"));
        assert!(json.contains("sha256:abc123"));
    }

    #[test]
    fn beacon_without_tls_omits_fields() {
        let beacon = DiscoveryBeacon::new(18789, "plain-gw");
        let json = serde_json::to_string(&beacon).unwrap();
        assert!(!json.contains("tlsEnabled"));
        assert!(!json.contains("tlsFingerprint"));
    }

    #[tokio::test]
    async fn discovery_service_starts_and_stops() {
        let svc = DiscoveryService::start_with_options(
            18789,
            "test",
            Duration::from_millis(100),
        )
        .await;

        // Service should start successfully
        assert!(svc.is_ok());
        let svc = svc.unwrap();

        // Give it a tick
        tokio::time::sleep(Duration::from_millis(150)).await;

        // Stop should not panic
        svc.stop();
    }
}
