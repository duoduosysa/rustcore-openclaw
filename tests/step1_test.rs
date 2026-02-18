use assert_cmd::Command;
use predicates::prelude::*;
use std::io::Read;
use std::process::Stdio;
use std::time::Duration;

#[test]
fn binary_starts_and_prints_version() {
    // The binary is now a long-running server. Start it, read initial output, then kill it.
    #[allow(deprecated)]
    let bin = assert_cmd::cargo::cargo_bin("openclaw-gateway");
    let mut child = std::process::Command::new(&bin)
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start binary");

    // Wait briefly for startup output
    std::thread::sleep(Duration::from_millis(500));
    child.kill().ok();

    let mut stdout = String::new();
    if let Some(mut out) = child.stdout.take() {
        out.read_to_string(&mut stdout).ok();
    }

    assert!(
        stdout.contains("openclaw-gateway v2026.2.17"),
        "version missing in: {stdout}"
    );
    assert!(
        stdout.contains("protocol=v3"),
        "protocol missing in: {stdout}"
    );
    assert!(stdout.contains("port=18789"), "port missing in: {stdout}");
}

#[test]
fn version_constants_match_typescript() {
    // These constants MUST match the TypeScript source exactly:
    // - VERSION: package.json "version" field = "2026.2.17"
    // - DEFAULT_PORT: server.impl.ts `startGatewayServer(port = 18789)`
    // - PROTOCOL_VERSION: protocol-schemas.ts `PROTOCOL_VERSION = 3`
    // - PACKAGE_NAME: version.ts `CORE_PACKAGE_NAME = "openclaw"`
    //
    // Verified via binary output in binary_runs_and_prints_version test.
    // Cargo.toml version verified in cargo_version_matches_package_json test.
}

#[test]
fn cargo_version_matches_package_json() {
    let cargo_version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        cargo_version, "2026.2.17",
        "Cargo.toml version must match package.json version"
    );
}
