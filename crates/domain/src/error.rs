//! Domain error types.
//!
//! Layer paling dalam: tidak boleh tahu apa pun tentang I/O, async, atau
//! framework. Semua error di sini adalah kegagalan *invariant domain*.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("invalid video id: {0}")]
    InvalidVideoId(String),

    #[error("invalid reminder duration: {0}")]
    InvalidReminderDuration(String),

    #[error("reminder exceeds maximum of {max_days} days")]
    ReminderTooLong { max_days: u64 },

    #[error("empty message content")]
    EmptyContent,
}

pub type DomainResult<T> = Result<T, DomainError>;
