//! `.ai help` — daftar semua command.

use async_trait::async_trait;
use changli_domain::{CommandMeta, Permission};

use crate::ai::group::{HOURS, LIMIT};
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

        let tip = if ctx.is_group {
            "Ketik @, pilih akun bot di grup, lalu tulis pertanyaanmu."
        } else {
            "Tandai akun bot atau awali pertanyaan dengan @nama, misalnya @Changli halo."
        };
        let mut help = format!(
            "📖 Available Commands:\n\n{list}\n\n💬 Mau tanya AI? {tip}\n\n\
             Untuk lanjut ngobrol, pilih *Balas* pada pesan Changli dan tulis pertanyaanmu tanpa @ atau {prefix}."
        );
        if ctx.services.web_search.is_some() {
            help.push_str(&format!(
                "\n\n*Cari di web*\n{prefix} browse versi Rust terbaru\n\
                 Bisa juga mention atau balas Changli dengan “cari di web” diikuti topiknya. \
                 Brave menerima teks pencarian. Jangan sertakan data pribadi."
            ));
            if ctx.services.auto_search {
                help.push_str(
                    "\nKamu juga bisa langsung bertanya, misalnya “Berapa harga emas hari ini?” \
                     Aku akan memutuskan kapan perlu mencari. Tambahkan “tanpa internet” \
                     untuk melewati pencarian otomatis.",
                );
            }
        } else if ctx.is_admin {
            help.push_str(
                "\n\nPencarian web belum aktif. Isi BRAVE_API_KEY di .env lalu jalankan ulang bot.",
            );
        }
        if ctx.services.access.group_context_enabled(&ctx.chat) {
            help.push_str(&format!(
                "\n\nChangli menyimpan konteks grup ini di perangkat bot selama {HOURS} jam, termasuk pesan tanpa mention. Saat kamu memanggil AI, penyedia AI menerima hingga {LIMIT} pesan terbaru, ringkasan topik lama, dan percakapanmu dengan Changli di grup ini."
            ));
        }
        ctx.services.messaging.send_text(&ctx.chat, &help).await?;
        Ok(())
    }
}
