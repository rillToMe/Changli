//! Port untuk mengirim/menerima pesan WhatsApp.

use async_trait::async_trait;
use changli_domain::{ChatId, ParticipantId};

/// Hasil pengiriman pesan (ID pesan untuk keperluan quote).
#[derive(Debug, Clone)]
pub struct SentMessage {
    pub id: String,
}

/// Attachment gambar yang perlu di-download dari pesan.
#[derive(Debug, Clone)]
pub struct ImageRef {
    pub mimetype: String,
    /// Opaque handle untuk adapter mengambil kembali media (mis. proto message).
    pub handle: MediaHandle,
}

/// Handle opaque menuju media yang bisa di-download adapter.
#[derive(Debug, Clone)]
pub enum MediaHandle {
    /// Media ada pada pesan ini sendiri.
    Direct { message_id: String },
    /// Media ada pada pesan yang di-quote.
    Quoted { message_id: String },
}

/// Kontrak pengiriman pesan ke WhatsApp.
#[async_trait]
pub trait MessagingPort: Send + Sync {
    async fn send_text(&self, chat: &ChatId, text: &str) -> anyhow::Result<SentMessage>;

    /// Balas dengan mengutip pesan tertentu.
    async fn reply_text(
        &self,
        chat: &ChatId,
        quoted_message_id: &str,
        text: &str,
    ) -> anyhow::Result<SentMessage>;

    /// Kirim pesan dengan mention participant.
    async fn send_mention(
        &self,
        chat: &ChatId,
        text: &str,
        mention: &ParticipantId,
    ) -> anyhow::Result<SentMessage>;

    /// Set status presence (mis. "composing").
    async fn send_presence(&self, chat: &ChatId, presence: &str) -> anyhow::Result<()>;

    /// Download media gambar sebagai base64.
    async fn download_image_base64(&self, handle: &MediaHandle) -> anyhow::Result<String>;

    /// Kirim pesan dengan external ad reply (thumbnail + link).
    async fn send_external_ad(
        &self,
        chat: &ChatId,
        text: &str,
        title: &str,
        body: &str,
        source_url: &str,
        thumbnail_url: &str,
    ) -> anyhow::Result<SentMessage>;

    /// Jadwalkan reminder: tunggu `delay_millis` lalu kirim pesan + mention.
    /// Adapter yang memegang runtime (tokio) bertanggung jawab atas spawn.
    async fn schedule_reminder(
        &self,
        chat: &ChatId,
        participant: &ParticipantId,
        message: &str,
        delay_millis: u64,
    ) -> anyhow::Result<()>;
}
