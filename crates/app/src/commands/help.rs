//! `.ai help` — daftar semua command.

use async_trait::async_trait;
use changli_domain::{CommandMeta, Permission};

use crate::commands::registry::all_metas;
use crate::commands::traits::Command;
use crate::context::CommandContext;

pub struct HelpCommand;

#[async_trait]
impl Command for HelpCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            name: "help",
            permission: Permission::Public,
            cooldown_ms: 3000,
            description: "Mengingat semua commands",
            usage: ".ai help",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let prefix = &ctx.prefix;
        let list = all_metas()
            .iter()
            .map(|m| {
                let usage = if m.usage.is_empty() {
                    String::new()
                } else {
                    format!("\n   Contoh: {}", m.usage)
                };
                let desc = if m.description.is_empty() {
                    String::new()
                } else {
                    format!("\n   {}", m.description)
                };
                format!("{prefix} {}{desc}{usage}", m.name)
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        ctx.services
            .messaging
            .send_text(&ctx.chat, &format!("📖 Available Commands:\n\n{list}"))
            .await?;
        Ok(())
    }
}
