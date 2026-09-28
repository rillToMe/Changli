//! # changli-domain
//!
//! Layer paling dalam dari Clean Architecture. Berisi **entities** dan
//! **invariant domain** murni — tanpa async, tanpa I/O, tanpa pengetahuan
//! tentang WhatsApp, HTTP, atau JSON persistence.
//!
//! Dependency rule: crate ini tidak boleh bergantung pada crate lain di
//! workspace ini.

pub mod ai;
pub mod chat;
pub mod command;
pub mod error;
pub mod memory;
pub mod message;
pub mod reminder;
pub mod transcript;
pub mod usage;

pub use ai::{AiResponse, ChatMessage, ChatRole, VisionRequest};
pub use chat::{ChatId, ChatKind, ParticipantId};
pub use command::{CommandMeta, Permission};
pub use error::{DomainError, DomainResult};
pub use memory::{MemoryEntry, Role, UserMemory};
pub use message::{IncomingMessage, MessageContent, QuotedImage};
pub use reminder::{Reminder, ReminderDuration, TimeUnit};
pub use transcript::{Transcript, VideoId};
pub use usage::{TokenUsage, UsageRecord};
