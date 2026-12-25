//! # changli-infra
//!
//! Layer adapter (Clean Architecture). Mengimplementasikan ports yang
//! didefinisikan `changli-app` menggunakan teknologi konkret:
//! whatsapp-rust, reqwest, JSON files, tracing.

pub mod ai;
pub mod clock;
pub mod config;
pub mod logger;
pub mod persistence;
pub mod whatsapp;

pub use clock::SystemClock;
pub use config::Config;

use std::sync::Arc;

use anyhow::Result;
use changli_app::key_rotation::KeyRotator;
use changli_app::{AccessPolicy, Services};

use crate::ai::{build_http_client, OpenAiCompat, YoutubeTranscriptSource};
use crate::persistence::{JsonMemoryRepository, JsonUsageRepository, TranscriptCache};
use crate::whatsapp::{MediaCache, WhatsappMessaging};

/// Semua adapter yang dirakit, siap dijalankan.
pub struct App {
    pub config: Config,
    pub services: Arc<Services>,
    pub media: Arc<MediaCache>,
}

/// Rakit seluruh adapter menjadi `Services`.
///
/// `whatsapp_client` dibutuhkan oleh `MessagingPort`; karena client baru ada
/// setelah `Bot::build`, provider AI + repo dibangun lebih dulu dan messaging
/// di-inject belakangan lewat [`Services`] yang di-rebuild.
pub async fn build_services(config: &Config, whatsapp: Arc<dyn changli_app::ports::messaging::MessagingPort>) -> Result<Services> {
    let http = build_http_client();

    // Data dir & komponen persistence.
    logger::ensure_dir(&config.data_dir)?;
    let memory = Arc::new(JsonMemoryRepository::new(&config.data_dir));
    let usage = Arc::new(JsonUsageRepository::new(&config.data_dir));
    let transcript_cache = TranscriptCache::new(&config.data_dir)?;

    // Satu gateway OpenAI-compatible (xKiro) melayani chat, summarize, dan
    // vision — cukup beda nilai `model`. Rotasi key tetap didukung.
    let rotator = || {
        Arc::new(KeyRotator::from_csv(
            config.ai_api_keys.as_deref(),
            None,
        ))
    };

    let chat = Arc::new(OpenAiCompat::new(
        "xkiro-chat",
        config.ai_base_url.clone(),
        config.ai_chat_model.clone(),
        rotator(),
        http.clone(),
    ));
    let summarizer = Arc::new(OpenAiCompat::new(
        "xkiro-summary",
        config.ai_base_url.clone(),
        config.ai_summary_model.clone(),
        rotator(),
        http.clone(),
    ).with_max_tokens(1024));
    let vision = Arc::new(OpenAiCompat::new(
        "xkiro-vision",
        config.ai_base_url.clone(),
        config.ai_vision_model.clone(),
        rotator(),
        http.clone(),
    ));

    let transcript = Arc::new(YoutubeTranscriptSource::new(
        config.supadata_api_key.clone(),
        Arc::new(KeyRotator::from_csv(
            config.assemblyai_api_keys.as_deref(),
            config.assemblyai_api_key.as_deref(),
        )),
        http,
        transcript_cache,
        std::path::PathBuf::from(&config.data_dir).join("transcript"),
        std::env::var("YTDLP_BIN").unwrap_or_else(|_| "yt-dlp".to_string()),
    ));

    let access = Arc::new(AccessPolicy {
        admin_id: config.admin_lid.clone(),
        allowed_group: config.allowed_group.clone(),
        aliases: config.aliases(),
    });

    Ok(Services {
        messaging: whatsapp,
        chat,
        summarizer,
        vision,
        memory,
        usage,
        transcript,
        clock: Arc::new(SystemClock::new()),
        cooldowns: Arc::new(changli_app::cooldown::CooldownTracker::new()),
        access,
    })
}

/// Bangun `MessagingPort` dari client WhatsApp yang sudah jadi.
pub fn build_messaging(
    client: Arc<whatsapp_rust::prelude::Client>,
    media: Arc<MediaCache>,
    store: whatsapp_rust::prelude::SqliteStore,
) -> Arc<dyn changli_app::ports::messaging::MessagingPort> {
    Arc::new(WhatsappMessaging::new(
        client,
        media,
        build_http_client(),
        store,
    ))
}
