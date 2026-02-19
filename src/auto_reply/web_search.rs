/// Web search tool — Bocha AI Search API provider.
/// Matches TypeScript `src/agents/tools/web-search.ts` architecture
/// but uses Bocha (api.bochaai.com) instead of Brave/Perplexity/Grok.
///
/// Bocha API docs: https://open.bochaai.com/
/// - Web Search: POST https://api.bochaai.com/v1/web/search
/// - AI Search: POST https://api.bochaai.com/v1/ai/search (includes modal cards)
use serde::{Deserialize, Serialize};

use crate::config::types::WebSearchConfig;
use crate::logging::create_subsystem_logger;

const DEFAULT_BOCHA_BASE_URL: &str = "https://api.bochaai.com";
const DEFAULT_SEARCH_COUNT: u32 = 5;
const MAX_SEARCH_COUNT: u32 = 50;

/// A single web search result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub site_name: Option<String>,
    pub date_published: Option<String>,
}

/// Complete search response.
#[derive(Debug, Clone)]
pub struct SearchResponse {
    pub query: String,
    pub results: Vec<SearchResult>,
    pub summary: Option<String>,
}

/// Bocha API response format.
/// Response is wrapped: { code: 200, data: { webPages: { value: [...] } } }
#[derive(Debug, Deserialize)]
struct BochaApiResponse {
    data: Option<BochaApiData>,
}

#[derive(Debug, Deserialize)]
struct BochaApiData {
    #[serde(rename = "webPages")]
    web_pages: Option<BochaWebPages>,
}

#[derive(Debug, Deserialize)]
struct BochaWebPages {
    value: Option<Vec<BochaWebResult>>,
}

#[derive(Debug, Deserialize)]
struct BochaWebResult {
    name: Option<String>,
    url: Option<String>,
    snippet: Option<String>,
    summary: Option<String>,
    #[serde(rename = "siteName")]
    site_name: Option<String>,
    #[serde(rename = "datePublished")]
    date_published: Option<String>,
}

/// Execute a web search using Bocha API.
/// Returns structured search results that can be injected into the LLM context.
pub async fn search_web(query: &str, config: &WebSearchConfig) -> Result<SearchResponse, String> {
    let log = create_subsystem_logger("tools/web-search");

    let api_key = config.api_key.as_deref()
        .or_else(|| std::env::var("BOCHA_API_KEY").ok().as_deref().map(|_| ""))
        .ok_or("Bocha API key not configured. Set tools.webSearch.apiKey in config.json5 or BOCHA_API_KEY env var.")?;

    // Re-read env if config didn't have it
    let api_key = if api_key.is_empty() {
        std::env::var("BOCHA_API_KEY").map_err(|_| "BOCHA_API_KEY not set".to_string())?
    } else {
        api_key.to_string()
    };

    let base_url = config.base_url.as_deref().unwrap_or(DEFAULT_BOCHA_BASE_URL);
    let count = config
        .count
        .unwrap_or(DEFAULT_SEARCH_COUNT)
        .min(MAX_SEARCH_COUNT);

    let url = format!("{base_url}/v1/web-search");

    log.info(&format!("searching: query=\"{query}\" count={count}"));

    let client = reqwest::Client::new();
    let body = serde_json::json!({
        "query": query,
        "count": count,
        "summary": true,
        "freshness": "noLimit",
    });

    let resp = client
        .post(&url)
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Bocha request failed: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("Bocha API error {status}: {text}"));
    }

    let data: BochaApiResponse = resp
        .json()
        .await
        .map_err(|e| format!("Bocha parse error: {e}"))?;

    let results = data
        .data
        .and_then(|d| d.web_pages)
        .and_then(|wp| wp.value)
        .unwrap_or_default()
        .into_iter()
        .map(|r| SearchResult {
            title: r.name.unwrap_or_default(),
            url: r.url.unwrap_or_default(),
            snippet: r.summary.or(r.snippet).unwrap_or_default(),
            site_name: r.site_name,
            date_published: r.date_published,
        })
        .collect::<Vec<_>>();

    log.info(&format!("got {} results for \"{query}\"", results.len()));

    Ok(SearchResponse {
        query: query.to_string(),
        results,
        summary: None,
    })
}

/// Format search results as text for injection into LLM context.
/// Matches how TypeScript formats Brave search results as JSON.
pub fn format_search_results(response: &SearchResponse) -> String {
    if response.results.is_empty() {
        return format!("No search results found for \"{}\".", response.query);
    }

    let mut text = format!(
        "Web search results for \"{}\" ({} results):\n\n",
        response.query,
        response.results.len()
    );

    for (i, r) in response.results.iter().enumerate() {
        text.push_str(&format!("{}. **{}**\n", i + 1, r.title));
        text.push_str(&format!("   URL: {}\n", r.url));
        if !r.snippet.is_empty() {
            text.push_str(&format!("   {}\n", r.snippet));
        }
        if let Some(ref date) = r.date_published {
            text.push_str(&format!("   Published: {date}\n"));
        }
        text.push('\n');
    }

    text
}

/// Check if web search is enabled in config.
pub fn is_web_search_enabled(config: &crate::config::types::OpenClawConfig) -> bool {
    config
        .tools
        .as_ref()
        .and_then(|t| t.web_search.as_ref())
        .and_then(|ws| ws.api_key.as_ref())
        .map_or(false, |key| !key.is_empty())
}

/// Get the web search config from the main config, if configured.
pub fn resolve_web_search_config(
    config: &crate::config::types::OpenClawConfig,
) -> Option<WebSearchConfig> {
    config.tools.as_ref()?.web_search.clone()
}

/// Build the OpenAI function/tool definition for web_search.
/// This is sent to the LLM so it knows it can call web_search.
pub fn web_search_tool_definition() -> serde_json::Value {
    serde_json::json!({
        "type": "function",
        "function": {
            "name": "web_search",
            "description": "Search the web for current information. Use this when the user asks about recent events, weather, news, prices, or anything that requires up-to-date information.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "The search query string."
                    },
                    "count": {
                        "type": "integer",
                        "description": "Number of results to return (1-10). Default: 5.",
                        "minimum": 1,
                        "maximum": 10
                    }
                },
                "required": ["query"]
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_empty_results() {
        let resp = SearchResponse {
            query: "test".into(),
            results: vec![],
            summary: None,
        };
        let text = format_search_results(&resp);
        assert!(text.contains("No search results"));
    }

    #[test]
    fn format_results_with_data() {
        let resp = SearchResponse {
            query: "北京天气".into(),
            results: vec![SearchResult {
                title: "北京天气预报".into(),
                url: "https://weather.com/beijing".into(),
                snippet: "今天晴，最高 25°C".into(),
                site_name: Some("Weather.com".into()),
                date_published: Some("2026-02-19".into()),
            }],
            summary: None,
        };
        let text = format_search_results(&resp);
        assert!(text.contains("北京天气"));
        assert!(text.contains("25°C"));
        assert!(text.contains("weather.com"));
    }

    #[test]
    fn tool_definition_format() {
        let def = web_search_tool_definition();
        assert_eq!(def["type"], "function");
        assert_eq!(def["function"]["name"], "web_search");
        assert!(def["function"]["parameters"]["properties"]["query"].is_object());
    }

    #[test]
    fn web_search_not_enabled_without_key() {
        let cfg = crate::config::types::OpenClawConfig::default();
        assert!(!is_web_search_enabled(&cfg));
    }

    #[test]
    fn web_search_enabled_with_key() {
        let cfg = crate::config::types::OpenClawConfig {
            tools: Some(crate::config::types::ToolsConfig {
                web_search: Some(WebSearchConfig {
                    api_key: Some("test-key".into()),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        };
        assert!(is_web_search_enabled(&cfg));
    }
}
