//! Input adapter: menerjemahkan `MessageContext` whatsapp-rust menjadi
//! `IncomingMessage` domain, lalu memanggil use-case `process_message`.

use std::sync::Arc;

use changli_app::Services;
use changli_domain::{IncomingMessage, MessageContent};
use whatsapp_rust::prelude::*;

use crate::whatsapp::jid_util;
use crate::whatsapp::media::MediaCache;

/// Hitung bentuk-bentuk identitas alternatif pengirim (LID ↔ PN).
///
/// WhatsApp bisa mengalamatkan pengirim sebagai LID (`…@lid`) meski config
/// (`ADMIN_LID`) ditulis sebagai PN (`…@s.whatsapp.net`) — atau sebaliknya.
/// Kita kumpulkan:
/// 1. `sender_alt` dari stanza (bila server mengirim bentuk pasangannya);
/// 2. resolusi kanonik lewat cache/DB library (`get_lid_pn_entry`), yang tetap
///    bekerja walau stanza tidak menyertakan bentuk alternatif.
async fn resolve_sender_aliases(ctx: &MessageContext) -> Vec<changli_domain::ParticipantId> {
    let sender = &ctx.info.source.sender;
    let sender_str = sender.to_string();

    // Kandidat mentah (string JID) — dideduplikasi & dibuang yang sama persis
    // dengan pengirim aslinya sebelum dikonversi ke domain.
    let mut raw: Vec<String> = Vec::new();

    if let Some(alt) = ctx.info.source.sender_alt.as_ref() {
        let alt = alt.to_string();
        if alt != sender_str && !raw.contains(&alt) {
            raw.push(alt);
        }
    }

    if let Ok(Some(entry)) = ctx.client.get_lid_pn_entry(sender).await {
        let candidate = if sender.is_lid() {
            jid_util::pn_form(entry.phone_number.as_ref())
        } else if sender.is_pn() {
            jid_util::lid_form(entry.lid.as_ref())
        } else {
            String::new()
        };
        if !candidate.is_empty() && candidate != sender_str && !raw.contains(&candidate) {
            raw.push(candidate);
        }
    }

    raw.into_iter()
        .map(changli_domain::ParticipantId::new)
        .collect()
}

/// Konversi satu pesan masuk adapter → entity domain.
pub async fn to_incoming(ctx: &MessageContext, media: &MediaCache) -> IncomingMessage {
    let message = &ctx.message;
    let quoted = MediaCache::extract_quoted(message);

    let text = message
        .conversation
        .clone()
        .or_else(|| {
            message
                .extended_text_message
                .as_option()
                .and_then(|ext| ext.text.clone())
        });

    let caption = message
        .image_message
        .as_option()
        .and_then(|img| img.caption.clone());

    let quoted_text = quoted.as_ref().and_then(|q| {
        q.conversation.clone().or_else(|| {
            q.extended_text_message
                .as_option()
                .and_then(|ext| ext.text.clone())
        })
    });

    let has_image = crate::whatsapp::media::has_image(message, quoted.as_deref());

    let content = MessageContent {
        text,
        caption,
        has_image,
        quoted_text,
        quoted_image: None,
    };

    // Simpan pesan agar adapter bisa mengunduh media nanti.
    media.remember(&ctx.info.id, Arc::clone(message), quoted);

    IncomingMessage {
        id: ctx.info.id.clone(),
        chat: jid_util::to_chat_id(&ctx.info.source.chat),
        sender: jid_util::to_participant_id(&ctx.info.source.sender),
        sender_aliases: resolve_sender_aliases(ctx).await,
        from_me: ctx.info.source.is_from_me,
        content,
    }
}

/// Handler lengkap untuk satu pesan masuk: konversi lalu proses.
pub async fn handle_message(ctx: MessageContext, services: Arc<Services>, media: Arc<MediaCache>) {
    let incoming = to_incoming(&ctx, &media).await;
    if let Err(e) = changli_app::process_message(&incoming, &services).await {
        tracing::error!("process_message error: {e:#}");
    }
}
