use std::io::Read;

use serde::{Deserialize, Serialize};

const CLAWHUB_API: &str = "https://clawhub.ai";

// ── Search API ──

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiSearchItem {
    slug: String,
    display_name: String,
    summary: String,
    version: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ApiSearchResponse {
    results: Vec<ApiSearchItem>,
}

/// Normalized skill for search results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClawHubSkill {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub skills: Vec<ClawHubSkill>,
    pub query: String,
}

// ── Detail API ──

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiSkillStats {
    #[serde(default)]
    stars: u64,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    comments: u64,
    #[serde(default)]
    versions: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiSkillInfo {
    slug: String,
    display_name: String,
    summary: String,
    #[serde(default)]
    stats: Option<ApiSkillStats>,
    created_at: Option<u64>,
    updated_at: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiVersionInfo {
    version: Option<String>,
    changelog: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiOwnerInfo {
    handle: Option<String>,
    display_name: Option<String>,
    image: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiSkillDetailResponse {
    skill: ApiSkillInfo,
    latest_version: Option<ApiVersionInfo>,
    owner: Option<ApiOwnerInfo>,
}

/// Full skill detail for the detail page.
pub struct SkillDetail {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub changelog: String,
    pub stars: u64,
    pub downloads: u64,
    pub comments: u64,
    pub versions: u64,
    pub owner_name: String,
    pub owner_handle: String,
    pub owner_avatar: String,
    pub skill_md: String,
    pub clawhub_url: String,
}

fn make_client() -> reqwest::Client {
    reqwest::Client::new()
}

/// Search ClawHub registry for skills matching the query.
pub async fn search_skills(query: &str) -> Result<SearchResult, String> {
    let url = format!("{}/api/search", CLAWHUB_API);
    let resp = make_client()
        .get(&url)
        .query(&[("q", query)])
        .header("User-Agent", "openclaw-gateway-admin")
        .send()
        .await
        .map_err(|e| format!("ClawHub request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("ClawHub returned {}", resp.status()));
    }

    let api_resp: ApiSearchResponse = resp
        .json()
        .await
        .map_err(|e| format!("failed to parse ClawHub response: {e}"))?;

    let skills = api_resp
        .results
        .into_iter()
        .map(|item| ClawHubSkill {
            slug: item.slug,
            name: item.display_name,
            description: item.summary,
            version: item.version,
        })
        .collect();

    Ok(SearchResult {
        query: query.to_string(),
        skills,
    })
}

/// Fetch full skill detail including stats, owner, and SKILL.md content.
pub async fn get_skill_detail(slug: &str) -> Result<SkillDetail, String> {
    let client = make_client();

    // 1. Fetch detail metadata
    let detail_url = format!("{}/api/skill", CLAWHUB_API);
    let resp = client
        .get(&detail_url)
        .query(&[("slug", slug)])
        .header("User-Agent", "openclaw-gateway-admin")
        .send()
        .await
        .map_err(|e| format!("detail request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("skill '{}' not found ({})", slug, resp.status()));
    }

    let detail: ApiSkillDetailResponse = resp
        .json()
        .await
        .map_err(|e| format!("failed to parse skill detail: {e}"))?;

    let stats = detail.skill.stats.unwrap_or(ApiSkillStats {
        stars: 0,
        downloads: 0,
        comments: 0,
        versions: 0,
    });
    let owner = detail.owner.unwrap_or(ApiOwnerInfo {
        handle: None,
        display_name: None,
        image: None,
    });
    let latest = detail.latest_version.unwrap_or(ApiVersionInfo {
        version: None,
        changelog: None,
    });

    // 2. Fetch SKILL.md from ZIP download
    let skill_md = download_skill_md(&client, slug).await.unwrap_or_default();

    Ok(SkillDetail {
        slug: detail.skill.slug.clone(),
        name: detail.skill.display_name,
        description: detail.skill.summary,
        version: latest.version.unwrap_or_else(|| "—".to_string()),
        changelog: latest.changelog.unwrap_or_default(),
        stars: stats.stars,
        downloads: stats.downloads,
        comments: stats.comments,
        versions: stats.versions,
        owner_name: owner.display_name.unwrap_or_default(),
        owner_handle: owner.handle.unwrap_or_default(),
        owner_avatar: owner.image.unwrap_or_default(),
        skill_md,
        clawhub_url: format!("{}/skills/{}", CLAWHUB_API, detail.skill.slug),
    })
}

/// Download the ZIP and extract SKILL.md content.
async fn download_skill_md(client: &reqwest::Client, slug: &str) -> Result<String, String> {
    let url = format!("{}/api/download?slug={}", CLAWHUB_API, slug);
    let resp = client
        .get(&url)
        .header("User-Agent", "openclaw-gateway-admin")
        .send()
        .await
        .map_err(|e| format!("download failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("download returned {}", resp.status()));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("failed to read download: {e}"))?;

    extract_skill_md_from_zip(&bytes)
}

/// Extract SKILL.md from a ZIP archive in memory.
fn extract_skill_md_from_zip(data: &[u8]) -> Result<String, String> {
    let cursor = std::io::Cursor::new(data);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("invalid ZIP: {e}"))?;

    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("ZIP read error: {e}"))?;
        if file.name().ends_with("SKILL.md") {
            let mut content = String::new();
            file.read_to_string(&mut content)
                .map_err(|e| format!("read SKILL.md: {e}"))?;
            return Ok(content);
        }
    }

    Err("SKILL.md not found in ZIP".to_string())
}

/// Download and install a skill's SKILL.md to the workspace.
pub async fn download_skill_for_install(slug: &str) -> Result<String, String> {
    let client = make_client();
    download_skill_md(&client, slug).await
}
