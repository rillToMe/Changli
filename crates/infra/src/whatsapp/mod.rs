//! Adapter WhatsApp (whatsapp-rust).

pub mod client;
pub mod event;
pub mod jid_util;
pub mod media;
pub mod messaging;
mod session;

pub use client::run;
pub use media::MediaCache;
pub use messaging::WhatsappMessaging;
