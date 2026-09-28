//! Setup logging (tracing): console + file.
//!
//! Menggantikan `utils/logger.js` (pino multistream).

use std::path::Path;

use anyhow::Result;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

/// Inisialisasi tracing dengan dua sink: stdout dan `logs/app.log`.
///
/// Guard `_guard` harus tetap hidup selama program berjalan agar
/// non-blocking file appender tidak ter-flush prematur.
pub fn init(log_level: &str, log_dir: &str) -> Result<tracing_appender::non_blocking::WorkerGuard> {
    std::fs::create_dir_all(log_dir)?;

    let file_appender = tracing_appender::rolling::never(log_dir, "app.log");
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(log_level));

    let stdout_layer = fmt::layer().with_target(false);
    let file_layer = fmt::layer()
        .with_target(false)
        .with_ansi(false)
        .with_writer(non_blocking);

    tracing_subscriber::registry()
        .with(filter)
        .with(stdout_layer)
        .with(file_layer)
        .init();

    Ok(guard)
}

/// Pastikan direktori ada (dipakai saat startup).
pub fn ensure_dir(path: &str) -> Result<()> {
    if !Path::new(path).exists() {
        std::fs::create_dir_all(path)?;
    }
    Ok(())
}
