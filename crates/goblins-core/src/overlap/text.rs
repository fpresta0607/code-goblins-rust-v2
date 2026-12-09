use crate::shows::is_hidden;
use serde_json::Value;

pub fn is_plain_line(text: &str, max_bytes: usize) -> bool {
    !text.trim().is_empty() && text.len() <= max_bytes && !text.chars().any(is_hidden)
}

pub fn quoted(text: &str) -> String {
    Value::String(text.to_owned())
        .to_string()
        .chars()
        .map(|character| {
            if is_hidden(character) {
                let mut units = [0u16; 2];
                character
                    .encode_utf16(&mut units)
                    .iter()
                    .map(|unit| format!("\\u{unit:04x}"))
                    .collect()
            } else {
                character.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_text_shows_its_hidden_characters_as_escapes_that_read_back_the_same() {
        let title = "Fix\u{202e}gnirts\u{200b} \"quoted\"\nnext\u{e0041}";

        let shown = quoted(title);

        assert_eq!(
            shown,
            r#""Fix\u202egnirts\u200b \"quoted\"\nnext\udb40\udc41""#
        );
        assert!(!shown.chars().any(is_hidden));
        assert_eq!(serde_json::from_str::<String>(&shown).unwrap(), title);
    }

    #[test]
    fn a_plain_line_is_bounded_visible_and_not_blank() {
        assert!(is_plain_line("Quest A owns the form.", 64));
        assert!(!is_plain_line("   ", 64));
        assert!(!is_plain_line("x".repeat(65).as_str(), 64));
        assert!(!is_plain_line("one\ntwo", 64));
        for hidden in ['\u{ad}', '\u{200b}', '\u{2028}', '\u{202e}', '\u{feff}'] {
            assert!(!is_plain_line(&format!("A{hidden}B"), 64));
        }
    }
}
