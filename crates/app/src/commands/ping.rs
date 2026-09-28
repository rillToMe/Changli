//! `.ai ping` — status & latency bot.

use async_trait::async_trait;
use changli_domain::{CommandMeta, Permission};

use crate::commands::traits::Command;
use crate::context::CommandContext;

pub struct PingCommand;

#[async_trait]
impl Command for PingCommand {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            name: "ping",
            permission: Permission::Public,
            cooldown_ms: 5000,
            description: "Cek status dan latency bot",
            usage: ".ai ping",
        }
    }

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()> {
        let start = ctx.services.clock.now_millis();
        let sent = ctx.services.messaging.send_text(&ctx.chat, "🏓 Pong...").await?;
        let latency = ctx.services.clock.now_millis() - start;

        let uptime = format_uptime(ctx.services.clock.uptime_secs());
        let ram = format!("{:.1}", ctx.services.clock.rss_mb());

        let status = if latency < 400 {
            "🟢 Excellent"
        } else if latency < 1000 {
            "🟢 Normal"
        } else {
            "🔴 Slow"
        };

        let text = format!(
            "🏓 Pong\n\n    ⚡ Latency : {latency} ms\n    📶 Status  : {status}\n    ⏳ Uptime  : {uptime}\n    💾 RAM     : {ram} MB"
        );

        ctx.services
            .messaging
            .reply_text(&ctx.chat, &sent.id, &text)
            .await?;
        Ok(())
    }
}

fn format_uptime(seconds: u64) -> String {
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    format!("{h}h {m}m {s}s")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_uptime() {
        assert_eq!(format_uptime(3661), "1h 1m 1s");
        assert_eq!(format_uptime(0), "0h 0m 0s");
    }
}
