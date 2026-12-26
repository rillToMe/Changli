//! Konteks bersama dan tanya jawab per akun, dipisahkan menurut grup.

mod memory;

use std::collections::HashMap;
use std::sync::Arc;

use changli_domain::{ChatId, IncomingMessage};
use serde_json::Value;
use tokio::sync::Mutex;

use super::context::display_name;
use crate::context::{AccessPolicy, CommandContext};
use crate::ports::repositories::GroupMemoryRepository;
pub use memory::GroupMemory;
use memory::{Line, excerpt};

pub(crate) const LIMIT: usize = 50;
pub(crate) const HOURS: i64 = 6;
const TTL_MS: i64 = HOURS * 60 * 60_000;
const USER_CHARS: usize = 1_000;
const BOT_CHARS: usize = 3_000;

#[derive(Default)]
pub struct GroupContext {
    groups: Mutex<HashMap<ChatId, Arc<Mutex<State>>>>,
    repository: Option<Arc<dyn GroupMemoryRepository>>,
}

#[derive(Default)]
struct State {
    memory: Option<GroupMemory>,
    dirty: bool,
    generation: u64,
}

#[derive(PartialEq)]
pub(crate) struct GroupStats {
    pub recent: usize,
    pub exchanges: usize,
    pub highlights: usize,
}

/// Pertanyaan bisa sudah tergeser dari 50 pesan terbaru saat jawaban tiba.
/// Generasi berubah saat admin menghapus memori di tengah permintaan AI.
pub(crate) struct GroupTurn {
    pub context: Value,
    question: Line,
    generation: u64,
}

impl GroupContext {
    pub fn new(repository: Arc<dyn GroupMemoryRepository>) -> Self {
        Self {
            repository: Some(repository),
            ..Self::default()
        }
    }

    async fn group(&self, chat: &ChatId) -> Arc<Mutex<State>> {
        self.groups
            .lock()
            .await
            .entry(chat.clone())
            .or_default()
            .clone()
    }

    // Kunci hanya satu grup selama baca/ubah/tulis berkas lokal. Tidak ditahan
    // saat menunggu penyedia AI atau pengiriman balasan ke WhatsApp.
    async fn with_group<T>(
        &self,
        chat: &ChatId,
        now: i64,
        f: impl FnOnce(&mut GroupMemory, u64) -> (T, bool),
    ) -> anyhow::Result<T> {
        let group = self.group(chat).await;
        let mut state = group.lock().await;
        if state.memory.is_none() {
            // Jika gagal dibaca, jangan timpa riwayat di disk dengan grup kosong.
            state.memory = Some(match &self.repository {
                Some(repo) => repo.load(chat).await?,
                None => GroupMemory::default(),
            });
        }
        let State {
            memory,
            dirty,
            generation,
        } = &mut *state;
        let memory = memory.as_mut().expect("memori sudah dimuat");
        *dirty |= memory.prune(now);
        let (result, changed) = f(memory, *generation);
        *dirty |= changed;
        if *dirty && let Some(repo) = &self.repository {
            let saved = if memory.is_empty() {
                repo.clear(chat).await
            } else {
                repo.save(chat, memory).await
            };
            match saved {
                Ok(()) => *dirty = false,
                Err(err) => tracing::warn!("Konteks grup masih di RAM, akan dicoba lagi: {err}"),
            }
        }
        Ok(result)
    }

    /// Pesan biasa tidak melewati middleware akses. Periksa izin sebelum menyimpan.
    pub(crate) async fn observe(&self, msg: &IncomingMessage, access: &AccessPolicy, now: i64) {
        if msg.from_me
            || msg.content.view_once
            || !access.group_context_enabled(&msg.chat)
            || msg.timestamp_ms <= now - TTL_MS
        {
            return;
        }
        let Some(text) = msg.content.effective_text() else {
            return;
        };
        let line = Line {
            id: msg.id.clone(),
            sent: msg.timestamp_ms.min(now),
            speaker: Some(access.account_key(&msg.sender, &msg.sender_aliases)),
            name: msg.sender_name.as_deref().and_then(display_name),
            text: excerpt(text, USER_CHARS),
            reply_to: msg.content.quoted_message_id.clone(),
        };
        if let Err(err) = self
            .with_group(&msg.chat, now, |memory, _| ((), memory.insert(line)))
            .await
        {
            tracing::warn!("Gagal memuat konteks grup: {err}");
        }
    }

    /// Setelah deduplikasi, ambil konteks sebelum menambahkan pertanyaan terbaru.
    pub(crate) async fn begin_turn(&self, ctx: &CommandContext) -> Option<GroupTurn> {
        let now = ctx.services.clock.now_millis();
        if ctx.view_once
            || !ctx.services.access.group_context_enabled(&ctx.chat)
            || ctx.timestamp_ms <= now - TTL_MS
        {
            return None;
        }
        let sender = ctx.account_key();
        let question = Line {
            id: ctx.message_id.clone(),
            sent: ctx.timestamp_ms.min(now),
            speaker: Some(sender.clone()),
            name: ctx.sender_name.as_deref().and_then(display_name),
            text: excerpt(&ctx.prompt, USER_CHARS),
            reply_to: ctx.quoted_message_id.clone(),
        };
        self.with_group(&ctx.chat, now, |memory, generation| {
            let context = memory.snapshot(&sender, question.sent, question.reply_to.as_deref());
            let changed = memory.insert(question.clone());
            (
                GroupTurn {
                    context,
                    question,
                    generation,
                },
                changed,
            )
        })
        .await
        .inspect_err(|err| tracing::warn!("AI berjalan tanpa konteks grup: {err}"))
        .ok()
    }

    pub(crate) async fn record_reply(
        &self,
        ctx: &CommandContext,
        turn: GroupTurn,
        id: String,
        text: &str,
    ) {
        let now = ctx.services.clock.now_millis();
        let result = self
            .with_group(&ctx.chat, now, |memory, generation| {
                if turn.generation != generation || turn.question.sent <= now - TTL_MS {
                    return ((), false);
                }
                let reply = Line {
                    id,
                    sent: now,
                    speaker: None,
                    name: Some("Changli".into()),
                    text: excerpt(text, BOT_CHARS),
                    reply_to: Some(turn.question.id.clone()),
                };
                ((), memory.complete(turn.question, reply))
            })
            .await;
        if let Err(err) = result {
            tracing::warn!("Gagal mencatat balasan grup: {err}");
        }
    }

    pub(crate) async fn stats(&self, chat: &ChatId, now: i64) -> anyhow::Result<GroupStats> {
        self.with_group(chat, now, |memory, _| (memory.stats(), false))
            .await
    }

    /// Bersihkan juga grup yang sedang sepi, tanpa menunggu pesan berikutnya.
    pub async fn expire(&self, chat: &ChatId, now: i64) -> anyhow::Result<()> {
        self.with_group(chat, now, |_, _| ((), false)).await
    }

    pub(crate) async fn clear(&self, chat: &ChatId) -> anyhow::Result<()> {
        let group = self.group(chat).await;
        let mut state = group.lock().await;
        state.generation += 1;
        state.memory = Some(GroupMemory::default());
        state.dirty = true;
        if let Some(repo) = &self.repository {
            repo.clear(chat).await?;
        }
        state.dirty = false;
        Ok(())
    }
}
