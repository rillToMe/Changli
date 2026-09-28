//! Registry command — pengganti auto-loader `fs.readdirSync` di Node.
//!
//! Di Rust dynamic require tidak idiomatik, jadi command didaftarkan statis.
//! Menambah command = tambah satu entri di `build_all()`.

use std::collections::HashMap;
use std::sync::OnceLock;

use changli_domain::CommandMeta;

use super::traits::Command;
use super::{
    clear::ClearCommand, help::HelpCommand, memory::MemoryCommand, owner::OwnerCommand,
    ping::PingCommand, remind::RemindCommand, yt_ts::YtTsCommand,
};

/// Bangun seluruh command yang tersedia.
pub fn build_all() -> Vec<Box<dyn Command>> {
    vec![
        Box::new(PingCommand),
        Box::new(HelpCommand),
        Box::new(MemoryCommand),
        Box::new(ClearCommand),
        Box::new(RemindCommand),
        Box::new(YtTsCommand),
        Box::new(OwnerCommand),
    ]
}

static REGISTRY: OnceLock<HashMap<&'static str, Box<dyn Command>>> = OnceLock::new();

fn registry() -> &'static HashMap<&'static str, Box<dyn Command>> {
    REGISTRY.get_or_init(|| {
        let mut map = HashMap::new();
        for cmd in build_all() {
            let name = cmd.meta().name;
            map.insert(name, cmd);
        }
        map
    })
}

/// Cari command berdasarkan nama.
pub fn find(name: &str) -> Option<&'static dyn Command> {
    registry().get(name).map(|c| c.as_ref())
}

/// Semua metadata command (untuk `.ai help`).
pub fn all_metas() -> Vec<CommandMeta> {
    let mut metas: Vec<CommandMeta> = registry().values().map(|c| c.meta()).collect();
    metas.sort_by(|a, b| a.name.cmp(b.name));
    metas
}
