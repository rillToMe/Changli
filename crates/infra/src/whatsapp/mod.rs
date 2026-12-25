//! Adapter WhatsApp (whatsapp-rust).

pub mod client;
pub mod event;
mod inbox;
pub mod jid_util;
pub mod media;
pub mod messaging;
mod session;
mod typing;

pub use client::run;
pub use media::MediaCache;
pub use messaging::WhatsappMessaging;
