//! Port untuk sumber transcript YouTube.

use async_trait::async_trait;
use changli_domain::VideoId;

/// Sumber transcript (Supadata subtitle, AssemblyAI fallback, cache).
#[async_trait]
pub trait TranscriptSource: Send + Sync {
    /// Ambil transcript untuk video. Implementasi bertanggung jawab atas
    /// strategi cache + fallback (Supadata → AssemblyAI).
    async fn fetch(&self, video_id: &VideoId) -> anyhow::Result<String>;
}
