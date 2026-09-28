//! `.ai remind <waktu> <pesan>` — set reminder.
//!
//! Scheduling (sleep + kirim) dilakukan command ini lewat `tokio::spawn`
//! pada implementasi adapter; di app layer kita hanya menyiapkan data.

use async_trait::async_trait;
use changli_domain::{CommandMeta, Permission, ReminderDuration};

use crate::commands::traits::Command;
use crate::context::CommandContext;

pub struct RemindCommand;

#[async_trait]
impl Command for RemindCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            name: "remind",
            permission: Permission::Public,
            cooldown_ms: 3000,
            description: "Set reminder, format waktu: s/m/h/d",
            usage: ".ai remind 30m beli susu",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let Some(time_arg) = ctx.args.first() else {
            return format_error(ctx).await;
        };
        let message = ctx.args[1..].join(" ").trim().to_string();
        if message.is_empty() {
            return format_error(ctx).await;
        }

        let duration = match ReminderDuration::parse(time_arg) {
            Ok(d) => d,
            Err(_) => {
                ctx.services
                    .messaging
                    .send_text(
                        &ctx.chat,
                        "❌ Format waktu salah. Gunakan: `30s`, `10m`, `2h`, `1d`",
                    )
                    .await?;
                return Ok(());
            }
        };

        if duration.validate_max().is_err() {
            ctx.services
                .messaging
                .send_text(&ctx.chat, "❌ Maksimal reminder 7 hari.")
                .await?;
            return Ok(());
        }

        ctx.services
            .messaging
            .send_text(
                &ctx.chat,
                &format!(
                    "⏰ Oke! Aku akan ingatkan kamu soal \"{message}\" dalam {}.",
                    duration.humanized()
                ),
            )
            .await?;

        // Delegasikan penjadwalan ke port messaging (adapter yang memegang runtime).
        ctx.services
            .messaging
            .schedule_reminder(&ctx.chat, &ctx.sender, &message, duration.as_millis())
            .await?;
        Ok(())
    }
}

async fn format_error(ctx: &CommandContext) -> anyhow::Result<()> {
    ctx.services
        .messaging
        .send_text(
            &ctx.chat,
            "❌ Format salah\nContoh:\n`.ai remind 30m beli susu`\n`.ai remind 2h meeting sama bos`\n`.ai remind 1d deadline tugas`",
        )
        .await?;
    Ok(())
}
