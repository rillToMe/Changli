//! Cooldown tracker in-memory (global + per-command).
//!
//! Menggantikan `utils/cooldown.js`. Menyimpan waktu "terakhir dipakai" per key.

use dashmap::DashMap;

/// Tracker cooldown berbasis map key → timestamp terakhir.
#[derive(Debug, Default)]
pub struct CooldownTracker {
    last_used: DashMap<String, i64>,
}

impl CooldownTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cek cooldown untuk `key`.
    ///
    /// - Jika belum pernah / sudah lewat: catat `now` dan kembalikan `0`.
    /// - Jika masih dalam durasi: kembalikan sisa milliseconds.
    pub fn check(&self, key: &str, duration_ms: u64, now: i64) -> u64 {
        if duration_ms == 0 {
            return 0;
        }

        match self.last_used.get(key) {
            Some(entry) => {
                let expiration = *entry + duration_ms as i64;
                if now < expiration {
                    (expiration - now) as u64
                } else {
                    drop(entry);
                    self.last_used.insert(key.to_string(), now);
                    0
                }
            }
            None => {
                self.last_used.insert(key.to_string(), now);
                0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_use_is_free() {
        let tracker = CooldownTracker::new();
        assert_eq!(tracker.check("u:global", 2000, 1000), 0);
    }

    #[test]
    fn second_use_within_window_is_blocked() {
        let tracker = CooldownTracker::new();
        tracker.check("u:global", 2000, 1000);
        let remaining = tracker.check("u:global", 2000, 2000);
        assert_eq!(remaining, 1000);
    }

    #[test]
    fn expires_after_window() {
        let tracker = CooldownTracker::new();
        tracker.check("u:global", 2000, 1000);
        assert_eq!(tracker.check("u:global", 2000, 4000), 0);
    }

    #[test]
    fn zero_duration_never_blocks() {
        let tracker = CooldownTracker::new();
        tracker.check("k", 0, 1000);
        assert_eq!(tracker.check("k", 0, 1001), 0);
    }
}
