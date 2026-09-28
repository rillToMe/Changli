//! Middleware akses: batasi private ke admin & grup ke allow-list.
//!
//! BUG FIX: logika ini di `handler.js` versi Node berada setelah
//! `runMiddlewares` sehingga tidak pernah jalan. Di sini ia menjadi tahap
//! pipeline pertama yang benar-benar dievaluasi.

use async_trait::async_trait;

use super::traits::{Flow, Middleware};
use crate::context::CommandContext;

pub struct AccessMiddleware;

#[async_trait]
impl Middleware for AccessMiddleware {
    fn name(&self) -> &'static str {
        "access"
    }

    async fn handle(&self, ctx: &CommandContext) -> anyhow::Result<Flow> {
        let access = &ctx.services.access;

        if ctx.is_group {
            if !access.is_allowed_group(ctx.chat.as_str()) {
                tracing::warn!(chat = %ctx.chat, "blocked message from unauthorized group");
                return Ok(Flow::Stop);
            }
        } else if !access.is_admin(ctx.sender.as_str(), &ctx.sender_aliases) {
            // Private chat hanya untuk admin.
            tracing::warn!(
                sender = %ctx.sender,
                aliases = ?ctx.sender_aliases.iter().map(|a| a.as_str()).collect::<Vec<_>>(),
                admin = ?access.admin_id,
                "blocked private message from non-admin"
            );
            return Ok(Flow::Stop);
        }

        Ok(Flow::Continue)
    }
}
