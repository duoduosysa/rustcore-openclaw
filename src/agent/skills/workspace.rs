use std::collections::HashMap;
use std::path::Path;

use crate::agent::skills::types::{
    SkillEntry, SkillInvocationPolicy, SkillMetadata, SkillSnapshot,
};

/// Parse SKILL.md frontmatter (YAML-like key: value block between --- delimiters).
/// Matches TypeScript `parseFrontmatter` in `src/agents/skills/frontmatter.ts`.
pub fn parse_frontmatter(content: &str) -> HashMap<String, String> {
    let mut result = HashMap::new();
    let trimmed = content.trim();

    if !trimmed.starts_with("---") {
        return result;
    }

    let after_first = &trimmed[3..];
    let end_pos = after_first.find("---");
    let block = match end_pos {
        Some(pos) => &after_first[..pos],
        None => return result,
    };

    for line in block.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(colon_pos) = line.find(':') {
            let key = line[..colon_pos].trim().to_string();
            let value = line[colon_pos + 1..].trim().to_string();
            if !key.is_empty() {
                result.insert(key, value);
            }
        }
    }

    result
}

/// Extract the skill description (body after frontmatter).
fn extract_description(content: &str) -> String {
    let trimmed = content.trim();
    if !trimmed.starts_with("---") {
        return trimmed.to_string();
    }
    let after_first = &trimmed[3..];
    if let Some(end_pos) = after_first.find("---") {
        let body = after_first[end_pos + 3..].trim();
        // Take first paragraph as description
        body.split("\n\n").next().unwrap_or("").trim().to_string()
    } else {
        String::new()
    }
}

/// Load a single skill from a SKILL.md file path.
pub fn load_skill_entry(file_path: &Path) -> Result<SkillEntry, String> {
    let content = std::fs::read_to_string(file_path)
        .map_err(|e| format!("read {}: {e}", file_path.display()))?;

    let frontmatter = parse_frontmatter(&content);
    let name = frontmatter
        .get("name")
        .cloned()
        .or_else(|| {
            file_path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "unknown".to_string());

    let description = frontmatter
        .get("description")
        .cloned()
        .unwrap_or_else(|| extract_description(&content));

    let metadata = resolve_metadata(&frontmatter);
    let invocation = resolve_invocation_policy(&frontmatter);

    Ok(SkillEntry {
        name,
        description,
        file_path: file_path.to_string_lossy().to_string(),
        frontmatter,
        metadata,
        invocation,
    })
}

/// Load all SKILL.md files from a directory.
/// Matches TypeScript `loadSkillEntries` in `src/agents/skills/workspace.ts`.
pub fn load_skill_entries(dir: &Path) -> Vec<SkillEntry> {
    let mut entries = Vec::new();
    if !dir.exists() {
        return entries;
    }

    let read_dir = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return entries,
    };

    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let skill_file = path.join("SKILL.md");
            if skill_file.exists() {
                if let Ok(skill) = load_skill_entry(&skill_file) {
                    entries.push(skill);
                }
            }
        } else if path.file_name().and_then(|n| n.to_str()) == Some("SKILL.md") {
            if let Ok(skill) = load_skill_entry(&path) {
                entries.push(skill);
            }
        }
    }

    entries
}

/// List skill names from the default agent workspace.
/// Returns an empty vec if no skills directory exists.
pub fn list_skill_names() -> Vec<String> {
    let skills_dir = crate::config::paths::resolve_skills_dir();
    load_skill_entries(&skills_dir)
        .iter()
        .map(|s| s.name.clone())
        .collect()
}

/// Build the skills prompt text for injection into the system prompt.
/// Matches TypeScript `buildWorkspaceSkillsPrompt` in `src/agents/skills/workspace.ts`.
pub fn build_skills_prompt(snapshot: &SkillSnapshot) -> String {
    if snapshot.skills.is_empty() {
        return String::new();
    }

    let mut lines = vec!["Available skills:".to_string()];
    for skill in &snapshot.skills {
        if skill.invocation.disable_model_invocation {
            continue;
        }
        let emoji = skill
            .metadata
            .as_ref()
            .and_then(|m| m.emoji.as_deref())
            .unwrap_or("🔧");
        lines.push(format!("- {} {}: {}", emoji, skill.name, skill.description));
    }

    if lines.len() <= 1 {
        return String::new();
    }

    lines.join("\n")
}

fn resolve_metadata(frontmatter: &HashMap<String, String>) -> Option<SkillMetadata> {
    // Simplified metadata extraction from frontmatter
    let has_any = frontmatter.contains_key("always")
        || frontmatter.contains_key("emoji")
        || frontmatter.contains_key("homepage")
        || frontmatter.contains_key("skillKey")
        || frontmatter.contains_key("os");

    if !has_any {
        return None;
    }

    Some(SkillMetadata {
        always: frontmatter.get("always").map(|v| v == "true"),
        emoji: frontmatter.get("emoji").cloned(),
        homepage: frontmatter.get("homepage").cloned(),
        skill_key: frontmatter.get("skillKey").cloned(),
        primary_env: frontmatter.get("primaryEnv").cloned(),
        os: None,
        install: None,
    })
}

fn resolve_invocation_policy(frontmatter: &HashMap<String, String>) -> SkillInvocationPolicy {
    SkillInvocationPolicy {
        user_invocable: frontmatter
            .get("user-invocable")
            .map(|v| v != "false")
            .unwrap_or(true),
        disable_model_invocation: frontmatter
            .get("disable-model-invocation")
            .map(|v| v == "true")
            .unwrap_or(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parse_frontmatter_basic() {
        let content =
            "---\nname: web-search\ndescription: Search the web\nemoji: 🔍\n---\nBody text here.";
        let fm = parse_frontmatter(content);
        assert_eq!(fm.get("name").unwrap(), "web-search");
        assert_eq!(fm.get("description").unwrap(), "Search the web");
        assert_eq!(fm.get("emoji").unwrap(), "🔍");
    }

    #[test]
    fn parse_frontmatter_empty() {
        let fm = parse_frontmatter("No frontmatter here.");
        assert!(fm.is_empty());
    }

    #[test]
    fn extract_description_from_body() {
        let content = "---\nname: test\n---\nThis is the description.\n\nMore details here.";
        let desc = extract_description(content);
        assert_eq!(desc, "This is the description.");
    }

    #[test]
    fn load_skill_entry_from_file() {
        let dir = tempfile::tempdir().unwrap();
        let skill_dir = dir.path().join("web-search");
        std::fs::create_dir_all(&skill_dir).unwrap();
        let skill_file = skill_dir.join("SKILL.md");
        let mut f = std::fs::File::create(&skill_file).unwrap();
        writeln!(f, "---\nname: web-search\ndescription: Search the web\nemoji: 🔍\n---\nDetailed description.").unwrap();

        let entry = load_skill_entry(&skill_file).unwrap();
        assert_eq!(entry.name, "web-search");
        assert_eq!(entry.description, "Search the web");
        assert_eq!(
            entry.metadata.as_ref().unwrap().emoji.as_deref(),
            Some("🔍")
        );
    }

    #[test]
    fn load_skill_entries_from_dir() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["skill-a", "skill-b"] {
            let skill_dir = dir.path().join(name);
            std::fs::create_dir_all(&skill_dir).unwrap();
            let mut f = std::fs::File::create(skill_dir.join("SKILL.md")).unwrap();
            writeln!(f, "---\nname: {name}\ndescription: Skill {name}\n---").unwrap();
        }

        let entries = load_skill_entries(dir.path());
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn build_skills_prompt_formats() {
        let snapshot = SkillSnapshot {
            skills: vec![SkillEntry {
                name: "web-search".to_string(),
                description: "Search the web".to_string(),
                file_path: String::new(),
                frontmatter: HashMap::new(),
                metadata: Some(SkillMetadata {
                    emoji: Some("🔍".to_string()),
                    ..Default::default()
                }),
                invocation: SkillInvocationPolicy::default(),
            }],
        };
        let prompt = build_skills_prompt(&snapshot);
        assert!(prompt.contains("Available skills:"));
        assert!(prompt.contains("🔍 web-search: Search the web"));
    }

    #[test]
    fn build_skills_prompt_empty() {
        let snapshot = SkillSnapshot::default();
        assert!(build_skills_prompt(&snapshot).is_empty());
    }

    #[test]
    fn disabled_skills_excluded_from_prompt() {
        let snapshot = SkillSnapshot {
            skills: vec![SkillEntry {
                name: "hidden".to_string(),
                description: "Hidden skill".to_string(),
                file_path: String::new(),
                frontmatter: HashMap::new(),
                metadata: None,
                invocation: SkillInvocationPolicy {
                    user_invocable: true,
                    disable_model_invocation: true,
                },
            }],
        };
        assert!(build_skills_prompt(&snapshot).is_empty());
    }
}
