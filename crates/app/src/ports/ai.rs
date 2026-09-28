//! Port untuk provider AI.

use async_trait::async_trait;
use changli_domain::{AiResponse, ChatMessage, VisionRequest};

/// Provider chat completion (gateway OpenAI-compatible, mis. xKiro).
#[async_trait]
pub trait ChatProvider: Send + Sync {
    /// Nama provider, untuk logging.
    fn name(&self) -> &'static str;

    async fn chat(&self, messages: &[ChatMessage]) -> anyhow::Result<AiResponse>;
}

/// Provider vision (model vision pada gateway yang sama).
#[async_trait]
pub trait VisionProvider: Send + Sync {
    fn name(&self) -> &'static str;

    async fn analyze_image(&self, request: &VisionRequest) -> anyhow::Result<AiResponse>;
}
