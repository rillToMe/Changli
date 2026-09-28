//! Port untuk repositories (memory & usage).

use async_trait::async_trait;
use changli_domain::{ParticipantId, TokenUsage, UserMemory};

/// Repository memory percakapan per user.
#[async_trait]
pub trait MemoryRepository: Send + Sync {
    async fn load(&self, user: &ParticipantId) -> anyhow::Result<UserMemory>;
    async fn save(&self, user: &ParticipantId, memory: &UserMemory) -> anyhow::Result<()>;
    async fn clear(&self, user: &ParticipantId) -> anyhow::Result<()>;
}

/// Repository pencatatan usage token.
#[async_trait]
pub trait UsageRepository: Send + Sync {
    async fn log(&self, user: &ParticipantId, usage: TokenUsage) -> anyhow::Result<()>;
}
