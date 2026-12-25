//! Sesuaikan penekanan teks dari model dengan format pesan WhatsApp.

pub(crate) fn format_reply(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Salin blok kode dan kode sebaris apa adanya, termasuk operator **.
    for (index, block) in text.split_inclusive("```").enumerate() {
        if index % 2 == 1 {
            out.push_str(block);
            continue;
        }
        for line in block.split_inclusive('\n') {
            let trimmed = line.trim_start();
            let line = if let Some(item) = trimmed.strip_prefix("* ") {
                out.push_str(&line[..line.len() - trimmed.len()]);
                out.push_str("- ");
                item
            } else {
                line
            };
            for (pos, part) in line.split_inclusive('`').enumerate() {
                if pos % 2 == 1 {
                    out.push_str(part);
                } else {
                    write_emphasis(part, &mut out);
                }
            }
        }
    }
    out
}

fn write_emphasis(mut text: &str, out: &mut String) {
    while let Some(start) = text.find(['*', '~']) {
        let (prefix, rest) = text.split_at(start);
        out.push_str(prefix);
        let symbol = rest.as_bytes()[0] as char;
        text = rest.trim_start_matches(symbol);
        let marker = &rest[..rest.len() - text.len()];
        let (open, close) = match marker {
            "**" => ("*", "*"),
            "***" => ("*_", "_*"),
            "~~" => ("~", "~"),
            _ => {
                out.push_str(marker);
                continue;
            }
        };

        // Hanya konversi pasangan utuh. Biarkan x**2, 2 ** 3 dan tanda tunggal.
        if !prefix.ends_with(char::is_alphanumeric)
            && !prefix.ends_with('\\')
            && !text.starts_with(char::is_whitespace)
            && let Some((body, suffix)) = text.split_once(marker)
            && !body.ends_with(char::is_whitespace)
            && !suffix.starts_with(char::is_alphanumeric)
        {
            out.push_str(open);
            out.push_str(body);
            out.push_str(close);
            text = suffix;
        } else {
            out.push_str(marker);
        }
    }
    out.push_str(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_image_description_and_list_to_whatsapp_bold() {
        let input = "Ini **“Kalender Tontonanmu”** di **YouTube Shorts**.\n\n\
                     * **Juli** – Wuthering Waves\n- **Oktober** – Belajar C++ dan UI";
        let expected = "Ini *“Kalender Tontonanmu”* di *YouTube Shorts*.\n\n\
                        - *Juli* – Wuthering Waves\n- *Oktober* – Belajar C++ dan UI";
        assert_eq!(format_reply(input), expected);
        assert_eq!(format_reply(expected), expected);
    }

    #[test]
    fn preserves_code_and_math_in_mixed_replies() {
        let input = "**Contoh** `**teks**` dan 2 ** 3 = 8.\n```python\nx = 2 ** 5\ns = '**halo**'\n```\n**Selesai**";
        let expected = "*Contoh* `**teks**` dan 2 ** 3 = 8.\n```python\nx = 2 ** 5\ns = '**halo**'\n```\n*Selesai*";
        assert_eq!(format_reply(input), expected);
    }

    #[test]
    fn preserves_native_formatting_and_literal_stars() {
        let text =
            "*Tebal* _miring_ ~coret~\n2 * 3, 2 ** 3 ** 4, x**2 + y**2\n**/*.rs\n**belum selesai";
        assert_eq!(format_reply(text), text);
    }

    #[test]
    fn converts_combined_emphasis_and_strikethrough() {
        assert_eq!(format_reply("***baru*** ~~lama~~"), "*_baru_* ~lama~");
    }
}
