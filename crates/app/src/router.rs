//! Router: prefix untuk command atau AI, mention dan balasan ke bot untuk AI.
//!
//! Menggantikan bagian parsing di `handler.js`.

/// Hasil routing satu pesan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    pub command_name: Option<String>,
    pub args: Vec<String>,
    pub prompt: String,
}

/// Cek apakah teks diawali salah satu alias (case-insensitive).
pub fn match_alias<'a>(text: &str, aliases: &'a [String]) -> Option<&'a str> {
    let lower = text.to_lowercase();
    aliases
        .iter()
        .find(|alias| lower.starts_with(&alias.to_lowercase()))
        .map(|s| s.as_str())
}

/// Pecah sisa teks setelah alias menjadi command + args.
pub fn route(
    text: &str,
    aliases: &[String],
    known_command: impl Fn(&str) -> bool,
) -> Option<Routed> {
    route_message(text, false, aliases, known_command)
}

/// Hanya prefix eksplisit yang boleh menjalankan command seperti `clear`.
pub fn route_message(
    text: &str,
    addressed_to_bot: bool,
    aliases: &[String],
    known_command: impl Fn(&str) -> bool,
) -> Option<Routed> {
    let alias = match_alias(text, aliases);
    let prompt = match alias {
        Some(prefix) => text.get(prefix.len()..)?,
        None if addressed_to_bot => text,
        None => return None,
    }
    .trim()
    .to_string();
    if prompt.is_empty() {
        return None;
    }

    let mut parts = prompt.split_whitespace();
    let first = parts.next().unwrap_or("");
    let command_name = first.to_lowercase();

    if alias.is_some() && known_command(&command_name) {
        let args: Vec<String> = parts.map(|s| s.to_string()).collect();
        Some(Routed {
            command_name: Some(command_name),
            args,
            prompt,
        })
    } else {
        // Bukan command yang dikenal → seluruh prompt untuk AI.
        Some(Routed {
            command_name: None,
            args: vec![],
            prompt,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aliases() -> Vec<String> {
        vec![".ai".into(), ".changli".into(), ".ch".into()]
    }

    fn known(name: &str) -> bool {
        matches!(name, "ping" | "help" | "remind")
    }

    #[test]
    fn matches_alias_case_insensitive() {
        assert_eq!(match_alias(".AI ping", &aliases()), Some(".ai"));
    }

    #[test]
    fn routes_known_command() {
        let r = route(".ai remind 30m beli susu", &aliases(), known).unwrap();
        assert_eq!(r.command_name.as_deref(), Some("remind"));
        assert_eq!(r.args, vec!["30m", "beli", "susu"]);
    }

    #[test]
    fn routes_unknown_as_ai() {
        let r = route(".ai halo apa kabar", &aliases(), known).unwrap();
        assert_eq!(r.command_name, None);
        assert_eq!(r.prompt, "halo apa kabar");
    }

    #[test]
    fn rejects_without_alias() {
        assert!(route("halo", &aliases(), known).is_none());
    }

    #[test]
    fn rejects_empty_prompt() {
        assert!(route(".ai", &aliases(), known).is_none());
    }

    #[test]
    fn mention_calls_ai_even_when_prompt_starts_with_command_name() {
        let r = route_message("help aku belajar Rust", true, &aliases(), known).unwrap();
        assert_eq!(r.command_name, None);
        assert_eq!(r.prompt, "help aku belajar Rust");
        assert!(route_message("   ", true, &aliases(), known).is_none());
    }

    #[test]
    fn explicit_command_still_works_with_mention() {
        let r = route_message(".ai ping", true, &aliases(), known).unwrap();
        assert_eq!(r.command_name.as_deref(), Some("ping"));
        assert!(route_message(".ai", true, &aliases(), known).is_none());
        assert!(route_message("@Changli halo", false, &aliases(), known).is_none());
    }
}
