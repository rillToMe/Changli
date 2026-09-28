//! Adapter WhatsApp: membangun bot, menampilkan QR, merakit Services, dan
//! menjalankan loop.
//!
//! Urutan perakitan penting: `Services` membutuhkan `MessagingPort`, yang
//! membutuhkan `Client` hasil `Bot::build`. Karena handler `on_message` harus
//! terdaftar *sebelum* build, kita titipkan `Services` lewat `OnceLock` yang
//! diisi tepat setelah build (sebelum `run`, sehingga tidak ada pesan yang
//! diproses dengan services kosong).

use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};
use changli_app::Services;
use whatsapp_rust::prelude::*;

use crate::config::Config;
use crate::whatsapp::event::handle_message;
use crate::whatsapp::media::MediaCache;

/// Render QR payload ke terminal.
///
/// Memakai renderer `Dense1x2` (half-block `▀▄█`): satu karakter mewakili blok
/// modul 1x2. Karena sel karakter terminal ±1:2 (lebar:tinggi), ini membuat
/// modul jadi persegi. Renderer `char` biasa membuat tiap modul 1 karakter,
/// sehingga QR ketarik 2x ke bawah dan tidak bisa discan.
fn render_qr(code: &str) {
    match qrcode::QrCode::new(code.as_bytes()) {
        Ok(qr) => {
            let rendered = qr
                .render::<qrcode::render::unicode::Dense1x2>()
                .module_dimensions(1, 1)
                .build();
            println!("\nScan QR berikut di WhatsApp:\n\n{rendered}\n");
        }
        Err(e) => eprintln!("gagal render QR: {e}"),
    }
}

/// Jalankan bot sampai menerima signal shutdown.
pub async fn run(config: Config) -> Result<()> {
    let store = SqliteStore::new(&config.session_db)
        .await
        .context("gagal membuat SQLite store")?;

    let media = Arc::new(MediaCache::new());
    let services_slot: Arc<OnceLock<Arc<Services>>> = Arc::new(OnceLock::new());

    let slot_for_handler = services_slot.clone();
    let media_for_handler = media.clone();

    let bot = Bot::builder()
        .with_backend(store)
        .on_qr_code(|code, timeout| async move {
            tracing::info!("QR code diterima (valid {}s)", timeout.as_secs());
            render_qr(&code);
        })
        .on_connected(|_client| async {
            tracing::info!("Bot terhubung ✅");
        })
        .on_logged_out(|_info| async {
            tracing::warn!("Bot logout — perlu pairing ulang.");
        })
        .on_event_for(
            &[
                EventKind::Disconnected,
                EventKind::ConnectFailure,
                EventKind::StreamError,
            ],
            |event, _client| async move {
                tracing::warn!(kind = ?event.kind(), "koneksi WhatsApp bermasalah/terputus");
            },
        )
        .on_event(|event, _client| async move {
            // Diagnostik: log SEMUA event (kecuali pesan, yang sudah punya log
            // sendiri) supaya terlihat apa yang sebenarnya dipancarkan bus.
            let kind = event.kind();
            if kind != EventKind::Messages {
                tracing::debug!(kind = ?kind, "event WhatsApp");
            }
        })
        .on_message(move |ctx| {
            let slot = slot_for_handler.clone();
            let media = media_for_handler.clone();
            async move {
                // Diagnostik: catat SEMUA pesan yang sampai ke adapter sebelum
                // filter apa pun, supaya kelihatan apakah event handler menyala.
                tracing::info!(
                    id = %ctx.info.id,
                    chat = %ctx.info.source.chat,
                    sender = %ctx.info.source.sender,
                    from_me = ctx.info.source.is_from_me,
                    is_group = ctx.info.source.is_group,
                    "pesan masuk (adapter)"
                );
                let Some(services) = slot.get().cloned() else {
                    tracing::warn!("services belum siap, pesan diabaikan");
                    return;
                };
                handle_message(ctx, services, media).await;
            }
        })
        .build()
        .await
        .context("gagal membangun bot")?;

    // Rakit messaging + services dari client yang sudah jadi.
    let client = bot.client();
    let messaging = crate::build_messaging(client, media.clone());
    let services = Arc::new(crate::build_services(&config, messaging).await?);
    services_slot
        .set(services)
        .map_err(|_| anyhow::anyhow!("services sudah di-set"))?;

    let mut handle = bot.spawn();
    tokio::select! {
        _ = &mut handle => {
            tracing::warn!("Bot loop berhenti.");
        }
        _ = whatsapp_rust::shutdown_signal() => {
            tracing::info!("Menerima sinyal shutdown, menutup...");
            handle.shutdown().await;
        }
    }

    Ok(())
}
