//! Sumber transcript YouTube dengan strategi bertingkat.
//!
//! Menggantikan `transcriptEngine.js`:
//! 1. Cache hit → langsung kembalikan.
//! 2. Supadata (subtitle) bila tersedia & cukup panjang.
//! 3. Fallback AssemblyAI: download audio via `yt-dlp`, upload, transcribe.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use changli_app::key_rotation::{should_rotate, KeyRotator};
use changli_app::ports::transcript::TranscriptSource;
use changli_domain::VideoId;
use serde_json::json;

use crate::persistence::TranscriptCache;

/// Panjang minimum transcript yang dianggap valid.
const MIN_SUBTITLE_CHARS: usize = 100;

pub struct YoutubeTranscriptSource {
    supadata_key: Option<String>,
    assembly_rotator: Arc<KeyRotator>,
    http: reqwest::Client,
    cache: TranscriptCache,
    cache_dir: PathBuf,
    ytdlp_bin: String,
}

impl YoutubeTranscriptSource {
    pub fn new(
        supadata_key: Option<String>,
        assembly_rotator: Arc<KeyRotator>,
        http: reqwest::Client,
        cache: TranscriptCache,
        cache_dir: impl Into<PathBuf>,
        ytdlp_bin: impl Into<String>,
    ) -> Self {
        Self {
            supadata_key,
            assembly_rotator,
            http,
            cache,
            cache_dir: cache_dir.into(),
            ytdlp_bin: ytdlp_bin.into(),
        }
    }

    async fn fetch_supadata(&self, video_id: &VideoId) -> anyhow::Result<String> {
        let Some(key) = &self.supadata_key else {
            anyhow::bail!("SUPADATA_API_KEY tidak diset");
        };

        let url = format!(
            "https://api.supadata.ai/v1/youtube/transcript?videoId={}&text=true",
            video_id.as_str()
        );
        let resp = self.http.get(&url).header("x-api-key", key).send().await?;
        if !resp.status().is_success() {
            anyhow::bail!("supadata HTTP {}", resp.status().as_u16());
        }

        let body: serde_json::Value = resp.json().await?;
        let text = match body.get("content") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Array(arr)) => arr
                .iter()
                .filter_map(|v| v.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        };

        Ok(strip_brackets(&text))
    }

    async fn fetch_assemblyai(&self, video_id: &VideoId) -> anyhow::Result<String> {
        let attempts = self.assembly_rotator.len();
        let mp3 = self.cache_dir.join(format!("{}_audio.mp3", video_id.as_str()));

        for _ in 0..attempts {
            let now = chrono::Utc::now().timestamp_millis();
            let Some(key) = self.assembly_rotator.next_available(now) else {
                anyhow::bail!("assemblyai: all keys cooling down");
            };

            // Download audio via yt-dlp (sekali per percobaan pertama).
            if !mp3.exists() {
                self.download_audio(video_id, &mp3).await?;
            }

            match self.upload_and_transcribe(&key, &mp3).await {
                Ok(text) => {
                    let _ = tokio::fs::remove_file(&mp3).await;
                    return Ok(text);
                }
                Err(err) => {
                    if let Some(status) = err.downcast_ref::<HttpStatusError>()
                        && should_rotate(status.0)
                    {
                        tracing::warn!(status = status.0, "assemblyai key cooling down 60s");
                        self.assembly_rotator
                            .cooldown(&key, chrono::Utc::now().timestamp_millis());
                        continue;
                    }
                    return Err(err);
                }
            }
        }

        anyhow::bail!("assemblyai: all keys exhausted")
    }

    async fn download_audio(&self, video_id: &VideoId, out: &Path) -> anyhow::Result<()> {
        let url = format!("https://www.youtube.com/watch?v={}", video_id.as_str());
        let output_template = self
            .cache_dir
            .join(format!("{}_audio.%(ext)s", video_id.as_str()));

        tracing::info!("[ASSEMBLY] downloading audio via yt-dlp");
        let status = tokio::process::Command::new(&self.ytdlp_bin)
            .arg("-x")
            .arg("--audio-format")
            .arg("mp3")
            .arg("--audio-quality")
            .arg("5")
            .arg("--no-playlist")
            .arg("-o")
            .arg(&output_template)
            .arg(&url)
            .status()
            .await
            .map_err(|e| anyhow::anyhow!("gagal menjalankan yt-dlp ({}): {e}", self.ytdlp_bin))?;

        if !status.success() || !out.exists() {
            anyhow::bail!("yt-dlp gagal mengunduh audio");
        }
        Ok(())
    }

    async fn upload_and_transcribe(&self, key: &str, mp3: &PathBuf) -> anyhow::Result<String> {
        let bytes = tokio::fs::read(mp3).await?;

        // Upload file audio.
        let upload = self
            .http
            .post("https://api.assemblyai.com/v2/upload")
            .header("authorization", key)
            .body(bytes)
            .send()
            .await?;
        if !upload.status().is_success() {
            return Err(HttpStatusError(upload.status().as_u16()).into());
        }
        let upload_body: serde_json::Value = upload.json().await?;
        let audio_url = upload_body
            .get("upload_url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("assemblyai: upload_url tidak ada"))?;

        // Minta transkripsi.
        let create = self
            .http
            .post("https://api.assemblyai.com/v2/transcript")
            .header("authorization", key)
            .json(&json!({
                "audio_url": audio_url,
                "language_detection": true,
                "speech_models": ["universal-2"]
            }))
            .send()
            .await?;
        if !create.status().is_success() {
            return Err(HttpStatusError(create.status().as_u16()).into());
        }
        let create_body: serde_json::Value = create.json().await?;
        let id = create_body
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("assemblyai: transcript id tidak ada"))?;

        // Polling sampai selesai.
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let poll = self
                .http
                .get(format!("https://api.assemblyai.com/v2/transcript/{id}"))
                .header("authorization", key)
                .send()
                .await?;
            if !poll.status().is_success() {
                return Err(HttpStatusError(poll.status().as_u16()).into());
            }
            let body: serde_json::Value = poll.json().await?;
            match body.get("status").and_then(|v| v.as_str()) {
                Some("completed") => {
                    return Ok(body
                        .get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string());
                }
                Some("error") => {
                    anyhow::bail!(
                        "assemblyai error: {}",
                        body.get("error").and_then(|v| v.as_str()).unwrap_or("unknown")
                    );
                }
                _ => continue,
            }
        }
    }
}

#[async_trait]
impl TranscriptSource for YoutubeTranscriptSource {
    async fn fetch(&self, video_id: &VideoId) -> anyhow::Result<String> {
        if let Some(cached) = self.cache.load(video_id) {
            tracing::info!("[ROUTER] cache hit: {}", video_id.as_str());
            return Ok(cached);
        }

        match self.fetch_supadata(video_id).await {
            Ok(text) if text.len() > MIN_SUBTITLE_CHARS => {
                tracing::info!("[ROUTER] subtitle OK ({} chars)", text.len());
                let _ = self.cache.save(video_id, &text);
                return Ok(text);
            }
            Ok(_) => tracing::info!("[ROUTER] subtitle terlalu pendek, fallback"),
            Err(e) => tracing::info!("[ROUTER] subtitle gagal: {e}"),
        }

        tracing::info!("[ROUTER] fallback ke AssemblyAI");
        let text = self.fetch_assemblyai(video_id).await?;
        if !text.is_empty() {
            let _ = self.cache.save(video_id, &text);
        }
        Ok(text)
    }
}

/// Error pembawa status HTTP untuk keputusan rotasi key.
#[derive(Debug, thiserror::Error)]
#[error("http status {0}")]
struct HttpStatusError(u16);

/// Hapus penanda seperti `[Musik]` dari transcript.
fn strip_brackets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut depth = 0usize;
    for ch in input.chars() {
        match ch {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_bracket_markers() {
        assert_eq!(strip_brackets("hello [Music] world"), "hello  world");
        assert_eq!(strip_brackets("no markers"), "no markers");
    }
}
