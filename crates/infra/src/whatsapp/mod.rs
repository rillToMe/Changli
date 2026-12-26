//! Adapter WhatsApp (whatsapp-rust).

pub mod client;
mod delivery;
pub mod event;
mod inbox;
pub mod jid_util;
pub mod media;
pub mod messaging;
mod session;
mod typing;

pub use client::run;
pub use messaging::WhatsappMessaging;
