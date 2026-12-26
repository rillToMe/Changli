//! Satu berkas konteks per grup. GroupContext mengurutkan operasi untuk grup yang sama.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::Result;
use async_trait::async_trait;
use changli_app::ai::group::GroupMemory;
use changli_app::ports::repositories::GroupMemoryRepository;
use changli_domain::ChatId;
use tokio::fs;

pub struct JsonGroupRepository {
    dir: PathBuf,
}

impl JsonGroupRepository {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self {
            dir: dir.as_ref().to_path_buf(),
        }
    }

    /// Cari grup yang perlu diperiksa masa simpan konteksnya saat bot mulai.
    pub async fn stored_groups(&self) -> Result<Vec<ChatId>> {
        let mut entries = match fs::read_dir(&self.dir).await {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err.into()),
        };
        let mut groups = HashSet::new();
        while let Some(entry) = entries.next_entry().await? {
            let name = entry.file_name();
            if let Some((id, "json" | "tmp")) = name.to_str().and_then(|name| name.rsplit_once('.'))
                && valid_id(id)
                && entry.file_type().await?.is_file()
            {
                groups.insert(ChatId::new(format!("{id}@g.us")));
            }
        }
        Ok(groups.into_iter().collect())
    }

    fn path(&self, chat: &ChatId) -> Result<PathBuf> {
        // Tolak ID tidak valid agar dua grup tidak berbagi nama berkas setelah sanitasi.
        let Some(id) = chat.as_str().strip_suffix("@g.us") else {
            anyhow::bail!("Konteks grup hanya tersedia untuk grup WhatsApp");
        };
        if !valid_id(id) {
            anyhow::bail!("ID grup tidak valid");
        }
        Ok(self.dir.join(format!("{id}.json")))
    }
}

fn valid_id(id: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    match id.split_once('-') {
        Some((owner, timestamp)) => digits(owner) && digits(timestamp),
        None => digits(id),
    }
}

async fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path).await {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[async_trait]
impl GroupMemoryRepository for JsonGroupRepository {
    async fn load(&self, chat: &ChatId) -> Result<GroupMemory> {
        let path = self.path(chat)?;
        // Saat pertama kali dimuat, kunci grup sudah dipegang. Berkas sementara
        // hanya mungkin berasal dari penulisan yang terputus sebelum rename.
        remove_if_present(&path.with_extension("tmp")).await?;
        match fs::read(path).await {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| anyhow::anyhow!("Format berkas konteks grup tidak valid")),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(GroupMemory::default()),
            Err(err) => Err(err.into()),
        }
    }

    async fn save(&self, chat: &ChatId, memory: &GroupMemory) -> Result<()> {
        let path = self.path(chat)?;
        let temp = path.with_extension("tmp");
        let bytes = serde_json::to_vec(memory)?;
        fs::create_dir_all(&self.dir).await?;
        // Ganti berkas lama hanya setelah semua data baru selesai ditulis.
        let result = async {
            fs::write(&temp, bytes).await?;
            fs::rename(&temp, &path).await
        }
        .await;
        if result.is_err() {
            let _ = remove_if_present(&temp).await;
        }
        result.map_err(Into::into)
    }

    async fn clear(&self, chat: &ChatId) -> Result<()> {
        let path = self.path(chat)?;
        remove_if_present(&path).await?;
        remove_if_present(&path.with_extension("tmp")).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_group_ids_can_name_context_files() {
        let repo = JsonGroupRepository::new("groups");
        for raw in ["@g.us", "12@lid", "../12@g.us", r"..\12@g.us", "1:2@g.us"] {
            assert!(repo.path(&ChatId::new(raw)).is_err());
        }
        assert_ne!(
            repo.path(&ChatId::new("12-34@g.us")).unwrap(),
            repo.path(&ChatId::new("1234@g.us")).unwrap()
        );
    }

    #[tokio::test]
    async fn interrupted_write_does_not_replace_snapshot_and_clear_removes_both() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("changli-snapshot-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let repo = JsonGroupRepository::new(&dir);
        let chat = ChatId::new("123@g.us");
        let path = repo.path(&chat)?;
        assert!(repo.stored_groups().await?.is_empty());
        let memory = repo.load(&chat).await?;
        repo.save(&chat, &memory).await?;
        fs::write(path.with_extension("tmp"), "{").await?;
        fs::write(dir.join("usage.json"), "{}").await?;
        std::fs::create_dir(dir.join("456.json"))?;
        assert_eq!(repo.stored_groups().await?, std::slice::from_ref(&chat));
        repo.load(&chat).await?;
        assert!(!path.with_extension("tmp").exists());
        fs::write(&path, "{").await?;
        assert!(repo.load(&chat).await.is_err());
        repo.clear(&chat).await?;
        repo.clear(&chat).await?;
        fs::write(path.with_extension("tmp"), "{").await?;
        assert_eq!(repo.stored_groups().await?, std::slice::from_ref(&chat));
        repo.load(&chat).await?;
        assert!(repo.stored_groups().await?.is_empty());
        fs::remove_file(dir.join("usage.json")).await?;
        std::fs::remove_dir(dir.join("456.json"))?;
        std::fs::remove_dir(dir)?;
        assert!(repo.stored_groups().await?.is_empty());
        Ok(())
    }
}
