//! # Changli — WhatsApp AI bot (Rust)
//!
//! Composition root (Clean Architecture): membaca konfigurasi, menyiapkan
//! logging, lalu menjalankan adapter WhatsApp yang merakit seluruh layer.

use anyhow::{Context, Result};
use changli_infra::{Config, logger};

#[tokio::main]
async fn main() -> Result<()> {
    // Muat .env (opsional — env bisa juga di-set dari sistem).
    let _ = dotenvy::dotenv();

    let config = Config::from_env().context("gagal membaca konfigurasi")?;

    // Logging: console + logs/app.log. Guard harus hidup sampai program selesai.
    let log_dir = std::env::var("LOG_DIR").unwrap_or_else(|_| "logs".to_string());
    let _guard = logger::init(&config.log_level, &log_dir)?;

    tracing::info!("Changli (Rust) starting…");

    changli_infra::whatsapp::run(config)
        .await
        .context("bot berhenti dengan error")?;

    tracing::info!("Changli berhenti.");
    Ok(())
}
