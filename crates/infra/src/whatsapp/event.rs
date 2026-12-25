//! Input adapter: menerjemahkan `MessageContext` whatsapp-rust menjadi
//! `IncomingMessage` domain, lalu memanggil use-case `process_message`.

use std::sync::{Arc, LazyLock};

use changli_app::Services;
use changli_domain::{IncomingMessage, MessageContent, QuotedImage};
use regex::{Captures, Regex};
use whatsapp_rust::prelude::*;
use whatsapp_rust::wacore_binary::JidExt;

use crate::whatsapp::jid_util;
use crate::whatsapp::media::{self, MediaCache};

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

/// WhatsApp menampilkan nama kontak, tetapi teks pesan biasanya berisi
/// @nomor atau @LID. Buang hanya token utuh milik bot, termasuk di tengah teks.
fn strip_bot_mention(text: &str, own: &[Option<&Jid>; 2]) -> String {
    static MENTION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\B@([0-9]+)\b[,:]?[ \t]?").unwrap());
    MENTION
        .replace_all(text, |cap: &Captures<'_>| {
            if own.iter().flatten().any(|id| id.user.as_str() == &cap[1]) {
                String::new()
            } else {
                cap[0].to_owned()
            }
        })
        .trim()
        .to_owned()
}

/// Nama kontak lokal bisa berbeda tiap perangkat. Bila yang diterima berupa
/// teks, hanya ambil satu token @nama di awal. Nomor harus milik bot.
fn after_leading_tag<'a>(text: &'a str, own: &[Option<&Jid>; 2]) -> Option<&'a str> {
    let rest = text.trim_start().strip_prefix('@')?;
    let (tag, prompt) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let tag = tag.trim_end_matches([',', ':']);
    let matches_bot_id = own.iter().flatten().any(|id| id.user.as_str() == tag);
    if tag.contains('@') || !(matches_bot_id || tag.chars().any(char::is_alphabetic)) {
        return None;
    }
    Some(prompt.trim())
}

fn read_content(
    message: &wa::Message,
    own: [Option<&Jid>; 2],
    chat: &Jid,
) -> (MessageContent, Option<Arc<wa::Message>>) {
    let message = message.get_base_message();
    let image = message.image_message.as_option();
    let context = MediaCache::context_info(message);
    let is_private = chat.is_pn() || chat.is_lid();

    // Identitas akun tetap sama meski nama kontak dan perangkat berbeda.
    let is_bot = |raw: &str| {
        raw.parse::<Jid>()
            .is_ok_and(|jid| own.iter().flatten().any(|id| jid.is_same_chat_as(id)))
    };

    // Hanya periksa mention pada pesan ini, jangan ikuti isi pesan kutipan.
    let tags = context.map_or(&[][..], |info| info.mentioned_jid.as_slice());
    let mentions_bot = tags.iter().any(|raw| is_bot(raw));

    let quoted = MediaCache::extract_quoted(message);
    let quoted_message_id = context
        .and_then(|info| info.stanza_id.as_deref())
        .filter(|id| !id.trim().is_empty());
    // participant menunjuk penulis pesan asli. remote_jid biasanya kosong
    // kecuali untuk kutipan lintas chat, termasuk balasan ke status.
    let replies_to_bot = (is_private || chat.is_group())
        && (quoted.is_some() || quoted_message_id.is_some())
        && context.is_some_and(|info| {
            info.participant.as_deref().is_some_and(is_bot)
                && info.remote_jid.as_deref().is_none_or(|remote| {
                    remote
                        .parse::<Jid>()
                        .is_ok_and(|jid| jid.is_same_chat_as(chat))
                })
        });
    let has_image = media::has_image(message, quoted.as_deref());
    // Prioritaskan foto yang dikirim langsung jika pesan juga membalas foto lain.
    let quoted_image = quoted
        .as_deref()
        .filter(|_| has_image && image.is_none())
        .map(|msg| QuotedImage {
            mimetype: media::image_mimetype(msg),
        });
    let mut content = MessageContent {
        text: message.text_content().map(str::to_owned),
        caption: image.and_then(|img| img.caption.clone()),
        mentions_bot,
        replies_to_bot,
        has_image,
        quoted_message_id: quoted_message_id.map(str::to_owned),
        quoted_text: quoted
            .as_ref()
            .and_then(|msg| msg.text_content())
            .map(str::to_owned),
        quoted_image,
    };

    // Hanya chat pribadi tanpa metadata mention yang boleh memakai @nama
    // bebas. Jika WhatsApp menyertakan ID, selalu hormati target tersebut.
    let allow_alias = is_private && tags.is_empty();
    if let Some(text) = content.text.as_mut().or(content.caption.as_mut()) {
        if (allow_alias || (mentions_bot && tags.len() == 1))
            && let Some(prompt) = after_leading_tag(text, &own)
            && (allow_alias || !prompt.contains('@'))
        {
            content.mentions_bot = true;
            *text = prompt.to_owned();
        } else if mentions_bot {
            *text = strip_bot_mention(text, &own);
        }
    }
    (content, quoted)
}

/// Konversi satu pesan masuk adapter → entity domain.
pub async fn to_incoming(ctx: &MessageContext, media: &MediaCache) -> IncomingMessage {
    let chat = &ctx.info.source.chat;
    let (content, quoted) = read_content(
        &ctx.message,
        [ctx.client.pn().as_ref(), ctx.client.lid().as_ref()],
        chat,
    );

    // Simpan pesan agar adapter bisa mengunduh media nanti.
    media.remember(&ctx.info.id, Arc::clone(&ctx.message), quoted);

    IncomingMessage {
        id: ctx.info.id.clone(),
        chat: jid_util::to_chat_id(chat),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mentions(ids: &[&str]) -> wa::ContextInfo {
        wa::ContextInfo {
            mentioned_jid: ids.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    fn content(message: &wa::Message) -> MessageContent {
        read_for_chat(message, false)
    }

    fn read_for_chat(message: &wa::Message, is_private: bool) -> MessageContent {
        let pn = "15550100001:3@s.whatsapp.net".parse().unwrap();
        let lid = "100000000000001:4@lid".parse().unwrap();
        let chat = if is_private { "123@lid" } else { "100@g.us" }
            .parse()
            .unwrap();
        read_content(message, [Some(&pn), Some(&lid)], &chat).0
    }

    fn quote(author: &str) -> wa::ContextInfo {
        wa::ContextInfo {
            participant: Some(author.into()),
            stanza_id: Some("previous".into()),
            quoted_message: MessageField::some(wa::Message::text("Contoh kode sudah benar.")),
            ..Default::default()
        }
    }

    #[test]
    fn reply_to_bot_preserves_prompt_and_quote_without_a_mention() {
        for author in ["15550100001@s.whatsapp.net", "100000000000001:75@lid"] {
            let reply = wa::Message::text_with_context("halo", quote(author));
            for private in [false, true] {
                let body = read_for_chat(&reply, private);
                assert!(body.replies_to_bot);
                assert!(!body.mentions_bot);
                assert_eq!(body.effective_text(), Some("halo"));
                assert_eq!(body.quoted_message_id.as_deref(), Some("previous"));
                assert_eq!(
                    body.quoted_text.as_deref(),
                    Some("Contoh kode sudah benar.")
                );
            }
        }
    }

    #[test]
    fn reply_requires_a_quote_from_the_bot_in_this_chat() {
        let bot = "100000000000001@lid";
        for info in [
            quote("999@lid"),
            quote("15550100001@lid"),
            quote("invalid"),
            wa::ContextInfo {
                participant: None,
                ..quote(bot)
            },
            wa::ContextInfo {
                participant: Some(bot.into()),
                ..Default::default()
            },
            wa::ContextInfo {
                remote_jid: Some("101@g.us".into()),
                ..quote(bot)
            },
            wa::ContextInfo {
                remote_jid: Some("status@broadcast".into()),
                ..quote(bot)
            },
        ] {
            let msg = wa::Message::text_with_context("halo", info);
            for private in [false, true] {
                let body = read_for_chat(&msg, private);
                assert!(!body.replies_to_bot && !body.mentions_bot);
            }
        }
        let same_chat = wa::ContextInfo {
            remote_jid: Some("100@g.us".into()),
            quoted_message: Default::default(),
            ..quote(bot)
        };
        assert!(content(&wa::Message::text_with_context("lanjut", same_chat)).replies_to_bot);
    }

    #[test]
    fn image_caption_can_answer_a_bot_message() {
        let msg = wa::Message {
            image_message: MessageField::some(wa::message::ImageMessage {
                caption: Some("Kalau ini?".into()),
                context_info: MessageField::some(quote("100000000000001@lid")),
                ..Default::default()
            }),
            ..Default::default()
        };
        let body = content(&msg);
        assert!(body.replies_to_bot && body.has_image);
        assert_eq!(body.effective_text(), Some("Kalau ini?"));
        assert_eq!(
            body.quoted_text.as_deref(),
            Some("Contoh kode sudah benar.")
        );
    }

    #[test]
    fn native_mention_uses_bot_identity_regardless_of_contact_name() {
        for text in ["@rilll halo", "@Asistenku, halo", "@100000000000001 halo"] {
            let msg = wa::Message::text_with_context(text, mentions(&["100000000000001@lid"]));
            for private in [true, false] {
                let body = read_for_chat(&msg, private);
                assert!(body.mentions_bot);
                assert_eq!(body.effective_text(), Some("halo"));
            }
        }
    }

    #[test]
    fn local_name_fallback_requires_private_chat_without_other_targets() {
        for text in ["@rilll halo", "@Bot_Ku:  halo", "@15550100001 halo"] {
            let msg = wa::Message::text(text);
            let body = read_for_chat(&msg, true);
            assert!(body.mentions_bot);
            assert_eq!(body.effective_text(), Some("halo"));
            assert!(!content(&msg).mentions_bot);
        }
        let other = wa::Message::text_with_context("@rilll halo", mentions(&["999@lid"]));
        assert!(!read_for_chat(&other, true).mentions_bot);
        for text in ["halo", "hai @rilll", "@999 halo", "@ halo", "a@b.com halo"] {
            assert!(!read_for_chat(&wa::Message::text(text), true).mentions_bot);
        }
        let empty = read_for_chat(&wa::Message::text("@rilll "), true);
        assert_eq!(empty.effective_text(), None);
    }

    #[test]
    fn native_mention_recognizes_both_identities_and_preserves_other_tags() {
        let msg = wa::Message::text_with_context(
            "@15550100001, bantu @155501000012 dan @15550100002",
            mentions(&["15550100002@s.whatsapp.net", "15550100001@s.whatsapp.net"]),
        );
        let body = content(&msg);
        assert!(body.mentions_bot);
        assert_eq!(
            body.effective_text(),
            Some("bantu @155501000012 dan @15550100002")
        );

        let msg = wa::Message::text_with_context(
            "Tolong @100000000000001 jelaskan ini\nbaris kedua",
            mentions(&["100000000000001@lid"]),
        );
        let body = content(&msg);
        assert!(body.mentions_bot);
        assert_eq!(
            body.effective_text(),
            Some("Tolong jelaskan ini\nbaris kedua")
        );
    }

    #[test]
    fn ignores_plain_text_other_members_and_mentions_only_in_quotes() {
        let msg = wa::Message::text("@15550100001 halo");
        assert!(!content(&msg).mentions_bot);
        let other = wa::Message::text_with_context(
            "@15550100001 halo",
            mentions(&["15550100001@lid", "15550100002@s.whatsapp.net"]),
        );
        assert!(!content(&other).mentions_bot);

        let quoted = wa::Message::text_with_context(
            "@15550100001 halo",
            mentions(&["15550100001@s.whatsapp.net"]),
        );
        let reply = wa::Message::text_with_context(
            "setuju",
            wa::ContextInfo {
                quoted_message: MessageField::some(quoted),
                ..Default::default()
            },
        );
        let body = content(&reply);
        assert!(!body.mentions_bot);
        assert!(!body.replies_to_bot);
        assert_eq!(body.quoted_text.as_deref(), Some("@15550100001 halo"));
    }

    #[test]
    fn caption_can_call_ai_and_empty_mention_is_ignored() {
        let msg = wa::Message {
            image_message: MessageField::some(wa::message::ImageMessage {
                caption: Some("Gambar apa ini? @15550100001".into()),
                context_info: MessageField::some(mentions(&["100000000000001@lid"])),
                ..Default::default()
            }),
            ..Default::default()
        };
        let body = content(&msg);
        assert!(body.mentions_bot && body.has_image);
        assert_eq!(body.effective_text(), Some("Gambar apa ini?"));

        let tag = wa::Message::text_with_context(
            "@15550100001 ",
            mentions(&["15550100001@s.whatsapp.net"]),
        );
        assert_eq!(content(&tag).effective_text(), None);
    }

    #[test]
    fn mentioning_bot_in_a_reply_selects_the_quoted_photo_for_vision() {
        let photo = wa::Message {
            image_message: MessageField::some(wa::message::ImageMessage {
                mimetype: Some("image/png".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let reply = wa::Message::text_with_context(
            "@15550100001 ini apa?",
            wa::ContextInfo {
                quoted_message: MessageField::some(photo),
                ..mentions(&["15550100001@s.whatsapp.net"])
            },
        );
        let body = content(&reply);
        assert!(body.mentions_bot && body.has_image);
        assert_eq!(body.effective_text(), Some("ini apa?"));
        assert_eq!(body.quoted_image.unwrap().mimetype, "image/png");
    }
}
