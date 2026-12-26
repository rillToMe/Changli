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
            description: "Hapus konteks grup ini atau memori chat pribadi saat di DM",
            usage: ".ai clear",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let confirmation = if ctx.is_group {
            ctx.services.group_context.clear(&ctx.chat).await?;
            "Konteks grup ini sudah dihapus."
        } else {
            ctx.services.memory.clear(&ctx.account_key()).await?;
            "Memori chat pribadi sudah dihapus."
        };
        ctx.services
            .messaging
            .send_text(&ctx.chat, confirmation)
            .await?;
        Ok(())
    }
}
