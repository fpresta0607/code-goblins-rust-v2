use super::CardError;
use crate::shows::{is_hidden, visible};
use std::collections::VecDeque;

pub(super) const KEPT_LINES: usize = 12;

pub(super) fn is_plain(text: &str) -> bool {
    !text
        .chars()
        .any(|character| is_hidden(character) || (character.is_whitespace() && character != ' '))
}

pub(super) fn plain_line(what: &str, text: &str, limit: usize) -> Result<(), CardError> {
    if text.trim().is_empty() || text.len() > limit || !is_plain(text) {
        return Err(CardError::Invalid(format!(
            "{what} must be 1 to {limit} bytes of plain text, with no control, hidden or direction characters"
        )));
    }
    Ok(())
}

/// A part of a command or a path, which the owner reads to decide what runs.
pub(super) fn token(what: &str, text: &str, limit: usize) -> Result<(), CardError> {
    plain_line(what, text, limit)?;
    if !text.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        return Err(CardError::Invalid(format!(
            "{what} must be printable ASCII, so that no letter can pass for another"
        )));
    }
    if text.trim() != text {
        return Err(CardError::Invalid(format!(
            "{what} must not start or end with a space"
        )));
    }
    Ok(())
}

pub(super) fn cleaned(raw: &str) -> Option<String> {
    let line = crate::agents::plain_words(&visible(raw));
    (!line.is_empty()).then_some(line)
}

#[derive(Debug, Default)]
pub(super) struct Tail {
    lines: VecDeque<String>,
    partial: String,
}

impl Tail {
    pub(super) fn push(&mut self, raw: &str) {
        self.partial.push_str(raw);
        while let Some(end) = self.partial.find('\n') {
            let line: String = self.partial.drain(..=end).collect();
            self.keep(&line);
        }
        if self.partial.len() > 4096 {
            let line = std::mem::take(&mut self.partial);
            self.keep(&line);
        }
    }

    fn keep(&mut self, raw: &str) {
        let Some(line) = cleaned(raw) else { return };
        if self.lines.len() == KEPT_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    pub(super) fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.lines.iter().cloned().collect();
        if let Some(line) = cleaned(&self.partial) {
            if lines.len() == KEPT_LINES {
                lines.remove(0);
            }
            lines.push(line);
        }
        lines
    }
}

pub(super) fn last_lines(text: &str) -> Vec<String> {
    let mut tail = Tail::default();
    tail.push(text);
    tail.lines()
}
