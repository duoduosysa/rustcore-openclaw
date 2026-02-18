use std::io::Read;
use std::process::Stdio;
use std::time::Duration;

fn start_and_capture_output() -> String {
    #[allow(deprecated)]
    let bin = assert_cmd::cargo::cargo_bin("openclaw-gateway");
    let mut child = std::process::Command::new(&bin)
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start binary");

    std::thread::sleep(Duration::from_millis(500));
    child.kill().ok();

    let mut stdout = String::new();
    if let Some(mut out) = child.stdout.take() {
        out.read_to_string(&mut stdout).ok();
    }
    stdout
}

#[test]
fn binary_outputs_subsystem_prefix() {
    let stdout = start_and_capture_output();
    assert!(
        stdout.contains("subsystem=gateway"),
        "output should contain subsystem=gateway, got: {stdout}"
    );
    assert!(
        stdout.contains("openclaw-gateway v2026.2.17"),
        "output should contain version string, got: {stdout}"
    );
}

#[test]
fn binary_still_shows_version_protocol_port() {
    let stdout = start_and_capture_output();
    assert!(
        stdout.contains("protocol=v3"),
        "missing protocol=v3 in: {stdout}"
    );
    assert!(
        stdout.contains("port=18789"),
        "missing port=18789 in: {stdout}"
    );
}
