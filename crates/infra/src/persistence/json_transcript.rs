//! Cache transcript berbasis JSON.
//!
//! Format `data/transcript/<videoId>.json` identik dengan Node:
//! `{ "videoId", "cachedAt", "transcript" }`.

use std::path::{Path, PathBuf};

use changli_domain::VideoId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
struct CacheFile {
    #[serde(rename = "videoId")]
    video_id: String,
    #[serde(rename = "cachedAt")]
    cached_at: String,
    transcript: String,
}

/// Cache transcript di disk.
pub struct TranscriptCache {
    dir: PathBuf,
}

impl TranscriptCache {
    pub fn new(data_dir: impl AsRef<Path>) -> anyhow::Result<Self> {
        let dir = data_dir.as_ref().join("transcript");
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    fn path(&self, video_id: &VideoId) -> PathBuf {
        self.dir.join(format!("{}.json", video_id.as_str()))
    }

    pub fn load(&self, video_id: &VideoId) -> Option<String> {
        let raw = std::fs::read_to_string(self.path(video_id)).ok()?;
        let parsed: CacheFile = serde_json::from_str(&raw).ok()?;
        if parsed.transcript.is_empty() {
            None
        } else {
            Some(parsed.transcript)
        }
    }

    pub fn save(&self, video_id: &VideoId, transcript: &str) -> anyhow::Result<()> {
        let data = CacheFile {
            video_id: video_id.as_str().to_string(),
            cached_at: chrono::Utc::now().to_rfc3339(),
            transcript: transcript.to_string(),
        };
        std::fs::write(self.path(video_id), serde_json::to_string_pretty(&data)?)?;
        Ok(())
    }
}
