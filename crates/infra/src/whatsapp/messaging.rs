//! Implementasi `MessagingPort` di atas whatsapp-rust `Client`.

use std::sync::Arc;

use async_trait::async_trait;
use changli_app::ports::messaging::{MediaHandle, MessagingPort, SentMessage, TypingGuard};
use changli_domain::{ChatId, ParticipantId};
use whatsapp_rust::prelude::*;
use whatsapp_rust::wacore::proto_helpers::MessageBuilderExt;

use crate::whatsapp::inbox::Inbox;
use crate::whatsapp::jid_util;
use crate::whatsapp::media::MediaCache;
use crate::whatsapp::typing::TypingIndicators;

pub struct WhatsappMessaging {
    client: Arc<Client>,
    media: Arc<MediaCache>,
    http: reqwest::Client,
    inbox: Inbox,
    typing: TypingIndicators,
}

impl WhatsappMessaging {
    pub fn new(
        client: Arc<Client>,
        media: Arc<MediaCache>,
        http: reqwest::Client,
        store: SqliteStore,
    ) -> Self {
        Self {
            client,
            media,
            http,
            inbox: Inbox::new(store),
            typing: TypingIndicators::default(),
        }
    }
}

fn quoted_message(message_id: &str, sender: Option<&str>) -> wa::ContextInfo {
    wa::ContextInfo {
        stanza_id: Some(message_id.to_string()),
        participant: sender.map(|s| s.to_string()),
        ..Default::default()
    }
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
        Ok(SentMessage { id: result.message_id })
    }

    async fn reply_text(
        &self,
        chat: &ChatId,
        quoted_message_id: &str,
        text: &str,
    ) -> anyhow::Result<SentMessage> {
        let jid = jid_util::to_jid(chat)?;
        let context = quoted_message(quoted_message_id, None);
        let message = wa::Message::text_with_context(text, context);
        let result = self
            .client
            .send_message(jid, message)
            .await
            .map_err(|e| anyhow::anyhow!("gagal kirim reply: {e}"))?;
        Ok(SentMessage { id: result.message_id })
    }

    async fn send_mention(
        &self,
        chat: &ChatId,
        text: &str,
        mention: &ParticipantId,
    ) -> anyhow::Result<SentMessage> {
        let jid = jid_util::to_jid(chat)?;
        let context = wa::ContextInfo {
            mentioned_jid: vec![mention.as_str().to_string()],
            ..Default::default()
        };
        let message = wa::Message::text_with_context(text, context);
        let result = self
            .client
            .send_message(jid, message)
            .await
            .map_err(|e| anyhow::anyhow!("gagal kirim mention: {e}"))?;
        Ok(SentMessage { id: result.message_id })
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

    async fn download_image_base64(&self, handle: &MediaHandle) -> anyhow::Result<String> {
        match handle {
            MediaHandle::Direct { message_id } => {
                self.media
                    .download_base64(&self.client, message_id, false)
                    .await
            }
            MediaHandle::Quoted { message_id } => {
                self.media
                    .download_base64(&self.client, message_id, true)
                    .await
            }
        }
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

        let external_ad = wa::context_info::ExternalAdReplyInfo {
            title: Some(title.to_string()),
            body: Some(body.to_string()),
            source_url: Some(source_url.to_string()),
            media_type: Some(wa::context_info::external_ad_reply_info::MediaType::IMAGE),
            render_larger_thumbnail: Some(true),
            thumbnail,
            ..Default::default()
        };

        let context = wa::ContextInfo {
            external_ad_reply: whatsapp_rust::prelude::MessageField::some(external_ad),
            ..Default::default()
        };

        let message = wa::Message::text_with_context(text, context);
        let result = self
            .client
            .send_message(jid, message)
            .await
            .map_err(|e| anyhow::anyhow!("gagal kirim external ad: {e}"))?;
        Ok(SentMessage { id: result.message_id })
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
            let context = wa::ContextInfo {
                mentioned_jid: vec![participant.as_str().to_string()],
                ..Default::default()
            };
            let body = wa::Message::text_with_context(&text, context);
            if let Err(e) = client.send_message(jid, body).await {
                tracing::error!("reminder send error: {e}");
            }
        });

        Ok(())
    }
}
