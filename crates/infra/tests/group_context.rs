//! Jalankan alur pesan lengkap tanpa koneksi ke WhatsApp, AI, atau data pengguna.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use async_trait::async_trait;
use changli_app::ai::group::GroupContext;
use changli_app::ports::{
    ai::{ChatProvider, VisionProvider},
    clock::Clock,
    messaging::{IncomingMessagePort, MessagingPort, SentMessage, TypingGuard},
    repositories::{MemoryRepository, UsageRepository},
    transcript::TranscriptSource,
};
use changli_app::{AccessPolicy, Services, process_message};
use changli_domain::{
    AiResponse, ChatId, ChatMessage, IncomingMessage, MessageContent, ParticipantId, TokenUsage,
    UserMemory, VideoId, VisionRequest,
};
use changli_infra::persistence::JsonGroupRepository;
use serde_json::Value;

const OWNER: &str = "15550001111@s.whatsapp.net";
const GROUP: &str = "100@g.us";
const OTHER: &str = "200@g.us";
const NOW: i64 = 1_798_300_000_000;
const FOLLOW_UP_MS: i64 = (34 * 60 + 27) * 1000;
const SIX_HOURS: i64 = 6 * 60 * 60_000;

fn message(id: &str, chat: &str, sender: &str, name: &str, text: &str) -> IncomingMessage {
    IncomingMessage {
        id: id.into(),
        timestamp_ms: NOW,
        chat: ChatId::new(chat),
        sender: ParticipantId::new(sender),
        sender_name: Some(name.into()),
        sender_aliases: vec![],
        from_me: false,
        content: MessageContent {
            text: Some(text.into()),
            ..Default::default()
        },
    }
}

#[tokio::test]
async fn only_invocations_send_context_and_only_from_the_same_group() -> Result<()> {
    let (services, bot) = fixture();
    let mut own = message("1", GROUP, "900@lid", "Changli", "pesan sendiri");
    own.from_me = true;
    let mut once = message("once", GROUP, OWNER, "Adit", "sekali lihat");
    once.content.view_once = true;
    for msg in [
        own,
        once,
        message("2", "300@g.us", OWNER, "Adit", ".ai grup terlarang"),
        message("3", OTHER, OWNER, "Adit", "rapat lain"),
        message("4", GROUP, "111@lid", "Afa", "Aku pilih Rust"),
        message("5", GROUP, "222@lid", "Radit", "Aku pilih C++"),
    ] {
        process_message(&msg, &services, bot.clone()).await?;
    }
    assert!(bot.prompts.lock().unwrap().is_empty());
    assert!(bot.replies.lock().unwrap().is_empty());

    let dm = message("6", OWNER, OWNER, "Adit", ".ai catatan rahasia");
    let mut question = message("7", GROUP, OWNER, "Adit", "Siapa yang benar?");
    question.content.mentions_bot = true;
    let mut followup = message("8", GROUP, "111@lid", "Afa", "Beri contoh");
    followup.content.replies_to_bot = true;
    for msg in [
        dm,
        question,
        followup,
        message("9", OTHER, OWNER, "Adit", ".ai Bahas rapat"),
    ] {
        process_message(&msg, &services, bot.clone()).await?;
    }
    let prompts = bot.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 4);
    assert!(!prompts[0].contains("Aku pilih"));
    for text in ["Afa", "Aku pilih Rust", "Radit", "Aku pilih C++"] {
        assert!(prompts[1].contains(text), "{text}");
    }
    for text in [
        "pesan sendiri",
        "sekali lihat",
        "grup terlarang",
        "rapat lain",
        "catatan rahasia",
        "balasan-1",
        OWNER,
        "111@lid",
    ] {
        assert!(!prompts[1].contains(text), "{text}");
    }
    assert_eq!(prompts[1].matches("Siapa yang benar?").count(), 1);
    assert!(prompts[2].contains("Siapa yang benar?"));
    assert!(prompts[2].contains("balasan-2"));
    assert!(prompts[3].contains("rapat lain"));
    assert!(!prompts[3].contains("Aku pilih"));
    assert!(!prompts[3].contains("Siapa yang benar?"));
    assert_eq!(bot.private.lock().unwrap().messages.len(), 2);
    Ok(())
}

#[tokio::test]
async fn excluded_group_still_answers_without_reading_other_messages() -> Result<()> {
    let (mut services, bot) = fixture();
    Arc::make_mut(&mut services.access).group_context_groups = Some(OTHER.into());
    for msg in [
        message("1", GROUP, "111@lid", "Afa", "percakapan biasa"),
        message("2", GROUP, OWNER, "Adit", ".ai apa kabar?"),
    ] {
        process_message(&msg, &services, bot.clone()).await?;
    }
    let prompts = bot.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert!(!prompts[0].contains("percakapan biasa"));
    assert!(bot.private.lock().unwrap().is_empty());
    Ok(())
}

#[tokio::test]
async fn same_name_is_not_the_same_member_and_quotes_refer_to_the_right_message() -> Result<()> {
    let (services, bot) = fixture();
    let first = message("a", GROUP, "111:75@lid", "Adit", "Aku mau jam dua");
    let mut second = message("b", GROUP, OWNER, "Adit", "Kalau jam tiga?");
    second.content.quoted_message_id = Some("a".into());
    let mut last = message(
        "c",
        GROUP,
        "111@lid",
        "Adit",
        ".ai Usul siapa yang lebih awal?",
    );
    last.content.quoted_message_id = Some("b".into());
    for msg in [first.clone(), first, second, last] {
        process_message(&msg, &services, bot.clone()).await?;
    }
    let data = bot.last_metadata();
    assert!(data["panggilan_pengirim"].is_null());
    let group = &data["konteks_grup"];
    let history = group["riwayat"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0]["anggota"], group["anggota_pengirim"]);
    assert_ne!(history[0]["anggota"], history[1]["anggota"]);
    assert_eq!(history[1]["balas_ke"], 1);
    assert_eq!(group["balas_ke"], 2);
    Ok(())
}

#[tokio::test]
async fn group_supplies_fifty_recent_excerpts_and_truncates_on_character_boundaries() -> Result<()>
{
    let (services, bot) = fixture();
    for i in 0..51 {
        let msg = message(
            &i.to_string(),
            GROUP,
            "111@lid",
            "Afa",
            &format!("item-{i:02}"),
        );
        process_message(&msg, &services, bot.clone()).await?;
    }
    let prompt = message("ask", GROUP, OWNER, "Adit", ".ai apa saja tadi?");
    process_message(&prompt, &services, bot.clone()).await?;
    let data = bot.last_metadata();
    let history = data["konteks_grup"]["riwayat"].as_array().unwrap();
    assert_eq!(history.len(), 50);
    assert_eq!(history[0]["teks"], "item-01");
    assert_eq!(history[49]["teks"], "item-50");

    let mut expired = message("old", OTHER, OWNER, "Adit", "pesan kedaluwarsa");
    expired.timestamp_ms -= SIX_HOURS;
    let long = message("long", OTHER, OWNER, "Adit", &"🍉".repeat(1001));
    *bot.next_answer.lock().unwrap() = Some("🍊".repeat(3001));
    for msg in [
        expired,
        long,
        message("check", OTHER, OWNER, "Adit", ".ai rangkum"),
        message("again", OTHER, OWNER, "Adit", ".ai Lalu?"),
    ] {
        process_message(&msg, &services, bot.clone()).await?;
    }
    let data = bot.last_metadata();
    let history = data["konteks_grup"]["riwayat"].as_array().unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[0]["teks"], format!("{}…", "🍉".repeat(999)));
    assert_eq!(history[2]["teks"], format!("{}…", "🍊".repeat(2999)));
    Ok(())
}

#[tokio::test]
async fn mention_without_quote_keeps_the_topic_after_thirty_four_minutes() -> Result<()> {
    let (services, bot) = fixture();
    *bot.next_answer.lock().unwrap() = Some("Solusi untuk SaaS UMKM dengan Rust".into());
    let mut first = message("first", GROUP, OWNER, "Adit", "apakah kamu bisa");
    first.content.mentions_bot = true;
    process_message(&first, &services, bot.clone()).await?;

    *bot.elapsed_ms.lock().unwrap() = FOLLOW_UP_MS;
    let mut next = message(
        "next",
        GROUP,
        OWNER,
        "Adit",
        "kalau kamu jadi developernya gimana sayang",
    );
    next.timestamp_ms = bot.now_millis();
    next.content.mentions_bot = true;
    process_message(&next, &services, bot.clone()).await?;
    let data = bot.last_metadata();
    let group = &data["konteks_grup"];
    assert_eq!(group["riwayat"][0]["teks"], "apakah kamu bisa");
    assert_eq!(
        group["riwayat"][1]["teks"],
        "Solusi untuk SaaS UMKM dengan Rust"
    );
    assert_eq!(group["percakapan_pengirim"].as_array().unwrap().len(), 1);
    assert!(data["kutipan"].is_null());
    Ok(())
}

#[tokio::test]
async fn sender_context_survives_a_busy_group_and_restart_until_cleared() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "changli-group-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    let open = || Arc::new(GroupContext::new(Arc::new(JsonGroupRepository::new(&dir))));
    let (mut services, bot) = fixture();
    services.group_context = open();
    busy_group(&services, &bot).await?;
    services.group_context = open();

    let friend = message(
        "friend",
        GROUP,
        "222@lid",
        "Adit",
        ".ai Bagaimana lanjutannya?",
    );
    process_message(&friend, &services, bot.clone()).await?;
    let data = bot.last_metadata();
    let group = &data["konteks_grup"];
    assert!(group["percakapan_pengirim"].as_array().unwrap().is_empty());
    assert!(!group["ringkasan"].as_array().unwrap().is_empty());
    assert_eq!(group["riwayat"].as_array().unwrap().len(), 50);

    let owner = message(
        "owner",
        GROUP,
        OWNER,
        "Profil baru",
        ".ai Kalau kamu jadi developernya?",
    );
    process_message(&owner, &services, bot.clone()).await?;
    let data = bot.last_metadata();
    let group = &data["konteks_grup"];
    let exchanges = group["percakapan_pengirim"].to_string();
    assert!(exchanges.contains("Pilih teknologi apa?"));
    assert!(exchanges.contains("SaaS UMKM dengan Rust"));
    assert!(!exchanges.contains("Bagaimana lanjutannya?"));
    assert!(!group["riwayat"].to_string().contains("SaaS UMKM"));
    for id in [OWNER, "111:75@lid", "222@lid", "@123456789", GROUP] {
        assert!(!data.to_string().contains(id), "{id}");
    }

    let other = message("separate", OTHER, OWNER, "Adit", ".ai Topik lain");
    process_message(&other, &services, bot.clone()).await?;
    assert_no_group_history(&bot);

    let clear = message("clear", GROUP, OWNER, "Adit", ".ai clear");
    process_message(&clear, &services, bot.clone()).await?;
    services.group_context = open();
    let next = message("again", GROUP, OWNER, "Adit", ".ai Masih ingat?");
    process_message(&next, &services, bot.clone()).await?;
    assert_no_group_history(&bot);
    let other_next = message("resume", OTHER, OWNER, "Adit", ".ai Lanjut?");
    process_message(&other_next, &services, bot.clone()).await?;
    assert_eq!(
        bot.last_metadata()["konteks_grup"]["riwayat"][0]["teks"],
        "Topik lain"
    );

    // Saat startup berikutnya, grup sepi juga dibersihkan tanpa pesan baru.
    let repo = JsonGroupRepository::new(&dir);
    services.group_context = open();
    let stored = repo.stored_groups().await?;
    assert_eq!(stored.len(), 2);
    for chat in stored {
        services
            .group_context
            .expire(&chat, NOW + SIX_HOURS)
            .await?;
    }
    assert!(repo.stored_groups().await?.is_empty());
    std::fs::remove_dir(&dir)?;
    Ok(())
}

#[tokio::test]
async fn late_reply_cannot_restore_history_after_a_clear() -> Result<()> {
    struct ClearDuringReply(Services, Arc<Bot>);
    #[async_trait]
    impl IncomingMessagePort for ClearDuringReply {
        async fn reply_to_sender(&self, text: &str) -> Result<SentMessage> {
            let clear = message("clear", GROUP, OWNER, "Adit", ".ai clear");
            process_message(&clear, &self.0, self.1.clone()).await?;
            self.1.reply_to_sender(text).await
        }

        async fn download_image_base64(&self) -> Result<String> {
            unreachable!()
        }
    }

    let (services, bot) = fixture();
    let first = message("old", GROUP, OWNER, "Adit", ".ai Topik lama");
    let incoming = Arc::new(ClearDuringReply(services.clone(), bot.clone()));
    process_message(&first, &services, incoming).await?;
    let next = message("new", GROUP, OWNER, "Adit", ".ai Lanjut?");
    process_message(&next, &services, bot.clone()).await?;
    assert_no_group_history(&bot);
    Ok(())
}

#[tokio::test]
async fn six_hour_expiry_applies_to_all_group_layers() -> Result<()> {
    let (services, bot) = fixture();
    busy_group(&services, &bot).await?;
    *bot.elapsed_ms.lock().unwrap() = SIX_HOURS;
    let mut next = message("new", GROUP, OWNER, "Adit", ".ai Lanjut?");
    next.timestamp_ms = bot.now_millis();
    process_message(&next, &services, bot.clone()).await?;
    assert_no_group_history(&bot);
    Ok(())
}

async fn busy_group(services: &Services, bot: &Arc<Bot>) -> Result<()> {
    let mut first = message(
        "first",
        GROUP,
        "111:75@lid",
        "Adit",
        ".ai Pilih teknologi apa?",
    );
    first.sender_aliases.push(ParticipantId::new(OWNER));
    *bot.next_answer.lock().unwrap() = Some("Kita akan membangun SaaS UMKM dengan Rust.".into());
    process_message(&first, services, bot.clone()).await?;
    for i in 0..100 {
        let msg = message(
            &format!("passive-{i}"),
            GROUP,
            "333@lid",
            "Afa",
            &format!("Rapat divisi {i} dipindah ke Jumat, kabari @123456789."),
        );
        process_message(&msg, services, bot.clone()).await?;
    }
    assert_eq!(bot.prompts.lock().unwrap().len(), 1);
    assert_eq!(bot.replies.lock().unwrap().len(), 1);
    Ok(())
}

fn assert_no_group_history(bot: &Bot) {
    let data = bot.last_metadata();
    for key in ["riwayat", "percakapan_pengirim", "ringkasan"] {
        assert!(
            data["konteks_grup"][key].as_array().unwrap().is_empty(),
            "{key}"
        );
    }
}

#[tokio::test]
async fn group_memory_command_shows_only_the_count() -> Result<()> {
    let (services, bot) = fixture();
    for msg in [
        message("dm", OWNER, OWNER, "Adit", ".ai rahasia pribadi"),
        message("group", GROUP, "111@lid", "Afa", "catatan grup"),
        message("status", GROUP, OWNER, "Adit", ".ai memory"),
    ] {
        process_message(&msg, &services, bot.clone()).await?;
    }
    let replies = bot.replies.lock().unwrap();
    assert!(replies[1].contains("1 dari maksimal 50"));
    assert!(replies[1].contains("6 jam"));
    assert!(!replies[1].contains("rahasia pribadi"));
    assert!(!replies[1].contains("catatan grup"));
    Ok(())
}

#[tokio::test]
async fn clearing_a_group_leaves_dm_and_other_group_intact() -> Result<()> {
    let (services, bot) = fixture();
    for msg in [
        message("dm", OWNER, OWNER, "Adit", ".ai rahasia pribadi"),
        message("group", GROUP, "111@lid", "Afa", "hapus saya"),
        message("other", OTHER, "222@lid", "Afa", "tetap ada"),
        message("clear", GROUP, OWNER, "Adit", ".ai clear"),
        message("ask", GROUP, OWNER, "Adit", ".ai Bahas apa?"),
        message("again", OTHER, OWNER, "Adit", ".ai Bahas apa?"),
    ] {
        process_message(&msg, &services, bot.clone()).await?;
    }
    let prompts = bot.prompts.lock().unwrap();
    assert!(!prompts[1].contains("hapus saya"));
    assert!(prompts[2].contains("tetap ada"));
    assert_eq!(bot.private.lock().unwrap().messages.len(), 2);
    Ok(())
}

#[tokio::test]
async fn profile_name_and_quoted_reply_cannot_grant_the_owners_nickname() -> Result<()> {
    let (services, bot) = fixture();
    let mut owner = message("1", GROUP, "123:75@lid", "Nama baru", ".ai siapa saya?");
    owner.sender_aliases.push(ParticipantId::new(OWNER));
    process_message(&owner, &services, bot.clone()).await?;
    assert_eq!(*bot.replies.lock().unwrap(), ["sayang"]);
    assert!(bot.prompts.lock().unwrap().is_empty());

    let mut friend = message("2", GROUP, "456@lid", "Adit", "siapa saya?");
    friend.content.replies_to_bot = true;
    friend.content.quoted_text = Some("sayang".into());
    process_message(&friend, &services, bot.clone()).await?;
    assert_eq!(*bot.replies.lock().unwrap(), ["sayang", "balasan-1"]);
    assert!(bot.prompts.lock().unwrap()[0].contains(r#""panggilan_pengirim":null"#));
    Ok(())
}

#[tokio::test]
async fn vision_receives_group_context_and_its_reply_reaches_chat() -> Result<()> {
    let (services, bot) = fixture();
    let first = message("1", GROUP, "111@lid", "Afa", "Susunan acara");
    let mut image = message("2", GROUP, OWNER, "Profil baru", ".ai Cek foto ini");
    image.content.has_image = true;
    let last = message("3", GROUP, "111@lid", "Afa", ".ai Kapan mulai?");
    for msg in [first, image, last] {
        process_message(&msg, &services, bot.clone()).await?;
    }
    let prompts = bot.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("Susunan acara"));
    assert!(prompts[0].contains(r#""panggilan_pengirim":"sayang""#));
    assert!(prompts[1].contains("hasil analisis gambar"));
    assert!(bot.private.lock().unwrap().is_empty());
    Ok(())
}

#[derive(Default)]
struct Bot {
    prompts: Mutex<Vec<String>>,
    replies: Mutex<Vec<String>>,
    private: Mutex<UserMemory>,
    next_answer: Mutex<Option<String>>,
    elapsed_ms: Mutex<i64>,
}

impl Bot {
    fn last_metadata(&self) -> Value {
        let prompts = self.prompts.lock().unwrap();
        let metadata = prompts
            .last()
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("Konteks WhatsApp "))
            .unwrap();
        serde_json::from_str(metadata).unwrap()
    }
}

fn fixture() -> (Services, Arc<Bot>) {
    let bot = Arc::new(Bot::default());
    let services = Services {
        messaging: bot.clone(),
        chat: bot.clone(),
        summarizer: bot.clone(),
        vision: bot.clone(),
        memory: bot.clone(),
        usage: bot.clone(),
        transcript: bot.clone(),
        clock: bot.clone(),
        cooldowns: Default::default(),
        group_context: Default::default(),
        access: Arc::new(AccessPolicy {
            admin_id: Some(OWNER.to_owned()),
            allowed_group: Some(format!("{GROUP},{OTHER}")),
            aliases: vec![".ai".into()],
            ..Default::default()
        }),
    };
    (services, bot)
}

#[async_trait]
impl ChatProvider for Bot {
    fn name(&self) -> &'static str {
        "test"
    }
    async fn chat(&self, messages: &[ChatMessage]) -> Result<AiResponse> {
        let mut prompts = self.prompts.lock().unwrap();
        prompts.push(
            messages
                .iter()
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        );
        Ok(AiResponse {
            text: self
                .next_answer
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| format!("balasan-{}", prompts.len())),
            usage: TokenUsage::default(),
        })
    }
}

#[async_trait]
impl VisionProvider for Bot {
    fn name(&self) -> &'static str {
        "test"
    }
    async fn analyze_image(&self, request: &VisionRequest) -> Result<AiResponse> {
        self.prompts.lock().unwrap().push(request.prompt.clone());
        Ok(AiResponse {
            text: "hasil analisis gambar".into(),
            usage: TokenUsage::default(),
        })
    }
}

#[async_trait]
impl IncomingMessagePort for Bot {
    async fn reply_to_sender(&self, text: &str) -> Result<SentMessage> {
        let mut replies = self.replies.lock().unwrap();
        replies.push(text.into());
        Ok(SentMessage {
            id: format!("reply-{}", replies.len()),
        })
    }
    async fn download_image_base64(&self) -> Result<String> {
        Ok("dGVzdA==".into())
    }
}

#[async_trait]
impl MessagingPort for Bot {
    async fn claim_incoming(
        &self,
        _: &ChatId,
        _: &ParticipantId,
        _: &str,
        _: Option<&str>,
        _: Option<&str>,
    ) -> Result<bool> {
        Ok(true)
    }
    async fn send_text(&self, _: &ChatId, text: &str) -> Result<SentMessage> {
        self.reply_to_sender(text).await
    }
    fn start_typing(&self, _: &ChatId) -> TypingGuard {
        TypingGuard::new(|| {})
    }
    async fn reply_text(&self, _: &ChatId, _: &str, _: &str) -> Result<SentMessage> {
        unreachable!()
    }
    async fn send_mention(&self, _: &ChatId, _: &str, _: &ParticipantId) -> Result<SentMessage> {
        unreachable!()
    }
    async fn send_external_ad(
        &self,
        _: &ChatId,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<SentMessage> {
        unreachable!()
    }
    async fn schedule_reminder(
        &self,
        _: &ChatId,
        _: &ParticipantId,
        _: &str,
        _: u64,
    ) -> Result<()> {
        unreachable!()
    }
}

#[async_trait]
impl MemoryRepository for Bot {
    async fn load(&self, _: &ParticipantId) -> Result<UserMemory> {
        Ok(self.private.lock().unwrap().clone())
    }
    async fn save(&self, _: &ParticipantId, memory: &UserMemory) -> Result<()> {
        *self.private.lock().unwrap() = memory.clone();
        Ok(())
    }
    async fn clear(&self, _: &ParticipantId) -> Result<()> {
        unreachable!()
    }
}

#[async_trait]
impl UsageRepository for Bot {
    async fn log(&self, _: &ParticipantId, _: TokenUsage) -> Result<()> {
        Ok(())
    }
}

#[async_trait]
impl TranscriptSource for Bot {
    async fn fetch(&self, _: &VideoId) -> Result<String> {
        unreachable!()
    }
}

impl Clock for Bot {
    fn now_millis(&self) -> i64 {
        NOW + *self.elapsed_ms.lock().unwrap()
    }
    fn today(&self) -> String {
        "2026-12-26".into()
    }
    fn uptime_secs(&self) -> u64 {
        0
    }
    fn rss_mb(&self) -> f64 {
        0.0
    }
}
