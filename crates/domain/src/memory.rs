//! Conversation memory entities.

use serde::{Deserialize, Serialize};

/// Peran dalam percakapan AI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    System,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::System => "system",
        }
    }
}

/// Satu entri memory percakapan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub role: Role,
    pub content: String,
    /// Epoch milliseconds saat entri dibuat.
    pub time: i64,
}

/// Memory lengkap satu user. Format ini **identik** dengan versi Node lama
/// (`data/<user>.json`) supaya file lama bisa dipakai ulang.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserMemory {
    #[serde(default)]
    pub messages: Vec<MemoryEntry>,
    #[serde(default)]
    pub summary: String,
}

impl UserMemory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.summary.is_empty()
    }
}
