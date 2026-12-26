//! Tiga sumber konteks grup. Semua memakai waktu pesan asli, termasuk ringkasan.

use changli_domain::ParticipantId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{GroupStats, LIMIT, TTL_MS};

const EXCHANGES_PER_MEMBER: usize = 3;
const HIGHLIGHTS: usize = 8;
const HIGHLIGHT_CHARS: usize = 240;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct GroupMemory {
    recent: Vec<Line>,
    exchanges: Vec<Exchange>,
    highlights: Vec<Line>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Exchange {
    question: Line,
    answer: Line,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Line {
    pub id: String,
    pub sent: i64,
    // None khusus untuk balasan yang berhasil dikirim Changli sendiri.
    pub speaker: Option<ParticipantId>,
    pub name: Option<String>,
    pub text: String,
    pub reply_to: Option<String>,
}

impl Line {
    fn same_message(&self, other: &Line) -> bool {
        !self.id.is_empty() && self.id == other.id && self.speaker == other.speaker
    }
}

pub(super) fn excerpt(text: &str, limit: usize) -> String {
    // WhatsApp mengirim tag anggota sebagai @nomor atau @LID di dalam teks.
    let mut chars = text.trim().chars().peekable();
    let mut out = String::new();
    let mut length = 0;
    while length < limit
        && let Some(ch) = chars.next()
    {
        if ch == '@' && chars.peek().is_some_and(char::is_ascii_digit) {
            if length + "@anggota".len() > limit {
                break;
            }
            while chars.next_if(char::is_ascii_digit).is_some() {}
            out.push_str("@anggota");
            length += "@anggota".len();
        } else {
            out.push(ch);
            length += 1;
        }
    }
    if chars.peek().is_some() {
        if length == limit {
            out.pop();
        }
        out.push('…');
    }
    out
}

impl GroupMemory {
    pub(super) fn stats(&self) -> GroupStats {
        GroupStats {
            recent: self.recent.len(),
            exchanges: self.exchanges.len(),
            highlights: self.highlights.len(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.recent.is_empty() && self.exchanges.is_empty() && self.highlights.is_empty()
    }

    pub(super) fn prune(&mut self, now: i64) -> bool {
        let cutoff = now - TTL_MS;
        let before = self.stats();
        self.recent.retain(|line| line.sent > cutoff);
        self.exchanges
            .retain(|pair| pair.question.sent > cutoff && pair.answer.sent > cutoff);
        self.highlights.retain(|point| point.sent > cutoff);
        self.stats() != before
    }

    pub(super) fn insert(&mut self, line: Line) -> bool {
        if line.text.is_empty()
            || self
                .recent
                .iter()
                .chain(&self.highlights)
                .any(|old| old.same_message(&line))
        {
            return false;
        }
        // Stempel waktu WhatsApp beresolusi detik. Pertahankan urutan masuk jika sama.
        let index = self
            .recent
            .partition_point(|old| old.sent / 1000 <= line.sent / 1000);
        self.recent.insert(index, line);
        if self.recent.len() > LIMIT {
            let old = self.recent.remove(0);
            self.summarize(old);
        }
        true
    }

    pub(super) fn complete(&mut self, question: Line, answer: Line) -> bool {
        if question.text.is_empty() || !self.insert(answer.clone()) {
            return false;
        }
        let at = self
            .exchanges
            .partition_point(|pair| pair.question.sent <= question.sent);
        self.exchanges.insert(at, Exchange { question, answer });
        let sender = &self.exchanges[at].question.speaker;
        let excess = self
            .exchanges
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, pair)| &pair.question.speaker == sender)
            .nth(EXCHANGES_PER_MEMBER)
            .map(|(index, _)| index);
        if let Some(index) = excess {
            self.exchanges.remove(index);
        }
        true
    }

    // Ringkasan ekstraktif lokal. Utamakan keputusan, pertanyaan, dan jawaban
    // yang informatif tanpa memanggil AI untuk setiap pesan pasif.
    fn summarize(&mut self, mut line: Line) {
        let Some(sentence) = line
            .text
            .split_inclusive(['.', '?', '!', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .max_by_key(|sentence| importance(sentence))
        else {
            return;
        };
        line.text = excerpt(sentence, HIGHLIGHT_CHARS);
        if importance(&line.text) < 3 || self.highlights.iter().any(|p| p.text == line.text) {
            return;
        }
        let at = self.highlights.partition_point(|p| p.sent <= line.sent);
        self.highlights.insert(at, line);
        if self.highlights.len() > HIGHLIGHTS {
            // Sisakan ruang untuk beberapa topik baru walau skornya rendah.
            let (index, _) = self.highlights[..=HIGHLIGHTS / 2]
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| importance(&p.text) + if p.speaker.is_none() { 4 } else { 0 })
                .unwrap();
            self.highlights.remove(index);
        }
    }

    /// Nomor anggota dan pesan hanya berlaku dalam satu permintaan. ID WhatsApp
    /// tidak disertakan. Abaikan konteks dari masa depan saat memproses pesan offline.
    pub(super) fn snapshot(
        &self,
        current: &ParticipantId,
        sent: i64,
        quoted: Option<&str>,
    ) -> Value {
        let visible = |line: &Line| line.sent / 1000 <= sent / 1000;
        let lines = &self.recent[..self.recent.partition_point(visible)];
        let exchanges: Vec<_> = self
            .exchanges
            .iter()
            .filter(|pair| {
                pair.question.speaker.as_ref() == Some(current)
                    && visible(&pair.question)
                    && visible(&pair.answer)
            })
            .collect();
        let highlights: Vec<_> = self
            .highlights
            .iter()
            .filter(|point| {
                visible(point)
                    && !exchanges.iter().any(|pair| {
                        point.same_message(&pair.question) || point.same_message(&pair.answer)
                    })
            })
            .collect();
        let member = |sender: &ParticipantId| {
            lines
                .iter()
                .chain(highlights.iter().copied())
                .position(|line| line.speaker.as_ref() == Some(sender))
                .unwrap_or(lines.len() + highlights.len())
                + 1
        };
        let reference = |id: &str| {
            // Kutipan tidak selalu membawa pengirim aslinya. Jangan tebak jika
            // beberapa anggota menggunakan ID pesan yang sama.
            let mut matches = lines
                .iter()
                .enumerate()
                .filter(|(_, p)| !id.is_empty() && p.id == id);
            let (index, _) = matches.next()?;
            matches.next().is_none().then_some(index + 1)
        };
        let describe = |line: &Line| {
            json!({
                "anggota": line.speaker.as_ref().map_or(0, member),
                "nama": line.name,
                "teks": line.text,
            })
        };
        let history: Vec<_> = lines
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let mut entry = describe(line);
                entry["no"] = json!(index + 1);
                entry["balas_ke"] = json!(line.reply_to.as_deref().and_then(reference));
                entry
            })
            .collect();
        // Jangan gandakan teks tanya jawab yang masih ada di jendela bersama.
        let part = |line: &Line| match lines.iter().position(|p| p.same_message(line)) {
            Some(index) => json!({ "no": index + 1 }),
            None => json!({ "teks": line.text }),
        };
        let conversation: Vec<_> = exchanges
            .iter()
            .map(|pair| {
                json!({
                    "pertanyaan": part(&pair.question),
                    "jawaban": part(&pair.answer),
                })
            })
            .collect();
        let summary: Vec<_> = highlights.iter().copied().map(describe).collect();
        json!({
            "anggota_pengirim": member(current),
            "balas_ke": quoted.and_then(reference),
            "riwayat": history,
            "percakapan_pengirim": conversation,
            "ringkasan": summary,
        })
    }
}

fn importance(sentence: &str) -> usize {
    let decision = sentence.split_whitespace().any(|word| {
        matches!(
            word.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
                .as_str(),
            "sepakat"
                | "dipilih"
                | "keputusan"
                | "disepakati"
                | "kesimpulan"
                | "jadwal"
                | "deadline"
        )
    });
    let words = sentence.split_whitespace().take(12).count();
    words
        + if decision {
            8
        } else if sentence.ends_with('?') {
            4
        } else {
            0
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: usize, text: &str, sent: i64) -> Line {
        Line {
            id: id.to_string(),
            sent,
            speaker: Some(ParticipantId::new("111@lid")),
            name: None,
            text: text.into(),
            reply_to: None,
        }
    }

    #[test]
    fn summaries_keep_the_decision_once_and_expire_at_the_original_time() {
        let mut memory = GroupMemory::default();
        for id in 0..2 {
            memory.insert(line(id, "Siap. Kita sepakat pakai Rust. Oke!", 1000));
        }
        for id in 2..LIMIT + 12 {
            memory.insert(line(id, &format!("Pesan lain {id}."), 2000));
        }
        assert_eq!(memory.highlights.len(), HIGHLIGHTS);
        assert_eq!(memory.highlights[0].text, "Kita sepakat pakai Rust.");
        assert_eq!(memory.highlights[1].sent, 2000);
        memory.prune(1000 + TTL_MS);
        assert_eq!(memory.highlights.len(), HIGHLIGHTS - 1);
        assert_eq!(memory.recent.len(), LIMIT);
    }

    #[test]
    fn only_the_last_three_exchanges_are_prioritized_and_never_from_the_future() {
        let mut memory = GroupMemory::default();
        let user = ParticipantId::new("111@lid");
        for id in 1..=4 {
            let sent = id as i64 * 2000;
            let question = line(id, "Ceritakan tentang Rust", sent);
            let mut reply = line(id + 4, "Rust untuk SaaS", sent + 1000);
            reply.speaker = None;
            memory.insert(question.clone());
            memory.complete(question, reply);
        }
        let data = memory.snapshot(&user, 9000, None);
        let pairs = data["percakapan_pengirim"].as_array().unwrap();
        assert_eq!(pairs.len(), 3);
        assert_eq!(pairs[0]["pertanyaan"]["no"], 3);
        assert_eq!(pairs[2]["jawaban"]["no"], 8);
        assert!(!pairs[2].to_string().contains("Rust"));
        let offline = memory.snapshot(&user, 6000, None);
        assert_eq!(offline["riwayat"].as_array().unwrap().len(), 5);
        assert_eq!(offline["percakapan_pengirim"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn previous_numeric_mentions_do_not_expose_whatsapp_ids() {
        assert_eq!(
            excerpt("@123456789, @Afa dan @987654321?", 1000),
            "@anggota, @Afa dan @anggota?"
        );
    }

    #[test]
    fn duplicate_ids_cannot_mix_two_accounts() {
        let mut memory = GroupMemory::default();
        let mut other = line(1, "Pesan anggota lain", 1000);
        other.speaker = Some(ParticipantId::new("222@lid"));
        memory.insert(other);
        let question = line(1, "Pertanyaan saya", 1000);
        memory.insert(question.clone());
        let mut reply = line(2, "Jawaban", 1000);
        reply.speaker = None;
        memory.complete(question, reply);
        let data = memory.snapshot(&ParticipantId::new("111@lid"), 1000, Some("1"));
        assert!(data["balas_ke"].is_null());
        assert_eq!(data["percakapan_pengirim"][0]["pertanyaan"]["no"], 2);
    }
}
