//! ID pesan bertahan setelah restart. Teks hanya dibandingkan sebentar di RAM.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use diesel::sql_types::{Integer, Text};
use diesel::{RunQueryDsl, sql_query};
use whatsapp_rust::prelude::SqliteStore;
use whatsapp_rust::store::error::StoreError;

const REPEAT_WINDOW: Duration = Duration::from_secs(8);

pub(super) struct Inbox {
    store: SqliteStore,
    hasher: RandomState,
    recent: Mutex<HashMap<u64, Instant>>,
}

impl Inbox {
    pub(super) fn new(store: SqliteStore) -> Self {
        Self {
            store,
            hasher: RandomState::new(),
            recent: Mutex::default(),
        }
    }

    pub(super) async fn claim(
        &self,
        chat: String,
        sender: String,
        id: &str,
        text: Option<&str>,
        quoted_message_id: Option<&str>,
    ) -> Result<bool> {
        let tag = text.map(|text| {
            self.hasher
                .hash_one((&chat, &sender, text, quoted_message_id))
        });
        if !id.is_empty() {
            let device = self.store.device_id();
            let id = id.to_owned();
            // INSERT atomik juga mencatat ID kedua bila teksnya berulang.
            let inserted = self
                .store
                .shared()
                .run(move |conn| {
                    let db_error = |e| StoreError::Database(Box::new(e));
                    sql_query("DELETE FROM changli_inbox WHERE seen_at <= unixepoch() - 86400")
                        .execute(conn)
                        .map_err(db_error)?;
                    sql_query(
                        "INSERT INTO changli_inbox (device_id, chat, sender, message_id, seen_at)
                         VALUES (?, ?, ?, ?, unixepoch()) ON CONFLICT DO NOTHING",
                    )
                    .bind::<Integer, _>(device)
                    .bind::<Text, _>(chat)
                    .bind::<Text, _>(sender)
                    .bind::<Text, _>(id)
                    .execute(conn)
                    .map_err(db_error)
                })
                .await
                .context("gagal mencatat ID pesan masuk")?;
            if inserted == 0 {
                return Ok(false);
            }
        }
        Ok(tag.is_none_or(|key| self.claim_text(key, Instant::now())))
    }

    fn claim_text(&self, key: u64, now: Instant) -> bool {
        let mut recent = self.recent.lock().unwrap_or_else(|err| err.into_inner());
        recent.retain(|_, seen| now.duration_since(*seen) < REPEAT_WINDOW);
        if recent.contains_key(&key) {
            return false;
        }
        recent.insert(key, now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whatsapp::session::{SessionStart, open_store};
    use changli_domain::{ChatId, ParticipantId};
    use whatsapp_rust::prelude::Bot;

    #[tokio::test]
    async fn concurrent_repeats_are_claimed_once_even_across_devices() -> Result<()> {
        let path = "file:changli_inbox_race?mode=memory&cache=shared";
        let store = open_store(path, SessionStart::Resume).await?;
        let bot = Bot::builder().with_backend(store.clone()).build().await?;
        let messaging = crate::build_messaging(bot.client(), Default::default(), store);
        let chat = ChatId::new("100@g.us");
        let phone = ParticipantId::new("123@lid");
        let desktop = ParticipantId::new("123:75@lid");
        let text = Some("apakah kamu di siu");
        let (first, second) = tokio::join!(
            messaging.claim_incoming(&chat, &phone, "first", text, None),
            messaging.claim_incoming(&chat, &desktop, "second", text, None),
        );
        assert_ne!(first?, second?);

        // ID yang disaring karena isi sama juga tidak boleh diputar ulang.
        let reopened = open_store(path, SessionStart::Resume).await?;
        let restarted = crate::build_messaging(bot.client(), Default::default(), reopened);
        for id in ["first", "second"] {
            assert!(
                !restarted
                    .claim_incoming(&chat, &phone, id, None, None)
                    .await?
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn only_identical_text_from_same_chat_and_sender_is_blocked() -> Result<()> {
        let path = "file:changli_inbox_text?mode=memory&cache=shared";
        let inbox = Inbox::new(open_store(path, SessionStart::Resume).await?);
        let text = Some("halo");
        for (chat, sender, id, body, accepted) in [
            ("a", "me", "1", text, true),
            ("a", "me", "2", text, false),
            ("a", "me", "3", Some("pertanyaan lain"), true),
            ("b", "me", "1", text, true),
            ("a", "other", "1", text, true),
            ("a", "me", "4", None, true),
            ("a", "me", "5", None, true),
            ("a", "me", "4", None, false),
        ] {
            assert_eq!(
                inbox
                    .claim(chat.into(), sender.into(), id, body, None)
                    .await?,
                accepted,
                "{chat}/{sender}/{id}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn identical_questions_are_independent_per_quoted_message() -> Result<()> {
        let path = "file:changli_inbox_replies?mode=memory&cache=shared";
        let inbox = Inbox::new(open_store(path, SessionStart::Resume).await?);
        for (id, quote, expected) in [
            ("1", Some("a"), true),
            ("2", Some("a"), false),
            ("3", Some("b"), true),
            ("4", None, true),
        ] {
            let accepted = inbox
                .claim("chat".into(), "me".into(), id, Some("kenapa?"), quote)
                .await?;
            assert_eq!(accepted, expected, "{id}");
        }
        Ok(())
    }

    #[tokio::test]
    async fn expired_ids_are_pruned_and_sessions_are_independent() -> Result<()> {
        let path = "file:changli_inbox_retention?mode=memory&cache=shared";
        let store = open_store(path, SessionStart::Resume).await?;
        let old = Inbox::new(store.clone());
        let claim = || old.claim("chat".into(), "me".into(), "id", None, None);
        assert!(claim().await?);
        assert!(!claim().await?);

        let fresh = Inbox::new(SqliteStore::new_for_device(path, store.device_id() + 1).await?);
        assert!(
            fresh
                .claim("chat".into(), "me".into(), "id", None, None)
                .await?
        );
        store
            .shared()
            .run(|conn| {
                sql_query("UPDATE changli_inbox SET seen_at = unixepoch() - 86400")
                    .execute(conn)
                    .map_err(|e| StoreError::Database(Box::new(e)))
            })
            .await?;
        assert!(claim().await?);
        Ok(())
    }

    #[tokio::test]
    async fn repeats_do_not_extend_the_window() -> Result<()> {
        let path = "file:changli_inbox_window?mode=memory&cache=shared";
        let inbox = Inbox::new(open_store(path, SessionStart::Resume).await?);
        let start = Instant::now();
        assert!(inbox.claim_text(1, start));
        assert!(!inbox.claim_text(1, start + Duration::from_millis(3600)));
        assert!(inbox.claim_text(1, start + REPEAT_WINDOW));
        Ok(())
    }
}
