/// TTS (Text-to-Speech) provider skeleton.
/// Matches TypeScript `src/tts/tts.ts` — provides the interface for
/// converting text replies to audio.
///
/// Currently a skeleton with the provider trait and configuration types.
/// Actual TTS providers (OpenAI, ElevenLabs, Azure) to be implemented later.

use serde::{Deserialize, Serialize};

/// TTS configuration matching TypeScript `TtsConfig`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsConfig {
    pub mode: Option<String>,       // "final" | "block" | "disabled"
    pub provider: Option<String>,   // "openai" | "elevenlabs" | "azure"
    pub voice: Option<String>,
    pub model: Option<String>,
}

/// TTS provider trait.
/// Each TTS provider (OpenAI, ElevenLabs, Azure) would implement this.
pub trait TtsProvider: Send + Sync {
    fn name(&self) -> &str;

    fn convert(
        &self,
        text: &str,
        voice: Option<&str>,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<TtsResult, String>> + Send + '_>,
    >;
}

/// Result of a TTS conversion.
#[derive(Debug, Clone)]
pub struct TtsResult {
    pub audio_url: Option<String>,
    pub audio_data: Option<Vec<u8>>,
    pub mime_type: String,
    pub duration_ms: Option<u64>,
}

/// Apply TTS to a reply payload if configured.
/// Matches TypeScript `maybeApplyTtsToPayload` in `src/tts/tts.ts`.
/// Returns the payload with media_url set if TTS was applied.
pub fn maybe_apply_tts(
    text: &str,
    config: &TtsConfig,
    channel: &str,
) -> Option<String> {
    // TTS is disabled by default; return None unless explicitly enabled
    let mode = config.mode.as_deref().unwrap_or("disabled");
    if mode == "disabled" {
        return None;
    }

    // Future: call the configured TTS provider to generate audio
    // For now, log that TTS was requested but not yet implemented
    None
}

/// Resolve TTS config from the main config.
pub fn resolve_tts_config(cfg: &crate::config::types::OpenClawConfig) -> TtsConfig {
    // Future: read from cfg.tts or cfg.agents.defaults.tts
    TtsConfig::default()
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
        assert!(tts.mode.is_none());
    }
}
