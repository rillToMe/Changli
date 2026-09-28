//! `.ai owner` — informasi owner bot.

use async_trait::async_trait;
use changli_domain::{CommandMeta, Permission};

use crate::commands::traits::Command;
use crate::context::CommandContext;

pub struct OwnerCommand;

#[async_trait]
impl Command for OwnerCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            name: "owner",
            permission: Permission::Public,
            cooldown_ms: 5000,
            description: "Informasi owner bot",
            usage: ".ai owner",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let caption = "╭───  『 *OWNER PROFILE* 』  ───\n│\n│  👤 *Nama* : DitDev\n│  🌐 *GitHub* : github.com/rillToMe\n│  🎵 *TikTok* : @goodvibes_music28\n│  📸 *Instagram* : @rill_lyrics\n│  💬 *Discord* : rill_lyrics (ID: 880387714896244787)\n│\n╰───────────────────────────\n\n*Note:* Silakan hubungi owner jika ada kendala atau ingin melakukan kerjasama.";

        ctx.services
            .messaging
            .send_external_ad(
                &ctx.chat,
                caption,
                "Contact My Developer",
                "DitDev Official Bot Support",
                "https://github.com/rillToMe",
                "https://github.com/rillToMe.png",
            )
            .await?;
        Ok(())
    }
}
