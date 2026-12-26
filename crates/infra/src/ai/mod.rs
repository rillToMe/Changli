//! Adapter provider AI.
//!
//! Semua provider AI kini diakses lewat satu gateway OpenAI-compatible
//! (xKiro) — lihat [`openai`].

pub mod brave;
pub mod http;
pub mod openai;
pub mod transcript;

pub use brave::BraveSearch;
pub use http::build_http_client;
pub use openai::OpenAiCompat;
pub use transcript::YoutubeTranscriptSource;
