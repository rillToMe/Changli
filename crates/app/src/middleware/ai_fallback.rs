//! Middleware AI fallback: dipanggil ketika pesan bukan command.
//!
//! Menangani dua jalur (menggantikan `aiFallback.js`):
//! - Gambar → vision provider (model vision).
//! - Teks → chat provider dengan context + memory.

use async_trait::async_trait;
use changli_domain::{ChatMessage, MemoryEntry, Role, UserMemory, VisionRequest};

use super::traits::{Flow, Middleware};
use crate::ai::address::{address_reply, identity_reply};
use crate::ai::context::{build_context, history_message, whatsapp_prompt};
use crate::ai::format::format_reply;
use crate::ai::prompt::{COMPRESS_PROMPT, conversation_prompt};
use crate::ai::{browse, identity};
use crate::context::CommandContext;

/// Ambang jumlah pesan sebelum memory dikompresi.
const COMPRESS_THRESHOLD: usize = 20;
/// Jumlah pesan lama yang diringkas.
const COMPRESS_BATCH: usize = 15;

pub struct AiFallbackMiddleware;

enum ReplyPlan<'a> {
    Persona { fallback: &'static str },
    Regular(browse::Plan<'a>),
}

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

        // Browse punya jeda sendiri. Tetap deduplikasi ID, tetapi izinkan kueri
        // yang sama dicoba lagi segera setelah jeda global berakhir.
        let search = browse::prepare(ctx);
        let quoted_id = ctx.quoted_message_id.as_deref();
        let text = ((!matches!(&search, Ok(browse::Plan::Manual(..)))
            || ctx.message_id.is_empty())
            && !ctx.has_image
            && (ctx.quoted_text.is_none() || quoted_id.is_some()))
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

        match identity::classify(ctx.is_admin, &ctx.prompt) {
            identity::Intent::Local(reply) => {
                ctx.incoming
                    .reply_to_sender(&address_reply(ctx.is_admin, reply))
                    .await?;
            }
            identity::Intent::Persona { question, fallback } => {
                // Simpan pertanyaan netral di DM dan grup. Tidak perlu mengirim gambar ke AI.
                let question_ctx = CommandContext {
                    prompt: question.to_owned(),
                    has_image: false,
                    ..ctx.clone()
                };
                self.respond(&question_ctx, ReplyPlan::Persona { fallback })
                    .await?;
            }
            identity::Intent::Other => match search {
                Ok(plan) => self.respond(ctx, ReplyPlan::Regular(plan)).await?,
                Err(message) => {
                    ctx.incoming.reply_to_sender(&message).await?;
                }
            },
        }
        Ok(Flow::Stop)
    }
}

impl AiFallbackMiddleware {
    async fn respond(&self, ctx: &CommandContext, plan: ReplyPlan<'_>) -> anyhow::Result<()> {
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
        let (answer, usage, sources) = if !ctx.has_image
            && let Some(reply) = identity_reply(ctx.is_admin, &ctx.prompt)
                .map(str::to_owned)
                .or_else(|| browse::capability_reply(ctx))
        {
            (reply, None, String::new())
        } else {
            let response = if ctx.has_image {
                let request = VisionRequest {
                    system_prompt: conversation_prompt(ctx.is_admin, &svc.clock.today()),
                    prompt,
                    base64_image: ctx.incoming.download_image_base64().await?,
                    mime_type: ctx
                        .quoted_image
                        .as_ref()
                        .map(|image| image.mimetype.clone())
                        .unwrap_or_else(|| "image/jpeg".into()),
                };
                svc.vision
                    .analyze_image(&request)
                    .await
                    .map(|answer| (answer, String::new()))
                    .map_err(browse::provider_error)
            } else {
                let messages =
                    build_context(&memory, &prompt, now, &svc.clock.today(), ctx.is_admin);
                match plan {
                    ReplyPlan::Persona { fallback } => {
                        let answer = identity::persona_reply(
                            svc.chat.as_ref(),
                            messages,
                            ctx.is_admin,
                            fallback,
                        )
                        .await;
                        Ok((answer, String::new()))
                    }
                    ReplyPlan::Regular(search) => browse::chat(ctx, search, messages).await,
                }
            };
            match response {
                Ok((result, sources)) => (result.text, Some(result.usage), sources),
                Err(message) => {
                    ctx.incoming.reply_to_sender(&message).await?;
                    return Ok(());
                }
            }
        };

        let (reply, sources) = match identity::correction(ctx.is_admin, &answer) {
            Some(safe) => (safe.to_owned(), String::new()),
            None => (format_reply(&answer), sources),
        };
        let addressed = address_reply(ctx.is_admin, &reply);
        // Tambahkan URL setelah pemformatan agar karakter pada tautan tetap utuh.
        let outgoing = format!("{addressed}{sources}");
        let sent = ctx.incoming.reply_to_sender(&outgoing).await?;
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

        let mut prompt = vec![ChatMessage::system(COMPRESS_PROMPT)];
        prompt.extend(
            memory.messages[..COMPRESS_BATCH]
                .iter()
                .filter_map(history_message),
        );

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
