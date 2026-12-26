//! Tes manual tanpa WhatsApp dan tanpa riwayat percakapan. Memakai kuota API.

use std::sync::Arc;

use anyhow::{Result, ensure};
use changli_app::key_rotation::KeyRotator;
use changli_app::ports::ai::{ChatProvider, WebDecision};
use changli_app::ports::search::WebSearch;
use changli_domain::ChatMessage;
use changli_infra::Config;
use changli_infra::ai::{BraveSearch, OpenAiCompat, build_http_client};
use serde_json::json;

#[tokio::test]
#[ignore = "memakai gateway AI dan satu pencarian Brave dengan kunci lokal"]
async fn live_web_search_round_trip() -> Result<()> {
    let _ = dotenvy::dotenv();
    let config = Config::from_env()?;
    let provider = OpenAiCompat::new(
        "tool-test",
        config.ai_base_url,
        config.ai_chat_model,
        Arc::new(KeyRotator::from_csv(config.ai_api_keys.as_deref(), None)),
        build_http_client(),
    );
    let query = "rilis Rust terbaru site:blog.rust-lang.org";
    let messages = [
        ChatMessage::system(
            "Gunakan web_search untuk mengecek rilis terbaru. Jawab singkat berdasarkan hasil_web.",
        ),
        ChatMessage::user(query),
    ];
    let call = match provider.chat_with_web(&messages).await? {
        WebDecision::Search { call, .. } => call,
        WebDecision::Answer(_) => anyhow::bail!("Model memilih menjawab langsung"),
        WebDecision::Unsupported => anyhow::bail!("Gateway menolak tool"),
    };
    eprintln!("Gateway memanggil web_search");
    let key = config
        .brave_api_key
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("Kunci Brave belum terisi"))?;
    let hits = BraveSearch::new(key)?
        .search(query)
        .await
        .map_err(|err| anyhow::anyhow!("Brave Search gagal ({err:?})"))?;
    let hit = hits
        .first()
        .ok_or_else(|| anyhow::anyhow!("Tidak ada hasil Brave"))?;
    let payload =
        json!({"hasil_web":[{"no": 1, "judul":hit.title, "url":hit.url, "cuplikan":hit.snippet}]})
            .to_string();
    let answer = provider.answer_with_web(&messages, &call, &payload).await?;
    ensure!(!answer.text.trim().is_empty(), "Rangkuman kosong");
    Ok(())
}
