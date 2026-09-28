//! Utilitas konversi JID WhatsApp ↔ tipe domain.

use changli_domain::{ChatId, ParticipantId};
use whatsapp_rust::Jid;

/// Konversi `Jid` adapter → `ChatId` domain (bentuk string penuh).
pub fn to_chat_id(jid: &Jid) -> ChatId {
    ChatId::new(jid.to_string())
}

/// Konversi `Jid` adapter → `ParticipantId` domain.
pub fn to_participant_id(jid: &Jid) -> ParticipantId {
    ParticipantId::new(jid.to_string())
}

/// Bentuk LID kanonik (`user@lid`) dari user-part.
pub fn lid_form(user: &str) -> String {
    Jid::lid(user).to_string()
}

/// Bentuk PN kanonik (`user@s.whatsapp.net`) dari user-part.
pub fn pn_form(user: &str) -> String {
    Jid::pn(user).to_string()
}

/// Parse `ChatId` domain → `Jid` adapter.
pub fn to_jid(chat: &ChatId) -> anyhow::Result<Jid> {
    chat.as_str()
        .parse()
        .map_err(|e| anyhow::anyhow!("invalid jid '{}': {e}", chat.as_str()))
}

/// Parse `ParticipantId` domain → `Jid` adapter.
pub fn to_participant_jid(participant: &ParticipantId) -> anyhow::Result<Jid> {
    participant
        .as_str()
        .parse()
        .map_err(|e| anyhow::anyhow!("invalid jid '{}': {e}", participant.as_str()))
}
