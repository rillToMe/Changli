//! AI conversation entities (provider-agnostic).

use crate::usage::TokenUsage;
use serde::{Deserialize, Serialize};

/// Peran pesan dalam chat completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

impl ChatRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        }
    }
}

/// Satu pesan dalam prompt ke model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self { role: ChatRole::System, content: content.into() }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self { role: ChatRole::User, content: content.into() }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self { role: ChatRole::Assistant, content: content.into() }
    }
}

/// Hasil dari provider AI.
#[derive(Debug, Clone)]
pub struct AiResponse {
    pub text: String,
    pub usage: TokenUsage,
}

/// Input untuk vision request.
#[derive(Debug, Clone)]
pub struct VisionRequest {
    pub system_prompt: String,
    pub prompt: String,
    pub base64_image: String,
    pub mime_type: String,
}
