//! Middleware — tahap pemrosesan pesan sebelum/sesudah dispatch command.
//!
//! Pipeline dieksekusi berurutan: permission → cooldown → command → ai_fallback.

use async_trait::async_trait;

use crate::context::CommandContext;

/// Hasil eksekusi middleware.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Lanjut ke middleware berikutnya.
    Continue,
    /// Hentikan pipeline (pesan sudah ditangani / ditolak).
    Stop,
}

#[async_trait]
pub trait Middleware: Send + Sync {
    fn name(&self) -> &'static str;
    async fn handle(&self, ctx: &CommandContext) -> anyhow::Result<Flow>;
}
