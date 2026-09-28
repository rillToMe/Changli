//! Trait `Command` — kontrak untuk semua command.

use async_trait::async_trait;
use changli_domain::CommandMeta;

use crate::context::CommandContext;

/// Sebuah command yang dapat dieksekusi.
#[async_trait]
pub trait Command: Send + Sync {
    fn meta(&self) -> CommandMeta;

    async fn execute(&self, ctx: &CommandContext) -> anyhow::Result<()>;
}
