//! Saring antrean WhatsApp sebelum pesan mencapai command, memori, atau AI.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use whatsapp_rust::prelude::*;

// Batasi memori pada proses yang hidup terus dan sering reconnect.
const MAX_TRACKED: usize = 16_384;
type MessageKey = (String, String);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Backlog,
    LiveFailure,
}

#[derive(Default)]
struct Recoveries {
    origins: HashMap<MessageKey, Origin>,
    order: VecDeque<MessageKey>,
}

impl Recoveries {
    fn remember(&mut self, key: MessageKey, origin: Origin) {
        if let Some(previous) = self.origins.get_mut(&key) {
            // Kegagalan berikutnya dengan waktu baru tetap bagian dari antrean lama.
            if origin == Origin::Backlog {
                *previous = origin;
            }
            return;
        }
        self.origins.insert(key.clone(), origin);
        self.order.push_back(key);
        if self.order.len() > MAX_TRACKED
            && let Some(old) = self.order.pop_front()
        {
            self.origins.remove(&old);
        }
    }
}

#[derive(Clone)]
pub(super) struct LiveMessages {
    started_ms: i64,
    recoveries: Arc<Mutex<Recoveries>>,
}

impl LiveMessages {
    pub(super) fn new(started_ms: i64) -> Self {
        Self {
            started_ms,
            recoveries: Arc::default(),
        }
    }

    fn is_backlog(&self, info: &MessageInfo) -> bool {
        info.is_offline || info.timestamp.as_millis() < self.started_ms
    }

    fn key(info: &MessageInfo) -> MessageKey {
        // Saat dikirim ulang, waktu dan nomor perangkat pengirim bisa berubah.
        (info.source.chat.to_non_ad_string(), info.id.to_string())
    }

    fn remember(&self, info: &MessageInfo, origin: Origin) {
        if !info.id.is_empty() {
            self.recoveries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remember(Self::key(info), origin);
        }
    }

    pub(super) fn accepts(&self, info: &MessageInfo) -> bool {
        if self.is_backlog(info) || info.id.is_empty() {
            return false;
        }
        let key = Self::key(info);
        let recoveries = self.recoveries.lock().unwrap_or_else(|e| e.into_inner());
        match recoveries.origins.get(&key) {
            Some(Origin::Backlog) => false,
            Some(Origin::LiveFailure) => true,
            // PDO dari proses sebelumnya bisa datang tanpa waktu asli.
            None => info.unavailable_request_id.is_none(),
        }
    }
}

impl EventHandler for LiveMessages {
    fn interest(&self) -> EventInterest {
        EventInterest::of(&[EventKind::UndecryptableMessage, EventKind::Messages])
    }

    fn handle_event(&self, event: Arc<Event>) {
        // Tandai ID secara sinkron. Callback async bisa kalah cepat dari resend.
        match event.as_ref() {
            Event::UndecryptableMessage(failure) => {
                let info = &failure.info;
                if self.is_backlog(info) {
                    self.remember(info, Origin::Backlog);
                } else {
                    self.remember(info, Origin::LiveFailure);
                    tracing::warn!(id = %info.id, "pesan WhatsApp belum bisa dibaca");
                }
            }
            Event::Messages(batch) => {
                for msg in batch {
                    if self.is_backlog(&msg.info) && !msg.info.source.is_from_me {
                        self.remember(&msg.info, Origin::Backlog);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::types::events::{
        CoreEventBus, DecryptFailMode, UnavailableType, UndecryptableMessage,
    };

    const START: i64 = 1_798_277_717_179;

    fn message(id: &str, sent_ms: i64, offline: bool) -> MessageInfo {
        let mut info = MessageInfo {
            id: id.to_owned().into(),
            timestamp: whatsapp_rust::time::from_millis(sent_ms).unwrap(),
            is_offline: offline,
            ..Default::default()
        };
        info.source.chat = "100@g.us".parse().unwrap();
        info.source.sender = "123:75@lid".parse().unwrap();
        info
    }

    fn failure(info: MessageInfo) -> Event {
        Event::UndecryptableMessage(
            UndecryptableMessage::builder()
                .info(Arc::new(info))
                .is_unavailable(false)
                .unavailable_type(UnavailableType::Unknown)
                .decrypt_fail_mode(DecryptFailMode::Show)
                .build(),
        )
    }

    #[test]
    fn rejects_history_even_when_whatsapp_marks_it_live() {
        let live = LiveMessages::new(START);
        assert!(!live.accepts(&message("old", 1_798_222_588_000, false)));
        assert!(!live.accepts(&message("offline", START + 1000, true)));
        assert!(!live.accepts(&message("unknown", 0, false)));
        assert!(live.accepts(&message("fresh", START + 1000, false)));
    }

    #[test]
    fn offline_failure_stays_blocked_after_retries_with_new_timestamps() {
        let live = LiveMessages::new(START);
        let bus = CoreEventBus::new();
        let _subscription = bus.subscribe_handler(Arc::new(live.clone()));
        bus.dispatch(failure(message("retry", START - 1000, true)));
        let mut retry = message("retry", START + 1000, false);
        retry.source.sender = "123@lid".parse().unwrap();
        assert!(!live.accepts(&retry));
        bus.dispatch(failure(retry.clone()));
        assert!(!live.accepts(&retry));
        retry.source.chat = "101@g.us".parse().unwrap();
        assert!(live.accepts(&retry));
        assert!(live.accepts(&message("new", START + 1000, false)));
    }

    #[test]
    fn recovered_messages_require_a_live_failure_in_this_session() {
        let live = LiveMessages::new(START);
        let mut recovered = message("photo", START + 1000, false);
        recovered.unavailable_request_id = Some("pdo".into());
        assert!(!live.accepts(&recovered));
        live.handle_event(Arc::new(failure(message("photo", START + 500, false))));
        assert!(live.accepts(&recovered));
        assert!(!LiveMessages::new(START + 750).accepts(&recovered));
    }

    #[test]
    fn replaying_offline_clear_with_fresh_timestamp_cannot_erase_memory() {
        let live = LiveMessages::new(START);
        let original = message("clear", START - 1000, true);
        let entry = InboundMessage::builder()
            .info(Arc::new(original.clone()))
            .message(Arc::new(wa::Message::text(".ai clear")))
            .build();
        let batch = MessageBatch::builder()
            .origin(BatchOrigin::OfflineDrain)
            .messages(vec![entry].into())
            .build();
        live.handle_event(Arc::new(Event::Messages(batch)));
        assert!(!live.accepts(&original));
        assert!(!live.accepts(&message("clear", START + 1000, false)));
        assert!(live.accepts(&message("new-clear", START + 1000, false)));
    }
}
