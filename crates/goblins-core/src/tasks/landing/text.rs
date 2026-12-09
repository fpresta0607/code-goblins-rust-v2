use crate::shows::is_hidden;

pub(super) const MAX_TITLE_BYTES: usize = 256;
pub(super) const MAX_BODY_BYTES: usize = 64 * 1024;
const REFERENCE_BREAK: char = '\u{200B}';
const CLOSING_KEYWORDS: [&str; 9] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];
const REFERENCE_PATHS: [&str; 2] = ["/issues/", "/pull/"];
const LINE_BREAKS: [char; 5] = ['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'];

fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

pub(super) fn visible(value: &str) -> String {
    value
        .chars()
        .filter_map(|character| match character {
            character if !is_hidden(character) => Some(character),
            character if character.is_whitespace() => Some(' '),
            _ => None,
        })
        .collect()
}

pub(super) fn clipped(value: &str, limit: usize) -> String {
    let mut end = value.len().min(limit);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

fn push_word(text: &mut String, word: &mut String) {
    if CLOSING_KEYWORDS
        .iter()
        .any(|keyword| word.eq_ignore_ascii_case(keyword))
    {
        let mut letters = word.chars();
        text.extend(letters.next());
        text.push(REFERENCE_BREAK);
        text.extend(letters);
    } else {
        text.push_str(word);
    }
    word.clear();
}

fn without_references(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    let mut word = String::new();
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        if is_word(character) {
            word.push(character);
            continue;
        }
        let is_forge_prefix = word.eq_ignore_ascii_case("gh");
        push_word(&mut text, &mut word);
        text.push(character);
        let is_before_digit = characters.peek().is_some_and(|next| next.is_ascii_digit());
        if character == '@'
            || (character == '#' && is_before_digit)
            || (character == '-' && is_forge_prefix && is_before_digit)
            || (character == '/'
                && is_before_digit
                && REFERENCE_PATHS.iter().any(|path| text.ends_with(path)))
        {
            text.push(REFERENCE_BREAK);
        }
    }
    push_word(&mut text, &mut word);
    text
}

pub(super) fn title(raw: &str, task_id: &str) -> String {
    let line = visible(raw.split(LINE_BREAKS).next().unwrap_or_default());
    match line.trim() {
        "" => format!("Goblins task {task_id}"),
        line => clipped(&without_references(line), MAX_TITLE_BYTES),
    }
}

pub(super) fn body(raw: &str) -> String {
    let lines: Vec<String> = raw
        .split('\n')
        .map(|line| without_references(&visible(line)))
        .collect();
    clipped(&lines.join("\n"), MAX_BODY_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_its_first_visible_line_without_references() {
        let cases = [
            ("Write the notes", "Write the notes"),
            (
                "Write the notes\nCo-authored-by: Someone <someone@example.invalid>",
                "Write the notes",
            ),
            ("Write\rSigned-off-by: Someone", "Write"),
            ("Write\u{2028}Signed-off-by: Someone", "Write"),
            ("Tab\tand bell\u{7} gone", "Tab and bell gone"),
            (
                "Right\u{202e}to left\u{200b} and\u{feff} back",
                "Rightto left and back",
            ),
            (
                "Fixes #4 for @owner",
                "F\u{200B}ixes #\u{200B}4 for @\u{200B}owner",
            ),
            ("\nSigned-off-by: Someone", "Goblins task task"),
            ("  \u{7}\u{200b}  ", "Goblins task task"),
        ];
        for (raw, expected) in cases {
            let shown = title(raw, "task");

            assert_eq!(shown, expected, "{raw:?}");
        }
    }

    #[test]
    fn a_body_mentions_nobody_and_names_no_issue_a_keyword_could_close() {
        let cases = [
            ("Ping @team about it", "Ping @\u{200B}team about it"),
            (
                "Close #3, closes #4 and CLOSED #5",
                "C\u{200B}lose #\u{200B}3, c\u{200B}loses #\u{200B}4 and C\u{200B}LOSED #\u{200B}5",
            ),
            (
                "fix: #1; Fixed owner/repo#2",
                "f\u{200B}ix: #\u{200B}1; F\u{200B}ixed owner/repo#\u{200B}2",
            ),
            (
                "resolves https://github.com/o/r/issues/3 and https://github.com/o/r/pull/9",
                "r\u{200B}esolves https://github.com/o/r/issues/\u{200B}3 and https://github.com/o/r/pull/\u{200B}9",
            ),
            (
                "closes GH-12 and gh-13",
                "c\u{200B}loses GH-\u{200B}12 and gh-\u{200B}13",
            ),
            (
                "\u{fb01}xes #7 and \u{17f}olves #8",
                "\u{fb01}xes #\u{200B}7 and \u{17f}olves #\u{200B}8",
            ),
            ("caf\u{e9}fix #2", "caf\u{e9}f\u{200B}ix #\u{200B}2"),
            (
                "prefixes, fixture, #tag and issue/3 stay",
                "prefixes, fixture, #tag and issue/3 stay",
            ),
            (
                "first\u{202e} line\nsecond\u{7} line\r",
                "first line\nsecond line ",
            ),
        ];
        for (raw, expected) in cases {
            let shown = body(raw);

            assert_eq!(shown, expected, "{raw:?}");
        }
    }

    #[test]
    fn the_worst_title_and_body_fit_what_shipping_accepts() {
        let cases = [
            (title(&"@".repeat(128), "task"), MAX_TITLE_BYTES),
            (title(&"#1".repeat(64), "task"), MAX_TITLE_BYTES),
            (body(&"@".repeat(MAX_BODY_BYTES)), MAX_BODY_BYTES),
            (body(&"fix #1 ".repeat(MAX_BODY_BYTES / 7)), MAX_BODY_BYTES),
        ];
        for (shown, limit) in cases {
            assert!(shown.len() <= limit, "{} > {limit}", shown.len());
            assert!(
                shown.len() > limit - 4,
                "{} is clipped too far",
                shown.len()
            );
        }
    }
}
