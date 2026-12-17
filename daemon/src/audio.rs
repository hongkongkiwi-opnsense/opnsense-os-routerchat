//! Server-side speech-to-text and text-to-speech via OpenAI-compatible audio
//! endpoints (OpenAI, Groq Whisper, local whisper.cpp/Kokoro gateways).
//! Tokens are encrypted in the vault; browser Web Speech remains a fallback.

use std::time::Duration;

use base64::Engine;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::NetworkConfig;
use crate::error::{AppError, AppResult};
use crate::providers::build_external_http_client;
use crate::store::{SecretBox, Store};

pub const SETTINGS_KEY: &str = "audio";
pub const MAX_TTS_CHARS: usize = 4000;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SttConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_stt_url")]
    pub base_url: String,
    #[serde(default = "default_stt_model")]
    pub model: String,
    #[serde(default)]
    pub language: Option<String>,
}

fn default_stt_url() -> String {
    "https://api.openai.com/v1".into()
}
fn default_stt_model() -> String {
    "whisper-1".into()
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: default_stt_url(),
            model: default_stt_model(),
            language: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TtsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_tts_url")]
    pub base_url: String,
    #[serde(default = "default_tts_model")]
    pub model: String,
    #[serde(default = "default_tts_voice")]
    pub voice: String,
    #[serde(default = "default_tts_format")]
    pub format: String,
    #[serde(default)]
    pub speed: Option<f32>,
}

fn default_tts_url() -> String {
    "https://api.openai.com/v1".into()
}
fn default_tts_model() -> String {
    "tts-1".into()
}
fn default_tts_voice() -> String {
    "alloy".into()
}
fn default_tts_format() -> String {
    "mp3".into()
}

impl Default for TtsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: default_tts_url(),
            model: default_tts_model(),
            voice: default_tts_voice(),
            format: default_tts_format(),
            speed: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub stt: SttConfig,
    pub tts: TtsConfig,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateAudioConfig {
    #[serde(flatten)]
    pub settings: AudioSettings,
    pub stt_token: Option<String>,
    pub tts_token: Option<String>,
}

fn normalize_base_url(raw: &str, label: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(format!("{label} base URL is required"));
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| format!("{label} base URL is invalid"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("{label} base URL must use http or https"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!("{label}: put credentials in the token field, not the URL"));
    }
    Ok(trimmed.to_string())
}

impl AudioSettings {
    pub fn normalized(self) -> Result<Self, String> {
        let mut stt = self.stt;
        let mut tts = self.tts;
        stt.base_url = normalize_base_url(&stt.base_url, "STT")?;
        stt.model = stt.model.trim().to_string();
        if stt.model.is_empty() || stt.model.len() > 128 {
            return Err("STT model is required (max 128 chars)".into());
        }
        stt.language = stt
            .language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                if s.len() <= 16 {
                    Ok(s.to_string())
                } else {
                    Err("STT language is too long".to_string())
                }
            })
            .transpose()?;
        tts.base_url = normalize_base_url(&tts.base_url, "TTS")?;
        tts.model = tts.model.trim().to_string();
        if tts.model.is_empty() || tts.model.len() > 128 {
            return Err("TTS model is required (max 128 chars)".into());
        }
        tts.voice = tts.voice.trim().to_string();
        if tts.voice.is_empty() || tts.voice.len() > 64 {
            return Err("TTS voice is required (max 64 chars)".into());
        }
        tts.format = tts.format.trim().to_ascii_lowercase();
        if !matches!(tts.format.as_str(), "mp3" | "wav" | "opus" | "aac" | "flac") {
            return Err("TTS format must be mp3, wav, opus, aac or flac".into());
        }
        if let Some(speed) = tts.speed {
            if !(0.25..=4.0).contains(&speed) {
                return Err("TTS speed must be between 0.25 and 4.0".into());
            }
        }
        Ok(Self { stt, tts })
    }
}

pub fn mime_for_format(format: &str) -> &'static str {
    match format {
        "wav" => "audio/wav",
        "opus" => "audio/ogg",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        _ => "audio/mpeg",
    }
}

#[derive(Clone)]
pub struct AudioService {
    store: Store,
    secrets: SecretBox,
    network: NetworkConfig,
}

fn vault_key(kind: &str) -> String {
    format!("audio:{kind}")
}

impl AudioService {
    pub fn new(store: Store, secrets: SecretBox, network: NetworkConfig) -> Self {
        Self {
            store,
            secrets,
            network,
        }
    }

    pub async fn load_settings(&self) -> AppResult<AudioSettings> {
        let value = self.store.get_setting(SETTINGS_KEY).await?.unwrap_or(Value::Null);
        let raw: AudioSettings = serde_json::from_value(value).unwrap_or_default();
        Ok(raw.normalized().unwrap_or_default())
    }

    pub async fn has_token(&self, kind: &str) -> bool {
        self.store
            .get_secret(&vault_key(kind))
            .await
            .ok()
            .flatten()
            .is_some()
    }

    pub async fn update_config(&self, input: UpdateAudioConfig) -> AppResult<AudioSettings> {
        let settings = input
            .settings
            .normalized()
            .map_err(AppError::bad_request)?;
        for (kind, label, token) in [
            ("stt", "STT", input.stt_token),
            ("tts", "TTS", input.tts_token),
        ] {
            if let Some(token) = token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if token.len() > 4096 {
                    return Err(AppError::bad_request(format!(
                        "{label} token is too long (max 4096)"
                    )));
                }
                let cipher = self.secrets.encrypt(token).map_err(AppError::internal)?;
                self.store
                    .put_secret(
                        &vault_key(kind),
                        None,
                        &format!("Audio {label} API token"),
                        &cipher,
                    )
                    .await?;
            }
        }
        self.store
            .set_setting(SETTINGS_KEY, &serde_json::to_value(&settings)?)
            .await?;
        Ok(settings)
    }

    async fn token_for(&self, kind: &str) -> Result<Option<String>, String> {
        let Some(row) = self
            .store
            .get_secret(&vault_key(kind))
            .await
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        self.secrets
            .decrypt(&row.ciphertext)
            .map(Some)
            .map_err(|e| e.to_string())
    }

    async fn http(&self) -> Result<reqwest::Client, String> {
        build_external_http_client(
            self.network.proxy_for(None),
            Some(&self.network.effective_no_proxy()),
            Duration::from_secs(90),
        )
        .map_err(|e| e.to_string())
    }

    pub async fn transcribe(
        &self,
        audio: &[u8],
        filename: &str,
        mime: &str,
        language: Option<&str>,
    ) -> Result<String, String> {
        let settings = self.load_settings().await.map_err(|e| e.to_string())?;
        if !settings.stt.enabled {
            return Err("server STT is not enabled in Settings".into());
        }
        if audio.is_empty() {
            return Err("audio recording is empty".into());
        }
        let token = self.token_for("stt").await?;
        let http = self.http().await?;
        let mut form = Form::new()
            .text("model", settings.stt.model.clone())
            .part(
                "file",
                Part::bytes(audio.to_vec())
                    .file_name(filename.to_string())
                    .mime_str(mime)
                    .map_err(|e| e.to_string())?,
            );
        let lang = language
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(settings.stt.language.as_deref());
        if let Some(lang) = lang {
            form = form.text("language", lang.to_string());
        }
        let url = format!("{}/audio/transcriptions", settings.stt.base_url);
        let mut req = http.post(&url).multipart(form);
        if let Some(token) = token {
            req = req.bearer_auth(token);
        }
        let response = req.send().await.map_err(|e| format!("STT request failed: {e}"))?;
        let status = response.status();
        let text = response.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!(
                "STT provider HTTP {}: {}",
                status.as_u16(),
                text.chars().take(300).collect::<String>()
            ));
        }
        parse_stt_response(&text)
    }

    pub async fn synthesize(
        &self,
        text: &str,
        voice: Option<&str>,
    ) -> Result<(Vec<u8>, String), String> {
        let settings = self.load_settings().await.map_err(|e| e.to_string())?;
        if !settings.tts.enabled {
            return Err("server TTS is not enabled in Settings".into());
        }
        let input = text.trim();
        if input.is_empty() || input.chars().count() > MAX_TTS_CHARS {
            return Err(format!("TTS text is required (max {MAX_TTS_CHARS} chars)"));
        }
        let token = self.token_for("tts").await?;
        let http = self.http().await?;
        let voice = voice
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(settings.tts.voice.as_str());
        let mut body = json!({
            "model": settings.tts.model,
            "input": input,
            "voice": voice,
            "response_format": settings.tts.format
        });
        if let Some(speed) = settings.tts.speed {
            body["speed"] = json!(speed);
        }
        let url = format!("{}/audio/speech", settings.tts.base_url);
        let mut req = http.post(&url).json(&body);
        if let Some(token) = token {
            req = req.bearer_auth(token);
        }
        let response = req.send().await.map_err(|e| format!("TTS request failed: {e}"))?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(format!(
                "TTS provider HTTP {}: {}",
                status.as_u16(),
                text.chars().take(300).collect::<String>()
            ));
        }
        let bytes = response.bytes().await.map_err(|e| e.to_string())?;
        if bytes.is_empty() {
            return Err("TTS provider returned empty audio".into());
        }
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("TTS provider returned more than 16 MiB".into());
        }
        let mime = mime_for_format(&settings.tts.format).to_string();
        Ok((bytes.to_vec(), mime))
    }
}

/// Parse OpenAI-compatible transcription JSON (`{"text":"..."}`), tolerating
/// a plain-text body from lightweight local servers.
pub fn parse_stt_response(body: &str) -> Result<String, String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err("STT provider returned an empty response".into());
    }
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Some(text) = v.get("text").and_then(|t| t.as_str()) {
            let text = text.trim();
            if text.is_empty() {
                return Err("STT provider returned empty text".into());
            }
            return Ok(text.to_string());
        }
        if let Some(err) = v.get("error") {
            return Err(format!("STT provider error: {err}"));
        }
    }
    Ok(trimmed.to_string())
}

/// Encode raw audio bytes as base64 for the JSON STT endpoint payload.
pub fn encode_audio_base64(audio: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(audio)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_formats_and_response_parsing() {
        let s = AudioSettings::default();
        assert!(!s.stt.enabled);
        assert!(!s.tts.enabled);
        assert_eq!(s.stt.model, "whisper-1");
        assert_eq!(s.tts.format, "mp3");
        assert_eq!(mime_for_format("mp3"), "audio/mpeg");
        assert_eq!(mime_for_format("wav"), "audio/wav");
        assert_eq!(parse_stt_response(r#"{"text":" hello router "}"#).unwrap(), "hello router");
        assert_eq!(parse_stt_response("plain text transcript").unwrap(), "plain text transcript");
        assert!(parse_stt_response(r#"{"error":"bad audio"}"#).is_err());
        assert!(parse_stt_response("").is_err());
        let encoded = encode_audio_base64(b"abc");
        assert_eq!(encoded, "YWJj");
    }

    #[test]
    fn normalizes_and_validates_audio_settings() {
        let mut s = AudioSettings::default();
        s.stt.enabled = true;
        s.stt.base_url = "http://127.0.0.1:8080/v1/".into();
        s.tts.base_url = "https://api.openai.com/v1/".into();
        s.tts.voice = "alloy".into();
        s.tts.speed = Some(1.25);
        let n = s.normalized().unwrap();
        assert_eq!(n.stt.base_url, "http://127.0.0.1:8080/v1");
        assert_eq!(n.tts.base_url, "https://api.openai.com/v1");
        assert_eq!(n.tts.speed, Some(1.25));

        let mut bad = AudioSettings::default();
        bad.stt.base_url = "ftp://example".into();
        assert!(bad.normalized().is_err());
        let mut bad = AudioSettings::default();
        bad.tts.format = "exe".into();
        assert!(bad.normalized().is_err());
        let mut bad = AudioSettings::default();
        bad.tts.speed = Some(99.0);
        assert!(bad.normalized().is_err());
    }

    #[tokio::test]
    async fn config_encrypts_tokens_and_preserves_disabled_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("audio.db")).await.unwrap();
        let service = AudioService::new(
            store.clone(),
            SecretBox::new([5u8; 32]),
            NetworkConfig::default(),
        );
        let settings = service
            .update_config(UpdateAudioConfig {
                settings: AudioSettings {
                    stt: SttConfig {
                        enabled: true,
                        base_url: "https://api.openai.com/v1".into(),
                        model: "whisper-1".into(),
                        language: Some("en".into()),
                    },
                    tts: TtsConfig {
                        enabled: true,
                        base_url: "https://api.openai.com/v1".into(),
                        model: "tts-1".into(),
                        voice: "alloy".into(),
                        format: "mp3".into(),
                        speed: None,
                    },
                },
                stt_token: Some("stt-secret".into()),
                tts_token: Some("tts-secret".into()),
            })
            .await
            .unwrap();
        assert!(settings.stt.enabled && settings.tts.enabled);
        assert!(service.has_token("stt").await);
        assert!(service.has_token("tts").await);
        let row = store.get_secret(&vault_key("tts")).await.unwrap().unwrap();
        assert!(!row.ciphertext.contains("tts-secret"));
        // Disabled provider calls fail actionably before any network request.
        let mut disabled = settings.clone();
        disabled.stt.enabled = false;
        disabled.tts.enabled = false;
        service
            .update_config(UpdateAudioConfig {
                settings: disabled,
                stt_token: None,
                tts_token: None,
            })
            .await
            .unwrap();
        assert!(service.transcribe(b"abc", "a.webm", "audio/webm", None).await.unwrap_err().contains("not enabled"));
        assert!(service.synthesize("hello", None).await.unwrap_err().contains("not enabled"));
    }
}
