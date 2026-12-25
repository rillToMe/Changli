//! Satu indikator WhatsApp per chat, meski beberapa orang bertanya bersamaan.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use changli_app::ports::messaging::TypingGuard;
use tokio::sync::watch;
use tokio::time::timeout;
use whatsapp_rust::{ChatStateError, ChatStateType, Jid};

const REFRESH: Duration = Duration::from_secs(4);
const SEND_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Default)]
pub(super) struct TypingIndicators {
    chats: Arc<Mutex<HashMap<Jid, watch::Sender<usize>>>>,
}

impl TypingIndicators {
    pub(super) fn start<Fut>(
        &self,
        chat: Jid,
        send: impl Fn(Jid, ChatStateType) -> Fut + Send + 'static,
    ) -> TypingGuard
    where
        Fut: Future<Output = Result<(), ChatStateError>> + Send + 'static,
    {
        let mut chats = self.chats.lock().unwrap_or_else(|err| err.into_inner());
        let active = chats.entry(chat.clone()).or_insert_with(|| {
            let (tx, rx) = watch::channel(0);
            tokio::spawn(self.clone().run(chat, rx, send));
            tx
        });
        active.send_if_modified(|count| {
            *count += 1;
            *count == 1
        });
        let active = active.clone();
        // Saat satu balasan terkirim, aktifkan lagi jika masih ada balasan lain.
        TypingGuard::new(move || active.send_modify(|count| *count -= 1))
    }

    async fn run<Fut>(
        self,
        chat: Jid,
        mut active: watch::Receiver<usize>,
        send: impl Fn(Jid, ChatStateType) -> Fut,
    ) where
        Fut: Future<Output = Result<(), ChatStateError>>,
    {
        let mut was_typing = false;
        // Tunggu permintaan pertama, lalu perbarui status selama AI bekerja.
        loop {
            if let Ok(Err(_)) = timeout(REFRESH, active.changed()).await {
                return;
            }
            let typing = *active.borrow_and_update() > 0;
            if typing || was_typing {
                let state = if typing {
                    ChatStateType::Composing
                } else {
                    ChatStateType::Paused
                };
                match timeout(SEND_TIMEOUT, send(chat.clone(), state)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(err)) => tracing::debug!(%err, "gagal mengirim status mengetik"),
                    Err(_) => tracing::debug!("pengiriman status mengetik melewati batas waktu"),
                }
            }
            was_typing = typing;
            if !typing {
                // Permintaan baru bisa masuk saat pengiriman Paused berlangsung.
                let mut chats = self.chats.lock().unwrap_or_else(|err| err.into_inner());
                if *active.borrow() == 0 {
                    chats.remove(&chat);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::ChatStateType::{Composing, Paused};

    type States = watch::Receiver<Option<ChatStateType>>;

    fn observe(indicators: &TypingIndicators, chat: &str) -> (TypingGuard, States) {
        let chat: Jid = chat.parse().unwrap();
        let (tx, rx) = watch::channel(None);
        let guard = indicators.start(chat.clone(), move |to, state| {
            assert_eq!(to, chat);
            tx.send(Some(state)).unwrap();
            std::future::ready(Ok(()))
        });
        (guard, rx)
    }

    async fn next(rx: &mut States) -> ChatStateType {
        timeout(REFRESH + Duration::from_secs(2), rx.changed())
            .await
            .expect("status tidak diperbarui")
            .expect("indikator berhenti terlalu cepat");
        rx.borrow_and_update().unwrap()
    }

    #[tokio::test]
    async fn typing_refreshes_until_the_answer_is_ready() {
        let indicators = TypingIndicators::default();
        let (guard, mut states) = observe(&indicators, "123@lid");
        assert_eq!(next(&mut states).await, Composing);
        assert_eq!(next(&mut states).await, Composing);
        drop(guard);
        assert_eq!(next(&mut states).await, Paused);
        assert!(indicators.chats.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn group_stays_active_until_last_reply_and_other_chats_are_independent() {
        let indicators = TypingIndicators::default();
        let (first, mut group) = observe(&indicators, "100@g.us");
        let (second, _) = observe(&indicators, "100@g.us");
        let (dm, mut private) = observe(&indicators, "123@lid");
        assert_eq!(next(&mut group).await, Composing);
        assert_eq!(next(&mut private).await, Composing);
        drop(first);
        drop(dm);
        assert_eq!(next(&mut group).await, Composing);
        assert_eq!(next(&mut private).await, Paused);
        drop(second);
        assert_eq!(next(&mut group).await, Paused);
        assert!(indicators.chats.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn failed_status_still_allows_cleanup() {
        let indicators = TypingIndicators::default();
        let (tx, mut states) = watch::channel(None);
        let guard = indicators.start("123@lid".parse().unwrap(), move |_, state| {
            tx.send(Some(state)).unwrap();
            std::future::ready(Err(whatsapp_rust::ClientError::NotConnected.into()))
        });
        assert_eq!(next(&mut states).await, Composing);
        drop(guard);
        assert_eq!(next(&mut states).await, Paused);
        assert!(indicators.chats.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn cancellation_before_first_poll_sends_no_late_indicator() {
        let indicators = TypingIndicators::default();
        let (guard, mut states) = observe(&indicators, "123@lid");
        drop(guard);
        assert!(
            timeout(Duration::from_secs(1), states.changed())
                .await
                .unwrap()
                .is_err()
        );
        assert!(indicators.chats.lock().unwrap().is_empty());
    }
}
