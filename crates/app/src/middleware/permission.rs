//! Middleware permission: cek tingkat izin command.

use async_trait::async_trait;
use changli_domain::Permission;

use super::traits::{Flow, Middleware};
use crate::commands;
use crate::context::CommandContext;

pub struct PermissionMiddleware;

#[async_trait]
impl Middleware for PermissionMiddleware {
    fn name(&self) -> &'static str {
        "permission"
    }

    async fn handle(&self, ctx: &CommandContext) -> anyhow::Result<Flow> {
        let Some(name) = ctx.command_name.as_deref() else {
            return Ok(Flow::Continue);
        };
        let Some(cmd) = commands::find(name) else {
            return Ok(Flow::Continue);
        };

        let permission = cmd.meta().permission;

        let denied = match permission {
            Permission::Public => None,
            Permission::Admin if !ctx.is_admin => Some("❌ Admin only 😌"),
            Permission::Group if !ctx.is_group => Some("❌ Command hanya untuk group"),
            Permission::Private if ctx.is_group => Some("❌ Command hanya untuk private"),
            _ => None,
        };

        if let Some(text) = denied {
            ctx.services.messaging.send_text(&ctx.chat, text).await?;
            return Ok(Flow::Stop);
        }

        Ok(Flow::Continue)
    }
}
