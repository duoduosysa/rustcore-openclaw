use std::io::Read;
use std::process::Stdio;
use std::time::Duration;

#[test]
fn binary_still_runs_after_error_module() {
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
    assert!(
        stdout.contains("openclaw-gateway v2026.2.17"),
        "version string missing in: {stdout}"
    );
}
