use std::path::Path;

/// Check if a skill binary exists on the system.
/// Matches TypeScript `hasBinary` in `src/agents/skills/config.ts`.
pub fn has_binary(name: &str) -> bool {
    which(name).is_some()
}

/// Resolve the current runtime platform string.
/// Matches TypeScript `resolveRuntimePlatform` in `src/agents/skills/config.ts`.
/// Returns strings like "linux-x64", "linux-arm64", "darwin-x64", "darwin-arm64", "win32-x64".
pub fn resolve_runtime_platform() -> String {
    let os = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "windows") {
        "win32"
    } else {
        "unknown"
    };

    let arch = if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "unknown"
    };

    format!("{os}-{arch}")
}

/// Simple `which` implementation — find a binary in PATH.
fn which(name: &str) -> Option<std::path::PathBuf> {
    let path_var = std::env::var("PATH").unwrap_or_default();
    let separator = if cfg!(windows) { ';' } else { ':' };

    for dir in path_var.split(separator) {
        let candidate = Path::new(dir).join(name);
        if candidate.exists() {
            return Some(candidate);
        }
        // On Windows, also check with .exe extension
        if cfg!(windows) {
            let with_exe = Path::new(dir).join(format!("{name}.exe"));
            if with_exe.exists() {
                return Some(with_exe);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_platform_is_valid() {
        let platform = resolve_runtime_platform();
        assert!(
            platform.contains('-'),
            "platform should be os-arch format, got: {platform}"
        );
        let parts: Vec<&str> = platform.split('-').collect();
        assert_eq!(parts.len(), 2);
        assert!(
            ["linux", "darwin", "win32", "unknown"].contains(&parts[0]),
            "unexpected os: {}",
            parts[0]
        );
        assert!(
            ["x64", "arm64", "unknown"].contains(&parts[1]),
            "unexpected arch: {}",
            parts[1]
        );
    }

    #[test]
    fn has_binary_finds_cargo() {
        // cargo should always be available in the test environment
        assert!(has_binary("cargo"), "cargo should be found in PATH");
    }

    #[test]
    fn has_binary_nonexistent() {
        assert!(!has_binary("definitely_not_a_real_binary_xyz123"));
    }
}
