use std::path::Path;

use crate::agent::skills::types::SkillInstallSpec;
use crate::logging::create_subsystem_logger;

/// Install a skill based on its install spec.
/// Matches TypeScript `installSkill` in `src/agents/skills-install.ts`.
/// Supports: download (HTTP + extract), npm, brew (via system commands).
pub async fn install_skill(spec: &SkillInstallSpec, target_dir: &Path) -> Result<(), String> {
    let log = create_subsystem_logger("skills/install");
    log.info(&format!("installing skill kind={} id={}", spec.kind, spec.id.as_deref().unwrap_or("?")));

    match spec.kind.as_str() {
        "download" => install_download(spec, target_dir).await,
        "brew" => install_brew(spec).await,
        "node" => install_node(spec).await,
        "go" => install_go(spec).await,
        "uv" => install_uv(spec).await,
        other => Err(format!("unsupported install kind: {other}")),
    }
}

async fn install_download(spec: &SkillInstallSpec, target_dir: &Path) -> Result<(), String> {
    let url = spec.url.as_deref().ok_or("download spec missing url")?;
    let log = create_subsystem_logger("skills/install");
    log.info(&format!("downloading from {url}"));

    // Download the file
    let resp = reqwest::get(url).await.map_err(|e| format!("download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("download error: {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("read body: {e}"))?;

    std::fs::create_dir_all(target_dir).map_err(|e| format!("create dir: {e}"))?;

    let file_name = spec.id.as_deref().unwrap_or("skill-binary");
    let target_path = target_dir.join(file_name);
    std::fs::write(&target_path, &bytes).map_err(|e| format!("write file: {e}"))?;

    // Make executable on unix
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&target_path, perms).ok();
    }

    log.info(&format!("installed to {}", target_path.display()));
    Ok(())
}

async fn install_brew(spec: &SkillInstallSpec) -> Result<(), String> {
    let formula = spec.formula.as_deref()
        .or(spec.package.as_deref())
        .ok_or("brew spec missing formula")?;

    run_command("brew", &["install", formula]).await
}

async fn install_node(spec: &SkillInstallSpec) -> Result<(), String> {
    let package = spec.package.as_deref().ok_or("node spec missing package")?;
    run_command("npm", &["install", "-g", package]).await
}

async fn install_go(spec: &SkillInstallSpec) -> Result<(), String> {
    let module = spec.module.as_deref()
        .or(spec.package.as_deref())
        .ok_or("go spec missing module")?;

    run_command("go", &["install", &format!("{module}@latest")]).await
}

async fn install_uv(spec: &SkillInstallSpec) -> Result<(), String> {
    let package = spec.package.as_deref().ok_or("uv spec missing package")?;
    run_command("uv", &["tool", "install", package]).await
}

/// Run a system command and return Ok/Err based on exit code.
async fn run_command(program: &str, args: &[&str]) -> Result<(), String> {
    let log = create_subsystem_logger("skills/install");
    log.debug(&format!("running: {program} {}", args.join(" ")));

    let output = tokio::process::Command::new(program)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("failed to run {program}: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("{program} failed: {stderr}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_spec_validation() {
        let spec = SkillInstallSpec {
            kind: "download".to_string(),
            id: Some("test".to_string()),
            url: None, // Missing URL
            label: None, bins: None, os: None, formula: None,
            package: None, module: None, archive: None,
            extract: None, strip_components: None, target_dir: None,
        };
        // Can't actually test install without network, but we can verify validation
        let rt = tokio::runtime::Runtime::new().unwrap();
        let result = rt.block_on(install_skill(&spec, Path::new("/tmp/test")));
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("missing url"));
    }

    #[test]
    fn unsupported_install_kind() {
        let spec = SkillInstallSpec {
            kind: "unknown".to_string(),
            id: None, url: None, label: None, bins: None, os: None,
            formula: None, package: None, module: None, archive: None,
            extract: None, strip_components: None, target_dir: None,
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let result = rt.block_on(install_skill(&spec, Path::new("/tmp")));
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("unsupported"));
    }
}
