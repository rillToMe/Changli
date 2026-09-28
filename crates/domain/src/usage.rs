//! Token usage entities.

use serde::{Deserialize, Serialize};

/// Usage token yang dikembalikan provider AI.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

impl TokenUsage {
    /// Beberapa provider tidak mengisi `total_tokens`; hitung dari komponennya.
    pub fn normalized(self) -> Self {
        let total = if self.total_tokens == 0 {
            self.prompt_tokens + self.completion_tokens
        } else {
            self.total_tokens
        };
        Self {
            total_tokens: total,
            ..self
        }
    }
}

/// Akumulasi usage harian per user. Bentuk map di `data/usage.json`
/// kompatibel dengan versi Node lama: `{ "<date>": { "<user>": TokenUsage } }`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct UsageRecord {
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub prompt: u64,
    #[serde(default)]
    pub completion: u64,
}

impl UsageRecord {
    pub fn accumulate(&mut self, usage: TokenUsage) {
        let usage = usage.normalized();
        self.total += usage.total_tokens;
        self.prompt += usage.prompt_tokens;
        self.completion += usage.completion_tokens;
    }
}
