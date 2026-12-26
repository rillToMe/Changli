//! Implementasi `MessagingPort` di atas whatsapp-rust `Client`.

use std::sync::Arc;

use async_trait::async_trait;
use changli_app::ports::messaging::{IncomingMessagePort, MessagingPort, SentMessage, TypingGuard};
use changli_domain::{ChatId, ParticipantId};
use whatsapp_rust::prelude::*;
use whatsapp_rust::wacore::proto_helpers::build_quote_context_with_info;
use whatsapp_rust::wacore_binary::JidExt;

use crate::whatsapp::inbox::Inbox;
use crate::whatsapp::jid_util;
use crate::whatsapp::media;
use crate::whatsapp::typing::TypingIndicators;

/// Satu konteks per permintaan, termasuk saat beberapa anggota grup bertanya bersamaan.
pub(super) struct WhatsappIncoming(pub MessageContext);

fn sender_reply(info: &MessageInfo, original: &wa::Message, text: &str) -> wa::Message {
    let chat = &info.source.chat;
    let sender = info.source.sender.to_non_ad();
    let mut context = if info.id.is_empty() {
        wa::ContextInfo::default()
    } else if original.is_view_once() {
        // Rujuk pesan tanpa menyalin isi media sekali lihat ke pratinjau.
        proto!(wa::ContextInfo {
            stanza_id: info.id.as_str(),
            participant: Some(sender.to_string()),
        })
    } else {
        build_quote_context_with_info(info.id.as_str(), &sender, chat, chat, original)
    };

    // WhatsApp merender @ID sesuai nama kontak pada masing-masing perangkat.
    if chat.is_group() && (sender.is_lid() || sender.is_pn()) && !sender.user.is_empty() {
        context.mentioned_jid.push(sender.to_string());
        wa::Message::text_with_context(format!("@{} {text}", sender.user), context)
    } else {
        wa::Message::text_with_context(text, context)
    }
}

#[async_trait]
impl IncomingMessagePort for WhatsappIncoming {
    async fn reply_to_sender(&self, text: &str) -> anyhow::Result<SentMessage> {
        let ctx = &self.0;
        let message = sender_reply(&ctx.info, &ctx.message, text);
        let result = ctx.send_message(message).await?;
        Ok(SentMessage {
            id: result.message_id.into_string(),
        })
    }

    async fn download_image_base64(&self) -> anyhow::Result<String> {
        media::download_base64(&self.0).await
    }
}

pub struct WhatsappMessaging {
    client: Arc<Client>,
    http: reqwest::Client,
    inbox: Inbox,
    typing: TypingIndicators,
}

impl WhatsappMessaging {
    pub fn new(client: Arc<Client>, http: reqwest::Client, store: SqliteStore) -> Self {
        Self {
            client,
            http,
            inbox: Inbox::new(store),
            typing: TypingIndicators::default(),
        }
    }
}

fn mention_context(participant: &ParticipantId) -> wa::ContextInfo {
    proto!(wa::ContextInfo {
        mentioned_jid: vec![participant.as_str().to_string()],
    })
}

#[async_trait]
impl MessagingPort for WhatsappMessaging {
    async fn claim_incoming(
        &self,
        chat: &ChatId,
        sender: &ParticipantId,
        message_id: &str,
        text: Option<&str>,
        quoted_message_id: Option<&str>,
    ) -> anyhow::Result<bool> {
        let chat = jid_util::to_jid(chat)?.to_non_ad_string();
        let sender = jid_util::to_participant_jid(sender)?.to_non_ad_string();
        self.inbox
            .claim(chat, sender, message_id, text, quoted_message_id)
            .await
    }

    async fn send_text(&self, chat: &ChatId, text: &str) -> anyhow::Result<SentMessage> {
        let jid = jid_util::to_jid(chat)?;
        let result = self
            .client
            .send_message(jid, wa::Message::text(text))
            .await
            .map_err(|e| anyhow::anyhow!("gagal kirim pesan: {e}"))?;
        Ok(SentMessage {
            id: result.message_id.into_string(),
        })
    }

    async fn reply_text(
        &self,
        chat: &ChatId,
        quoted_message_id: &str,
        text: &str,
    ) -> anyhow::Result<SentMessage> {
        let jid = jid_util::to_jid(chat)?;
        let context = proto!(wa::ContextInfo {
            stanza_id: quoted_message_id
        });
        let message = wa::Message::text_with_context(text, context);
        let result = self
            .client
            .send_message(jid, message)
            .await
            .map_err(|e| anyhow::anyhow!("gagal kirim reply: {e}"))?;
        Ok(SentMessage {
            id: result.message_id.into_string(),
        })
    }

    async fn send_mention(
        &self,
        chat: &ChatId,
        text: &str,
        mention: &ParticipantId,
    ) -> anyhow::Result<SentMessage> {
        let jid = jid_util::to_jid(chat)?;
        let message = wa::Message::text_with_context(text, mention_context(mention));
        let result = self
            .client
            .send_message(jid, message)
            .await
            .map_err(|e| anyhow::anyhow!("gagal kirim mention: {e}"))?;
        Ok(SentMessage {
            id: result.message_id.into_string(),
        })
    }

    fn start_typing(&self, chat: &ChatId) -> TypingGuard {
        let Ok(jid) = jid_util::to_jid(chat) else {
            return TypingGuard::new(|| {});
        };
        let client = self.client.clone();
        self.typing.start(jid.into_non_ad(), move |to, state| {
            let client = client.clone();
            async move { client.chatstate().send(&to, state).await }
        })
    }

    async fn send_external_ad(
        &self,
        chat: &ChatId,
        text: &str,
        title: &str,
        body: &str,
        source_url: &str,
        thumbnail_url: &str,
    ) -> anyhow::Result<SentMessage> {
        let jid = jid_util::to_jid(chat)?;

        // Unduh thumbnail (gagal tidak fatal — kirim tanpa thumbnail).
        let thumbnail = match self.http.get(thumbnail_url).send().await {
            Ok(resp) if resp.status().is_success() => resp.bytes().await.ok().map(|b| b.to_vec()),
            _ => None,
        };

        let external_ad = proto!(wa::context_info::ExternalAdReplyInfo {
            title: title,
            body: body,
            source_url: source_url,
            media_type: Some(wa::context_info::external_ad_reply_info::MediaType::IMAGE),
            render_larger_thumbnail: Some(true),
            thumbnail: thumbnail,
        });

        let context = proto!(wa::ContextInfo {
            external_ad_reply: MessageField::some(external_ad),
        });

        let message = wa::Message::text_with_context(text, context);
        let result = self
            .client
            .send_message(jid, message)
            .await
            .map_err(|e| anyhow::anyhow!("gagal kirim external ad: {e}"))?;
        Ok(SentMessage {
            id: result.message_id.into_string(),
        })
    }

    async fn schedule_reminder(
        &self,
        chat: &ChatId,
        participant: &ParticipantId,
        message: &str,
        delay_millis: u64,
    ) -> anyhow::Result<()> {
        let client = self.client.clone();
        let chat = chat.clone();
        let participant = participant.clone();
        let text = format!("⏰ *Reminder!*\n\n{message}");

        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(delay_millis)).await;
            let Ok(jid) = jid_util::to_jid(&chat) else {
                return;
            };
            let body = wa::Message::text_with_context(&text, mention_context(&participant));
            if let Err(e) = client.send_message(jid, body).await {
                tracing::error!("reminder send error: {e}");
            }
        });

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(chat: &str, sender: &str) -> MessageInfo {
        let mut info = MessageInfo {
            id: "current".into(),
            ..Default::default()
        };
        info.source.chat = chat.parse().unwrap();
        info.source.is_group = info.source.chat.is_group();
        info.source.sender = sender.parse().unwrap();
        info
    }

    #[test]
    fn group_reply_quotes_current_question_and_mentions_only_its_sender() {
        let previous = proto!(wa::ContextInfo {
            stanza_id: "older",
            participant: "555@lid",
            quoted_message: MessageField::some(wa::Message::text("Pesan sebelumnya")),
            mentioned_jid: vec!["555@lid".to_string(), "888@lid".to_string()],
        });
        let question = wa::Message::text_with_context("@555 siapa @888?", previous);
        for (sender, participant, expected) in [
            ("123:75@lid", "123@lid", "@123 *Halo*"),
            (
                "15550100002:2@s.whatsapp.net",
                "15550100002@s.whatsapp.net",
                "@15550100002 *Halo*",
            ),
        ] {
            let reply = sender_reply(&info("100@g.us", sender), &question, "*Halo*");
            assert_eq!(reply.text_content(), Some(expected));
            let ctx = reply.context_info().unwrap();
            assert_eq!(ctx.stanza_id.as_deref(), Some("current"));
            assert_eq!(ctx.participant.as_deref(), Some(participant));
            assert_eq!(ctx.mentioned_jid, [participant]);
            assert!(ctx.remote_jid.is_none());
            let preview = ctx.quoted_message.as_option().unwrap();
            assert_eq!(preview.text_content(), question.text_content());
            assert!(preview.context_info().is_none_or(|inner| {
                inner.mentioned_jid.is_empty() && !inner.quoted_message.is_set()
            }));
        }
    }

    #[test]
    fn private_reply_quotes_without_mention() {
        let question = wa::Message::text(".ai halo");
        let reply = sender_reply(&info("123@lid", "123:4@lid"), &question, "Hai!");
        assert_eq!(reply.text_content(), Some("Hai!"));
        let ctx = reply.context_info().unwrap();
        assert_eq!(ctx.quoted_message.text_content(), Some(".ai halo"));
        assert_eq!(ctx.stanza_id.as_deref(), Some("current"));
        assert_eq!(ctx.participant.as_deref(), Some("123@lid"));
        assert!(ctx.mentioned_jid.is_empty());
    }

    #[test]
    fn photo_preview_includes_caption_but_excludes_view_once_media() {
        let info = info("100@g.us", "123@lid");
        for view_once in [false, true] {
            let image = proto!(wa::message::ImageMessage {
                caption: "@555 ini apa?",
                view_once: Some(view_once),
            });
            let question = proto!(wa::Message {
                image_message: MessageField::some(image)
            });
            let reply = sender_reply(&info, &question, "Foto");
            let ctx = reply.context_info().unwrap();
            assert_eq!(ctx.stanza_id.as_deref(), Some("current"));
            assert_eq!(ctx.mentioned_jid, ["123@lid"]);
            if view_once {
                assert!(!ctx.quoted_message.is_set());
            } else {
                assert_eq!(ctx.quoted_message.get_caption(), Some("@555 ini apa?"));
            }
        }
    }
}
