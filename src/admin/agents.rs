use std::path::{Path, PathBuf};

use crate::config::loader::load_config;
use crate::workspace::{ensure_workspace, resolve_workspace_dir};

/// An agent entry for the admin UI.
pub struct AgentInfo {
    pub id: String,
    pub display_name: String,
    pub workspace_dir: String,
    pub is_default: bool,
    pub has_soul: bool,
    pub has_identity: bool,
    pub has_user: bool,
    pub has_heartbeat: bool,
    pub has_memory: bool,
    pub skill_count: usize,
}

/// Resolve the default workspace directory.
fn default_workspace() -> PathBuf {
    let cfg = load_config().unwrap_or_default();
    let ws_override = cfg
        .agents
        .as_ref()
        .and_then(|a| a.defaults.as_ref())
        .and_then(|d| d.workspace.as_deref());
    resolve_workspace_dir(ws_override)
}

/// Resolve workspace directory for a given agent id.
fn agent_workspace(agent_id: &str) -> PathBuf {
    let default_ws = default_workspace();
    if agent_id == "main" {
        return default_ws;
    }
    // Non-default agents get workspace-{id} next to the default workspace
    let parent = default_ws.parent().unwrap_or(Path::new("."));
    parent.join(format!("workspace-{}", agent_id))
}

/// List all agents (default + any workspace-* directories).
pub fn list_agents() -> Vec<AgentInfo> {
    let default_ws = default_workspace();
    let mut agents = Vec::new();

    // Default agent
    agents.push(build_agent_info("main", "默认 Agent", &default_ws, true));

    // Scan for workspace-{id} directories next to default workspace
    if let Some(parent) = default_ws.parent() {
        if let Ok(entries) = std::fs::read_dir(parent) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("workspace-") && entry.path().is_dir() {
                    let id = name.strip_prefix("workspace-").unwrap_or(&name);
                    if !id.is_empty() {
                        let display = format!("Agent: {}", id);
                        agents.push(build_agent_info(id, &display, &entry.path(), false));
                    }
                }
            }
        }
    }

    agents
}

fn build_agent_info(id: &str, display: &str, ws_dir: &Path, is_default: bool) -> AgentInfo {
    let has = |f: &str| ws_dir.join(f).exists();
    let skill_count = ws_dir
        .join("skills")
        .read_dir()
        .map(|rd| rd.filter(|e| e.as_ref().map(|e| e.path().is_dir()).unwrap_or(false)).count())
        .unwrap_or(0);

    AgentInfo {
        id: id.to_string(),
        display_name: display.to_string(),
        workspace_dir: ws_dir.to_string_lossy().to_string(),
        is_default,
        has_soul: has("SOUL.md"),
        has_identity: has("IDENTITY.md"),
        has_user: has("USER.md"),
        has_heartbeat: has("HEARTBEAT.md"),
        has_memory: has("MEMORY.md"),
        skill_count,
    }
}

/// Create a new agent by copying md files from default workspace.
pub fn create_agent(agent_id: &str) -> Result<PathBuf, String> {
    let id = agent_id.trim().to_lowercase();
    if id.is_empty() || id == "main" {
        return Err("invalid agent id".to_string());
    }
    // Only allow alphanumeric + hyphens
    if !id.chars().all(|c| c.is_alphanumeric() || c == '-') {
        return Err("agent id can only contain letters, numbers, and hyphens".to_string());
    }

    let ws_dir = agent_workspace(&id);
    if ws_dir.exists() {
        return Err(format!("agent '{}' already exists", id));
    }

    // Create workspace directory
    std::fs::create_dir_all(&ws_dir)
        .map_err(|e| format!("failed to create workspace: {e}"))?;

    // Copy md files from default workspace
    let default_ws = default_workspace();
    let files_to_copy = [
        "AGENTS.md",
        "SOUL.md",
        "IDENTITY.md",
        "USER.md",
        "TOOLS.md",
        "HEARTBEAT.md",
        "BOOTSTRAP.md",
    ];

    for fname in &files_to_copy {
        let src = default_ws.join(fname);
        let dst = ws_dir.join(fname);
        if src.exists() {
            let _ = std::fs::copy(&src, &dst);
        }
    }

    // Copy skills directory
    let src_skills = default_ws.join("skills");
    let dst_skills = ws_dir.join("skills");
    if src_skills.is_dir() {
        copy_dir_recursive(&src_skills, &dst_skills);
    }

    // If workspace files are still missing (e.g. default workspace was empty),
    // ensure_workspace will create them from embedded templates
    ensure_workspace(&ws_dir);

    Ok(ws_dir)
}

/// Delete an agent (remove its workspace directory).
pub fn delete_agent(agent_id: &str) -> Result<(), String> {
    let id = agent_id.trim().to_lowercase();
    if id == "main" {
        return Err("cannot delete default agent".to_string());
    }
    let ws_dir = agent_workspace(&id);
    if !ws_dir.exists() {
        return Err(format!("agent '{}' not found", id));
    }
    std::fs::remove_dir_all(&ws_dir)
        .map_err(|e| format!("failed to delete: {e}"))?;
    Ok(())
}

/// Build the session key for an agent (matches TS `buildAgentMainSessionKey`).
pub fn agent_session_key(agent_id: &str) -> String {
    if agent_id == "main" {
        "agent:main:main".to_string()
    } else {
        format!("agent:{}:main", agent_id.to_lowercase())
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    let _ = std::fs::create_dir_all(dst);
    if let Ok(entries) = std::fs::read_dir(src) {
        for entry in entries.flatten() {
            let src_path = entry.path();
            let dst_path = dst.join(entry.file_name());
            if src_path.is_dir() {
                copy_dir_recursive(&src_path, &dst_path);
            } else {
                let _ = std::fs::copy(&src_path, &dst_path);
            }
        }
    }
}
