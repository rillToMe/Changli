//! Chat & participant identities.

use serde::{Deserialize, Serialize};

/// Jenis percakapan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatKind {
    Group,
    Private,
}

/// Identifier chat (WhatsApp JID, mis. `123@g.us` atau `456@s.whatsapp.net`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatId(String);

impl ChatId {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Grup WhatsApp selalu berakhiran `@g.us`.
    pub fn kind(&self) -> ChatKind {
        if self.0.ends_with("@g.us") {
            ChatKind::Group
        } else {
            ChatKind::Private
        }
    }

    pub fn is_group(&self) -> bool {
        matches!(self.kind(), ChatKind::Group)
    }
}

impl std::fmt::Display for ChatId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Identifier pengirim pesan.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ParticipantId(String);

impl ParticipantId {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ParticipantId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
