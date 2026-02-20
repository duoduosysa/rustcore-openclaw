pub mod agents;
pub mod clawhub;

use std::path::PathBuf;
use std::sync::Arc;

use askama::Template;
use axum::extract::{Query, State};
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::{get, post};
use axum::{Form, Router};
use serde::Deserialize;

use crate::agent::skills::workspace::load_skill_entries;
use crate::config::loader::load_config;
use crate::workspace::resolve_workspace_dir;

/// Shared state for admin handlers.
#[derive(Clone)]
pub struct AdminState {
    pub gateway_port: u16,
    pub admin_port: u16,
}

/// A simplified skill view for templates.
pub struct SkillView {
    pub name: String,
    pub description: String,
    pub emoji: Option<String>,
}

/// A workspace file view for templates.
pub struct WorkspaceFileView {
    pub name: String,
    pub icon: String,
    pub hint: String,
    pub content: String,
    pub size_display: String,
}

/// Extra file entry (non-key files in workspace).
pub struct ExtraFileView {
    pub name: String,
    pub size_display: String,
}

/// A search result with pre-computed installed flag for templates.
pub struct SearchResultView {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    pub installed: bool,
}

// ── Askama Templates ──

#[derive(Template)]
#[template(path = "admin/dashboard.html")]
struct DashboardTemplate {
    port: u16,
    admin_port: u16,
    skill_count: usize,
    recent_skills: Vec<SkillView>,
}

#[derive(Template)]
#[template(path = "admin/skills_local.html")]
struct SkillsLocalTemplate {
    port: u16,
    skills: Vec<SkillView>,
    filter: String,
    flash_ok: Option<String>,
    flash_err: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/skills_search.html")]
struct SkillsSearchTemplate {
    port: u16,
    query: String,
    results: Vec<SearchResultView>,
    search_error: Option<String>,
    flash_ok: Option<String>,
    flash_err: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/config.html")]
struct ConfigTemplate {
    port: u16,
    config_path: String,
    config_content: String,
    workspace_dir: String,
    flash_ok: Option<String>,
    flash_err: Option<String>,
}

// ── Askama Filter ──

#[derive(Template)]
#[template(path = "admin/skill_detail.html")]
struct SkillDetailTemplate {
    port: u16,
    detail: clawhub::SkillDetail,
    query: String,
    installed: bool,
}

#[derive(Template)]
#[template(path = "admin/workspace.html")]
struct WorkspaceTemplate {
    port: u16,
    workspace_dir: String,
    files: Vec<WorkspaceFileView>,
    extra_files: Vec<ExtraFileView>,
}

#[derive(Template)]
#[template(path = "admin/agents.html")]
struct AgentsTemplate {
    port: u16,
    agents: Vec<agents::AgentInfo>,
    flash_ok: Option<String>,
    flash_err: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/chat.html")]
struct ChatTemplate {
    port: u16,
    gateway_port: u16,
    agent_id: String,
    agent_display_name: String,
    session_key: String,
    agents: Vec<agents::AgentInfo>,
}

mod filters {
    pub fn truncate(s: &str, len: &usize) -> askama::Result<String> {
        if s.len() <= *len {
            Ok(s.to_string())
        } else {
            Ok(format!("{}...", &s[..*len]))
        }
    }

    pub fn fmt_num(n: &u64) -> askama::Result<String> {
        if *n >= 1_000_000 {
            Ok(format!("{:.1}M", *n as f64 / 1_000_000.0))
        } else if *n >= 1_000 {
            Ok(format!("{:.1}k", *n as f64 / 1_000.0))
        } else {
            Ok(n.to_string())
        }
    }
}

// ── Helpers ──

fn get_workspace_dir() -> PathBuf {
    let cfg = load_config().unwrap_or_default();
    let ws_override = cfg
        .agents
        .as_ref()
        .and_then(|a| a.defaults.as_ref())
        .and_then(|d| d.workspace.as_deref());
    resolve_workspace_dir(ws_override)
}

fn get_skills_dir() -> PathBuf {
    get_workspace_dir().join("skills")
}

fn load_skill_views(filter: &str) -> Vec<SkillView> {
    let entries = load_skill_entries(&get_skills_dir());
    let filter_lower = filter.to_lowercase();
    entries
        .into_iter()
        .filter(|e| {
            if filter_lower.is_empty() {
                return true;
            }
            e.name.to_lowercase().contains(&filter_lower)
                || e.description.to_lowercase().contains(&filter_lower)
        })
        .map(|e| SkillView {
            emoji: e.metadata.as_ref().and_then(|m| m.emoji.clone()),
            name: e.name,
            description: e.description,
        })
        .collect()
}

fn get_config_path() -> PathBuf {
    crate::config::loader::resolve_config_path()
}

// ── Router ──

pub fn create_admin_router(state: AdminState) -> Router {
    Router::new()
        .route("/", get(dashboard_handler))
        .route("/skills", get(skills_local_handler))
        .route("/skills/delete", post(skills_delete_handler))
        .route("/skills/search", get(skills_search_handler))
        .route("/skills/install", post(skills_install_handler))
        .route("/skills/detail", get(skills_detail_handler))
        .route("/workspace", get(workspace_handler))
        .route("/agents", get(agents_handler))
        .route("/agents/create", post(agents_create_handler))
        .route("/agents/delete", post(agents_delete_handler))
        .route("/chat", get(chat_handler))
        .route("/config", get(config_handler))
        .route("/config/save", post(config_save_handler))
        .with_state(Arc::new(state))
}

// ── Handlers ──

async fn dashboard_handler(State(st): State<Arc<AdminState>>) -> impl IntoResponse {
    let skills = load_skill_views("");
    let skill_count = skills.len();
    let recent_skills: Vec<SkillView> = skills.into_iter().take(10).collect();
    let tmpl = DashboardTemplate {
        port: st.gateway_port,
        admin_port: st.admin_port,
        skill_count,
        recent_skills,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}

#[derive(Deserialize)]
struct FilterParams {
    q: Option<String>,
}

async fn skills_local_handler(
    State(st): State<Arc<AdminState>>,
    Query(params): Query<FilterParams>,
) -> impl IntoResponse {
    let filter = params.q.unwrap_or_default();
    let skills = load_skill_views(&filter);
    let tmpl = SkillsLocalTemplate {
        port: st.gateway_port,
        skills,
        filter,
        flash_ok: None,
        flash_err: None,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}

#[derive(Deserialize)]
struct DeleteForm {
    name: String,
}

async fn skills_delete_handler(Form(form): Form<DeleteForm>) -> impl IntoResponse {
    let skills_dir = get_skills_dir();
    let skill_dir = skills_dir.join(&form.name);
    if skill_dir.exists() && skill_dir.starts_with(&skills_dir) {
        match std::fs::remove_dir_all(&skill_dir) {
            Ok(()) => {}
            Err(e) => {
                let _ = e; // redirect will show updated list
            }
        }
    }
    Redirect::to("/skills")
}

#[derive(Deserialize)]
struct SearchParams {
    q: Option<String>,
}

async fn skills_search_handler(
    State(st): State<Arc<AdminState>>,
    Query(params): Query<SearchParams>,
) -> impl IntoResponse {
    let query = params.q.unwrap_or_default().trim().to_string();

    // Get installed skill names for "already installed" badges
    let installed_names: std::collections::HashSet<String> = load_skill_entries(&get_skills_dir())
        .into_iter()
        .map(|e| e.name)
        .collect();

    let (results, search_error) = if query.is_empty() {
        (vec![], None)
    } else {
        match clawhub::search_skills(&query).await {
            Ok(r) => {
                let views: Vec<SearchResultView> = r
                    .skills
                    .into_iter()
                    .map(|s| SearchResultView {
                        installed: installed_names.contains(&s.slug)
                            || installed_names.contains(&s.name),
                        slug: s.slug,
                        name: s.name,
                        description: s.description,
                        version: s.version,
                    })
                    .collect();
                (views, None)
            }
            Err(e) => (vec![], Some(e)),
        }
    };

    let tmpl = SkillsSearchTemplate {
        port: st.gateway_port,
        query,
        results,
        search_error,
        flash_ok: None,
        flash_err: None,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}

#[derive(Deserialize)]
struct InstallForm {
    slug: String,
    name: Option<String>,
}

async fn skills_install_handler(Form(form): Form<InstallForm>) -> impl IntoResponse {
    let skill_name = form
        .name
        .as_deref()
        .unwrap_or(&form.slug)
        .trim()
        .to_string();
    let skills_dir = get_skills_dir();
    let dest_dir = skills_dir.join(&skill_name);
    let dest_file = dest_dir.join("SKILL.md");

    if dest_file.exists() {
        // Already installed, redirect back
        return Redirect::to("/skills/search");
    }

    match clawhub::download_skill_for_install(&form.slug).await {
        Ok(content) => {
            let _ = std::fs::create_dir_all(&dest_dir);
            let _ = std::fs::write(&dest_file, &content);
        }
        Err(_e) => {
            // redirect back; in the future show error flash
        }
    }

    Redirect::to("/skills")
}

#[derive(Deserialize)]
struct DetailParams {
    slug: String,
    q: Option<String>,
}

async fn skills_detail_handler(
    State(st): State<Arc<AdminState>>,
    Query(params): Query<DetailParams>,
) -> impl IntoResponse {
    let slug = params.slug.trim().to_string();
    let query = params.q.unwrap_or_default();

    match clawhub::get_skill_detail(&slug).await {
        Ok(detail) => {
            let installed_names: std::collections::HashSet<String> =
                load_skill_entries(&get_skills_dir())
                    .into_iter()
                    .map(|e| e.name)
                    .collect();
            let installed = installed_names.contains(&slug);
            let tmpl = SkillDetailTemplate {
                port: st.gateway_port,
                detail,
                query,
                installed,
            };
            Html(
                tmpl.render()
                    .unwrap_or_else(|e| format!("Template error: {e}")),
            )
            .into_response()
        }
        Err(e) => Html(format!(
            "<h1>Error</h1><p>{e}</p><a href='/skills/search?q={query}'>Back</a>"
        ))
        .into_response(),
    }
}

async fn workspace_handler(State(st): State<Arc<AdminState>>) -> impl IntoResponse {
    let ws_dir = get_workspace_dir();

    // Key files with icons and hints
    let key_files: Vec<(&str, &str, &str)> = vec![
        ("SOUL.md", "🧠", "AI 的性格和核心价值观 — 它觉得自己是谁"),
        ("IDENTITY.md", "🪪", "AI 的名字、形象、签名 emoji"),
        ("USER.md", "👤", "关于你（用户）的信息 — AI 觉得你是谁"),
        ("AGENTS.md", "📋", "行为指令 — 安全边界、群聊规则、记忆策略"),
        ("HEARTBEAT.md", "💓", "定期关注清单 — AI 心跳检查时执行"),
        ("MEMORY.md", "📝", "AI 自维护的长期记忆"),
        ("TOOLS.md", "🔧", "工具使用说明和本地配置"),
        ("BOOTSTRAP.md", "🚀", "首次运行引导（完成后会被 AI 删除）"),
    ];

    let key_names: std::collections::HashSet<&str> = key_files.iter().map(|(n, _, _)| *n).collect();

    let mut files = Vec::new();
    for (name, icon, hint) in &key_files {
        let path = ws_dir.join(name);
        let (content, size_display) = if path.exists() {
            let c = std::fs::read_to_string(&path).unwrap_or_default();
            let size = c.len();
            let display = if size >= 1024 {
                format!("{:.1} KB", size as f64 / 1024.0)
            } else {
                format!("{} B", size)
            };
            (c, display)
        } else {
            (String::new(), "不存在".to_string())
        };
        files.push(WorkspaceFileView {
            name: name.to_string(),
            icon: icon.to_string(),
            hint: hint.to_string(),
            content,
            size_display,
        });
    }

    // Collect extra files in workspace root (not in key_files, not directories)
    let mut extra_files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&ws_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if key_names.contains(fname.as_str()) {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let size = meta.len();
                    let display = if size >= 1024 {
                        format!("{:.1} KB", size as f64 / 1024.0)
                    } else {
                        format!("{} B", size)
                    };
                    extra_files.push(ExtraFileView {
                        name: fname,
                        size_display: display,
                    });
                }
            }
        }
    }
    extra_files.sort_by(|a, b| a.name.cmp(&b.name));

    let tmpl = WorkspaceTemplate {
        port: st.gateway_port,
        workspace_dir: ws_dir.to_string_lossy().to_string(),
        files,
        extra_files,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}

async fn agents_handler(State(st): State<Arc<AdminState>>) -> impl IntoResponse {
    let agent_list = agents::list_agents();
    let tmpl = AgentsTemplate {
        port: st.gateway_port,
        agents: agent_list,
        flash_ok: None,
        flash_err: None,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}

#[derive(Deserialize)]
struct AgentCreateForm {
    id: String,
}

async fn agents_create_handler(
    State(st): State<Arc<AdminState>>,
    Form(form): Form<AgentCreateForm>,
) -> impl IntoResponse {
    let (flash_ok, flash_err) = match agents::create_agent(&form.id) {
        Ok(ws_dir) => (
            Some(format!(
                "Agent「{}」创建成功！workspace: {}",
                form.id,
                ws_dir.display()
            )),
            None,
        ),
        Err(e) => (None, Some(format!("创建失败：{e}"))),
    };
    let agent_list = agents::list_agents();
    let tmpl = AgentsTemplate {
        port: st.gateway_port,
        agents: agent_list,
        flash_ok,
        flash_err,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}

#[derive(Deserialize)]
struct AgentDeleteForm {
    id: String,
}

async fn agents_delete_handler(Form(form): Form<AgentDeleteForm>) -> impl IntoResponse {
    let _ = agents::delete_agent(&form.id);
    Redirect::to("/agents")
}

#[derive(Deserialize)]
struct ChatParams {
    agent: Option<String>,
}

async fn chat_handler(
    State(st): State<Arc<AdminState>>,
    Query(params): Query<ChatParams>,
) -> impl IntoResponse {
    let agent_list = agents::list_agents();
    let agent_id = params.agent.unwrap_or_else(|| "main".to_string());

    let agent_display = agent_list
        .iter()
        .find(|a| a.id == agent_id)
        .map(|a| a.display_name.clone())
        .unwrap_or_else(|| format!("Agent: {}", agent_id));

    let session_key = agents::agent_session_key(&agent_id);

    let tmpl = ChatTemplate {
        port: st.admin_port,
        gateway_port: st.gateway_port,
        agent_id,
        agent_display_name: agent_display,
        session_key,
        agents: agent_list,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}

async fn config_handler(State(st): State<Arc<AdminState>>) -> impl IntoResponse {
    let config_path = get_config_path();
    let config_content = std::fs::read_to_string(&config_path).unwrap_or_default();
    let workspace_dir = get_workspace_dir();
    let tmpl = ConfigTemplate {
        port: st.gateway_port,
        config_path: config_path.to_string_lossy().to_string(),
        config_content,
        workspace_dir: workspace_dir.to_string_lossy().to_string(),
        flash_ok: None,
        flash_err: None,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}

#[derive(Deserialize)]
struct ConfigSaveForm {
    content: String,
}

async fn config_save_handler(
    State(st): State<Arc<AdminState>>,
    Form(form): Form<ConfigSaveForm>,
) -> impl IntoResponse {
    let config_path = get_config_path();
    let (flash_ok, flash_err) = match std::fs::write(&config_path, &form.content) {
        Ok(()) => (Some("配置已保存。重启 gateway 后生效。".to_string()), None),
        Err(e) => (None, Some(format!("保存失败：{e}"))),
    };
    let workspace_dir = get_workspace_dir();
    let tmpl = ConfigTemplate {
        port: st.gateway_port,
        config_path: config_path.to_string_lossy().to_string(),
        config_content: form.content,
        workspace_dir: workspace_dir.to_string_lossy().to_string(),
        flash_ok,
        flash_err,
    };
    Html(
        tmpl.render()
            .unwrap_or_else(|e| format!("Template error: {e}")),
    )
}
