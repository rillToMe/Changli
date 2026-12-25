//! Setup logging (tracing): console + file.
//!
//! Menggantikan `utils/logger.js` (pino multistream).

use std::path::Path;

use anyhow::Result;
use tracing_subscriber::{
    EnvFilter,
    fmt::{self, FmtContext, FormatEvent, FormatFields, format::Writer},
    prelude::*,
    registry::LookupSpan,
};

// wacore-libsignal 0.7 mencetak rincian kunci diikuti dua baris ERROR
// sebelum mengembalikan DuplicatedMessage. Ringkas hanya laporan ini.
fn session_message(message: &str) -> Option<&str> {
    let old = message.contains("message with old counter");
    if message.starts_with("Failed to decrypt ") && message.contains("message with ratchet key:") {
        return Some(if old {
            "WhatsApp menerima ulang pesan lama (old counter)."
        } else {
            "Percobaan membaca pesan WhatsApp dengan sesi ini gagal."
        });
    }
    if message.starts_with("No valid session for recipient:")
        && message.contains("current session base key")
    {
        // Rincian kegagalan yang sama menyusul dalam laporan per pesan.
        return None;
    }
    if message.starts_with("Message from ")
        && message.contains("failed to decrypt; sender ratchet public key")
    {
        return (!old).then_some("Tidak ada sesi yang berhasil membaca pesan WhatsApp.");
    }
    Some(message)
}

struct BotLog;

impl<S, N> FormatEvent<S, N> for BotLog
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> std::fmt::Result {
        if *event.metadata().level() <= tracing::Level::WARN {
            // Format dengan target untuk mengenali juga event dari log::warn!.
            let mut line = String::new();
            fmt::format().format_event(ctx, Writer::new(&mut line), event)?;
            if let Some((prefix, message)) =
                line.split_once("wacore_libsignal::protocol::session_cipher: ")
            {
                if let Some(summary) = session_message(message.trim_end()) {
                    writeln!(writer, "{prefix}{summary}")?;
                }
                return Ok(());
            }
        }
        fmt::format()
            .with_target(false)
            .format_event(ctx, writer, event)
    }
}

/// Inisialisasi tracing dengan dua sink: stdout dan `logs/app.log`.
///
/// Guard `_guard` harus tetap hidup selama program berjalan agar
/// non-blocking file appender tidak ter-flush prematur.
pub fn init(log_level: &str, log_dir: &str) -> Result<tracing_appender::non_blocking::WorkerGuard> {
    std::fs::create_dir_all(log_dir)?;

    let file_appender = tracing_appender::rolling::never(log_dir, "app.log");
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(log_level));

    let stdout_layer = fmt::layer().event_format(BotLog);
    let file_layer = fmt::layer()
        .event_format(BotLog)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_counter_is_reported_once_without_session_details() {
        let report = [
            "Failed to decrypt Whisper message with ratchet key: sample. message with old counter 2 / 0",
            "No valid session for recipient: sample, current session base key sample",
            "Message from sample failed to decrypt; sender ratchet public key sample\nCandidate session 0 failed with 'message with old counter 2 / 0'",
        ];
        let logs: Vec<_> = report.into_iter().filter_map(session_message).collect();
        assert_eq!(logs.len(), 1);
        assert!(logs[0].contains("old counter"));
        assert!(!logs[0].contains("sample"));
    }

    #[test]
    fn other_failures_stay_visible() {
        let failure = "Message from sample failed to decrypt; sender ratchet public key sample\nCandidate session 0 failed with 'invalid message'";
        let summary = session_message(failure).unwrap();
        assert!(summary.contains("Tidak ada sesi"));
        assert!(!summary.contains("sample"));
        assert_eq!(session_message("database error"), Some("database error"));
    }
}
