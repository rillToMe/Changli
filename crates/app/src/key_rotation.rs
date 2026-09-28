//! Kebijakan rotasi multi-API-key.
//!
//! Logika murni (tanpa I/O) yang dipakai bersama oleh semua provider:
//! gateway AI (xKiro) dan AssemblyAI. Ini menggantikan copy-paste
//! `getNextAvailableKey` di kode Node yang menyebabkan bug typo
//! `cooldownutils` pada klien Mistral.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Cooldown standar saat key kena rate-limit / invalid (60 detik).
pub const KEY_COOLDOWN_MS: i64 = 60_000;

/// Status HTTP yang memicu cooldown key.
pub fn should_rotate(status: u16) -> bool {
    matches!(status, 429 | 401 | 402 | 503)
}

#[derive(Debug)]
struct KeyEntry {
    key: String,
    cooldown_until: i64,
}

/// Pool key dengan rotasi round-robin + cooldown per key.
#[derive(Debug)]
pub struct KeyRotator {
    entries: Mutex<Vec<KeyEntry>>,
    pointer: AtomicUsize,
}

impl KeyRotator {
    /// Bangun rotator dari daftar key mentah. String kosong difilter.
    pub fn new(keys: impl IntoIterator<Item = String>) -> Self {
        let entries = keys
            .into_iter()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            .map(|key| KeyEntry { key, cooldown_until: 0 })
            .collect();
        Self {
            entries: Mutex::new(entries),
            pointer: AtomicUsize::new(0),
        }
    }

    /// Bangun dari string yang dipisah koma, dengan fallback single key.
    pub fn from_csv(csv: Option<&str>, fallback: Option<&str>) -> Self {
        let keys: Vec<String> = match csv {
            Some(s) if !s.trim().is_empty() => s.split(',').map(|k| k.to_string()).collect(),
            _ => fallback.map(|k| vec![k.to_string()]).unwrap_or_default(),
        };
        Self::new(keys)
    }

    pub fn len(&self) -> usize {
        self.entries.lock().expect("key pool lock").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Ambil key berikutnya yang tidak sedang cooldown, sekaligus maju pointer.
    /// Mengembalikan `None` jika semua key sedang cooldown atau pool kosong.
    pub fn next_available(&self, now: i64) -> Option<String> {
        let entries = self.entries.lock().expect("key pool lock");
        let len = entries.len();
        if len == 0 {
            return None;
        }

        let start = self.pointer.load(Ordering::Relaxed);
        for i in 0..len {
            let index = (start + i) % len;
            if entries[index].cooldown_until <= now {
                self.pointer.store((index + 1) % len, Ordering::Relaxed);
                return Some(entries[index].key.clone());
            }
        }
        None
    }

    /// Tandai sebuah key sedang cooldown selama `KEY_COOLDOWN_MS`.
    pub fn cooldown(&self, key: &str, now: i64) {
        let mut entries = self.entries.lock().expect("key pool lock");
        if let Some(entry) = entries.iter_mut().find(|e| e.key == key) {
            entry.cooldown_until = now + KEY_COOLDOWN_MS;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_round_robin() {
        let rot = KeyRotator::new(["a", "b", "c"].map(String::from));
        assert_eq!(rot.next_available(0).as_deref(), Some("a"));
        assert_eq!(rot.next_available(0).as_deref(), Some("b"));
        assert_eq!(rot.next_available(0).as_deref(), Some("c"));
        assert_eq!(rot.next_available(0).as_deref(), Some("a"));
    }

    #[test]
    fn skips_cooling_key() {
        let rot = KeyRotator::new(["a", "b"].map(String::from));
        assert_eq!(rot.next_available(0).as_deref(), Some("a"));
        rot.cooldown("a", 0);
        // a sedang cooldown, jadi harus lompat ke b.
        assert_eq!(rot.next_available(0).as_deref(), Some("b"));
        // Setelah cooldown habis, a kembali tersedia.
        assert_eq!(rot.next_available(KEY_COOLDOWN_MS).as_deref(), Some("a"));
    }

    #[test]
    fn returns_none_when_all_cooling() {
        let rot = KeyRotator::new(["a"].map(String::from));
        rot.cooldown("a", 0);
        assert!(rot.next_available(0).is_none());
    }

    #[test]
    fn csv_fallback() {
        let rot = KeyRotator::from_csv(None, Some("solo"));
        assert_eq!(rot.len(), 1);
        let rot = KeyRotator::from_csv(Some("x, y ,z"), None);
        assert_eq!(rot.len(), 3);
    }
}
