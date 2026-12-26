//! Ports — abstraksi yang dibutuhkan use-case layer dari dunia luar.
//!
//! Semua trait di sini adalah *interface* yang diimplementasikan oleh `infra`.
//! App layer hanya tahu kontrak ini, bukan implementasinya.

pub mod ai;
pub mod clock;
pub mod messaging;
pub mod repositories;
pub mod search;
pub mod transcript;
