//! # changli-app
//!
//! Layer use-case (Clean Architecture). Bergantung **hanya** pada
//! `changli-domain`. Mendefinisikan *ports* (trait) yang diimplementasikan
//! oleh `changli-infra`, serta use-case, middleware, command, dan router.
//!
//! Crate ini tidak boleh tahu tentang WhatsApp, HTTP, atau JSON.

pub mod ai;
pub mod cooldown;
pub mod commands;
pub mod context;
pub mod key_rotation;
pub mod middleware;
pub mod ports;
pub mod process_message;
pub mod router;

pub use context::{AccessPolicy, CommandContext, Services};
pub use process_message::process_message;
