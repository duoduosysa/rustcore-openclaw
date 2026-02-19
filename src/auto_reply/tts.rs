//! TTS (Text-to-Speech) subsystem.
//! Matches TypeScript `src/tts/tts.ts` + `src/gateway/server-methods/tts.ts`.
//!
//! Supports: OpenAI, ElevenLabs, Edge providers.
//! Provider resolution, enable/disable prefs, auto modes, and audio conversion.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::config::types::{OpenClawConfig, TtsProviderConfig};
use crate::logging::create_subsystem_logger;

// ── Constants matching TS ──

pub const OPENAI_TTS_MODELS: &[&str] = &["tts-1", "tts-1-hd", "gpt-4o-mini-tts"];
pub const OPENAI_TTS_VOICES: &[&str] = &["alloy", "echo", "fable", "onyx", "nova", "shimmer"];
const ELEVENLABS_MODELS: &[&str] = &[
    "eleven_multilingual_v2",
    "eleven_turbo_v2_5",
    "eleven_monolingual_v1",
];

const DEFAULT_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_MAX_TEXT_LENGTH: usize = 4096;
const DEFAULT_OPENAI_MODEL: &str = "gpt-4o-mini-tts";
const DEFAULT_OPENAI_VOICE: &str = "alloy";
const DEFAULT_EDGE_VOICE: &str = "en-US-MichelleNeural";
const DEFAULT_ELEVENLABS_VOICE_ID: &str = "pMsXgVXv3BLzUgSXRplE";
const DEFAULT_ELEVENLABS_MODEL_ID: &str = "eleven_multilingual_v2";

/// Valid TTS auto modes. Matches TS `TTS_AUTO_MODES`.
const TTS_AUTO_MODES: &[&str] = &["off", "always", "inbound", "tagged"];

/// Valid TTS providers. Matches TS `TtsProvider`.
const TTS_PROVIDERS: &[&str] = &["openai", "elevenlabs", "edge"];

// ── Resolved config (matches TS ResolvedTtsConfig) ──

/// Resolved TTS configuration. Matches TS `ResolvedTtsConfig`.
#[derive(Debug, Clone)]
pub struct ResolvedTtsConfig {
    pub auto: String,
    pub mode: String,
    pub provider: String,
    pub provider_source: String, // "config" | "default"
    pub openai_api_key: Option<String>,
    pub openai_model: String,
    pub openai_voice: String,
    pub elevenlabs_api_key: Option<String>,
    pub elevenlabs_voice_id: String,
    pub elevenlabs_model_id: String,
    pub edge_enabled: bool,
    pub edge_voice: String,
    pub prefs_path: Option<String>,
    pub max_text_length: usize,
    pub timeout_ms: u64,
}

/// Resolve TTS config from the main config. Matches TS `resolveTtsConfig`.
pub fn resolve_tts_config(cfg: &OpenClawConfig) -> ResolvedTtsConfig {
    let raw = cfg.tts.as_ref();
    let provider_source = if raw.and_then(|r| r.provider.as_ref()).is_some() {
        "config"
    } else {
        "default"
    };
    let auto_raw = raw.and_then(|r| r.auto.as_deref());
    let enabled_raw = raw.and_then(|r| r.enabled);
    let auto = normalize_tts_auto_mode(auto_raw)
        .unwrap_or_else(|| {
            if enabled_raw == Some(true) {
                "always"
            } else {
                "off"
            }
        })
        .to_string();

    ResolvedTtsConfig {
        auto,
        mode: raw
            .and_then(|r| r.mode.clone())
            .unwrap_or_else(|| "final".into()),
        provider: raw
            .and_then(|r| r.provider.clone())
            .unwrap_or_else(|| "edge".into()),
        provider_source: provider_source.into(),
        openai_api_key: raw
            .and_then(|r| r.openai.as_ref())
            .and_then(|o| o.api_key.clone())
            .or_else(|| raw.and_then(|r| r.api_key.clone())),
        openai_model: raw
            .and_then(|r| r.openai.as_ref())
            .and_then(|o| o.model.clone())
            .or_else(|| raw.and_then(|r| r.model.clone()))
            .unwrap_or_else(|| DEFAULT_OPENAI_MODEL.into()),
        openai_voice: raw
            .and_then(|r| r.openai.as_ref())
            .and_then(|o| o.voice.clone())
            .or_else(|| raw.and_then(|r| r.voice.clone()))
            .unwrap_or_else(|| DEFAULT_OPENAI_VOICE.into()),
        elevenlabs_api_key: raw
            .and_then(|r| r.elevenlabs.as_ref())
            .and_then(|e| e.api_key.clone()),
        elevenlabs_voice_id: raw
            .and_then(|r| r.elevenlabs.as_ref())
            .and_then(|e| e.voice_id.clone())
            .unwrap_or_else(|| DEFAULT_ELEVENLABS_VOICE_ID.into()),
        elevenlabs_model_id: raw
            .and_then(|r| r.elevenlabs.as_ref())
            .and_then(|e| e.model_id.clone())
            .unwrap_or_else(|| DEFAULT_ELEVENLABS_MODEL_ID.into()),
        edge_enabled: raw
            .and_then(|r| r.edge.as_ref())
            .and_then(|e| e.enabled)
            .unwrap_or(true),
        edge_voice: raw
            .and_then(|r| r.edge.as_ref())
            .and_then(|e| e.voice.clone())
            .unwrap_or_else(|| DEFAULT_EDGE_VOICE.into()),
        prefs_path: raw.and_then(|r| r.prefs_path.clone()),
        max_text_length: raw
            .and_then(|r| r.max_text_length)
            .unwrap_or(DEFAULT_MAX_TEXT_LENGTH),
        timeout_ms: raw.and_then(|r| r.timeout_ms).unwrap_or(DEFAULT_TIMEOUT_MS),
    }
}

// ── TTS prefs (on-disk user preferences) ──

/// TTS user prefs stored on disk. Matches TS `TtsUserPrefs`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TtsUserPrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tts: Option<TtsPrefsInner>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TtsPrefsInner {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summarize: Option<bool>,
}

/// Resolve TTS prefs file path. Matches TS `resolveTtsPrefsPath`.
pub fn resolve_tts_prefs_path(config: &ResolvedTtsConfig) -> PathBuf {
    if let Some(ref p) = config.prefs_path {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(env_path) = std::env::var("OPENCLAW_TTS_PREFS") {
        let trimmed = env_path.trim().to_string();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    crate::config::loader::resolve_state_dir()
        .join("settings")
        .join("tts.json")
}

fn read_prefs(prefs_path: &Path) -> TtsUserPrefs {
    if !prefs_path.exists() {
        return TtsUserPrefs::default();
    }
    std::fs::read_to_string(prefs_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn update_prefs(prefs_path: &Path, f: impl FnOnce(&mut TtsUserPrefs)) -> Result<(), String> {
    let mut prefs = read_prefs(prefs_path);
    f(&mut prefs);
    if let Some(parent) = prefs_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(&prefs).map_err(|e| format!("serialize: {e}"))?;
    std::fs::write(prefs_path, json).map_err(|e| format!("write: {e}"))
}

// ── Auto mode resolution ──

/// Normalize a TTS auto mode string. Matches TS `normalizeTtsAutoMode`.
pub fn normalize_tts_auto_mode(value: Option<&str>) -> Option<&str> {
    let v = value?.trim();
    let lower = v.to_lowercase();
    // We can't return a reference to a local, so match directly
    match v.to_ascii_lowercase().as_str() {
        "off" | "always" | "inbound" | "tagged" => Some(match v.to_ascii_lowercase().as_str() {
            "off" => "off",
            "always" => "always",
            "inbound" => "inbound",
            "tagged" => "tagged",
            _ => unreachable!(),
        }),
        _ => None,
    }
}

/// Resolve the effective TTS auto mode. Matches TS `resolveTtsAutoMode`.
pub fn resolve_tts_auto_mode(config: &ResolvedTtsConfig, prefs_path: &Path) -> String {
    let prefs = read_prefs(prefs_path);
    if let Some(ref inner) = prefs.tts {
        if let Some(auto) = normalize_tts_auto_mode(inner.auto.as_deref()) {
            return auto.to_string();
        }
        if let Some(enabled) = inner.enabled {
            return if enabled { "always" } else { "off" }.to_string();
        }
    }
    config.auto.clone()
}

/// Check if TTS is enabled. Matches TS `isTtsEnabled`.
pub fn is_tts_enabled(config: &ResolvedTtsConfig, prefs_path: &Path) -> bool {
    resolve_tts_auto_mode(config, prefs_path) != "off"
}

/// Set TTS enabled/disabled. Matches TS `setTtsEnabled`.
pub fn set_tts_enabled(prefs_path: &Path, enabled: bool) -> Result<(), String> {
    update_prefs(prefs_path, |prefs| {
        let inner = prefs.tts.get_or_insert_with(Default::default);
        inner.enabled = None; // clear legacy
        inner.auto = Some(if enabled { "always" } else { "off" }.into());
    })
}

// ── Provider resolution ──

/// Resolve TTS API key for a provider. Matches TS `resolveTtsApiKey`.
pub fn resolve_tts_api_key(config: &ResolvedTtsConfig, provider: &str) -> Option<String> {
    match provider {
        "openai" => config
            .openai_api_key
            .clone()
            .or_else(|| std::env::var("OPENAI_API_KEY").ok())
            .filter(|v| !v.is_empty()),
        "elevenlabs" => config
            .elevenlabs_api_key
            .clone()
            .or_else(|| std::env::var("ELEVEN_API_KEY").ok())
            .filter(|v| !v.is_empty()),
        _ => None,
    }
}

/// Check if a specific TTS provider is configured. Matches TS `isTtsProviderConfigured`.
pub fn is_tts_provider_configured(config: &ResolvedTtsConfig, provider: &str) -> bool {
    match provider {
        "openai" => resolve_tts_api_key(config, "openai").is_some(),
        "elevenlabs" => resolve_tts_api_key(config, "elevenlabs").is_some(),
        "edge" => config.edge_enabled,
        _ => false,
    }
}

/// Get the active TTS provider. Matches TS `getTtsProvider`.
pub fn get_tts_provider(config: &ResolvedTtsConfig, prefs_path: &Path) -> String {
    let prefs = read_prefs(prefs_path);
    if let Some(ref inner) = prefs.tts {
        if let Some(ref p) = inner.provider {
            return p.clone();
        }
    }
    if config.provider_source == "config" {
        return config.provider.clone();
    }
    // Auto-detect: prefer openai > elevenlabs > edge
    if resolve_tts_api_key(config, "openai").is_some() {
        return "openai".into();
    }
    if resolve_tts_api_key(config, "elevenlabs").is_some() {
        return "elevenlabs".into();
    }
    "edge".into()
}

/// Set TTS provider. Matches TS `setTtsProvider`.
pub fn set_tts_provider(prefs_path: &Path, provider: &str) -> Result<(), String> {
    update_prefs(prefs_path, |prefs| {
        let inner = prefs.tts.get_or_insert_with(Default::default);
        inner.provider = Some(provider.to_string());
    })
}

/// Resolve provider fallback order. Matches TS `resolveTtsProviderOrder`.
pub fn resolve_tts_provider_order(active: &str) -> Vec<String> {
    let mut order = vec![active.to_string()];
    for p in TTS_PROVIDERS {
        if *p != active {
            order.push(p.to_string());
        }
    }
    order
}

// ── TTS result ──

/// Result of a TTS conversion. Matches TS `TtsResult`.
#[derive(Debug, Clone)]
pub struct TtsResult {
    pub success: bool,
    pub audio_path: Option<String>,
    pub error: Option<String>,
    pub latency_ms: Option<u64>,
    pub provider: Option<String>,
    pub output_format: Option<String>,
    pub voice_compatible: Option<bool>,
}

// ── Convert ──

/// Convert text to speech. Matches TS `textToSpeech`.
pub async fn text_to_speech(
    text: &str,
    config: &ResolvedTtsConfig,
    prefs_path: &Path,
    channel: Option<&str>,
) -> TtsResult {
    let log = create_subsystem_logger("tts");

    if text.len() > config.max_text_length {
        return TtsResult {
            success: false,
            audio_path: None,
            error: Some(format!(
                "Text too long ({} chars, max {})",
                text.len(),
                config.max_text_length
            )),
            latency_ms: None,
            provider: None,
            output_format: None,
            voice_compatible: None,
        };
    }

    let user_provider = get_tts_provider(config, prefs_path);
    let providers = resolve_tts_provider_order(&user_provider);
    let mut errors: Vec<String> = Vec::new();

    for provider in &providers {
        let start = std::time::Instant::now();
        match provider.as_str() {
            "edge" => {
                if !config.edge_enabled {
                    errors.push("edge: disabled".into());
                    continue;
                }
                // Edge TTS requires node-edge-tts; stub for now
                errors.push("edge: not yet implemented in Rust".into());
                continue;
            }
            "openai" => {
                let api_key = match resolve_tts_api_key(config, "openai") {
                    Some(k) => k,
                    None => {
                        errors.push("openai: no API key".into());
                        continue;
                    }
                };
                let base_url = std::env::var("OPENAI_BASE_URL")
                    .unwrap_or_else(|_| "https://api.openai.com/v1".into());
                let client = reqwest::Client::new();
                match client
                    .post(format!("{base_url}/audio/speech"))
                    .header("Authorization", format!("Bearer {api_key}"))
                    .timeout(std::time::Duration::from_millis(config.timeout_ms))
                    .json(&serde_json::json!({
                        "model": config.openai_model,
                        "input": text,
                        "voice": config.openai_voice,
                        "response_format": "mp3",
                    }))
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                        Ok(bytes) => {
                            let state_dir = crate::config::loader::resolve_state_dir();
                            let tts_dir = state_dir.join("tts-cache");
                            let _ = std::fs::create_dir_all(&tts_dir);
                            let file_name = format!("tts_{}.mp3", uuid::Uuid::new_v4());
                            let file_path = tts_dir.join(&file_name);
                            if let Err(e) = std::fs::write(&file_path, &bytes) {
                                errors.push(format!("openai: write failed: {e}"));
                                continue;
                            }
                            return TtsResult {
                                success: true,
                                audio_path: Some(file_path.to_string_lossy().into()),
                                error: None,
                                latency_ms: Some(start.elapsed().as_millis() as u64),
                                provider: Some("openai".into()),
                                output_format: Some("mp3".into()),
                                voice_compatible: Some(true),
                            };
                        }
                        Err(e) => errors.push(format!("openai: read response: {e}")),
                    },
                    Ok(resp) => {
                        let body = resp.text().await.unwrap_or_default();
                        errors.push(format!("openai: {}", &body[..body.len().min(200)]));
                    }
                    Err(e) => errors.push(format!("openai: {e}")),
                }
            }
            "elevenlabs" => {
                let api_key = match resolve_tts_api_key(config, "elevenlabs") {
                    Some(k) => k,
                    None => {
                        errors.push("elevenlabs: no API key".into());
                        continue;
                    }
                };
                let url = format!(
                    "https://api.elevenlabs.io/v1/text-to-speech/{}",
                    config.elevenlabs_voice_id
                );
                let client = reqwest::Client::new();
                match client
                    .post(&url)
                    .header("xi-api-key", &api_key)
                    .timeout(std::time::Duration::from_millis(config.timeout_ms))
                    .json(&serde_json::json!({
                        "text": text,
                        "model_id": config.elevenlabs_model_id,
                        "output_format": "mp3_44100_128",
                    }))
                    .send()
                    .await
                {
                    Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                        Ok(bytes) => {
                            let state_dir = crate::config::loader::resolve_state_dir();
                            let tts_dir = state_dir.join("tts-cache");
                            let _ = std::fs::create_dir_all(&tts_dir);
                            let file_name = format!("tts_{}.mp3", uuid::Uuid::new_v4());
                            let file_path = tts_dir.join(&file_name);
                            if let Err(e) = std::fs::write(&file_path, &bytes) {
                                errors.push(format!("elevenlabs: write failed: {e}"));
                                continue;
                            }
                            return TtsResult {
                                success: true,
                                audio_path: Some(file_path.to_string_lossy().into()),
                                error: None,
                                latency_ms: Some(start.elapsed().as_millis() as u64),
                                provider: Some("elevenlabs".into()),
                                output_format: Some("mp3_44100_128".into()),
                                voice_compatible: Some(false),
                            };
                        }
                        Err(e) => errors.push(format!("elevenlabs: read response: {e}")),
                    },
                    Ok(resp) => {
                        let body = resp.text().await.unwrap_or_default();
                        errors.push(format!("elevenlabs: {}", &body[..body.len().min(200)]));
                    }
                    Err(e) => errors.push(format!("elevenlabs: {e}")),
                }
            }
            _ => errors.push(format!("{provider}: unknown")),
        }
    }

    let error_msg = if errors.is_empty() {
        "no providers available".to_string()
    } else {
        errors.join("; ")
    };
    TtsResult {
        success: false,
        audio_path: None,
        error: Some(format!("TTS conversion failed: {error_msg}")),
        latency_ms: None,
        provider: None,
        output_format: None,
        voice_compatible: None,
    }
}

/// Apply TTS to a reply payload if configured.
/// Matches TypeScript `maybeApplyTtsToPayload`.
pub fn maybe_apply_tts(
    text: &str,
    config: &ResolvedTtsConfig,
    prefs_path: &Path,
    channel: &str,
) -> bool {
    let auto = resolve_tts_auto_mode(config, prefs_path);
    if auto == "off" {
        return false;
    }
    if text.trim().len() < 10 {
        return false;
    }
    true // caller should call text_to_speech() async
}

/// Validate a TTS provider string.
pub fn is_valid_tts_provider(provider: &str) -> bool {
    TTS_PROVIDERS.contains(&provider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_default_config() {
        let cfg = OpenClawConfig::default();
        let tts = resolve_tts_config(&cfg);
        assert_eq!(tts.auto, "off");
        assert_eq!(tts.provider, "edge");
        assert_eq!(tts.openai_model, DEFAULT_OPENAI_MODEL);
        assert_eq!(tts.openai_voice, DEFAULT_OPENAI_VOICE);
    }

    #[test]
    fn resolve_enabled_config() {
        let cfg = OpenClawConfig {
            tts: Some(TtsProviderConfig {
                enabled: Some(true),
                provider: Some("openai".into()),
                voice: Some("nova".into()),
                model: Some("tts-1-hd".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let tts = resolve_tts_config(&cfg);
        assert_eq!(tts.auto, "always");
        assert_eq!(tts.provider, "openai");
        assert_eq!(tts.openai_voice, "nova");
        assert_eq!(tts.openai_model, "tts-1-hd");
        assert_eq!(tts.provider_source, "config");
    }

    #[test]
    fn resolve_auto_mode_from_config() {
        let cfg = OpenClawConfig {
            tts: Some(TtsProviderConfig {
                auto: Some("tagged".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let tts = resolve_tts_config(&cfg);
        assert_eq!(tts.auto, "tagged");
    }

    #[test]
    fn tts_prefs_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tts.json");
        let cfg = OpenClawConfig::default();
        let config = resolve_tts_config(&cfg);

        assert!(!is_tts_enabled(&config, &path));
        set_tts_enabled(&path, true).unwrap();
        assert!(is_tts_enabled(&config, &path));
        set_tts_enabled(&path, false).unwrap();
        assert!(!is_tts_enabled(&config, &path));
    }

    #[test]
    fn tts_provider_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tts.json");
        let cfg = OpenClawConfig::default();
        let config = resolve_tts_config(&cfg);

        // Default: edge (no API keys)
        assert_eq!(get_tts_provider(&config, &path), "edge");

        set_tts_provider(&path, "elevenlabs").unwrap();
        assert_eq!(get_tts_provider(&config, &path), "elevenlabs");
    }

    #[test]
    fn provider_order() {
        let order = resolve_tts_provider_order("elevenlabs");
        assert_eq!(order[0], "elevenlabs");
        assert!(order.contains(&"openai".to_string()));
        assert!(order.contains(&"edge".to_string()));
        assert_eq!(order.len(), 3);
    }

    #[test]
    fn provider_configured_edge() {
        let cfg = OpenClawConfig::default();
        let config = resolve_tts_config(&cfg);
        assert!(is_tts_provider_configured(&config, "edge"));
        assert!(!is_tts_provider_configured(&config, "openai"));
    }

    #[test]
    fn normalize_auto_modes() {
        assert_eq!(normalize_tts_auto_mode(Some("off")), Some("off"));
        assert_eq!(normalize_tts_auto_mode(Some("always")), Some("always"));
        assert_eq!(normalize_tts_auto_mode(Some("tagged")), Some("tagged"));
        assert_eq!(normalize_tts_auto_mode(Some("invalid")), None);
        assert_eq!(normalize_tts_auto_mode(None), None);
    }

    #[test]
    fn valid_provider_check() {
        assert!(is_valid_tts_provider("openai"));
        assert!(is_valid_tts_provider("elevenlabs"));
        assert!(is_valid_tts_provider("edge"));
        assert!(!is_valid_tts_provider("azure"));
    }

    #[test]
    fn openai_tts_constants() {
        assert!(OPENAI_TTS_MODELS.contains(&"tts-1"));
        assert!(OPENAI_TTS_MODELS.contains(&"gpt-4o-mini-tts"));
        assert!(OPENAI_TTS_VOICES.contains(&"alloy"));
        assert!(OPENAI_TTS_VOICES.contains(&"nova"));
    }

    #[test]
    fn prefs_path_default() {
        let cfg = OpenClawConfig::default();
        let config = resolve_tts_config(&cfg);
        let path = resolve_tts_prefs_path(&config);
        assert!(path.to_string_lossy().contains("tts.json"));
    }

    #[test]
    fn maybe_apply_checks() {
        let cfg = OpenClawConfig::default();
        let config = resolve_tts_config(&cfg);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tts.json");

        // Off by default
        assert!(!maybe_apply_tts(
            "hello world test",
            &config,
            &path,
            "telegram"
        ));

        // Enable
        set_tts_enabled(&path, true).unwrap();
        assert!(maybe_apply_tts(
            "hello world test message",
            &config,
            &path,
            "telegram"
        ));

        // Too short
        assert!(!maybe_apply_tts("hi", &config, &path, "telegram"));
    }
}
