//! Sapaan pribadi hanya berlaku untuk akun yang cocok dengan ADMIN_LID.

use std::borrow::Cow;

const NICKNAME: &str = "sayang";

pub(crate) fn nickname(is_admin: bool) -> Option<&'static str> {
    is_admin.then_some(NICKNAME)
}

/// Hanya jawab langsung untuk pertanyaan identitas yang berdiri sendiri.
pub(crate) fn identity_reply(is_admin: bool, prompt: &str) -> Option<&'static str> {
    let nickname = nickname(is_admin)?;
    let question = prompt
        .trim()
        .trim_end_matches(['?', '!', '.'])
        .to_ascii_lowercase();
    let words = question.split_whitespace().collect::<Vec<_>>();
    let words = match words.as_slice() {
        [
            "changli" | "changli," | "menurutmu" | "menurutmu,",
            rest @ ..,
        ] => rest,
        ["kamu", "tahu" | "tau", rest @ ..] => rest,
        rest => rest,
    };
    let subject = words
        .strip_prefix(&["siapa"])
        .or_else(|| words.strip_suffix(&["siapa"]))?;
    let subject = subject.strip_prefix(&["nama"]).unwrap_or(subject);
    matches!(subject, ["aku" | "saya" | "gw" | "gue" | "gua" | "namaku"]).then_some(nickname)
}

/// Model bisa meniru sapaan dari kutipan atau percakapan anggota grup lain.
/// Hanya ubah sapaan langsung di awal, biarkan pembahasan kata tersebut apa adanya.
fn neutral_greeting(text: &str) -> &str {
    let body = text.trim_start();
    let body = body
        .split_once(' ')
        .filter(|(first, _)| {
            ["halo", "hai", "hi"]
                .iter()
                .any(|word| first.trim_end_matches(',').eq_ignore_ascii_case(word))
        })
        .map_or(body, |(_, rest)| rest.trim_start());
    let (greeting, rest) =
        body.split_at(body.find([',', '.', '!', '?', '\n']).unwrap_or(body.len()));
    if !greeting
        .trim_matches(['*', '_'])
        .eq_ignore_ascii_case(NICKNAME)
    {
        return text;
    }
    let rest = rest.trim_start_matches(['!', '?', '.']);
    if !rest.is_empty() && !rest.starts_with(',') && !rest.starts_with(char::is_whitespace) {
        return text;
    }
    let rest = rest.trim_start_matches(',').trim_start();
    if rest.is_empty() { "Halo!" } else { rest }
}

/// Tambahkan sapaan saat mengirim agar tidak terbawa ke riwayat percakapan.
pub(crate) fn address_reply(is_admin: bool, text: &str) -> Cow<'_, str> {
    if !is_admin {
        return Cow::Borrowed(neutral_greeting(text));
    }
    let body = text.trim_start();
    if body.split_whitespace().any(|word| {
        word.trim_matches(['*', '_', ',', '.', '!', '?'])
            .eq_ignore_ascii_case(NICKNAME)
    }) {
        return Cow::Borrowed(text);
    }
    let separator = if body.contains('\n') || body.starts_with("- ") {
        '\n'
    } else {
        ' '
    };
    if separator == ' ' && (body.starts_with("Aku ") || body.starts_with("Kamu ")) {
        let (first, rest) = body.split_at(1);
        return Cow::Owned(format!("Sayang, {}{rest}", first.to_ascii_lowercase()));
    }
    Cow::Owned(format!("Sayang,{separator}{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_verified_account_gets_the_nickname() {
        assert_eq!(nickname(true), Some("sayang"));
        assert_eq!(nickname(false), None);
        assert_eq!(identity_reply(true, "Siapa saya?"), Some("sayang"));
        assert_eq!(identity_reply(false, "Siapa saya?"), None);
        assert_eq!(
            address_reply(true, "ini jawabannya."),
            "Sayang, ini jawabannya."
        );
        assert_eq!(address_reply(false, "Halo, Adit!"), "Halo, Adit!");
    }

    #[test]
    fn only_short_identity_questions_bypass_the_model() {
        for question in [
            "aku siapa",
            "SIAPA  GW?!",
            "Changli, siapa gue?",
            "kamu tahu aku siapa?",
            "menurutmu siapa saya?",
            "nama saya siapa?",
            "siapa namaku?",
        ] {
            assert_eq!(identity_reply(true, question), Some("sayang"));
            assert_eq!(identity_reply(false, question), None);
        }
        for question in [
            "Siapa Radit?",
            "Siapa saya di foto ini?",
            "Aku siapa dan kamu siapa?",
            "halo",
        ] {
            assert_eq!(identity_reply(true, question), None);
        }
    }

    #[test]
    fn quoted_greeting_is_not_reused_for_another_sender() {
        assert_eq!(address_reply(false, "Sayang, aku di sini."), "aku di sini.");
        assert_eq!(address_reply(false, "*Sayang*, halo."), "halo.");
        assert_eq!(address_reply(false, "Halo, sayang!"), "Halo!");
        assert_eq!(address_reply(false, "Hai Sayang! Apa kabar?"), "Apa kabar?");
        assert_eq!(address_reply(false, "sayang"), "Halo!");
        for ordinary in [
            "Sayang sekali, waktunya habis.",
            "Kata sayang berarti kasih.",
            "\"Halo, sayang!\" adalah contoh sapaan.",
            "print(\"Sayang, halo!\")",
            "sayang.to_string()",
        ] {
            assert_eq!(address_reply(false, ordinary), ordinary);
        }
    }

    #[test]
    fn keeps_one_greeting_and_preserves_whatsapp_lists() {
        for reply in [
            "sayang",
            "Sayang, ini jawabannya.",
            "*Sayang*, ini jawabannya.",
            "Halo, sayang!",
        ] {
            assert_eq!(address_reply(true, reply), reply);
        }
        assert_eq!(
            address_reply(true, "- Satu\n- Dua"),
            "Sayang,\n- Satu\n- Dua"
        );
    }
}
