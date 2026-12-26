//! Middleware AI fallback: dipanggil ketika pesan bukan command.
//!
//! Menangani dua jalur (menggantikan `aiFallback.js`):
//! - Gambar → vision provider (model vision).
//! - Teks → chat provider dengan context + memory.

use async_trait::async_trait;
use changli_domain::{ChatMessage, MemoryEntry, Role, UserMemory, VisionRequest};

use super::traits::{Flow, Middleware};
use crate::ai::address::{address_reply, identity_reply};
use crate::ai::context::{build_context, whatsapp_prompt};
use crate::ai::format::format_reply;
use crate::ai::prompt::{COMPRESS_PROMPT, WHATSAPP_FORMAT, WHATSAPP_SENDER};
use crate::context::CommandContext;

/// Ambang jumlah pesan sebelum memory dikompresi.
const COMPRESS_THRESHOLD: usize = 20;
/// Jumlah pesan lama yang diringkas.
const COMPRESS_BATCH: usize = 15;
const PROVIDER_ERROR: &str = "Hm… sepertinya ada gangguan pada AI engine. Coba lagi nanti.";

pub struct AiFallbackMiddleware;

#[async_trait]
impl Middleware for AiFallbackMiddleware {
    fn name(&self) -> &'static str {
        "ai_fallback"
    }

    async fn handle(&self, ctx: &CommandContext) -> anyhow::Result<Flow> {
        // Hanya tangani pesan non-command.
        if ctx.command_name.is_some() {
            return Ok(Flow::Continue);
        }

        // Tanpa ID kutipan, dua balasan dengan teks sama bisa berbeda konteks.
        let quoted_id = ctx.quoted_message_id.as_deref();
        let text = (!ctx.has_image && (ctx.quoted_text.is_none() || quoted_id.is_some()))
            .then_some(ctx.prompt.as_str());
        if !ctx
            .services
            .messaging
            .claim_incoming(&ctx.chat, &ctx.sender, &ctx.message_id, text, quoted_id)
            .await?
        {
            tracing::info!(id = %ctx.message_id, "permintaan AI duplikat diabaikan");
            return Ok(Flow::Stop);
        }

        self.respond(ctx).await?;
        Ok(Flow::Stop)
    }
}

impl AiFallbackMiddleware {
    async fn respond(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let svc = &ctx.services;
        let group = svc.group_context.begin_turn(ctx).await;
        let prompt = whatsapp_prompt(
            ctx.sender_name.as_deref(),
            ctx.is_group,
            ctx.is_admin,
            group.as_ref().map(|turn| &turn.context),
            ctx.quoted_text.as_deref(),
            &ctx.prompt,
        );
        // Memori DM tetap terpisah dari konteks grup, termasuk untuk vision.
        let private_key = (!ctx.is_group && !ctx.view_once).then(|| ctx.account_key());
        let mut memory = match &private_key {
            Some(key) => svc.memory.load(key).await?,
            None => UserMemory::new(),
        };
        let now = svc.clock.now_millis();
        if ctx.has_image {
            svc.messaging
                .send_text(&ctx.chat, "Sedang menganalisis gambar… ⏳")
                .await?;
        }
        let typing = svc.messaging.start_typing(&ctx.chat);
        let (answer, usage) = if !ctx.has_image
            && let Some(reply) = identity_reply(ctx.is_admin, &ctx.prompt)
        {
            (reply.to_owned(), None)
        } else {
            let response = if ctx.has_image {
                let request = VisionRequest {
                    prompt: format!("{prompt}\n\n{WHATSAPP_SENDER}\n{WHATSAPP_FORMAT}"),
                    base64_image: ctx.incoming.download_image_base64().await?,
                    mime_type: ctx
                        .quoted_image
                        .as_ref()
                        .map(|image| image.mimetype.clone())
                        .unwrap_or_else(|| "image/jpeg".into()),
                };
                svc.vision.analyze_image(&request).await
            } else {
                let messages = build_context(&memory, &prompt, now, &svc.clock.today());
                svc.chat.chat(&messages).await
            };
            match response {
                Ok(result) => (result.text, Some(result.usage)),
                Err(err) => {
                    tracing::error!(vision = ctx.has_image, "AI error: {err:#}");
                    ctx.incoming.reply_to_sender(PROVIDER_ERROR).await?;
                    return Ok(());
                }
            }
        };

        let reply = format_reply(&answer);
        let addressed = address_reply(ctx.is_admin, &reply);
        let sent = ctx.incoming.reply_to_sender(&addressed).await?;
        drop(typing);
        tracing::info!(id = %ctx.message_id, reply_id = %sent.id, "balasan AI terkirim");

        if let Some(turn) = group {
            // Jangan ajarkan sapaan pribadi ke anggota lain dari riwayat balasan bot.
            let body = if ctx.is_admin { &reply[..] } else { &addressed };
            svc.group_context
                .record_reply(ctx, turn, sent.id, body)
                .await;
        } else if let Some(key) = private_key {
            memory.messages.push(MemoryEntry {
                role: Role::User,
                content: if ctx.has_image {
                    format!("[Kirim gambar] {}", ctx.prompt)
                } else {
                    ctx.prompt.clone()
                },
                time: now,
            });
            memory.messages.push(MemoryEntry {
                role: Role::Assistant,
                content: reply,
                time: now,
            });
            self.maybe_compress(ctx, &mut memory).await?;
            svc.memory.save(&key, &memory).await?;
        }
        if let Some(usage) = usage {
            svc.usage.log(&ctx.sender, usage).await?;
        }
        Ok(())
    }

    async fn maybe_compress(
        &self,
        ctx: &CommandContext,
        memory: &mut changli_domain::UserMemory,
    ) -> anyhow::Result<()> {
        if memory.messages.len() < COMPRESS_THRESHOLD {
            return Ok(());
        }

        let old: Vec<ChatMessage> = memory.messages[..COMPRESS_BATCH]
            .iter()
            .map(|m| ChatMessage {
                role: match m.role {
                    Role::User => changli_domain::ChatRole::User,
                    Role::Assistant => changli_domain::ChatRole::Assistant,
                    Role::System => changli_domain::ChatRole::System,
                },
                content: m.content.clone(),
            })
            .collect();

        let mut prompt = vec![ChatMessage::system(COMPRESS_PROMPT)];
        prompt.extend(old);

        match ctx.services.chat.chat(&prompt).await {
            Ok(summary) => {
                memory.summary = summary.text;
                memory.messages.drain(..COMPRESS_BATCH);
            }
            Err(err) => tracing::warn!("memory compression failed: {err:#}"),
        }
        Ok(())
    }
}
