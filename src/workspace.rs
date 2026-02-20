use std::path::{Path, PathBuf};

use crate::config::loader::resolve_state_dir;
use crate::logging::create_subsystem_logger;

/// Embedded workspace template files (compiled into the binary from rustcore/templates/).
/// Matches TypeScript templates in `docs/reference/templates/`.
struct Template {
    filename: &'static str,
    content: &'static str,
}

const TEMPLATES: &[Template] = &[
    Template {
        filename: "AGENTS.md",
        content: include_str!("../templates/AGENTS.md"),
    },
    Template {
        filename: "SOUL.md",
        content: include_str!("../templates/SOUL.md"),
    },
    Template {
        filename: "TOOLS.md",
        content: include_str!("../templates/TOOLS.md"),
    },
    Template {
        filename: "IDENTITY.md",
        content: include_str!("../templates/IDENTITY.md"),
    },
    Template {
        filename: "USER.md",
        content: include_str!("../templates/USER.md"),
    },
    Template {
        filename: "BOOTSTRAP.md",
        content: include_str!("../templates/BOOTSTRAP.md"),
    },
    Template {
        filename: "HEARTBEAT.md",
        content: include_str!("../templates/HEARTBEAT.md"),
    },
];

/// Strip YAML frontmatter (between `---` markers) from template content.
/// Matches TypeScript `stripFrontMatter` in `src/agents/workspace.ts`.
fn strip_frontmatter(content: &str) -> &str {
    if !content.starts_with("---") {
        return content;
    }
    // Find the closing `---` (must be on its own line)
    if let Some(end_idx) = content[3..].find("\n---") {
        let after = 3 + end_idx + "\n---".len();
        content[after..].trim_start_matches(['\r', '\n'])
    } else {
        content
    }
}

/// Resolve the workspace directory.
/// Priority:
/// 1. Config override (agents.defaults.workspace)
/// 2. exe 同目录下的 `workspace/`
/// 3. ~/.openclaw/workspace/
pub fn resolve_workspace_dir(workspace_override: Option<&str>) -> PathBuf {
    if let Some(ws) = workspace_override {
        return PathBuf::from(ws);
    }
    // Check exe directory first
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let local_ws = exe_dir.join("workspace");
            if local_ws.exists() {
                return local_ws;
            }
        }
    }
    resolve_state_dir().join("workspace")
}

/// Resolve workspace directory for a specific agent id.
/// Matches TypeScript `resolveAgentWorkspaceDir` in `src/agents/agent-scope.ts`.
/// - "main" (or default) → default workspace
/// - other ids → `workspace-{id}` next to the default workspace
pub fn resolve_agent_workspace_dir(workspace_override: Option<&str>, agent_id: &str) -> PathBuf {
    let default_ws = resolve_workspace_dir(workspace_override);
    let normalized = agent_id.trim().to_lowercase();
    if normalized.is_empty() || normalized == "main" {
        return default_ws;
    }
    let parent = default_ws.parent().unwrap_or(Path::new("."));
    let agent_ws = parent.join(format!("workspace-{}", normalized));
    if agent_ws.exists() {
        agent_ws
    } else {
        // Fall back to default workspace if agent-specific one doesn't exist
        default_ws
    }
}

/// Ensure the workspace directory exists and all template files are present.
/// Missing files are created from embedded templates; existing files are never overwritten.
/// Called on gateway startup.
/// Matches TypeScript `ensureAgentWorkspace` in `src/agents/workspace.ts`.
pub fn ensure_workspace(workspace_dir: &Path) {
    let log = create_subsystem_logger("workspace");

    // Create workspace directory if it doesn't exist
    if let Err(e) = std::fs::create_dir_all(workspace_dir) {
        log.warn(&format!(
            "failed to create workspace dir {}: {e}",
            workspace_dir.display()
        ));
        return;
    }

    let mut created = 0u32;
    for tmpl in TEMPLATES {
        let file_path = workspace_dir.join(tmpl.filename);
        if file_path.exists() {
            continue;
        }
        let content = strip_frontmatter(tmpl.content);
        match std::fs::write(&file_path, content) {
            Ok(()) => created += 1,
            Err(e) => {
                log.warn(&format!("failed to write {}: {e}", file_path.display()));
            }
        }
    }

    if created > 0 {
        log.info(&format!(
            "workspace ready: {} (created {created} template files)",
            workspace_dir.display()
        ));
    } else {
        log.info(&format!("workspace ready: {}", workspace_dir.display()));
    }

    // Deploy bundled skills to workspace/skills/
    ensure_bundled_skills(workspace_dir, &log);
}

/// Resolve the bundled skills source directory (external, next to exe).
/// Returns None if no skills/ directory is found next to the exe.
fn resolve_bundled_skills_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let skills_dir = exe_dir.join("skills");
            if skills_dir.is_dir() {
                return Some(skills_dir);
            }
        }
    }
    None
}

/// Copy bundled skills from exe's skills/ directory to workspace/skills/.
/// Only copies missing skills; never overwrites user-modified ones.
fn ensure_bundled_skills(workspace_dir: &Path, log: &crate::logging::SubsystemLogger) {
    let source_dir = match resolve_bundled_skills_dir() {
        Some(dir) => dir,
        None => {
            log.debug("no bundled skills/ directory found next to exe, skipping");
            return;
        }
    };

    let dest_skills_dir = workspace_dir.join("skills");
    if let Err(e) = std::fs::create_dir_all(&dest_skills_dir) {
        log.warn(&format!("failed to create workspace skills dir: {e}"));
        return;
    }

    let mut deployed = 0u32;
    // Iterate over subdirectories in the source skills/ directory
    let entries = match std::fs::read_dir(&source_dir) {
        Ok(entries) => entries,
        Err(e) => {
            log.warn(&format!(
                "failed to read skills dir {}: {e}",
                source_dir.display()
            ));
            return;
        }
    };

    for entry in entries.flatten() {
        let entry_path = entry.path();
        if !entry_path.is_dir() {
            continue;
        }
        let skill_md = entry_path.join("SKILL.md");
        if !skill_md.exists() {
            continue;
        }
        let skill_name = match entry_path.file_name() {
            Some(name) => name.to_string_lossy().to_string(),
            None => continue,
        };
        let dest_dir = dest_skills_dir.join(&skill_name);
        let dest_file = dest_dir.join("SKILL.md");
        if dest_file.exists() {
            continue;
        }
        if let Err(e) = std::fs::create_dir_all(&dest_dir) {
            log.warn(&format!(
                "failed to create skill dir {}: {e}",
                dest_dir.display()
            ));
            continue;
        }
        match std::fs::copy(&skill_md, &dest_file) {
            Ok(_) => deployed += 1,
            Err(e) => {
                log.warn(&format!("failed to copy skill {}: {e}", skill_name));
            }
        }
    }

    if deployed > 0 {
        log.info(&format!(
            "deployed {deployed} bundled skills from {} to {}",
            source_dir.display(),
            dest_skills_dir.display()
        ));
    }
}

/// Read a workspace file by name (e.g. "SOUL.md").
/// Returns `None` if the file doesn't exist or can't be read.
pub fn read_workspace_file(workspace_dir: &Path, filename: &str) -> Option<String> {
    let path = workspace_dir.join(filename);
    std::fs::read_to_string(&path).ok()
}

/// Workspace file names used for system prompt injection.
pub const PROMPT_FILES: &[&str] = &["AGENTS.md", "SOUL.md", "IDENTITY.md", "USER.md", "TOOLS.md"];

/// Read all prompt-relevant workspace files and return their contents.
/// Used to build the agent system prompt on each request.
pub fn read_prompt_files(workspace_dir: &Path) -> Vec<(String, String)> {
    let mut results = Vec::new();
    for &name in PROMPT_FILES {
        if let Some(content) = read_workspace_file(workspace_dir, name) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                results.push((name.to_string(), trimmed.to_string()));
            }
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn strip_frontmatter_with_yaml() {
        let input = "---\ntitle: Test\n---\n# Hello";
        assert_eq!(strip_frontmatter(input), "# Hello");
    }

    #[test]
    fn strip_frontmatter_no_frontmatter() {
        let input = "# Hello\nWorld";
        assert_eq!(strip_frontmatter(input), "# Hello\nWorld");
    }

    #[test]
    fn strip_frontmatter_unclosed() {
        let input = "---\ntitle: Test\n# No closing marker";
        assert_eq!(strip_frontmatter(input), input);
    }

    #[test]
    fn templates_are_embedded() {
        // Verify all templates are non-empty
        for tmpl in TEMPLATES {
            assert!(
                !tmpl.content.is_empty(),
                "template {} is empty",
                tmpl.filename
            );
        }
    }

    #[test]
    fn ensure_workspace_creates_files() {
        let tmp = std::env::temp_dir().join("openclaw-ws-test");
        let _ = fs::remove_dir_all(&tmp);
        ensure_workspace(&tmp);

        for tmpl in TEMPLATES {
            let path = tmp.join(tmpl.filename);
            assert!(path.exists(), "{} should exist", tmpl.filename);
            let content = fs::read_to_string(&path).unwrap();
            // Should NOT contain frontmatter
            assert!(
                !content.starts_with("---"),
                "{} should have frontmatter stripped",
                tmpl.filename
            );
        }

        // Cleanup
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn ensure_workspace_does_not_overwrite() {
        let tmp = std::env::temp_dir().join("openclaw-ws-test-no-overwrite");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        // Write a custom SOUL.md
        let custom = "# My Custom Soul";
        fs::write(tmp.join("SOUL.md"), custom).unwrap();

        ensure_workspace(&tmp);

        // Custom content should be preserved
        let content = fs::read_to_string(tmp.join("SOUL.md")).unwrap();
        assert_eq!(content, custom);

        // Other files should have been created
        assert!(tmp.join("AGENTS.md").exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
