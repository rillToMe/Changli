//! Klien HTTP bersama untuk semua provider AI.

use std::time::Duration;

/// Bangun `reqwest::Client` yang dipakai bersama semua provider.
pub fn build_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("failed to build reqwest client")
}
