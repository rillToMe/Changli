//! `.ai yt-ts <url>` — ringkas video YouTube dari transcript.

use async_trait::async_trait;
use changli_domain::{ChatMessage, CommandMeta, Permission, VideoId};

use crate::ai::address::address_reply;
use crate::ai::prompt::YOUTUBE_SUMMARY_PROMPT;
use crate::commands::traits::Command;
use crate::context::CommandContext;

const MAX_TRANSCRIPT_CHARS: usize = 30_000;
const MIN_TRANSCRIPT_CHARS: usize = 50;

pub struct YtTsCommand;

#[async_trait]
impl Command for YtTsCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            name: "yt-ts",
            permission: Permission::Public,
            cooldown_ms: 30000,
            description: "Ringkas video YouTube dari transcript",
            usage: ".ai yt-ts https://youtu.be/xxxxx",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let Some(url) = ctx.args.first() else {
            ctx.services
                .messaging
                .send_text(
                    &ctx.chat,
                    "❌ Kasih URL YouTube-nya\nContoh: `.ai yt-ts https://youtu.be/xxxxx`",
                )
                .await?;
            return Ok(());
        };

        let video_id = match VideoId::from_url(url) {
            Ok(id) => id,
            Err(_) => {
                ctx.services
                    .messaging
                    .send_text(&ctx.chat, "❌ URL tidak valid.")
                    .await?;
                return Ok(());
            }
        };

        let wait = ctx
            .services
            .messaging
            .send_text(&ctx.chat, "⏳ Mengambil transcript, tunggu sebentar...")
            .await?;

        let _typing = ctx.services.messaging.start_typing(&ctx.chat);
        let transcript = match ctx.services.transcript.fetch(&video_id).await {
            Ok(t) => t,
            Err(err) => {
                tracing::error!("Transcript error: {err:#}");
                ctx.services
                    .messaging
                    .reply_text(
                        &ctx.chat,
                        &wait.id,
                        "❌ Gagal mengambil transcript. Coba lagi nanti.",
                    )
                    .await?;
                return Ok(());
            }
        };

        if transcript.len() < MIN_TRANSCRIPT_CHARS {
            ctx.services
                .messaging
                .reply_text(
                    &ctx.chat,
                    &wait.id,
                    "❌ Transcript tidak tersedia untuk video ini.",
                )
                .await?;
            return Ok(());
        }

        let trimmed = if transcript.len() > MAX_TRANSCRIPT_CHARS {
            // Potong pada batas karakter (bukan byte) agar tidak panic pada UTF-8.
            let end = transcript
                .char_indices()
                .take_while(|(i, _)| *i < MAX_TRANSCRIPT_CHARS)
                .last()
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            format!("{}... [dipotong]", &transcript[..end])
        } else {
            transcript
        };

        let messages = vec![
            ChatMessage::system(YOUTUBE_SUMMARY_PROMPT),
            ChatMessage::user(format!(
                "Berikut transcript video YouTube:\n\n{trimmed}\n\nTolong buat ringkasan lengkap."
            )),
        ];

        let result = match ctx.services.summarizer.chat(&messages).await {
            Ok(r) => r,
            Err(err) => {
                tracing::error!("summarizer error: {err:#}");
                ctx.services
                    .messaging
                    .reply_text(&ctx.chat, &wait.id, "❌ Gagal meringkas transcript.")
                    .await?;
                return Ok(());
            }
        };

        let clean = clean_markdown(&result.text);
        let summary = format!("📝 Ringkasan Video\n\n{clean}");
        ctx.incoming
            .reply_to_sender(&address_reply(ctx.is_admin, &summary))
            .await?;
        Ok(())
    }
}

/// Hapus simbol markdown (menggantikan tiga `.replace` regex di `yt-ts.js`).
fn clean_markdown(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for line in input.lines() {
        let trimmed = line.trim_start_matches('#').trim_start();
        out.push_str(trimmed);
        out.push('\n');
    }
    out.replace(['*', '|'], "").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_markdown() {
        let input = "# Judul\n**tebal** dan | tabel |";
        let out = clean_markdown(input);
        assert!(!out.contains('#'));
        assert!(!out.contains('*'));
        assert!(!out.contains('|'));
        assert!(out.contains("Judul"));
    }
}
