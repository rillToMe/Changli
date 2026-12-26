//! Cooldown tracker in-memory (global + per-command).
//!
//! Menggantikan `utils/cooldown.js`. Menyimpan waktu "terakhir dipakai" per key.

use std::collections::HashMap;
use std::sync::Mutex;

use changli_domain::ParticipantId;
use dashmap::DashMap;

const SEARCH_GLOBAL_MS: i64 = 1_000;
const SEARCH_ACCOUNT_MS: i64 = 8_000;

/// Tracker cooldown berbasis map key → timestamp terakhir.
#[derive(Debug, Default)]
pub struct CooldownTracker {
    last_used: DashMap<String, i64>,
    searches: Mutex<HashMap<ParticipantId, i64>>,
}

impl CooldownTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Periksa dan pesan kuota global serta akun dalam satu operasi.
    /// Hasil nol berarti boleh mencari. Penolakan tidak memperpanjang jeda.
    pub(crate) fn check_search(&self, account: ParticipantId, now: i64) -> u64 {
        let mut searches = self.searches.lock().unwrap_or_else(|err| err.into_inner());
        // Batas global membuat riwayat delapan detik ini berisi paling banyak delapan akun.
        searches.retain(|_, last| last.saturating_add(SEARCH_ACCOUNT_MS) > now);
        let next = searches
            .iter()
            .map(|(id, last)| {
                let delay = if id == &account {
                    SEARCH_ACCOUNT_MS
                } else {
                    SEARCH_GLOBAL_MS
                };
                last.saturating_add(delay)
            })
            .max();
        if let Some(until) = next
            && until > now
        {
            return until.abs_diff(now);
        }
        searches.insert(account, now);
        0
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

    #[test]
    fn rejected_searches_do_not_reserve_either_slot() {
        let tracker = CooldownTracker::new();
        let a = ParticipantId::new("111@lid");
        let b = ParticipantId::new("222@lid");
        assert_eq!(tracker.check_search(a.clone(), 0), 0);
        assert_eq!(tracker.check_search(b.clone(), 500), 500);
        assert_eq!(tracker.check_search(a.clone(), 999), 7_001);
        assert_eq!(tracker.check_search(b, 1_000), 0);
        assert_eq!(tracker.check_search(a.clone(), 7_999), 1);
        assert_eq!(tracker.check_search(a, 8_000), 0);
        assert_eq!(
            tracker.check_search(ParticipantId::new("333@lid"), 16_000),
            0
        );
        assert_eq!(tracker.searches.lock().unwrap().len(), 1);
    }

    #[test]
    fn only_one_concurrent_search_is_admitted() {
        let tracker = CooldownTracker::new();
        let barrier = std::sync::Barrier::new(2);
        let attempt = |id: &str| {
            barrier.wait();
            tracker.check_search(ParticipantId::new(id), 1_000)
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(|| attempt("111@lid"));
            let second = attempt("222@lid");
            let mut waits = [first.join().unwrap(), second];
            waits.sort_unstable();
            assert_eq!(waits, [0, 1_000]);
        });
    }
}
