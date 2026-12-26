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
use changli_app::ai::group::GroupContext;
use changli_app::key_rotation::KeyRotator;
use changli_app::ports::clock::Clock;
use changli_app::ports::search::WebSearch;
use changli_app::{AccessPolicy, Services};

use crate::ai::{BraveSearch, OpenAiCompat, YoutubeTranscriptSource, build_http_client};
use crate::persistence::{
    JsonGroupRepository, JsonMemoryRepository, JsonUsageRepository, TranscriptCache,
};
use crate::whatsapp::WhatsappMessaging;

/// Semua adapter yang dirakit, siap dijalankan.
pub struct App {
    pub config: Config,
    pub services: Arc<Services>,
}

/// Rakit seluruh adapter menjadi `Services`.
///
/// `whatsapp_client` dibutuhkan oleh `MessagingPort`; karena client baru ada
/// setelah `Bot::build`, provider AI + repo dibangun lebih dulu dan messaging
/// di-inject belakangan lewat [`Services`] yang di-rebuild.
pub async fn build_services(
    config: &Config,
    whatsapp: Arc<dyn changli_app::ports::messaging::MessagingPort>,
) -> Result<Services> {
    let http = build_http_client();
    let web_search = config
        .brave_api_key
        .as_deref()
        .and_then(|key| match BraveSearch::new(key) {
            Ok(search) => Some(Arc::new(search) as Arc<dyn WebSearch>),
            Err(_) => {
                tracing::warn!("Brave Search tidak dapat diaktifkan. Periksa BRAVE_API_KEY.");
                None
            }
        });
    let auto_search = web_search.is_some() && config.brave_auto_search;
    tracing::info!(enabled = web_search.is_some(), auto_search, "Brave Search");

    // Data dir & komponen persistence.
    logger::ensure_dir(&config.data_dir)?;
    // File lama tidak menandai asal grup/DM. Simpan DM baru secara terpisah.
    let private_dir = std::path::Path::new(&config.data_dir).join("private");
    std::fs::create_dir_all(&private_dir)?;
    let memory = Arc::new(JsonMemoryRepository::new(private_dir));
    let groups_dir = std::path::Path::new(&config.data_dir).join("groups");
    let groups = Arc::new(JsonGroupRepository::new(groups_dir));
    let group_context = Arc::new(GroupContext::new(groups.clone()));
    let clock = Arc::new(SystemClock::new());
    start_group_cleanup(&group_context, groups, clock.clone());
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
        group_context_groups: config.group_context_groups.clone(),
        aliases: config.aliases(),
    });

    Ok(Services {
        messaging: whatsapp,
        chat,
        summarizer,
        vision,
        web_search,
        auto_search,
        memory,
        group_context,
        usage,
        transcript,
        clock,
        cooldowns: Arc::new(changli_app::cooldown::CooldownTracker::new()),
        access,
    })
}

/// Sapu juga grup yang sepi saat startup dan tiap 15 menit. Pemeriksaan TTL
/// pada setiap akses tetap berlaku walaupun tugas ini belum berjalan.
fn start_group_cleanup(
    context: &Arc<GroupContext>,
    repo: Arc<JsonGroupRepository>,
    clock: Arc<dyn Clock>,
) {
    let weak = Arc::downgrade(context);
    tokio::spawn(async move {
        while let Some(context) = weak.upgrade() {
            match repo.stored_groups().await {
                Ok(groups) => {
                    for chat in groups {
                        if let Err(err) = context.expire(&chat, clock.now_millis()).await {
                            tracing::warn!("Gagal membersihkan konteks grup: {err}");
                        }
                    }
                }
                Err(err) => tracing::warn!("Gagal memindai penyimpanan grup: {err}"),
            }
            drop(context);
            tokio::time::sleep(std::time::Duration::from_secs(15 * 60)).await;
        }
    });
}

/// Bangun `MessagingPort` dari client WhatsApp yang sudah jadi.
pub fn build_messaging(
    client: Arc<whatsapp_rust::prelude::Client>,
    store: whatsapp_rust::prelude::SqliteStore,
) -> Arc<dyn changli_app::ports::messaging::MessagingPort> {
    Arc::new(WhatsappMessaging::new(
        client,
        build_http_client(),
        store,
    ))
}
