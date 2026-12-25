//! Satu sesi aktif per SESSION_DB. Tiap pairing ulang mendapat ruang penyimpanan
//! sendiri agar kunci dan pesan sesi lama tidak dipakai oleh perangkat baru.

use anyhow::{Context, Result};
use diesel::{OptionalExtension, RunQueryDsl, sql_query};
use whatsapp_rust::prelude::SqliteStore;
use whatsapp_rust::store::error::StoreError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionStart {
    Resume,
    PairAgain,
}

#[derive(diesel::QueryableByName)]
struct ActiveDevice {
    #[diesel(sql_type = diesel::sql_types::Integer)]
    device_id: i32,
}

pub(super) async fn open_store(path: &str, start: SessionStart) -> Result<SqliteStore> {
    let store = SqliteStore::new(path)
        .await
        .context("gagal membuka SESSION_DB")?;
    let active = store
        .shared()
        .run(move |conn| {
            let db_error = |e| StoreError::Database(Box::new(e));
            sql_query(
                "CREATE TABLE IF NOT EXISTS changli_inbox (
                    device_id INTEGER NOT NULL,
                    chat TEXT NOT NULL,
                    sender TEXT NOT NULL,
                    message_id TEXT NOT NULL,
                    seen_at INTEGER NOT NULL,
                    PRIMARY KEY (device_id, chat, sender, message_id)
                )",
            )
            .execute(conn)
            .map_err(db_error)?;
            sql_query("CREATE INDEX IF NOT EXISTS changli_inbox_age ON changli_inbox(seen_at)")
                .execute(conn)
                .map_err(db_error)?;
            sql_query(
                "CREATE TABLE IF NOT EXISTS changli_session (
                    slot INTEGER PRIMARY KEY CHECK (slot = 1),
                    device_id INTEGER NOT NULL CHECK (device_id BETWEEN 1 AND 2147483647)
                )",
            )
            .execute(conn)
            .map_err(db_error)?;
            if start == SessionStart::PairAgain {
                // Bot::build membuat perangkat bila ID ini belum ada.
                sql_query(
                    "INSERT OR REPLACE INTO changli_session (slot, device_id)
                     SELECT 1, COALESCE(MAX(id), 0) + 1 FROM device",
                )
                .execute(conn)
                .map_err(db_error)?;
            }
            sql_query("SELECT device_id FROM changli_session WHERE slot = 1")
                .get_result::<ActiveDevice>(conn)
                .optional()
                .map_err(db_error)
        })
        .await
        .context("gagal memilih sesi WhatsApp")?;

    // Database lama memakai perangkat bawaan sampai logout pertama.
    match active {
        None => Ok(store),
        Some(active) => SqliteStore::new_for_device(path, active.device_id)
            .await
            .context("gagal membuka sesi WhatsApp"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::prelude::{Bot, Jid};

    #[tokio::test]
    async fn pairing_uses_a_fresh_device_and_restart_resumes_it() -> Result<()> {
        let path = "file:changli_pairing_test?mode=memory&cache=shared";
        // Simulasi database dari versi sebelum ada tabel changli_session.
        let legacy = SqliteStore::new(path).await?;
        let old_id = legacy.create_new_device().await?;
        let mut old = legacy.load_device_data_for_device(old_id).await?.unwrap();
        old.pn = Some(Jid::pn("15550100001"));
        legacy.save_device_data_for_device(old_id, &old).await?;
        let resumed = open_store(path, SessionStart::Resume).await?;
        assert_eq!(resumed.device_id(), old_id);

        let fresh = open_store(path, SessionStart::PairAgain).await?;
        let new_id = fresh.device_id();
        assert_ne!(new_id, old_id);
        let bot = Bot::builder().with_backend(fresh.clone()).build().await?;
        assert!(bot.client().pn().is_none());
        assert!(legacy.device_exists(old_id).await?);

        let mut paired = fresh.load_device_data_for_device(new_id).await?.unwrap();
        paired.pn = Some(Jid::pn("15550100002"));
        fresh.save_device_data_for_device(new_id, &paired).await?;
        let restarted = open_store(path, SessionStart::Resume).await?;
        let bot = Bot::builder().with_backend(restarted).build().await?;
        assert_eq!(bot.client().pn(), paired.pn);
        Ok(())
    }
}
