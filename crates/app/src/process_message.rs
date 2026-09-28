//! Use case utama: proses satu pesan masuk.
//!
//! Alur (menggantikan `handler.js`):
//! 1. Abaikan pesan `from_me` / tanpa teks.
//! 2. Cocokkan alias prefix.
//! 3. Route → command + args atau prompt AI.
//! 4. Jalankan pipeline middleware.

use changli_domain::IncomingMessage;

use crate::commands;
use crate::context::{CommandContext, Services};
use crate::middleware;
use crate::router;

/// Proses satu pesan masuk. `services` berisi seluruh port yang dibutuhkan.
pub async fn process_message(message: &IncomingMessage, services: &Services) -> anyhow::Result<()> {
    if message.from_me {
        tracing::info!(id = %message.id, "diabaikan: pesan from_me (dikirim dari akun sendiri)");
        return Ok(());
    }

    let Some(text) = message.content.effective_text() else {
        tracing::info!(id = %message.id, "diabaikan: tidak ada teks efektif");
        return Ok(());
    };

    let known = |name: &str| commands::find(name).is_some();
    let Some(routed) = router::route(text, &services.access.aliases, known) else {
        tracing::info!(
            id = %message.id,
            text = %text,
            aliases = ?services.access.aliases,
            "diabaikan: tidak cocok alias prefix"
        );
        return Ok(());
    };

    let ctx = CommandContext {
        services: services.clone(),
        prefix: services
            .access
            .aliases
            .first()
            .cloned()
            .unwrap_or_else(|| ".ai".to_string()),
        chat: message.chat.clone(),
        sender: message.sender.clone(),
        sender_aliases: message.sender_aliases.clone(),
        message_id: message.id.clone(),
        command_name: routed.command_name,
        args: routed.args,
        prompt: routed.prompt,
        quoted_text: message.content.quoted_text.clone(),
        has_image: message.content.has_image,
        is_admin: services
            .access
            .is_admin(message.sender.as_str(), &message.sender_aliases),
        is_group: message.chat.is_group(),
    };

    tracing::info!(
        chat = %ctx.chat,
        sender = %ctx.sender,
        command = ?ctx.command_name,
        "processing message"
    );

    middleware::run(&ctx).await
}
