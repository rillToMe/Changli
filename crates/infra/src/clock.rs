//! Implementasi `Clock` dengan jam sistem nyata.

use async_trait::async_trait;
use changli_app::ports::clock::Clock;

/// Jam sistem berbasis `chrono` + metrik proses.
pub struct SystemClock {
    started_at: std::time::Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            started_at: std::time::Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Clock for SystemClock {
    fn now_millis(&self) -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    fn rss_mb(&self) -> f64 {
        // RSS proses tidak tersedia lintas-platform tanpa crate tambahan;
        // pakai estimasi alokasi. Nilai ini hanya untuk tampilan `.ai ping`.
        rss_estimate_mb()
    }

    fn today(&self) -> String {
        chrono::Utc::now().format("%Y-%m-%d").to_string()
    }
}

#[cfg(target_os = "linux")]
fn rss_estimate_mb() -> f64 {
    // Baca /proc/self/statm (jumlah halaman) → MB.
    if let Ok(content) = std::fs::read_to_string("/proc/self/statm") {
        if let Some(pages) = content.split_whitespace().nth(1) {
            if let Ok(pages) = pages.parse::<f64>() {
                let page_size = 4096.0;
                return (pages * page_size) / 1024.0 / 1024.0;
            }
        }
    }
    0.0
}

#[cfg(not(target_os = "linux"))]
fn rss_estimate_mb() -> f64 {
    // Fallback lintas-platform: 0.0 (tidak fatal untuk `.ai ping`).
    0.0
}
