//! Command metadata entities.

use serde::{Deserialize, Serialize};

/// Tingkat izin command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    #[default]
    Public,
    Admin,
    Group,
    Private,
}

/// Metadata statis sebuah command (tanpa logic eksekusi).
#[derive(Debug, Clone)]
pub struct CommandMeta {
    pub name: &'static str,
    pub permission: Permission,
    /// Cooldown per-command dalam milliseconds (0 = tanpa cooldown).
    pub cooldown_ms: u64,
    pub description: &'static str,
    pub usage: &'static str,
}
