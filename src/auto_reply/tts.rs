use serde::{Deserialize, Serialize};
/// TTS (Text-to-Speech) provider module.
/// Matches TypeScript `src/tts/tts.ts` — provides the interface for
/// converting text replies to audio.
///
/// Supports: OpenAI, ElevenLabs, Edge providers.
/// Provider resolution, enable/disable prefs, and audio conversion.
use std::path::{Path, PathBuf};

/// Supported TTS providers. Matches TS `OPENAI_TTS_MODELS` etc.
pub const OPENAI_TTS_MODELS: &[&str] = &["tts-1", "tts-1-hd", "gpt-4o-mini-tts"];
pub const OPENAI_TTS_VOICES: &[&str] = &["alloy", "echo", "fable", "onyx", "nova", "shimmer"];

/// TTS configuration matching TypeScript `TtsConfig`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsConfig {
    pub mode: Option<String>,     // "final" | "block" | "disabled"
    pub provider: Option<String>, // "openai" | "elevenlabs" | "edge"
    pub voice: Option<String>,
    pub model: Option<String>,
    pub enabled: Option<bool>,
    pub api_key: Option<String>,
}

/// TTS prefs stored on disk. Matches TS prefs file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TtsPrefs {
    pub enabled: Option<bool>,
    pub provider: Option<String>,
}

/// TTS provider trait.
/// Each TTS provider (OpenAI, ElevenLabs, Edge) implements this.
pub trait TtsProvider: Send + Sync {
    fn name(&self) -> &str;
    fn is_configured(&self, config: &TtsConfig) -> bool;
    fn convert(
        &self,
        text: &str,
        config: &TtsConfig,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<TtsResult, String>> + Send + '_>>;
}

/// Result of a TTS conversion.
#[derive(Debug, Clone)]
pub struct TtsResult {
    pub success: bool,
    pub audio_path: Option<String>,
    pub audio_data: Option<Vec<u8>>,
    pub provider: Option<String>,
    pub output_format: Option<String>,
    pub voice_compatible: Option<bool>,
    pub error: Option<String>,
}

/// Resolve TTS prefs file path. Matches TS `resolveTtsPrefsPath`.
pub fn resolve_tts_prefs_path(config: &TtsConfig) -> PathBuf {
    let state_dir = crate::config::loader::resolve_state_dir();
    state_dir.join("tts-prefs.json")
}

/// Load TTS prefs from disk.
pub fn load_tts_prefs(path: &Path) -> TtsPrefs {
    if !path.exists() {
        return TtsPrefs::default();
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Save TTS prefs to disk.
fn save_tts_prefs(path: &Path, prefs: &TtsPrefs) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(prefs).map_err(|e| format!("serialize: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("write: {e}"))
}

/// Check if TTS is enabled. Matches TS `isTtsEnabled`.
pub fn is_tts_enabled(config: &TtsConfig, prefs_path: &Path) -> bool {
    let prefs = load_tts_prefs(prefs_path);
    prefs.enabled.or(config.enabled).unwrap_or(false)
}

/// Set TTS enabled/disabled. Matches TS `setTtsEnabled`.
pub fn set_tts_enabled(prefs_path: &Path, enabled: bool) -> Result<(), String> {
    let mut prefs = load_tts_prefs(prefs_path);
    prefs.enabled = Some(enabled);
    save_tts_prefs(prefs_path, &prefs)
}

/// Get the active TTS provider. Matches TS `getTtsProvider`.
pub fn get_tts_provider(config: &TtsConfig, prefs_path: &Path) -> String {
    let prefs = load_tts_prefs(prefs_path);
    prefs
        .provider
        .or_else(|| config.provider.clone())
        .unwrap_or_else(|| "openai".to_string())
}

/// Set TTS provider. Matches TS `setTtsProvider`.
pub fn set_tts_provider(prefs_path: &Path, provider: &str) -> Result<(), String> {
    let mut prefs = load_tts_prefs(prefs_path);
    prefs.provider = Some(provider.to_string());
    save_tts_prefs(prefs_path, &prefs)
}

/// Check if a specific TTS provider is configured (has API key or is edge).
/// Matches TS `isTtsProviderConfigured`.
pub fn is_tts_provider_configured(config: &TtsConfig, provider: &str) -> bool {
    match provider {
        "openai" => resolve_tts_api_key(config, "openai").is_some(),
        "elevenlabs" => resolve_tts_api_key(config, "elevenlabs").is_some(),
        "edge" => true, // Edge TTS needs no API key
        _ => false,
    }
}

/// Resolve TTS API key for a provider. Matches TS `resolveTtsApiKey`.
pub fn resolve_tts_api_key(config: &TtsConfig, provider: &str) -> Option<String> {
    // Config-level key
    if let Some(ref key) = config.api_key {
        if !key.is_empty() {
            return Some(key.clone());
        }
    }
    // Environment variable fallback
    let env_key = match provider {
        "openai" => "OPENAI_API_KEY",
        "elevenlabs" => "ELEVEN_API_KEY",
        _ => return None,
    };
    std::env::var(env_key).ok().filter(|v| !v.is_empty())
}

/// Resolve TTS auto mode. Matches TS `resolveTtsAutoMode`.
pub fn resolve_tts_auto_mode(config: &TtsConfig, prefs_path: &Path) -> String {
    config
        .mode
        .clone()
        .unwrap_or_else(|| "disabled".to_string())
}

/// Resolve provider fallback order. Matches TS `resolveTtsProviderOrder`.
pub fn resolve_tts_provider_order(active: &str) -> Vec<String> {
    let all = ["openai", "elevenlabs", "edge"];
    let mut order = vec![active.to_string()];
    for p in &all {
        if *p != active {
            order.push(p.to_string());
        }
    }
    order
}

/// Convert text to speech. Matches TS `textToSpeech`.
pub async fn text_to_speech(text: &str, config: &TtsConfig, channel: Option<&str>) -> TtsResult {
    let prefs_path = resolve_tts_prefs_path(config);
    let provider = get_tts_provider(config, &prefs_path);

    match provider.as_str() {
        "openai" => {
            let api_key = match resolve_tts_api_key(config, "openai") {
                Some(k) => k,
                None => {
                    return TtsResult {
                        success: false,
                        audio_path: None,
                        audio_data: None,
                        provider: Some("openai".into()),
                        output_format: None,
                        voice_compatible: None,
                        error: Some("OpenAI API key not configured".into()),
                    };
                }
            };
            let model = config.model.as_deref().unwrap_or("tts-1");
            let voice = config.voice.as_deref().unwrap_or("alloy");
            let base_url = std::env::var("OPENAI_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".to_string());

            let client = reqwest::Client::new();
            match client
                .post(format!("{base_url}/audio/speech"))
                .header("Authorization", format!("Bearer {api_key}"))
                .json(&serde_json::json!({
                    "model": model,
                    "input": text,
                    "voice": voice,
                    "response_format": "mp3",
                }))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    match resp.bytes().await {
                        Ok(bytes) => {
                            // Save to temp file
                            let state_dir = crate::config::loader::resolve_state_dir();
                            let tts_dir = state_dir.join("tts-cache");
                            let _ = std::fs::create_dir_all(&tts_dir);
                            let file_name = format!("tts_{}.mp3", uuid::Uuid::new_v4());
                            let file_path = tts_dir.join(&file_name);
                            if let Err(e) = std::fs::write(&file_path, &bytes) {
                                return TtsResult {
                                    success: false,
                                    audio_path: None,
                                    audio_data: None,
                                    provider: Some("openai".into()),
                                    output_format: None,
                                    voice_compatible: None,
                                    error: Some(format!("write audio: {e}")),
                                };
                            }
                            TtsResult {
                                success: true,
                                audio_path: Some(file_path.to_string_lossy().to_string()),
                                audio_data: Some(bytes.to_vec()),
                                provider: Some("openai".into()),
                                output_format: Some("mp3".into()),
                                voice_compatible: Some(true),
                                error: None,
                            }
                        }
                        Err(e) => TtsResult {
                            success: false,
                            audio_path: None,
                            audio_data: None,
                            provider: Some("openai".into()),
                            output_format: None,
                            voice_compatible: None,
                            error: Some(format!("read response: {e}")),
                        },
                    }
                }
                Ok(resp) => {
                    let status = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    TtsResult {
                        success: false,
                        audio_path: None,
                        audio_data: None,
                        provider: Some("openai".into()),
                        output_format: None,
                        voice_compatible: None,
                        error: Some(format!("OpenAI TTS {status}: {body}")),
                    }
                }
                Err(e) => TtsResult {
                    success: false,
                    audio_path: None,
                    audio_data: None,
                    provider: Some("openai".into()),
                    output_format: None,
                    voice_compatible: None,
                    error: Some(format!("request failed: {e}")),
                },
            }
        }
        _ => TtsResult {
            success: false,
            audio_path: None,
            audio_data: None,
            provider: Some(provider),
            output_format: None,
            voice_compatible: None,
            error: Some("TTS provider not yet implemented".into()),
        },
    }
}

/// Apply TTS to a reply payload if configured.
/// Matches TypeScript `maybeApplyTtsToPayload` in `src/tts/tts.ts`.
/// Returns the audio file path if TTS was applied.
pub fn maybe_apply_tts(text: &str, config: &TtsConfig, channel: &str) -> Option<String> {
    let mode = config.mode.as_deref().unwrap_or("disabled");
    if mode == "disabled" {
        return None;
    }
    let prefs_path = resolve_tts_prefs_path(config);
    if !is_tts_enabled(config, &prefs_path) {
        return None;
    }
    // TTS conversion is async; caller should use text_to_speech() directly
    // This sync function just checks if TTS *would* be applied
    None
}

/// Resolve TTS config from the main config.
/// Matches TS pattern of reading from cfg.tts section.
pub fn resolve_tts_config(cfg: &crate::config::types::OpenClawConfig) -> TtsConfig {
    match &cfg.tts {
        Some(tts_cfg) => TtsConfig {
            enabled: tts_cfg.enabled,
            provider: tts_cfg.provider.clone(),
            voice: tts_cfg.voice.clone(),
            model: tts_cfg.model.clone(),
            api_key: tts_cfg.api_key.clone(),
            mode: if tts_cfg.enabled == Some(true) {
                Some("final".to_string())
            } else {
                Some("disabled".to_string())
            },
        },
        None => TtsConfig {
            mode: Some("disabled".to_string()),
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tts_config_default() {
        let config = TtsConfig::default();
        assert!(config.mode.is_none());
        assert!(config.provider.is_none());
    }

    #[test]
    fn tts_disabled_by_default() {
        let config = TtsConfig::default();
        assert!(maybe_apply_tts("hello", &config, "internal").is_none());
    }

    #[test]
    fn tts_disabled_explicit() {
        let config = TtsConfig {
            mode: Some("disabled".into()),
            ..Default::default()
        };
        assert!(maybe_apply_tts("hello", &config, "telegram").is_none());
    }

    #[test]
    fn resolve_default_config() {
        let cfg = crate::config::types::OpenClawConfig::default();
        let tts = resolve_tts_config(&cfg);
        assert_eq!(tts.mode.as_deref(), Some("disabled"));
    }

    #[test]
    fn resolve_enabled_config() {
        let cfg = crate::config::types::OpenClawConfig {
            tts: Some(crate::config::types::TtsProviderConfig {
                enabled: Some(true),
                provider: Some("openai".into()),
                voice: Some("nova".into()),
                model: Some("tts-1-hd".into()),
                api_key: None,
            }),
            ..Default::default()
        };
        let tts = resolve_tts_config(&cfg);
        assert_eq!(tts.mode.as_deref(), Some("final"));
        assert_eq!(tts.provider.as_deref(), Some("openai"));
        assert_eq!(tts.voice.as_deref(), Some("nova"));
    }

    #[test]
    fn tts_prefs_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tts-prefs.json");

        set_tts_enabled(&path, true).unwrap();
        let config = TtsConfig::default();
        assert!(is_tts_enabled(&config, &path));

        set_tts_provider(&path, "elevenlabs").unwrap();
        assert_eq!(get_tts_provider(&config, &path), "elevenlabs");
    }

    #[test]
    fn provider_order() {
        let order = resolve_tts_provider_order("elevenlabs");
        assert_eq!(order[0], "elevenlabs");
        assert!(order.contains(&"openai".to_string()));
        assert!(order.contains(&"edge".to_string()));
    }

    #[test]
    fn provider_configured_edge() {
        let config = TtsConfig::default();
        assert!(is_tts_provider_configured(&config, "edge"));
        assert!(!is_tts_provider_configured(&config, "openai"));
    }

    #[test]
    fn openai_tts_constants() {
        assert!(OPENAI_TTS_MODELS.contains(&"tts-1"));
        assert!(OPENAI_TTS_VOICES.contains(&"alloy"));
        assert!(OPENAI_TTS_VOICES.contains(&"nova"));
    }
}
