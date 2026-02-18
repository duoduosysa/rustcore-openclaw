use std::collections::HashMap;
use serde::{Deserialize, Serialize};

/// Skill install spec matching TypeScript `SkillInstallSpec` in `src/agents/skills/types.ts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillInstallSpec {
    pub kind: String, // "brew" | "node" | "go" | "uv" | "download"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bins: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extract: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strip_components: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_dir: Option<String>,
}

/// OpenClaw skill metadata from SKILL.md frontmatter.
/// Matches TypeScript `OpenClawSkillMetadata`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SkillMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub always: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_env: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<Vec<SkillInstallSpec>>,
}

/// Skill invocation policy.
/// Matches TypeScript `SkillInvocationPolicy`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillInvocationPolicy {
    pub user_invocable: bool,
    pub disable_model_invocation: bool,
}

impl Default for SkillInvocationPolicy {
    fn default() -> Self {
        Self {
            user_invocable: true,
            disable_model_invocation: false,
        }
    }
}

/// A loaded skill entry.
/// Matches TypeScript `SkillEntry` in `src/agents/skills/types.ts`.
#[derive(Debug, Clone)]
pub struct SkillEntry {
    pub name: String,
    pub description: String,
    pub file_path: String,
    pub frontmatter: HashMap<String, String>,
    pub metadata: Option<SkillMetadata>,
    pub invocation: SkillInvocationPolicy,
}

/// Snapshot of all loaded skills (for prompt injection).
#[derive(Debug, Clone, Default)]
pub struct SkillSnapshot {
    pub skills: Vec<SkillEntry>,
}

impl SkillSnapshot {
    pub fn skill_names(&self) -> Vec<&str> {
        self.skills.iter().map(|s| s.name.as_str()).collect()
    }

    pub fn find_by_name(&self, name: &str) -> Option<&SkillEntry> {
        self.skills.iter().find(|s| s.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_install_spec_serde() {
        let spec = SkillInstallSpec {
            kind: "download".to_string(),
            id: Some("ripgrep".to_string()),
            label: Some("ripgrep".to_string()),
            bins: Some(vec!["rg".to_string()]),
            os: None, formula: None, package: None, module: None,
            url: Some("https://example.com/rg.tar.gz".to_string()),
            archive: Some("tar.gz".to_string()),
            extract: Some(true),
            strip_components: Some(1),
            target_dir: None,
        };
        let json = serde_json::to_value(&spec).unwrap();
        assert_eq!(json["kind"], "download");
        assert_eq!(json["bins"][0], "rg");
        assert!(json.get("os").is_none()); // skip_serializing_if
    }

    #[test]
    fn skill_snapshot_operations() {
        let snapshot = SkillSnapshot {
            skills: vec![
                SkillEntry {
                    name: "web-search".to_string(),
                    description: "Search the web".to_string(),
                    file_path: "/skills/web-search/SKILL.md".to_string(),
                    frontmatter: HashMap::new(),
                    metadata: None,
                    invocation: SkillInvocationPolicy::default(),
                },
                SkillEntry {
                    name: "code-review".to_string(),
                    description: "Review code".to_string(),
                    file_path: "/skills/code-review/SKILL.md".to_string(),
                    frontmatter: HashMap::new(),
                    metadata: None,
                    invocation: SkillInvocationPolicy::default(),
                },
            ],
        };

        assert_eq!(snapshot.skill_names(), vec!["web-search", "code-review"]);
        assert!(snapshot.find_by_name("web-search").is_some());
        assert!(snapshot.find_by_name("nonexistent").is_none());
    }

    #[test]
    fn default_invocation_policy() {
        let policy = SkillInvocationPolicy::default();
        assert!(policy.user_invocable);
        assert!(!policy.disable_model_invocation);
    }
}
