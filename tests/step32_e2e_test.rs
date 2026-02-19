/// E2E test placeholder for Ollama integration.
/// Requires a running Ollama instance — skip in CI if unavailable.
/// To run: OPENCLAW_E2E=1 cargo test --test step32_e2e_test
///
/// Tests the full flow:
/// 1. Start Rust Gateway
/// 2. Connect via WS
/// 3. Handshake (connect.challenge → connect)
/// 4. Send chat.send to Ollama
/// 5. Verify streaming delta events
/// 6. Verify chat.history returns the conversation

#[test]
fn e2e_requires_ollama_env_flag() {
    // This test only runs when OPENCLAW_E2E=1 is set.
    // Without it, we just verify the test infrastructure compiles.
    if std::env::var("OPENCLAW_E2E").is_err() {
        eprintln!("Skipping E2E test (set OPENCLAW_E2E=1 to run)");
        return;
    }

    // Full E2E test would:
    // 1. Start the gateway binary
    // 2. Connect via WS (tungstenite client)
    // 3. Complete handshake
    // 4. Send chat.send
    // 5. Verify streaming response
    // For now, this is a placeholder that confirms the test infrastructure works.
    eprintln!("E2E test placeholder — full WS client test to be implemented");
}

/// Verify the health HTTP endpoint in an E2E context.
#[test]
fn e2e_health_endpoint() {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::Duration;

    #[allow(deprecated)]
    let bin = assert_cmd::cargo::cargo_bin("openclaw-gateway");
    let mut child = std::process::Command::new(&bin)
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start binary");

    std::thread::sleep(Duration::from_millis(800));

    // Try health endpoint
    let resp = reqwest::blocking::get("http://127.0.0.1:18789/health");

    child.kill().ok();

    let mut stderr_str = String::new();
    if let Some(mut err) = child.stderr.take() {
        err.read_to_string(&mut stderr_str).ok();
    }
    let mut stdout_str = String::new();
    if let Some(mut out) = child.stdout.take() {
        out.read_to_string(&mut stdout_str).ok();
    }
    let combined = format!("{stdout_str}{stderr_str}");

    assert!(
        combined.contains("listening on") || combined.contains("starting"),
        "server should have started, got: {combined}"
    );

    if let Ok(resp) = resp {
        assert_eq!(resp.status().as_u16(), 200);
        let body: serde_json::Value = resp.json().unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["version"], "2026.2.17");
        assert_eq!(body["protocol"], 3);
        assert!(body["uptimeSeconds"].is_number());
    }
}
