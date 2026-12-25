//! Konteks eksekusi command — kumpulan port + data pesan.
//!
//! Di-inject ke setiap command & middleware. Semua dependency berbentuk
//! trait object (`Arc<dyn ...>`) sehingga app layer tetap tidak tahu
//! implementasi konkretnya.

use std::sync::Arc;

use changli_domain::{ChatId, ParticipantId, QuotedImage};

use crate::cooldown::CooldownTracker;
use crate::ports::{
    ai::{ChatProvider, VisionProvider},
    clock::Clock,
    messaging::MessagingPort,
    repositories::{MemoryRepository, UsageRepository},
    transcript::TranscriptSource,
};

/// Kebijakan akses dari konfigurasi (admin & grup yang diizinkan).
///
/// Ini memperbaiki bug di `handler.js` versi Node: pengecekan admin/grup
/// ada *setelah* `runMiddlewares` sehingga praktis dead code. Di sini
/// kebijakan dipakai oleh `AccessMiddleware` sebelum dispatch.
#[derive(Debug, Clone, Default)]
pub struct AccessPolicy {
    /// Identitas admin dari konfigurasi (`ADMIN_LID`). Boleh berbentuk LID
    /// (`…@lid`) maupun PN (`…@s.whatsapp.net`) — pencocokan dilakukan
    /// terhadap semua bentuk identitas pengirim, bukan hanya string mentah.
    pub admin_id: Option<String>,
    /// Daftar ID grup dari `ALLOWED_GROUP`, dipisahkan dengan koma.
    pub allowed_group: Option<String>,
    /// Alias prefix yang dikenali, mis. `[".ai", ".changli", ".ch"]`.
    pub aliases: Vec<String>,
}

impl AccessPolicy {
    /// Cek apakah pengirim adalah admin.
    ///
    /// WhatsApp bisa mengalamatkan pengirim sebagai LID sementara `ADMIN_LID`
    /// ditulis sebagai PN (atau sebaliknya). Karena itu kita mencocokkan
    /// `sender` **dan** semua alias identitasnya (`aliases`) terhadap admin,
    /// dengan normalisasi ringan (huruf kecil, buang sufiks device).
    pub fn is_admin(&self, sender: &str, aliases: &[ParticipantId]) -> bool {
        let Some(admin) = self.admin_id.as_deref() else {
            return false;
        };
        let admin = normalize_identity(admin);
        std::iter::once(sender)
            .chain(aliases.iter().map(ParticipantId::as_str))
            .any(|candidate| normalize_identity(candidate) == admin)
    }

    pub fn is_allowed_group(&self, chat: &str) -> bool {
        self.allowed_group.as_deref().is_some_and(|groups| {
            groups
                .split(',')
                .map(str::trim)
                .any(|id| !id.is_empty() && id == chat)
        })
    }
}

/// Normalisasi identitas JID untuk perbandingan: huruf kecil, buang sufiks
/// device (`user:3@server` → `user@server`). Bentuk `user@server` dipertahankan
/// karena keluarga server (LID vs PN) membedakan dua ruang identitas yang
/// berbeda; penyetaraan antar-keluarga dilakukan lewat alias, bukan di sini.
fn normalize_identity(raw: &str) -> String {
    let raw = raw.trim().to_ascii_lowercase();
    match raw.split_once('@') {
        Some((user, server)) => {
            let user = user.split(':').next().unwrap_or(user);
            format!("{user}@{server}")
        }
        None => raw,
    }
}

/// Kumpulan port yang dibutuhkan use-case.
///
/// `chat`, `summarizer`, dan `vision` bisa jadi adapter yang sama di belakang
/// layar (satu gateway OpenAI-compatible), tapi tetap dipisah di sini karena
/// perannya berbeda dan memakai model yang berbeda.
#[derive(Clone)]
pub struct Services {
    pub messaging: Arc<dyn MessagingPort>,
    pub chat: Arc<dyn ChatProvider>,
    pub summarizer: Arc<dyn ChatProvider>,
    pub vision: Arc<dyn VisionProvider>,
    pub memory: Arc<dyn MemoryRepository>,
    pub usage: Arc<dyn UsageRepository>,
    pub transcript: Arc<dyn TranscriptSource>,
    pub clock: Arc<dyn Clock>,
    pub cooldowns: Arc<CooldownTracker>,
    pub access: Arc<AccessPolicy>,
}

/// Data runtime satu pesan yang sedang diproses.
#[derive(Clone)]
pub struct CommandContext {
    pub services: Services,
    pub prefix: String,
    pub chat: ChatId,
    pub sender: ParticipantId,
    /// Bentuk identitas lain dari pengirim (LID ↔ PN), diisi adapter.
    pub sender_aliases: Vec<ParticipantId>,
    pub message_id: String,
    pub command_name: Option<String>,
    pub args: Vec<String>,
    pub prompt: String,
    pub quoted_message_id: Option<String>,
    pub quoted_text: Option<String>,
    pub has_image: bool,
    pub quoted_image: Option<QuotedImage>,
    pub is_admin: bool,
    pub is_group: bool,
}

impl CommandContext {
    pub fn is_group(&self) -> bool {
        self.is_group
    }

    pub fn is_admin(&self) -> bool {
        self.is_admin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aliases(items: &[&str]) -> Vec<ParticipantId> {
        items.iter().map(|s| ParticipantId::new(*s)).collect()
    }

    #[test]
    fn allowed_groups_match_full_ids_in_comma_separated_list() {
        let policy = AccessPolicy {
            allowed_group: Some(" 123-456@g.us,789@g.us, , 101@g.us,789@g.us, ".into()),
            ..Default::default()
        };
        for id in ["123-456@g.us", "789@g.us", "101@g.us"] {
            assert!(policy.is_allowed_group(id), "{id}");
        }
        for id in ["456@g.us", "1789@g.us", "999@g.us", ""] {
            assert!(!policy.is_allowed_group(id), "{id}");
        }
    }

    #[test]
    fn single_group_still_works_and_empty_list_denies_all_groups() {
        let mut policy = AccessPolicy::default();
        assert!(!policy.is_allowed_group("123@g.us"));
        policy.allowed_group = Some(" , , ".into());
        assert!(!policy.is_allowed_group("123@g.us"));
        policy.allowed_group = Some("123@g.us".into());
        assert!(policy.is_allowed_group("123@g.us"));
        assert!(!policy.is_allowed_group("456@g.us"));
    }

    #[test]
    fn admin_matches_sender_when_configured_as_pn_and_sender_is_lid() {
        // Kasus bug nyata: config PN, WhatsApp mengirim LID.
        let policy = AccessPolicy {
            admin_id: Some("6282286523626@s.whatsapp.net".into()),
            ..Default::default()
        };
        let sender = "13271499329544@lid";
        let alias = aliases(&["6282286523626@s.whatsapp.net"]);
        assert!(policy.is_admin(sender, &alias));
    }

    #[test]
    fn admin_matches_sender_when_configured_as_lid_and_sender_is_pn() {
        let policy = AccessPolicy {
            admin_id: Some("13271499329544@lid".into()),
            ..Default::default()
        };
        let sender = "6282286523626@s.whatsapp.net";
        let alias = aliases(&["13271499329544@lid"]);
        assert!(policy.is_admin(sender, &alias));
    }

    #[test]
    fn admin_matches_direct_sender_regardless_of_case() {
        let policy = AccessPolicy {
            admin_id: Some("6282286523626@s.whatsapp.net".into()),
            ..Default::default()
        };
        assert!(policy.is_admin("6282286523626@s.whatsapp.net", &[]));
    }

    #[test]
    fn admin_ignores_device_suffix() {
        let policy = AccessPolicy {
            admin_id: Some("6282286523626@s.whatsapp.net".into()),
            ..Default::default()
        };
        assert!(policy.is_admin("6282286523626:12@s.whatsapp.net", &[]));
    }

    #[test]
    fn non_admin_is_rejected_even_with_aliases() {
        let policy = AccessPolicy {
            admin_id: Some("6282286523626@s.whatsapp.net".into()),
            ..Default::default()
        };
        let sender = "99999999999999@lid";
        let alias = aliases(&["6280000000000@s.whatsapp.net"]);
        assert!(!policy.is_admin(sender, &alias));
    }

    #[test]
    fn no_admin_configured_rejects_everyone() {
        let policy = AccessPolicy::default();
        assert!(!policy.is_admin("6282286523626@s.whatsapp.net", &[]));
    }
}
