//! Inbound message entities.

use crate::chat::{ChatId, ParticipantId};

/// Konten pesan yang sudah dinormalisasi dari berbagai bentuk WhatsApp
/// (conversation / extendedTextMessage / image caption).
#[derive(Debug, Clone, Default)]
pub struct MessageContent {
    pub text: Option<String>,
    pub caption: Option<String>,
    /// Mention akun bot atau sapaan @nama di awal chat pribadi.
    pub mentions_bot: bool,
    /// Pengguna membalas pesan akun bot di percakapan ini.
    pub replies_to_bot: bool,
    pub has_image: bool,
    pub view_once: bool,
    pub quoted_message_id: Option<String>,
    pub quoted_text: Option<String>,
    pub quoted_image: Option<QuotedImage>,
}

impl MessageContent {
    /// Teks efektif: conversation > extended text > caption gambar.
    pub fn effective_text(&self) -> Option<&str> {
        self.text
            .as_deref()
            .or(self.caption.as_deref())
            .filter(|s| !s.is_empty())
    }
}

/// Referensi gambar yang di-quote (untuk vision fallback).
#[derive(Debug, Clone)]
pub struct QuotedImage {
    pub mimetype: String,
}

/// Pesan masuk yang sudah sepenuhnya di-decode oleh adapter WhatsApp.
#[derive(Debug, Clone)]
pub struct IncomingMessage {
    pub id: String,
    /// Waktu kirim dari WhatsApp, agar pesan lama saat reconnect tidak dianggap baru.
    pub timestamp_ms: i64,
    pub chat: ChatId,
    pub sender: ParticipantId,
    /// Nama tampilan pengirim saat ini, hanya untuk konteks percakapan.
    pub sender_name: Option<String>,
    /// Bentuk identitas lain dari pengirim yang sama (LID ↔ PN).
    ///
    /// WhatsApp bisa mengalamatkan pengirim sebagai LID (`…@lid`) sementara
    /// konfigurasi (mis. `ADMIN_LID`) memakai PN (`…@s.whatsapp.net`), atau
    /// sebaliknya. Adapter mengisi alias ini supaya perbandingan identitas
    /// tidak gagal hanya karena beda bentuk penulisan.
    pub sender_aliases: Vec<ParticipantId>,
    pub from_me: bool,
    pub content: MessageContent,
}
