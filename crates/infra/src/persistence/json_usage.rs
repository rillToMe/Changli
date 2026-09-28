//! Repository usage token berbasis JSON.
//!
//! Struktur `data/usage.json` kompatibel dengan Node:
//! `{ "<date>": { "<user>": { total, prompt, completion } } }`.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use changli_app::ports::repositories::UsageRepository;
use changli_domain::{ParticipantId, TokenUsage, UsageRecord};
use std::sync::Arc;
use tokio::sync::Mutex;

type UsageMap = std::collections::BTreeMap<String, std::collections::BTreeMap<String, UsageRecord>>;

pub struct JsonUsageRepository {
    file: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl JsonUsageRepository {
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        Self {
            file: data_dir.as_ref().join("usage.json"),
            lock: Arc::new(Mutex::new(())),
        }
    }

    fn read(&self) -> UsageMap {
        std::fs::read_to_string(&self.file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }
}

#[async_trait]
impl UsageRepository for JsonUsageRepository {
    async fn log(&self, user: &ParticipantId, usage: TokenUsage) -> anyhow::Result<()> {
        let _guard = self.lock.lock().await;
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();

        let mut data = self.read();
        let entry = data
            .entry(today)
            .or_default()
            .entry(user.as_str().to_string())
            .or_default();
        entry.accumulate(usage);

        let json = serde_json::to_string_pretty(&data)?;
        tokio::fs::write(&self.file, json).await?;
        Ok(())
    }
}
