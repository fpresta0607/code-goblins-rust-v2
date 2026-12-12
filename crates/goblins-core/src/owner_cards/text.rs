use super::CardError;
use crate::shows::{STACKED_MARKS, is_hidden, visible};

pub(super) fn is_plain(text: &str) -> bool {
    !STACKED_MARKS.is_match(text)
        && !text.chars().any(|character| {
            is_hidden(character) || (character.is_whitespace() && character != ' ')
        })
}

pub(super) fn plain_line(what: &str, text: &str, limit: usize) -> Result<(), CardError> {
    if text.trim().is_empty() || text.len() > limit || !is_plain(text) {
        return Err(CardError::Invalid(format!(
            "{what} must be 1 to {limit} bytes of plain text, with no control, hidden, direction or stacked mark characters"
        )));
    }
    Ok(())
}

pub(crate) fn card_words(raw: &str) -> String {
    crate::agents::plain_words(&visible(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agents_words_keep_a_letters_accents_but_not_a_stack_of_marks() {
        let marks = |count| "\u{301}".repeat(count);

        let kept = card_words(&format!("Vie{}t", marks(3)));
        let cut = card_words(&format!("Vie{}t", marks(40)));

        assert_eq!(kept, format!("Vie{}t", marks(3)));
        assert_eq!(cut, kept);
    }

    #[test]
    fn nothing_the_web_app_refuses_to_show_is_taken_as_plain_text() {
        let refused_by_the_web_app = [
            (0xad, 0xad),
            (0x34f, 0x34f),
            (0x61c, 0x61c),
            (0x115f, 0x1160),
            (0x17b4, 0x17b5),
            (0x180b, 0x180e),
            (0x200b, 0x200f),
            (0x202a, 0x202e),
            (0x2028, 0x2029),
            (0x2060, 0x206f),
            (0x3164, 0x3164),
            (0xfe00, 0xfe0f),
            (0xfeff, 0xfeff),
            (0xffa0, 0xffa0),
            (0xfff9, 0xfffb),
        ];
        for (first, last) in refused_by_the_web_app {
            for code in first..=last {
                let character = char::from_u32(code).unwrap();

                assert!(!is_plain(&character.to_string()), "U+{code:04X}");
            }
        }
    }
}
