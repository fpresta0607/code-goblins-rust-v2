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
        let tail = self.longest_edge(&scrubbed, |form, length| {
            form.get(..length)
                .filter(|prefix| scrubbed.ends_with(prefix))
                .is_some()
        });
        let head = self.longest_edge(&scrubbed, |form, length| {
            form.get(form.len() - length..)
                .filter(|suffix| scrubbed.starts_with(suffix))
                .is_some()
        });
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

    fn longest_edge(&self, text: &str, matches: impl Fn(&str, usize) -> bool) -> usize {
        let mut longest = 0;
        for form in &self.forms {
            let limit = form.len().min(text.len() + 1);
            for length in (EDGE_MINIMUM_BYTES.max(longest + 1)..limit).rev() {
                if matches(form, length) {
                    longest = length;
                    break;
                }
            }
        }
        longest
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
        let mut keep = 0;
        for form in &self.forms {
            for (length, _) in form.char_indices().skip(1) {
                if length > keep && length <= text.len() && text.ends_with(&form[..length]) {
                    keep = length;
                }
            }
        }
        keep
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
    fn json_values_are_scrubbed_in_every_string() {
        let scrubber = scrubber(&[KEY]);
        let mut value = serde_json::json!({"a": [format!("x {KEY} y")], "b": KEY, "c": 4});

        scrubber.scrub_json(&mut value);

        assert!(!value.to_string().contains("recognisable"));
        assert_eq!(value["c"], 4);
    }
}
