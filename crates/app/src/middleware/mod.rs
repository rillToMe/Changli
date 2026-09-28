//! Pipeline middleware.
//!
//! Urutan eksekusi: access → permission → cooldown → command → ai_fallback.

pub mod access;
pub mod ai_fallback;
pub mod cooldown;
pub mod permission;
pub mod traits;

use crate::commands;
use crate::context::CommandContext;
use traits::{Flow, Middleware};

pub use access::AccessMiddleware;
pub use ai_fallback::AiFallbackMiddleware;
pub use cooldown::CooldownMiddleware;
pub use permission::PermissionMiddleware;

/// Jalankan seluruh pipeline untuk satu pesan.
pub async fn run(ctx: &CommandContext) -> anyhow::Result<()> {
    let access = AccessMiddleware;
    let permission = PermissionMiddleware;
    let cooldown = CooldownMiddleware;
    let ai_fallback = AiFallbackMiddleware;

    // 1. Access (admin/grup) — paling awal, memperbaiki bug dead-code Node.
    if access.handle(ctx).await? == Flow::Stop {
        return Ok(());
    }

    // 2. Permission command.
    if permission.handle(ctx).await? == Flow::Stop {
        return Ok(());
    }

    // 3. Cooldown.
    if cooldown.handle(ctx).await? == Flow::Stop {
        return Ok(());
    }

    // 4. Dispatch command bila ada.
    if let Some(name) = ctx.command_name.as_deref()
        && let Some(cmd) = commands::find(name)
    {
        cmd.execute(ctx).await?;
        return Ok(());
    }

    // 5. AI fallback untuk non-command.
    ai_fallback.handle(ctx).await?;
    Ok(())
}
