//! `.ai memory` — lihat memory percakapan AI user.
//!
//! BUG FIX: versi Node memakai `require("../memory/memory")` (sistem memory
//! terpisah) sehingga menampilkan data kosong. Di sini kita memakai
//! `MemoryRepository` yang sama dengan AI fallback.

use async_trait::async_trait;
use changli_domain::{CommandMeta, Permission};

use crate::ai::group::{HOURS, LIMIT};
use crate::commands::traits::Command;
use crate::context::CommandContext;

pub struct MemoryCommand;

#[async_trait]
impl Command for MemoryCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            name: "memory",
            permission: Permission::Admin,
            cooldown_ms: 5000,
            description: "Lihat status konteks grup atau isi memori pribadi saat di DM",
            usage: ".ai memory",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let text = if !ctx.is_group {
            let memory = ctx.services.memory.load(&ctx.account_key()).await?;
            serde_json::to_string_pretty(&memory)?
        } else if ctx.services.access.group_context_enabled(&ctx.chat) {
            let stats = ctx
                .services
                .group_context
                .stats(&ctx.chat, ctx.services.clock.now_millis())
                .await?;
            format!(
                "Konteks grup aktif. Tersimpan {} dari maksimal {LIMIT} pesan dalam {HOURS} jam terakhir.\n\
                 Memori lanjutan mencakup {} pasang tanya jawab dan {} poin ringkasan.",
                stats.recent, stats.exchanges, stats.highlights
            )
        } else {
            "Konteks grup ini nonaktif.".to_owned()
        };
        ctx.services.messaging.send_text(&ctx.chat, &text).await?;
        Ok(())
    }
}
