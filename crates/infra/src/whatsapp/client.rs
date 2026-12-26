//! Adapter WhatsApp: membangun bot, menampilkan QR, merakit Services, dan
//! menjalankan loop.
//!
//! Urutan perakitan penting: `Services` membutuhkan `MessagingPort`, yang
//! membutuhkan `Client` hasil `Bot::build`. Karena handler `on_message` harus
//! terdaftar *sebelum* build, kita titipkan `Services` lewat `OnceLock` yang
//! diisi tepat setelah build (sebelum `run`, sehingga tidak ada pesan yang
//! diproses dengan services kosong).

use std::sync::{Arc, OnceLock, Weak};

use anyhow::{Context, Result};
use changli_app::Services;
use whatsapp_rust::prelude::*;
use whatsapp_rust::types::events::ConnectFailureReason;

use crate::config::Config;
use crate::whatsapp::delivery::LiveMessages;
use crate::whatsapp::event::handle_message;
use crate::whatsapp::session::{SessionStart, open_store};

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

async fn build_bot(config: &Config, store: SqliteStore) -> Result<(Bot, Arc<Services>)> {
    // Services memiliki Client. Referensi lemah memutus siklus lewat handler
    // sehingga client lama bisa dilepas saat pairing ulang.
    let services_slot: Arc<OnceLock<Weak<Services>>> = Arc::new(OnceLock::new());

    let slot_for_handler = services_slot.clone();
    let live = LiveMessages::new(chrono::Utc::now().timestamp_millis());

    let bot = Bot::builder()
        .with_backend(store.clone())
        .with_event_handler(live.clone())
        .on_qr_code(|code, timeout| async move {
            tracing::info!("QR code diterima (valid {}s)", timeout.as_secs());
            render_qr(&code);
        })
        .on_connected(|_client| async {
            tracing::info!("Bot terhubung ✅");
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
            let accepted = live.accepts(&ctx.info);
            async move {
                if !accepted {
                    tracing::debug!(id = %ctx.info.id, "pesan lama atau offline diabaikan");
                    return;
                }
                tracing::info!(
                    id = %ctx.info.id,
                    chat = %ctx.info.source.chat,
                    sender = %ctx.info.source.sender,
                    from_me = ctx.info.source.is_from_me,
                    is_group = ctx.info.source.is_group,
                    offline = ctx.info.is_offline,
                    sent_at = %ctx.info.timestamp,
                    "pesan masuk (adapter)"
                );
                let Some(services) = slot.get().and_then(Weak::upgrade) else {
                    tracing::warn!("services belum siap, pesan diabaikan");
                    return;
                };
                handle_message(ctx, services).await;
            }
        })
        .build()
        .await
        .context("gagal membangun bot")?;

    // Rakit messaging + services dari client yang sudah jadi.
    let client = bot.client();
    let messaging = crate::build_messaging(client, store);
    let services = Arc::new(crate::build_services(config, messaging).await?);
    services_slot
        .set(Arc::downgrade(&services))
        .map_err(|_| anyhow::anyhow!("services sudah di-set"))?;

    Ok((bot, services))
}

fn should_pair_again(event: Option<&Event>, start: SessionStart, paired: bool) -> bool {
    let Some(Event::LoggedOut(info)) = event else {
        tracing::warn!("Bot loop berhenti.");
        return false;
    };
    if !matches!(
        info.reason,
        ConnectFailureReason::LoggedOut | ConnectFailureReason::UnknownLogout
    ) {
        tracing::warn!(reason = ?info.reason, "Logout tanpa pairing ulang otomatis.");
        return false;
    }
    if start == SessionStart::PairAgain && !paired {
        tracing::warn!("WhatsApp menolak sesi baru sebelum pairing selesai, bot berhenti.");
        return false;
    }
    true
}

/// Jalankan bot sampai shutdown. Setelah logout, mulai sesi baru untuk meminta QR.
pub async fn run(config: Config) -> Result<()> {
    let mut shutdown = std::pin::pin!(whatsapp_rust::shutdown_signal());
    let mut start = SessionStart::Resume;
    loop {
        let store = open_store(&config.session_db, start).await?;
        let (bot, _services) = build_bot(&config, store).await?;
        let client = bot.client();

        // Event masuk ke kanal secara sinkron. Callback async on_logged_out
        // bisa baru dijalankan setelah handle selesai.
        let (handler, logout) = ChannelEventHandler::new();
        let _subscription = client.subscribe(EventInterest::of(&[EventKind::LoggedOut]), handler);
        tracing::info!("Mode live aktif, pesan lama dan antrean offline diabaikan");
        let mut handle = bot.spawn();
        tokio::select! {
            biased;
            _ = &mut shutdown => {
                tracing::info!("Menerima sinyal shutdown, menutup...");
                handle.shutdown().await.into_result().context("shutdown WhatsApp tidak tuntas")?;
                return Ok(());
            }
            outcome = &mut handle => {
                let report = client.shutdown().await;
                if !report.is_clean() {
                    tracing::warn!("Penutupan sesi WhatsApp tidak tuntas");
                }
                if !matches!(outcome, BotRunOutcome::Completed(_)) {
                    anyhow::bail!("loop WhatsApp terhenti tanpa hasil: {outcome:?}");
                }
            }
        }

        let event = logout.try_recv().ok();
        if !should_pair_again(event.as_deref(), start, client.pn().is_some()) {
            return Ok(());
        }
        tracing::warn!("Bot logout, meminta QR baru untuk pairing ulang...");
        start = SessionStart::PairAgain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::types::events::LoggedOut;

    fn logout(code: i32, on_connect: bool) -> Event {
        Event::LoggedOut(Box::new(
            LoggedOut::builder()
                .on_connect(on_connect)
                .reason(ConnectFailureReason::from(code))
                .build(),
        ))
    }

    #[test]
    fn logout_requests_qr_but_rejected_fresh_session_does_not_loop() {
        let rejected = logout(401, true);
        assert!(should_pair_again(
            Some(&rejected),
            SessionStart::Resume,
            true
        ));
        assert!(!should_pair_again(
            Some(&rejected),
            SessionStart::PairAgain,
            false
        ));
        let unlinked = logout(401, false);
        assert!(should_pair_again(
            Some(&unlinked),
            SessionStart::PairAgain,
            true
        ));
    }

    #[test]
    fn stopped_loop_or_locked_account_keeps_session() {
        assert!(!should_pair_again(None, SessionStart::Resume, true));
        assert!(!should_pair_again(
            Some(&logout(403, true)),
            SessionStart::Resume,
            true
        ));
    }
}
