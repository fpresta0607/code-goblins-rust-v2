use super::SecretValue;
use serde_json::Value;
use std::fmt;
use zeroize::Zeroizing;

pub const REDACTED: &str = "[redacted]";
const ENCODED_FROM_BYTES: usize = 8;
const EDGE_MINIMUM_BYTES: usize = 4;
const STANDARD_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

#[derive(Clone, Default)]
pub struct Scrubber {
    forms: Vec<Zeroizing<String>>,
    longest: usize,
}

#[derive(Default)]
pub struct HeldText(Zeroizing<String>);

impl fmt::Debug for Scrubber {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Scrubber(..)")
    }
}

fn base64(bytes: &[u8], alphabet: &[u8; 64], padded: bool) -> String {
    let mut encoded = String::new();
    for group in bytes.chunks(3) {
        let joined = group
            .iter()
            .enumerate()
            .fold(0_u32, |joined, (index, byte)| {
                joined | u32::from(*byte) << (16 - 8 * index)
            });
        let characters = group.len() + 1;
        for index in 0..4 {
            if index < characters {
                encoded.push(char::from(
                    alphabet[(joined >> (18 - 6 * index)) as usize & 63],
                ));
            } else if padded {
                encoded.push('=');
            }
        }
    }
    encoded
}

fn percent(bytes: &[u8], upper: bool) -> String {
    bytes
        .iter()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(*byte).to_string()
            }
            _ if upper => format!("%{byte:02X}"),
            _ => format!("%{byte:02x}"),
        })
        .collect()
}

fn encodings(value: &str) -> Vec<String> {
    let mut forms = vec![value.to_owned()];
    if let Ok(quoted) = serde_json::to_string(value) {
        forms.push(quoted[1..quoted.len() - 1].to_owned());
    }
    if value.len() < ENCODED_FROM_BYTES {
        return forms;
    }
    let bytes = value.as_bytes();
    forms.push(percent(bytes, true));
    forms.push(percent(bytes, false));
    forms.push(hex::encode(bytes));
    forms.push(hex::encode_upper(bytes));
    for alphabet in [STANDARD_ALPHABET, URL_ALPHABET] {
        forms.push(base64(bytes, alphabet, true));
        for offset in 0..3 {
            let aligned = &bytes[offset..];
            let whole = &aligned[..aligned.len() / 3 * 3];
            if !whole.is_empty() {
                forms.push(base64(whole, alphabet, false));
            }
        }
    }
    forms
}

fn failure_table(pattern: &[u8]) -> Zeroizing<Vec<usize>> {
    let mut failure = Zeroizing::new(vec![0; pattern.len()]);
    let mut matched = 0;
    for index in 1..pattern.len() {
        while matched > 0 && pattern[index] != pattern[matched] {
            matched = failure[matched - 1];
        }
        if pattern[index] == pattern[matched] {
            matched += 1;
        }
        failure[index] = matched;
    }
    failure
}

fn longest_overlap(text: &[u8], pattern: &[u8]) -> usize {
    let window = &text[text.len().saturating_sub(pattern.len().saturating_sub(1))..];
    let failure = failure_table(pattern);
    let mut matched = 0;
    for byte in window {
        while matched > 0 && pattern[matched] != *byte {
            matched = failure[matched - 1];
        }
        if pattern[matched] == *byte {
            matched += 1;
        }
    }
    matched
}

fn longest_reversed_overlap(text: &[u8], pattern: &[u8]) -> usize {
    let window: Zeroizing<Vec<u8>> = Zeroizing::new(
        text[..text.len().min(pattern.len().saturating_sub(1))]
            .iter()
            .rev()
            .copied()
            .collect(),
    );
    let reversed: Zeroizing<Vec<u8>> = Zeroizing::new(pattern.iter().rev().copied().collect());
    longest_overlap(&window, &reversed)
}

fn spanning_end(earlier: &[u8], text: &[u8], pattern: &[u8]) -> usize {
    let failure = failure_table(pattern);
    let reach = text.len().min(pattern.len().saturating_sub(1));
    let mut matched = 0;
    let mut end = 0;
    for (index, byte) in earlier.iter().chain(&text[..reach]).enumerate() {
        while matched > 0 && pattern[matched] != *byte {
            matched = failure[matched - 1];
        }
        if pattern[matched] == *byte {
            matched += 1;
        }
        if matched == pattern.len() {
            let finish = index + 1;
            if finish > earlier.len() && finish - pattern.len() < earlier.len() {
                end = finish - earlier.len();
            }
            matched = failure[matched - 1];
        }
    }
    end
}

impl Scrubber {
    pub fn new<'a>(secrets: impl IntoIterator<Item = &'a SecretValue>) -> Self {
        let mut forms: Vec<String> = secrets
            .into_iter()
            .flat_map(|secret| encodings(secret.reveal()))
            .filter(|form| !form.is_empty())
            .collect();
        forms.sort_by(|left, right| right.len().cmp(&left.len()).then(left.cmp(right)));
        forms.dedup();
        Self {
            longest: forms.first().map_or(0, String::len),
            forms: forms.into_iter().map(Zeroizing::new).collect(),
        }
    }

    pub fn scrub(&self, text: &str) -> String {
        let mut scrubbed = text.to_owned();
        for form in &self.forms {
            if scrubbed.contains(form.as_str()) {
                scrubbed = scrubbed.replace(form.as_str(), REDACTED);
            }
        }
        scrubbed
    }

    pub fn scrub_edges(&self, text: &str) -> String {
        let scrubbed = self.scrub(text);
        if scrubbed.len() >= EDGE_MINIMUM_BYTES
            && self
                .forms
                .iter()
                .any(|form| form.contains(scrubbed.as_str()))
        {
            return REDACTED.into();
        }
        let tail = self.longest_edge(|form| longest_overlap(scrubbed.as_bytes(), form));
        let head = self.longest_edge(|form| longest_reversed_overlap(scrubbed.as_bytes(), form));
        if head + tail >= scrubbed.len() && head + tail > 0 {
            return REDACTED.into();
        }
        let mut edged = String::new();
        if head > 0 {
            edged.push_str(REDACTED);
        }
        edged.push_str(&scrubbed[head..scrubbed.len() - tail]);
        if tail > 0 {
            edged.push_str(REDACTED);
        }
        edged
    }

    fn longest_edge(&self, overlap: impl Fn(&[u8]) -> usize) -> usize {
        self.forms
            .iter()
            .map(|form| overlap(form.as_bytes()))
            .filter(|length| *length >= EDGE_MINIMUM_BYTES)
            .max()
            .unwrap_or(0)
    }

    pub fn scrub_json(&self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.scrub(text),
            Value::Array(values) => values.iter_mut().for_each(|value| self.scrub_json(value)),
            Value::Object(values) => values.values_mut().for_each(|value| self.scrub_json(value)),
            _ => {}
        }
    }

    fn pending(&self, text: &str) -> usize {
        self.forms
            .iter()
            .map(|form| longest_overlap(text.as_bytes(), form.as_bytes()))
            .max()
            .unwrap_or(0)
    }

    pub fn continue_text(&self, earlier: &mut HeldText, text: &str) -> (String, usize) {
        let head = self
            .forms
            .iter()
            .map(|form| spanning_end(earlier.0.as_bytes(), text.as_bytes(), form.as_bytes()))
            .max()
            .unwrap_or(0);
        let mut window = std::mem::take(&mut earlier.0);
        window.push_str(text);
        let mut start = window.len().saturating_sub(self.longest.saturating_sub(1));
        while !window.is_char_boundary(start) {
            start += 1;
        }
        earlier.0 = Zeroizing::new(window[start..].to_owned());
        let mut whole = String::new();
        if head > 0 {
            whole.push_str(REDACTED);
        }
        whole.push_str(&self.scrub(&text[head..]));
        let pending = self.pending(&whole);
        (whole, pending)
    }

    pub fn push(&self, held: &mut HeldText, chunk: &str) -> String {
        let mut joined = std::mem::take(&mut held.0);
        joined.push_str(chunk);
        let mut scrubbed = self.scrub(&joined);
        let keep = self.pending(&scrubbed);
        held.0 = Zeroizing::new(scrubbed.split_off(scrubbed.len() - keep));
        scrubbed
    }

    pub fn flush(&self, held: &mut HeldText) -> String {
        self.scrub(&std::mem::take(&mut held.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "sk-or-recognisable-0451";

    fn scrubber(values: &[&str]) -> Scrubber {
        let secrets: Vec<SecretValue> = values
            .iter()
            .map(|value| SecretValue::new((*value).into()).unwrap())
            .collect();
        Scrubber::new(&secrets)
    }

    fn streamed(scrubber: &Scrubber, chunks: &[&str]) -> String {
        let mut held = HeldText::default();
        let mut written = String::new();
        for chunk in chunks {
            written.push_str(&scrubber.push(&mut held, chunk));
        }
        written.push_str(&scrubber.flush(&mut held));
        written
    }

    #[test]
    fn a_value_split_at_every_point_across_two_chunks_never_reaches_the_output() {
        let scrubber = scrubber(&[KEY]);
        let text = format!("before {KEY} after");

        for split in 1..text.len() {
            let written = streamed(&scrubber, &[&text[..split], &text[split..]]);

            assert_eq!(written, "before [redacted] after", "split at {split}");
        }
    }

    #[test]
    fn a_value_split_at_every_pair_of_points_across_three_chunks_never_reaches_the_output() {
        let scrubber = scrubber(&[KEY]);
        let text = format!("a{KEY}b");

        for first in 1..text.len() {
            for second in first + 1..text.len() {
                let written = streamed(
                    &scrubber,
                    &[&text[..first], &text[first..second], &text[second..]],
                );

                assert_eq!(written, "a[redacted]b", "split at {first} and {second}");
            }
        }
    }

    #[test]
    fn text_that_only_resembles_the_start_of_a_value_is_written_once_the_stream_ends() {
        let scrubber = scrubber(&[KEY]);

        let written = streamed(&scrubber, &["ends with sk-or", "-something else"]);

        assert_eq!(written, "ends with sk-or-something else");
    }

    #[test]
    fn every_common_encoding_of_a_value_is_removed() {
        let quoted = "pass\"word\\recognisable";
        let scrubber = scrubber(&[KEY, quoted]);
        let mut texts = Vec::new();
        for alphabet in [STANDARD_ALPHABET, URL_ALPHABET] {
            for padding in ["", "x", "xy"] {
                let blob = format!("{padding}{KEY}tail");
                texts.push(base64(blob.as_bytes(), alphabet, true));
            }
        }
        texts.push(percent(KEY.as_bytes(), true));
        texts.push(percent(format!("{KEY}/").as_bytes(), false));
        texts.push(hex::encode(KEY));
        texts.push(hex::encode_upper(KEY));
        texts.push(serde_json::to_string(quoted).unwrap());
        texts.push(serde_json::json!({"nested": quoted}).to_string());

        for text in texts {
            let scrubbed = scrubber.scrub(&format!("<{text}>"));

            assert!(scrubbed.contains(REDACTED), "{text} was not scrubbed");
            for form in encodings(KEY).iter().chain(&encodings(quoted)) {
                assert!(
                    !scrubbed.contains(form.as_str()),
                    "{form} survived in {scrubbed}"
                );
            }
        }
    }

    #[test]
    fn a_value_split_across_separate_records_is_cut_at_both_edges() {
        let scrubber = scrubber(&[KEY]);

        for split in 1..KEY.len() {
            let first = scrubber.scrub_edges(&format!("tool says {}", &KEY[..split]));
            let second = scrubber.scrub_edges(&format!("{} then more", &KEY[split..]));
            let joined = format!("{first}{second}");

            assert!(!joined.contains(KEY), "split at {split}: {joined}");
        }
        for (first, second) in [(4, 12), (6, 15), (9, 18)] {
            let middle = scrubber.scrub_edges(&KEY[first..second]);
            assert_eq!(middle, REDACTED);
        }
    }

    #[test]
    fn a_record_that_finishes_a_value_begun_in_the_last_record_is_cut_where_it_ends() {
        let scrubber = scrubber(&[KEY]);

        for split in 1..KEY.len() {
            let mut earlier = HeldText::default();
            let (first, pending) =
                scrubber.continue_text(&mut earlier, &format!("tool says {}", &KEY[..split]));
            let (second, _) =
                scrubber.continue_text(&mut earlier, &format!("{} then more", &KEY[split..]));

            assert_eq!(pending, split, "split at {split}");
            assert_eq!(&first[..first.len() - pending], "tool says ");
            assert_eq!(second, "[redacted] then more", "split at {split}");
        }
        let mut earlier = HeldText::default();
        scrubber.continue_text(&mut earlier, "a whole record");
        assert_eq!(
            scrubber.continue_text(&mut earlier, "-or-recognisable starts plainly"),
            ("-or-recognisable starts plainly".to_owned(), 0)
        );
    }

    #[test]
    fn the_longest_value_in_repeated_text_is_scrubbed_in_linear_work() {
        let longest = "a".repeat(crate::secrets::value::MAX_SECRET_BYTES);
        let scrubber = scrubber(&[&longest]);
        let mut held = HeldText::default();

        let written = scrubber.push(&mut held, &"a".repeat(2 * longest.len() + 7));
        let mut earlier = HeldText::default();
        let (whole, pending) = scrubber.continue_text(&mut earlier, &"a".repeat(longest.len() - 1));

        assert_eq!(written, REDACTED.repeat(2));
        assert_eq!(scrubber.flush(&mut held), "aaaaaaa");
        assert_eq!(pending, whole.len());
    }

    #[test]
    fn json_values_are_scrubbed_in_every_string() {
        let scrubber = scrubber(&[KEY]);
        let mut value = serde_json::json!({"a": [format!("x {KEY} y")], "b": KEY, "c": 4});

        scrubber.scrub_json(&mut value);

        assert!(!value.to_string().contains("recognisable"));
        assert_eq!(value["c"], 4);
    }
}
