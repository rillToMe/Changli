//! Port untuk repositories (memory & usage).

use async_trait::async_trait;
use changli_domain::{ChatId, ParticipantId, TokenUsage, UserMemory};

use crate::ai::group::GroupMemory;

/// Riwayat dan ringkasan satu grup, terpisah dari memori chat pribadi.
#[async_trait]
pub trait GroupMemoryRepository: Send + Sync {
    async fn load(&self, chat: &ChatId) -> anyhow::Result<GroupMemory>;
    async fn save(&self, chat: &ChatId, memory: &GroupMemory) -> anyhow::Result<()>;
    async fn clear(&self, chat: &ChatId) -> anyhow::Result<()>;
}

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
