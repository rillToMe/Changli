//! Konfigurasi dari environment (`.env`).
//!
//! Menggantikan `config.js`, tapi lengkap: semua variabel yang dipakai
//! kode Node sekarang dikumpulkan di satu tempat.
//!
//! Catatan: versi Node memakai tiga provider terpisah (Groq untuk chat,
//! Mistral untuk vision, Cerebras untuk summarize). Di sini semuanya
//! disatukan lewat satu gateway OpenAI-compatible (**xKiro**) sehingga
//! cukup satu set API key dan satu base URL.

use anyhow::{Context, Result};

/// Default gateway xKiro (OpenAI-compatible).
pub const DEFAULT_XKIRO_BASE_URL: &str = "https://api.xkiro.com/v1";
/// Model default untuk chat & summarize (free tier, 1M context, vision-capable).
pub const DEFAULT_XKIRO_MODEL: &str = "qwen/qwen3.7-flash:free";
/// Model default untuk analisis gambar (free tier, vision).
pub const DEFAULT_XKIRO_VISION_MODEL: &str = "qwen/qwen3-vl-plus:free";

/// Konfigurasi runtime lengkap.
#[derive(Clone)]
pub struct Config {
    pub prefix: String,
    pub log_level: String,
    pub admin_lid: Option<String>,
    pub allowed_group: Option<String>,
    pub group_context_groups: Option<String>,
    pub brave_api_key: Option<String>,
    pub brave_auto_search: bool,

    /// Base URL gateway AI (OpenAI-compatible), mis. `https://api.xkiro.com/v1`.
    pub ai_base_url: String,
    /// API key gateway (boleh beberapa, dipisah koma, untuk rotasi).
    pub ai_api_keys: Option<String>,
    /// Model untuk chat utama.
    pub ai_chat_model: String,
    /// Model untuk analisis gambar (vision).
    pub ai_vision_model: String,
    /// Model untuk meringkas transcript panjang.
    pub ai_summary_model: String,

    pub supadata_api_key: Option<String>,

    pub assemblyai_api_keys: Option<String>,
    pub assemblyai_api_key: Option<String>,

    /// Direktori data (memory, usage, transcript).
    pub data_dir: String,
    /// Path database session WhatsApp.
    pub session_db: String,
}

impl Config {
    /// Muat dari environment (setelah `dotenvy::dotenv()`).
    pub fn from_env() -> Result<Self> {
        let get = |key: &str| std::env::var(key).ok().filter(|v| !v.trim().is_empty());

        let prefix = get("PREFIX").context("PREFIX wajib diisi di .env")?;

        // Dukung nama lama (GROQ_*) sebagai fallback agar .env lama tetap jalan.
        let ai_api_keys = get("XKIRO_API_KEYS").or_else(|| get("GROQ_API_KEYS"));
        let ai_base_url = get("XKIRO_BASE_URL")
            .unwrap_or_else(|| DEFAULT_XKIRO_BASE_URL.to_string());
        let ai_chat_model = get("XKIRO_MODEL")
            .or_else(|| get("GROQ_MODEL"))
            .unwrap_or_else(|| DEFAULT_XKIRO_MODEL.to_string());
        let ai_vision_model =
            get("XKIRO_VISION_MODEL").unwrap_or_else(|| DEFAULT_XKIRO_VISION_MODEL.to_string());
        let ai_summary_model = get("XKIRO_SUMMARY_MODEL")
            .or_else(|| get("CEREBRAS_MODEL"))
            .unwrap_or_else(|| DEFAULT_XKIRO_MODEL.to_string());

        Ok(Self {
            prefix,
            log_level: get("LOG_LEVEL").unwrap_or_else(|| "info".to_string()),
            admin_lid: get("ADMIN_LID"),
            allowed_group: get("ALLOWED_GROUP"),
            group_context_groups: get("GROUP_CONTEXT_GROUPS"),
            brave_api_key: get("BRAVE_API_KEY")
                .or_else(|| get("BRAVE_SEARCH_API_KEY"))
                .map(|key| key.trim().to_owned()),
            brave_auto_search: get("BRAVE_AUTO_SEARCH")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true")),

            ai_base_url,
            ai_api_keys,
            ai_chat_model,
            ai_vision_model,
            ai_summary_model,

            supadata_api_key: get("SUPADATA_API_KEY"),

            assemblyai_api_keys: get("ASSEMBLYAI_API_KEYS"),
            assemblyai_api_key: get("ASSEMBLYAI_API_KEY"),

            data_dir: get("DATA_DIR").unwrap_or_else(|| "data".to_string()),
            session_db: get("SESSION_DB").unwrap_or_else(|| "whatsapp.db".to_string()),
        })
    }

    /// Alias prefix yang dikenali (menggantikan `ALIASES` hard-coded di handler.js).
    pub fn aliases(&self) -> Vec<String> {
        vec![
            self.prefix.clone(),
            ".changli".to_string(),
            ".ch".to_string(),
        ]
    }
}
