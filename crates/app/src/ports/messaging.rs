//! Port untuk mengirim/menerima pesan WhatsApp.

use async_trait::async_trait;
use changli_domain::{ChatId, ParticipantId};

/// Hasil pengiriman pesan (ID pesan untuk keperluan quote).
#[derive(Debug, Clone)]
pub struct SentMessage {
    pub id: String,
}

/// Selama guard ini hidup, bot sedang menyiapkan satu balasan.
/// Drop juga menghentikan indikator saat permintaan gagal atau dibatalkan.
#[must_use = "Simpan guard sampai balasan terkirim"]
pub struct TypingGuard(Box<dyn Fn() + Send>);

impl TypingGuard {
    pub fn new(stop: impl Fn() + Send + 'static) -> Self {
        Self(Box::new(stop))
    }
}

impl Drop for TypingGuard {
    fn drop(&mut self) {
        (self.0)();
    }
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

/// Kontrak penerimaan dan pengiriman pesan.
#[async_trait]
pub trait MessagingPort: Send + Sync {
    /// Klaim ID sebelum memproses pesan. Teks opsional untuk mendeteksi
    /// pengiriman ulang pertanyaan yang sama pada kutipan yang sama.
    async fn claim_incoming(
        &self,
        chat: &ChatId,
        sender: &ParticipantId,
        message_id: &str,
        text: Option<&str>,
        quoted_message_id: Option<&str>,
    ) -> anyhow::Result<bool>;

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

    /// Indikator mengetik bersifat opsional dan tidak boleh menghambat balasan.
    fn start_typing(&self, chat: &ChatId) -> TypingGuard;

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
