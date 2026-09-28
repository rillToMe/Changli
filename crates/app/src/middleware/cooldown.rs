//! Middleware cooldown: global per-user + per-command.

use async_trait::async_trait;

use super::traits::{Flow, Middleware};
use crate::commands;
use crate::context::CommandContext;

/// Cooldown global antar-pesan (2 detik).
pub const GLOBAL_COOLDOWN_MS: u64 = 2000;

pub struct CooldownMiddleware;

#[async_trait]
impl Middleware for CooldownMiddleware {
    fn name(&self) -> &'static str {
        "cooldown"
    }

    async fn handle(&self, ctx: &CommandContext) -> anyhow::Result<Flow> {
        // Hanya berlaku untuk command (bukan AI chat bebas).
        let Some(name) = ctx.command_name.as_deref() else {
            return Ok(Flow::Continue);
        };

        let now = ctx.services.clock.now_millis();
        let tracker = &ctx.services.cooldowns;

        let global_key = format!("{}:global", ctx.sender);
        let remaining = tracker.check(&global_key, GLOBAL_COOLDOWN_MS, now);
        if remaining > 0 {
            ctx.services
                .messaging
                .send_text(
                    &ctx.chat,
                    &format!("⏳ Santai dulu {} detik 😌", remaining.div_ceil(1000)),
                )
                .await?;
            return Ok(Flow::Stop);
        }

        let duration = commands::find(name).map(|c| c.meta().cooldown_ms).unwrap_or(0);
        if duration > 0 {
            let key = format!("{}:{name}", ctx.sender);
            let remaining = tracker.check(&key, duration, now);
            if remaining > 0 {
                ctx.services
                    .messaging
                    .send_text(
                        &ctx.chat,
                        &format!("⏳ Command ini tunggu {} detik lagi 😌", remaining.div_ceil(1000)),
                    )
                    .await?;
                return Ok(Flow::Stop);
            }
        }

        Ok(Flow::Continue)
    }
}
