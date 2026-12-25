//! Context builder — menyusun prompt untuk chat completion.
//!
//! Menggantikan `contextBuilder.js`. Murni: menerima memory + waktu,
//! mengembalikan daftar `ChatMessage`.

use changli_domain::{ChatMessage, MemoryEntry, Role, UserMemory};

use crate::ai::prompt::{SYSTEM_PROMPT, WHATSAPP_FORMAT};

/// Batas memory yang diambil (sama dengan `MAX_MEMORY` di Node).
pub const MAX_MEMORY: usize = 8;
/// TTL memory: 24 jam.
pub const MEMORY_TTL_MS: i64 = 24 * 60 * 60 * 1000;

/// Ambil memory terbaru yang masih dalam TTL.
pub fn recent_memory(memory: &UserMemory, now: i64) -> Vec<MemoryEntry> {
    let mut filtered: Vec<MemoryEntry> = memory
        .messages
        .iter()
        .filter(|m| now - m.time < MEMORY_TTL_MS)
        .cloned()
        .collect();

    if filtered.len() > MAX_MEMORY {
        filtered = filtered.split_off(filtered.len() - MAX_MEMORY);
    }
    filtered
}

fn role_of(role: Role) -> changli_domain::ChatRole {
    match role {
        Role::User => changli_domain::ChatRole::User,
        Role::Assistant => changli_domain::ChatRole::Assistant,
        Role::System => changli_domain::ChatRole::System,
    }
}

/// Bangun daftar pesan untuk provider AI.
///
/// Urutan: system prompt (+ waktu) → ringkasan (opsional) → history → prompt baru.
pub fn build_context(memory: &UserMemory, prompt: &str, now: i64, now_human: &str) -> Vec<ChatMessage> {
    let mut messages = vec![ChatMessage::system(format!(
        "{SYSTEM_PROMPT}\n\n{WHATSAPP_FORMAT}\n\nWaktu sekarang: {now_human}\n\n\
         Ingat: jawab pertanyaan fakta secara langsung dan benar. \
         Persona hanya soal gaya bicara, bukan isi jawaban."
    ))];

    if !memory.summary.trim().is_empty() {
        messages.push(ChatMessage::system(format!(
            "Ringkasan percakapan sebelumnya:\n{}",
            memory.summary
        )));
    }

    for entry in recent_memory(memory, now) {
        messages.push(ChatMessage {
            role: role_of(entry.role),
            content: entry.content,
        });
    }

    messages.push(ChatMessage::user(prompt));
    messages
}

#[cfg(test)]
mod tests {
    use super::*;
    use changli_domain::{MemoryEntry, Role};

    fn entry(role: Role, content: &str, time: i64) -> MemoryEntry {
        MemoryEntry { role, content: content.to_string(), time }
    }

    #[test]
    fn builds_minimal_context() {
        let mem = UserMemory::new();
        let ctx = build_context(&mem, "hai", 0, "now");
        assert_eq!(ctx.len(), 2);
        assert_eq!(ctx[0].role, changli_domain::ChatRole::System);
        assert_eq!(ctx[1].content, "hai");
    }

    #[test]
    fn includes_summary_when_present() {
        let mut mem = UserMemory::new();
        mem.summary = "ringkasan".to_string();
        let ctx = build_context(&mem, "hai", 0, "now");
        assert!(ctx.iter().any(|m| m.content.contains("ringkasan")));
    }

    #[test]
    fn filters_expired_memory() {
        let mut mem = UserMemory::new();
        mem.messages.push(entry(Role::User, "lama", 0));
        let ctx = build_context(&mem, "hai", MEMORY_TTL_MS + 1, "now");
        // system + prompt saja (memory lama kedaluwarsa)
        assert_eq!(ctx.len(), 2);
    }

    #[test]
    fn caps_to_max_memory() {
        let mut mem = UserMemory::new();
        for i in 0..20 {
            mem.messages.push(entry(Role::User, &format!("m{i}"), 100));
        }
        let ctx = build_context(&mem, "hai", 200, "now");
        // system + MAX_MEMORY + prompt
        assert_eq!(ctx.len(), 1 + MAX_MEMORY + 1);
    }
}
