//! Middleware AI fallback: dipanggil ketika pesan bukan command.
//!
//! Menangani dua jalur (menggantikan `aiFallback.js`):
//! - Gambar → vision provider (model vision).
//! - Teks → chat provider dengan context + memory.

use async_trait::async_trait;
use changli_domain::{ChatMessage, MemoryEntry, Role, TokenUsage, VisionRequest};

use super::traits::{Flow, Middleware};
use crate::ai::context::build_context;
use crate::ai::format::format_reply;
use crate::ai::prompt::{COMPRESS_PROMPT, WHATSAPP_FORMAT};
use crate::context::CommandContext;
use crate::ports::messaging::MediaHandle;

/// Ambang jumlah pesan sebelum memory dikompresi.
const COMPRESS_THRESHOLD: usize = 20;
/// Jumlah pesan lama yang diringkas.
const COMPRESS_BATCH: usize = 15;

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

        if ctx.has_image {
            self.handle_image(ctx).await?;
        } else {
            self.handle_text(ctx).await?;
        }
        Ok(Flow::Stop)
    }
}

impl AiFallbackMiddleware {
    fn prompt_with_quote(ctx: &CommandContext) -> String {
        match &ctx.quoted_text {
            Some(quoted) => format!("[Pesan yang di-reply: \"{quoted}\"]\n\n{}", ctx.prompt),
            None => ctx.prompt.clone(),
        }
    }

    async fn send_reply(ctx: &CommandContext, text: &str) -> anyhow::Result<String> {
        let reply = format_reply(text);
        let sent = ctx.services.messaging.send_text(&ctx.chat, &reply).await?;
        tracing::info!(id = %ctx.message_id, reply_id = %sent.id, "balasan AI terkirim");
        Ok(reply)
    }

    async fn handle_image(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let svc = &ctx.services;

        svc.messaging
            .send_text(&ctx.chat, "Sedang menganalisis gambar… ⏳")
            .await?;

        let typing = svc.messaging.start_typing(&ctx.chat);
        let message_id = ctx.message_id.clone();
        let (handle, mime_type) = match &ctx.quoted_image {
            Some(image) => (MediaHandle::Quoted { message_id }, image.mimetype.clone()),
            None => (MediaHandle::Direct { message_id }, "image/jpeg".to_string()),
        };
        let base64 = svc.messaging.download_image_base64(&handle).await?;

        let request = VisionRequest {
            prompt: format!("{}\n\n{WHATSAPP_FORMAT}", Self::prompt_with_quote(ctx)),
            base64_image: base64,
            mime_type,
        };

        match svc.vision.analyze_image(&request).await {
            Ok(result) => {
                let reply = Self::send_reply(ctx, &result.text).await?;
                drop(typing);
                self.record(
                    ctx,
                    &format!("[Kirim gambar] {}", ctx.prompt),
                    &reply,
                    result.usage,
                )
                .await?;
            }
            Err(err) => {
                tracing::error!("vision error: {err:#}");
                svc.messaging
                    .send_text(
                        &ctx.chat,
                        "Hm… sepertinya ada gangguan pada AI engine. Coba lagi nanti.",
                    )
                    .await?;
            }
        }
        Ok(())
    }

    async fn handle_text(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let svc = &ctx.services;
        let typing = svc.messaging.start_typing(&ctx.chat);

        let full_prompt = Self::prompt_with_quote(ctx);

        let mut memory = svc.memory.load(&ctx.sender).await?;
        let now = svc.clock.now_millis();
        let messages = build_context(&memory, &full_prompt, now, &svc.clock.today());

        let result = match svc.chat.chat(&messages).await {
            Ok(r) => r,
            Err(err) => {
                tracing::error!("chat error: {err:#}");
                svc.messaging
                    .send_text(
                        &ctx.chat,
                        "Hm… sepertinya ada gangguan pada AI engine. Coba lagi nanti.",
                    )
                    .await?;
                return Ok(());
            }
        };

        let reply = Self::send_reply(ctx, &result.text).await?;
        drop(typing);

        // Update memory: prompt user + balasan assistant.
        memory.messages.push(MemoryEntry {
            role: Role::User,
            content: ctx.prompt.clone(),
            time: now,
        });
        memory.messages.push(MemoryEntry {
            role: Role::Assistant,
            content: reply,
            time: now,
        });

        // Kompresi memory bila sudah menumpuk.
        self.maybe_compress(ctx, &mut memory).await?;
        svc.memory.save(&ctx.sender, &memory).await?;
        svc.usage.log(&ctx.sender, result.usage).await?;

        Ok(())
    }

    async fn record(
        &self,
        ctx: &CommandContext,
        user_text: &str,
        assistant_text: &str,
        usage: TokenUsage,
    ) -> anyhow::Result<()> {
        let svc = &ctx.services;
        let now = svc.clock.now_millis();
        let mut memory = svc.memory.load(&ctx.sender).await?;
        memory.messages.push(MemoryEntry {
            role: Role::User,
            content: user_text.to_string(),
            time: now,
        });
        memory.messages.push(MemoryEntry {
            role: Role::Assistant,
            content: assistant_text.to_string(),
            time: now,
        });
        svc.memory.save(&ctx.sender, &memory).await?;
        svc.usage.log(&ctx.sender, usage).await?;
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
