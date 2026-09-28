//! Port waktu & runtime metrics (untuk testability).

use async_trait::async_trait;

/// Abstraksi waktu dan metrik proses, agar use-case bisa dites tanpa jam nyata.
#[async_trait]
pub trait Clock: Send + Sync {
    /// Epoch milliseconds sekarang.
    fn now_millis(&self) -> i64;

    /// Uptime proses dalam detik.
    fn uptime_secs(&self) -> u64;

    /// RSS memori proses dalam MB.
    fn rss_mb(&self) -> f64;

    /// Tanggal hari ini dalam format `YYYY-MM-DD`.
    fn today(&self) -> String;
}
