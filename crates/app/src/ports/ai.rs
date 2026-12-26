//! Port untuk provider AI.

use async_trait::async_trait;
use changli_domain::{AiResponse, ChatMessage, TokenUsage, VisionRequest};

/// Satu permintaan pencarian dari model, hanya berlaku untuk giliran ini.
pub struct WebCall {
    pub id: String,
    pub query: String,
}

pub enum WebDecision {
    Answer(AiResponse),
    Search {
        call: WebCall,
        usage: TokenUsage,
    },
    /// Gateway tidak mendukung tool. Aplikasi dapat memakai jalur pencarian lama.
    Unsupported,
}

/// Provider chat completion (gateway OpenAI-compatible, mis. xKiro).
#[async_trait]
pub trait ChatProvider: Send + Sync {
    /// Nama provider, untuk logging.
    fn name(&self) -> &'static str;

    async fn chat(&self, messages: &[ChatMessage]) -> anyhow::Result<AiResponse>;

    async fn chat_with_web(&self, _messages: &[ChatMessage]) -> anyhow::Result<WebDecision> {
        Ok(WebDecision::Unsupported)
    }

    async fn answer_with_web(
        &self,
        _messages: &[ChatMessage],
        _call: &WebCall,
        _results: &str,
    ) -> anyhow::Result<AiResponse> {
        anyhow::bail!("Provider tidak mendukung hasil pencarian melalui tool")
    }
}

/// Provider vision (model vision pada gateway yang sama).
#[async_trait]
pub trait VisionProvider: Send + Sync {
    fn name(&self) -> &'static str;

    async fn analyze_image(&self, request: &VisionRequest) -> anyhow::Result<AiResponse>;
}
