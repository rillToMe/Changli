//! `.ai memory` — lihat memory percakapan AI user.
//!
//! BUG FIX: versi Node memakai `require("../memory/memory")` (sistem memory
//! terpisah) sehingga menampilkan data kosong. Di sini kita memakai
//! `MemoryRepository` yang sama dengan AI fallback.

use async_trait::async_trait;
use changli_domain::{CommandMeta, Permission};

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
            description: "Lihat isi memory percakapan AI kamu",
            usage: ".ai memory",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let memory = ctx.services.memory.load(&ctx.sender).await?;
        let text = serde_json::to_string_pretty(&memory)?;
        ctx.services.messaging.send_text(&ctx.chat, &text).await?;
        Ok(())
    }
}
