//! Unduhan media WhatsApp → base64.
//!
//! Menyimpan pesan masuk terakhir secara singkat (keyed by message id) agar
//! adapter bisa mengambil kembali `wa::Message` dan mengunduh gambarnya.

use std::sync::Arc;

use base64::Engine;
use dashmap::DashMap;
use whatsapp_rust::prelude::*;

use crate::whatsapp::jid_util;

/// Pesan masuk yang di-cache untuk keperluan unduhan media.
pub struct CachedInbound {
    pub message: Arc<wa::Message>,
    pub quoted: Option<Arc<wa::Message>>,
}

/// Cache pesan masuk + helper unduh gambar.
#[derive(Default)]
pub struct MediaCache {
    entries: DashMap<String, Arc<CachedInbound>>,
}

impl MediaCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn remember(&self, id: &str, message: Arc<wa::Message>, quoted: Option<Arc<wa::Message>>) {
        self.entries
            .insert(id.to_string(), Arc::new(CachedInbound { message, quoted }));
    }

    /// Ambil gambar dari pesan (atau quoted message) lalu kembalikan base64.
    pub async fn download_base64(
        &self,
        client: &Client,
        message_id: &str,
        quoted: bool,
    ) -> anyhow::Result<String> {
        let entry = self
            .entries
            .get(message_id)
            .ok_or_else(|| anyhow::anyhow!("message {message_id} tidak ada di cache media"))?
            .clone();

        let source = if quoted {
            entry
                .quoted
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("quoted message tidak punya media"))?
                .clone()
        } else {
            entry.message.clone()
        };

        let image = source
            .get_base_message()
            .image_message
            .as_option()
            .ok_or_else(|| anyhow::anyhow!("pesan tidak mengandung gambar"))?;

        let bytes = client
            .download(image)
            .await
            .map_err(|e| anyhow::anyhow!("gagal unduh gambar: {e}"))?;

        Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    /// Mention dan kutipan diambil dari konteks pesan utama yang sama.
    pub(super) fn context_info(message: &wa::Message) -> Option<&wa::ContextInfo> {
        let message = message.get_base_message();
        message
            .extended_text_message
            .as_option()
            .and_then(|ext| ext.context_info.as_option())
            .or_else(|| message.image_message.as_option()?.context_info.as_option())
    }

    /// Ekstrak quoted message (gambar/teks) dari pesan masuk.
    pub fn extract_quoted(message: &wa::Message) -> Option<Arc<wa::Message>> {
        Self::context_info(message)
            .and_then(|ctx| ctx.quoted_message.as_option())
            .map(|q| Arc::new(q.get_base_message().clone()))
    }
}

/// Ambil mimetype gambar dari pesan (default jpeg).
pub fn image_mimetype(message: &wa::Message) -> String {
    message
        .image_message
        .as_option()
        .and_then(|img| img.mimetype.clone())
        .unwrap_or_else(|| "image/jpeg".to_string())
}

/// Apakah pesan (atau quoted-nya) mengandung gambar.
pub fn has_image(message: &wa::Message, quoted: Option<&wa::Message>) -> bool {
    if message.image_message.as_option().is_some() {
        return true;
    }
    quoted.and_then(|q| q.image_message.as_option()).is_some()
}

// Re-export agar modul lain tidak perlu mengimpor dua kali.
pub use jid_util::{to_chat_id, to_jid, to_participant_id, to_participant_jid};
