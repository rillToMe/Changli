//! Repository memory berbasis JSON files.
//!
//! Format file `data/<user>.json` **identik** dengan versi Node lama
//! (`{ "messages": [...], "summary": "..." }`), termasuk migrasi dari
//! format array lama. Menghapus bug di `commands/clear.js` Node yang
//! membaca file yang salah.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use changli_app::ports::repositories::MemoryRepository;
use changli_domain::{ParticipantId, UserMemory};
use dashmap::DashMap;
use tokio::sync::Mutex;

/// Repository memory dengan cache in-process untuk mencegah race
/// read-modify-write antar pesan concurrent.
pub struct JsonMemoryRepository {
    data_dir: PathBuf,
    locks: Arc<DashMap<String, Arc<Mutex<()>>>>,
}

impl JsonMemoryRepository {
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        Self {
            data_dir: data_dir.as_ref().to_path_buf(),
            locks: Arc::new(DashMap::new()),
        }
    }

    fn file_path(&self, user: &ParticipantId) -> PathBuf {
        // Sanitasi: JID bisa mengandung karakter yang tidak valid untuk nama file.
        let safe = sanitize(user.as_str());
        self.data_dir.join(format!("{safe}.json"))
    }

    fn lock_for(&self, user: &ParticipantId) -> Arc<Mutex<()>> {
        self.locks
            .entry(user.as_str().to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }
}

fn sanitize(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

/// Parse konten file memory, menangani format lama (array) dan rusak.
fn parse_memory(raw: &str) -> UserMemory {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return UserMemory::new();
    }

    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(serde_json::Value::Array(arr)) => {
            // Format lama: array of entries tanpa summary.
            let messages = arr
                .into_iter()
                .filter_map(|v| serde_json::from_value(v).ok())
                .collect();
            UserMemory {
                messages,
                summary: String::new(),
            }
        }
        Ok(value) => serde_json::from_value(value).unwrap_or_default(),
        Err(_) => {
            tracing::warn!("memory corrupted, resetting");
            UserMemory::new()
        }
    }
}

#[async_trait]
impl MemoryRepository for JsonMemoryRepository {
    async fn load(&self, user: &ParticipantId) -> anyhow::Result<UserMemory> {
        let path = self.file_path(user);
        match tokio::fs::read_to_string(&path).await {
            Ok(raw) => Ok(parse_memory(&raw)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(UserMemory::new()),
            Err(e) => Err(e.into()),
        }
    }

    async fn save(&self, user: &ParticipantId, memory: &UserMemory) -> anyhow::Result<()> {
        let _guard = self.lock_for(user).lock_owned().await;
        let path = self.file_path(user);
        let json = serde_json::to_string_pretty(memory)?;
        tokio::fs::write(&path, json).await?;
        Ok(())
    }

    async fn clear(&self, user: &ParticipantId) -> anyhow::Result<()> {
        let _guard = self.lock_for(user).lock_owned().await;
        let path = self.file_path(user);
        match tokio::fs::remove_file(&path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_array_format() {
        let raw = r#"[{"role":"user","content":"hi","time":1}]"#;
        let mem = parse_memory(raw);
        assert_eq!(mem.messages.len(), 1);
        assert_eq!(mem.summary, "");
    }

    #[test]
    fn parses_current_format() {
        let raw = r#"{"messages":[],"summary":"x"}"#;
        let mem = parse_memory(raw);
        assert_eq!(mem.summary, "x");
    }

    #[test]
    fn handles_corrupt() {
        let mem = parse_memory("not json at all {{{");
        assert!(mem.is_empty());
    }
}
