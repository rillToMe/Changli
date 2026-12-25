//! Use case utama: proses satu pesan masuk.
//!
//! Alur (menggantikan `handler.js`):
//! 1. Abaikan pesan `from_me` / tanpa teks.
//! 2. Cocokkan prefix, mention, atau balasan ke bot di chat pribadi maupun grup.
//! 3. Route → command + args atau prompt AI.
//! 4. Jalankan pipeline middleware.

use changli_domain::IncomingMessage;

use crate::commands;
use crate::context::{CommandContext, Services};
use crate::middleware;
use crate::router;

fn route_incoming(message: &IncomingMessage, aliases: &[String]) -> Option<router::Routed> {
    if message.from_me {
        tracing::info!(id = %message.id, "diabaikan: pesan from_me (dikirim dari akun sendiri)");
        return None;
    }

    let Some(text) = message.content.effective_text() else {
        tracing::info!(id = %message.id, "diabaikan: tidak ada teks efektif");
        return None;
    };

    let addressed_to_bot = message.content.mentions_bot || message.content.replies_to_bot;
    router::route_message(text, addressed_to_bot, aliases, |name| {
        commands::find(name).is_some()
    })
}

/// Proses satu pesan masuk. Akses chat pribadi dan grup diperiksa oleh middleware.
pub async fn process_message(message: &IncomingMessage, services: &Services) -> anyhow::Result<()> {
    let Some(routed) = route_incoming(message, &services.access.aliases) else {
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
        quoted_message_id: message.content.quoted_message_id.clone(),
        quoted_text: message.content.quoted_text.clone(),
        has_image: message.content.has_image,
        quoted_image: message.content.quoted_image.clone(),
        is_admin: services
            .access
            .is_admin(message.sender.as_str(), &message.sender_aliases),
        is_group: message.chat.is_group(),
    };

    tracing::info!(
        id = %ctx.message_id,
        chat = %ctx.chat,
        sender = %ctx.sender,
        mentions_bot = message.content.mentions_bot,
        replies_to_bot = message.content.replies_to_bot,
        command = ?ctx.command_name,
        "processing message"
    );

    middleware::run(&ctx).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use changli_domain::{ChatId, MessageContent, ParticipantId};

    #[test]
    fn reply_routes_to_ai_but_only_a_prefix_executes_commands() {
        let aliases = [".ai".to_owned()];
        let mut message = IncomingMessage {
            id: "reply".into(),
            chat: ChatId::new("123@g.us"),
            sender: ParticipantId::new("456@lid"),
            sender_aliases: vec![],
            from_me: false,
            content: MessageContent {
                text: Some("clear".into()),
                quoted_text: Some("Pesan sebelumnya".into()),
                ..Default::default()
            },
        };
        assert!(route_incoming(&message, &aliases).is_none());
        message.content.replies_to_bot = true;
        let routed = route_incoming(&message, &aliases).unwrap();
        assert_eq!(routed.prompt, "clear");
        assert_eq!(routed.command_name, None);
        message.content.mentions_bot = true;
        assert_eq!(route_incoming(&message, &aliases), Some(routed));
        message.content.text = Some(".ai clear".into());
        let command = route_incoming(&message, &aliases).unwrap();
        assert_eq!(command.command_name.as_deref(), Some("clear"));
        message.content.text = Some("   ".into());
        assert!(route_incoming(&message, &aliases).is_none());
        message.content.text = Some("halo".into());
        message.from_me = true;
        assert!(route_incoming(&message, &aliases).is_none());
    }

    #[test]
    fn private_mention_routes_like_ai_prefix_but_ignores_own_messages() {
        let aliases = [".ai".to_owned()];
        let mut message = IncomingMessage {
            id: "dm".into(),
            chat: ChatId::new("123@lid"),
            sender: ParticipantId::new("123@lid"),
            sender_aliases: vec![],
            from_me: false,
            content: MessageContent {
                text: Some("halo".into()),
                mentions_bot: true,
                ..Default::default()
            },
        };
        let mention = route_incoming(&message, &aliases).unwrap();
        assert_eq!(mention.prompt, "halo");
        assert_eq!(mention.command_name, None);

        message.from_me = true;
        assert!(route_incoming(&message, &aliases).is_none());
        message.from_me = false;
        message.content.mentions_bot = false;
        assert!(route_incoming(&message, &aliases).is_none());
        message.content.text = Some(".ai halo".into());
        assert_eq!(route_incoming(&message, &aliases), Some(mention));
    }
}
