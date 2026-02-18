use std::path::Path;
use std::time::Duration;

use crate::logging::create_subsystem_logger;

/// Result of a tool execution.
#[derive(Debug, Clone)]
pub struct ToolExecResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
}

/// Run a command with a timeout.
/// Matches TypeScript `runCommandWithTimeout` in `src/process/exec.ts`.
pub async fn run_command_with_timeout(
    command: &str,
    args: &[&str],
    cwd: Option<&Path>,
    timeout: Duration,
    env: Option<&[(&str, &str)]>,
) -> Result<ToolExecResult, String> {
    let log = create_subsystem_logger("tools/exec");
    log.debug(&format!("exec: {command} {}", args.join(" ")));

    let mut cmd = tokio::process::Command::new(command);
    cmd.args(args);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    if let Some(env_vars) = env {
        for (k, v) in env_vars {
            cmd.env(k, v);
        }
    }

    let child = cmd.spawn().map_err(|e| format!("spawn {command}: {e}"))?;

    // Wait with timeout
    let result = tokio::time::timeout(timeout, child.wait_with_output()).await;

    match result {
        Ok(Ok(output)) => {
            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            let exit_code = output.status.code();

            log.debug(&format!(
                "exec done: exit={} stdout={}B stderr={}B",
                exit_code.map(|c| c.to_string()).unwrap_or("?".into()),
                stdout.len(),
                stderr.len()
            ));

            Ok(ToolExecResult {
                stdout,
                stderr,
                exit_code,
                timed_out: false,
            })
        }
        Ok(Err(e)) => Err(format!("exec error: {e}")),
        Err(_) => {
            log.warn(&format!(
                "exec timed out after {}s: {command}",
                timeout.as_secs()
            ));
            Ok(ToolExecResult {
                stdout: String::new(),
                stderr: format!("command timed out after {}s", timeout.as_secs()),
                exit_code: None,
                timed_out: true,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn run_echo_command() {
        // Use a command that works on both Windows and Unix
        let (cmd, args) = if cfg!(windows) {
            ("cmd", vec!["/C", "echo hello"])
        } else {
            ("echo", vec!["hello"])
        };

        let result = run_command_with_timeout(cmd, &args, None, Duration::from_secs(5), None)
            .await
            .unwrap();

        assert!(!result.timed_out);
        assert_eq!(result.exit_code, Some(0));
        assert!(result.stdout.trim().contains("hello"));
    }

    #[tokio::test]
    async fn run_failing_command() {
        let (cmd, args) = if cfg!(windows) {
            ("cmd", vec!["/C", "exit 42"])
        } else {
            ("sh", vec!["-c", "exit 42"])
        };

        let result = run_command_with_timeout(cmd, &args, None, Duration::from_secs(5), None)
            .await
            .unwrap();

        assert_eq!(result.exit_code, Some(42));
    }

    #[tokio::test]
    async fn run_nonexistent_command() {
        let result = run_command_with_timeout(
            "nonexistent_cmd_xyz",
            &[],
            None,
            Duration::from_secs(1),
            None,
        )
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn timeout_works() {
        let (cmd, args) = if cfg!(windows) {
            ("ping", vec!["-n", "20", "127.0.0.1"])
        } else {
            ("sleep", vec!["10"])
        };

        let result = run_command_with_timeout(cmd, &args, None, Duration::from_millis(200), None)
            .await
            .unwrap();

        assert!(result.timed_out);
    }
}
