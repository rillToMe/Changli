//! `.ai clear` — hapus memory percakapan AI user.
//!
//! BUG FIX: versi Node membaca `./memory.json` di root (file yang salah)
//! sehingga memory AI asli tidak terhapus. Di sini kita memakai
//! `MemoryRepository::clear` yang menghapus storage per-user di `data/`.

use async_trait::async_trait;
use changli_domain::{CommandMeta, Permission};

use crate::commands::traits::Command;
use crate::context::CommandContext;

pub struct ClearCommand;

#[async_trait]
impl Command for ClearCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            name: "clear",
            permission: Permission::Admin,
            cooldown_ms: 10000,
            description: "Hapus memory percakapan AI kamu",
            usage: ".ai clear",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        ctx.services.memory.clear(&ctx.sender).await?;
        ctx.services
            .messaging
            .send_text(&ctx.chat, "Memory cleared 😌")
            .await?;
        Ok(())
    }
}
