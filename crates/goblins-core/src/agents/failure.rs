//! Why an agent cannot work, in a form the owner can read: a category, the
//! agent's or provider's own words, and the time to try again when one is
//! stated. The words are bounded and credential-looking text is removed.

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_MESSAGE: usize = 480;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCategory {
    NotSignedIn,
    UsageLimit,
    NotInstalled,
    Crashed,
    TimedOut,
    NoAnswer,
    InstallFailed,
    NoSandbox,
    Unsupported,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFailure {
    pub category: FailureCategory,
    /// What the agent, the provider or the installer said, bounded and redacted.
    pub message: String,
    /// When the provider said to try again, if it said so.
    pub retry_at_ms: Option<i64>,
    pub at_ms: i64,
}

impl AgentFailure {
    pub(crate) fn new(category: FailureCategory, message: &str) -> Self {
        Self {
            category,
            message: plain(message),
            retry_at_ms: None,
            at_ms: crate::state::now_ms(),
        }
    }

    pub(crate) fn stated(category: FailureCategory, message: &str) -> Self {
        Self {
            message: one_line(split_words(message).map(str::to_owned)),
            ..Self::new(category, "")
        }
    }

    pub(crate) fn recorded_at(self, now: i64) -> Self {
        let stated_wait = self
            .retry_at_ms
            .and_then(|retry_at| retry_at.checked_sub(self.at_ms))
            .filter(|wait| (1..=MAX_WAIT_MS).contains(wait));
        Self {
            retry_at_ms: stated_wait.and_then(|wait| now.checked_add(wait)),
            at_ms: now,
            ..self
        }
    }

    /// The failure as one sentence for a place that shows a single line.
    pub fn sentence(&self) -> String {
        let lead = match self.category {
            FailureCategory::NotSignedIn => "The agent is not signed in",
            FailureCategory::UsageLimit => "The provider's usage limit was reached",
            FailureCategory::NotInstalled => "The agent's program is missing",
            FailureCategory::Crashed => "The agent stopped before it answered",
            FailureCategory::TimedOut => "The agent did not answer in time",
            FailureCategory::NoAnswer => "The agent ended the turn without an answer",
            FailureCategory::InstallFailed => "The agent could not be installed",
            FailureCategory::NoSandbox => "The agent cannot run in its sandbox",
            FailureCategory::Unsupported => "The agent cannot take this message",
            FailureCategory::Other => "The agent reported an error",
        };
        format!("{lead}: {}", self.message)
    }
}

const AUTH_REQUIRED: i32 = -32000;
const MAX_WAIT_MS: i64 = 60 * 24 * 3_600_000;

/// What an agent's JSON-RPC error says, in its own words: the message, and
/// the detail it attached when that adds something.
fn words(message: &str, data: Option<&Value>) -> String {
    let detail = match data {
        Some(Value::String(text)) => Some(text.as_str()),
        Some(Value::Object(fields)) => ["details", "detail", "message", "error", "reason"]
            .iter()
            .find_map(|name| fields.get(*name).and_then(Value::as_str)),
        _ => None,
    };
    match detail.filter(|detail| !detail.trim().is_empty() && *detail != message) {
        Some(detail) if message.trim().is_empty() => detail.to_owned(),
        Some(detail) => format!("{message}: {detail}"),
        None => message.to_owned(),
    }
}

/// A status number that stands alone, so `429` matches and `14290` does not.
fn has_number(text: &str, number: &str) -> bool {
    text.match_indices(number).any(|(start, _)| {
        let digit = |index: Option<usize>| {
            index
                .and_then(|index| text.as_bytes().get(index))
                .is_some_and(u8::is_ascii_digit)
        };
        !digit(start.checked_sub(1)) && !digit(Some(start + number.len()))
    })
}

/// Read an error an agent returned over ACP. The protocol's own code says an
/// agent is not signed in; otherwise the category is read from the words every
/// provider uses for these conditions, never from which agent it is.
pub(crate) fn from_agent(code: i32, message: &str, data: Option<&Value>) -> AgentFailure {
    let words = words(message, data);
    let lower = words.to_ascii_lowercase();
    let says = |phrases: &[&str]| phrases.iter().any(|phrase| lower.contains(phrase));
    let category = if code == AUTH_REQUIRED {
        FailureCategory::NotSignedIn
    } else if says(&[
        "usage limit",
        "rate limit",
        "quota",
        "limit reached",
        "limit exceeded",
        "too many requests",
        "out of credits",
        "insufficient credit",
    ]) || has_number(&lower, "429")
    {
        FailureCategory::UsageLimit
    } else if says(&[
        "not logged in",
        "not signed in",
        "logged out",
        "signed out",
        "login required",
        "please log in",
        "please sign in",
        "/login",
        "authentication required",
        "unauthenticated",
        "unauthorized",
        "invalid api key",
    ]) || has_number(&lower, "401")
    {
        FailureCategory::NotSignedIn
    } else {
        FailureCategory::Other
    };
    let mut failure = AgentFailure::new(category, &words);
    failure.retry_at_ms = retry_at(&words, data, failure.at_ms);
    failure
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_based = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_based + 2) / 5 + 1;
    let month = if march_based < 10 {
        march_based + 3
    } else {
        march_based - 9
    };
    (era * 400 + year_of_era + i64::from(month <= 2), month, day)
}

pub fn utc_time(at_ms: i64) -> String {
    let (year, month, day) = civil_from_days(at_ms.div_euclid(86_400_000));
    let second = at_ms.rem_euclid(86_400_000) / 1_000;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second / 3_600,
        second / 60 % 60,
        second % 60
    )
}

/// An RFC 3339 timestamp at the start of `text`, as Unix milliseconds.
fn rfc3339(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let number = |from: usize, to: usize| -> Option<i64> {
        let digits = bytes.get(from..to)?;
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then(|| std::str::from_utf8(digits).ok()?.parse().ok())
            .flatten()
    };
    let is = |index: usize, expected: &[u8]| bytes.get(index).is_some_and(|b| expected.contains(b));
    if !(is(4, b"-") && is(7, b"-") && is(10, b"Tt ") && is(13, b":") && is(16, b":")) {
        return None;
    }
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut index = 19;
    let mut millis = 0;
    if is(index, b".") {
        let start = index + 1;
        index = start;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        let fraction = format!("{:0<3}", &text[start..index.min(start + 3)]);
        millis = fraction.parse().ok()?;
    }
    let offset_minutes = if is(index, b"Zz") {
        0
    } else if is(index, b"+-") && is(index + 3, b":") {
        let minutes = number(index + 1, index + 3)? * 60 + number(index + 4, index + 6)?;
        if bytes[index] == b'-' {
            -minutes
        } else {
            minutes
        }
    } else {
        // A time with no zone cannot be placed.
        return None;
    };
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second
        - offset_minutes * 60;
    Some(seconds * 1_000 + millis)
}

fn unit_ms(unit: &str) -> Option<i64> {
    match unit.trim_end_matches(['.', ',', ';', ')']) {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(1_000),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(60_000),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(3_600_000),
        "d" | "day" | "days" => Some(86_400_000),
        _ => None,
    }
}

/// A wait such as `2 hours 5 minutes` or `3h 20m` after the word `in`.
fn stated_wait(lower: &str) -> Option<i64> {
    if !["again", "retry", "reset", "available", "wait"]
        .iter()
        .any(|word| lower.contains(word))
    {
        return None;
    }
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let start = tokens.iter().position(|token| *token == "in")? + 1;
    let mut total = 0_i64;
    let mut index = start;
    while let Some(token) = tokens.get(index) {
        let digits = token.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(amount) = token[..digits].parse::<i64>() else {
            break;
        };
        let (unit, used) = match &token[digits..] {
            "" => (tokens.get(index + 1).copied().unwrap_or_default(), 2),
            glued => (glued, 1),
        };
        let Some(unit) = unit_ms(unit) else {
            break;
        };
        total = total.checked_add(amount.checked_mul(unit)?)?;
        index += used;
    }
    (index > start).then_some(total)
}

/// A number or timestamp a provider attached under a name such as `retryAfter`.
fn structured(data: &Value, now: i64) -> Option<i64> {
    let fields = data.as_object()?;
    fields.iter().find_map(|(name, value)| {
        let name: String = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        let number = value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()));
        match name.as_str() {
            "retryafter" | "retryafterseconds" | "retryaftersecs" | "resetsinseconds"
            | "resetinseconds" => Some(now.checked_add(number?.checked_mul(1_000)?)?),
            "retryafterms" => now.checked_add(number?),
            "resetsat" | "resetat" | "retryat" | "resettime" => match number {
                // Seconds since 1970, or milliseconds when the number is that large.
                Some(at) if at < 100_000_000_000 => at.checked_mul(1_000),
                Some(at) => Some(at),
                None => value.as_str().and_then(|text| rfc3339(text.trim())),
            },
            _ => None,
        }
    })
}

/// When the provider said to try again, as Unix milliseconds. Only a time that
/// is stated and can be placed is returned: a clock time without a date or a
/// zone is left to the provider's own words.
pub(crate) fn retry_at(words: &str, data: Option<&Value>, now: i64) -> Option<i64> {
    let lower = words.to_ascii_lowercase();
    let stamped = || {
        words
            .char_indices()
            .filter(|(_, c)| c.is_ascii_digit())
            .find_map(|(start, _)| rfc3339(&words[start..]))
    };
    let epoch = || {
        // Seconds since 1970 written out, as some providers append them.
        lower
            .split(|c: char| !c.is_ascii_digit())
            .filter(|token| token.len() == 10)
            .find_map(|token| token.parse::<i64>().ok()?.checked_mul(1_000))
            .filter(|_| lower.contains("limit") || lower.contains("reset"))
    };
    data.and_then(|data| structured(data, now))
        .or_else(stamped)
        .or_else(|| stated_wait(&lower).and_then(|wait| now.checked_add(wait)))
        .or_else(epoch)
        .filter(|at| *at > now && *at - now <= MAX_WAIT_MS)
}

/// A turn's failure as the wrapper leaves it beside the journal, for the
/// controller to copy onto the turn record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TurnFailureReport {
    pub turn_id: String,
    #[serde(flatten)]
    pub failure: AgentFailure,
}

impl TurnFailureReport {
    pub(crate) fn into_failure(self, now: i64) -> AgentFailure {
        AgentFailure {
            message: plain(&self.failure.message),
            ..self.failure
        }
        .recorded_at(now)
    }
}

const REDACTED: &str = "[redacted]";
const QUOTES_AND_BRACKETS: [char; 8] = ['"', '\'', '`', '(', '[', '{', '<', ','];
const TOKEN_SYMBOLS: &str = "_-+/=";
const SEPARATORS: [&str; 4] = ["=", ":", ":=", "=>"];
const MIN_SHORT_TOKEN: usize = 16;
const MIN_RANDOM_TOKEN: usize = 24;
const MIN_ONE_CLASS_TOKEN: usize = 32;
const MIN_RANDOM_BITS_PER_CHARACTER: f64 = 3.5;
const MIN_ONE_CLASS_BITS_PER_CHARACTER: f64 = 4.2;
const MAX_WORD_SEGMENT: usize = 10;

fn names_a_secret(name: &str) -> bool {
    let name = name
        .trim_matches(QUOTES_AND_BRACKETS)
        .trim_start_matches('-');
    !name.is_empty() && crate::integrations::sensitive_variable_name(name)
}

fn bits_per_character(token: &str) -> f64 {
    let mut counts = [0_u32; 128];
    for byte in token.bytes() {
        counts[usize::from(byte & 0x7f)] += 1;
    }
    let length = token.len() as f64;
    counts
        .iter()
        .filter(|count| **count > 0)
        .map(|count| {
            let share = f64::from(*count) / length;
            -share * share.log2()
        })
        .sum()
}

fn classes(token: &str) -> (bool, bool, bool) {
    let has = |kind: fn(&char) -> bool| token.chars().any(|c| kind(&c));
    (
        has(char::is_ascii_uppercase),
        has(char::is_ascii_lowercase),
        has(char::is_ascii_digit),
    )
}

fn hyphenated_words(token: &str) -> bool {
    let segments = || token.split('-');
    token.contains('-')
        && segments().all(|segment| {
            (1..=MAX_WORD_SEGMENT).contains(&segment.len())
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
        && segments().any(|segment| {
            segment.len() >= 3 && segment.bytes().all(|byte| byte.is_ascii_lowercase())
        })
}

fn random_looking(word: &str) -> bool {
    let token =
        word.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || TOKEN_SYMBOLS.contains(c)));
    let shaped = !token.starts_with('/')
        && !hyphenated_words(token)
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || TOKEN_SYMBOLS.contains(c));
    let (upper, lower, digit) = classes(token);
    let bits = bits_per_character(token);
    let mixed = (upper || lower) && digit && bits >= MIN_RANDOM_BITS_PER_CHARACTER;
    shaped
        && match token.len() {
            0..MIN_SHORT_TOKEN => false,
            MIN_SHORT_TOKEN..MIN_RANDOM_TOKEN => upper && lower && mixed,
            MIN_RANDOM_TOKEN..MIN_ONE_CLASS_TOKEN => mixed,
            _ => mixed || bits >= MIN_ONE_CLASS_BITS_PER_CHARACTER,
        }
}

fn looks_secret(part: &str) -> bool {
    crate::integrations::value_looks_like_credential(part.trim_matches(QUOTES_AND_BRACKETS))
        || random_looking(part)
}

fn secret_pair(word: &str) -> Option<String> {
    let separator = word.find(['=', ':'])?;
    let (name, value) = (&word[..separator], &word[separator + 1..]);
    (!value.is_empty() && names_a_secret(name))
        .then(|| format!("{name}{}{REDACTED}", &word[separator..=separator]))
}

fn hidden(part: &str) -> String {
    secret_pair(part).unwrap_or_else(|| {
        if looks_secret(part) {
            REDACTED.to_owned()
        } else {
            part.to_owned()
        }
    })
}

fn each_part(text: &str, separators: &[char], redact: &dyn Fn(&str) -> String) -> String {
    text.split_inclusive(separators)
        .map(|chunk| match chunk.chars().next_back() {
            Some(last) if separators.contains(&last) => {
                format!("{}{last}", redact(&chunk[..chunk.len() - last.len_utf8()]))
            }
            _ => redact(chunk),
        })
        .collect()
}

fn address_without_secrets(text: &str) -> String {
    let Some(start) = text.find("://") else {
        let path = text.trim_start_matches('/');
        let (upper, lower, digit) = classes(path);
        if path.contains('/')
            && path.len() >= MIN_ONE_CLASS_TOKEN
            && upper
            && lower
            && digit
            && random_looking(path)
        {
            return format!("{}{REDACTED}", &text[..text.len() - path.len()]);
        }
        return each_part(text, &['/'], &|segment| {
            each_part(segment, &[';', '&'], &hidden)
        });
    };
    let (lead, rest) = (&text[..start], &text[start + 3..]);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let host = match authority.rsplit_once('@') {
        Some((_, host)) => format!("{REDACTED}@{host}"),
        None => authority.to_owned(),
    };
    let tail = match tail.find(['?', '#']) {
        Some(index) => format!("{}?{REDACTED}", address_without_secrets(&tail[..index])),
        None => address_without_secrets(tail),
    };
    format!("{}://{host}{tail}", each_part(lead, &[';', '&'], &hidden))
}

fn redact_word(word: &str) -> Option<String> {
    let kept = each_part(word, &[','], &|piece| {
        if piece.contains("://") {
            address_without_secrets(piece)
        } else {
            each_part(piece, &[';', '&'], &hidden)
        }
    });
    (kept != word).then_some(kept)
}

pub(crate) fn after_the_cut(text: &str) -> &str {
    text.split_once('\n')
        .or_else(|| text.split_once(char::is_whitespace))
        .map_or("", |(_, rest)| rest)
}

fn introduces_a_secret(word: &str) -> bool {
    let bare = word.trim_end_matches(['"', '\'']);
    bare.eq_ignore_ascii_case("bearer")
        || bare.eq_ignore_ascii_case("basic")
        || (bare.ends_with([':', '=']) && names_a_secret(&bare[..bare.len() - 1]))
        || (bare.starts_with('-') && !bare.contains('=') && names_a_secret(bare))
}

fn one_line(words: impl Iterator<Item = String>) -> String {
    let line = words.collect::<Vec<_>>().join(" ");
    let line = crate::shows::STACKED_MARKS.replace_all(&line, "$1");
    match line.char_indices().nth(MAX_MESSAGE) {
        Some((end, _)) => format!("{}...", &line[..end]),
        None => line.into_owned(),
    }
}

fn split_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
}

/// One bounded line of someone else's words, safe to store and show.
pub(crate) fn plain(text: &str) -> String {
    let mut hides_next = false;
    let mut named = false;
    one_line(split_words(text).map(|word| {
        let introduces = introduces_a_secret(word) || (named && SEPARATORS.contains(&word));
        let scheme = word.eq_ignore_ascii_case("bearer") || word.eq_ignore_ascii_case("basic");
        let kept = if hides_next && !scheme {
            REDACTED.to_owned()
        } else if introduces {
            word.to_owned()
        } else {
            redact_word(word).unwrap_or_else(|| word.to_owned())
        };
        hides_next = introduces;
        named = names_a_secret(word);
        kept
    }))
}

#[cfg(test)]
pub(crate) fn made_up_value(index: u64, length: usize) -> String {
    let classes: [Vec<char>; 3] = [
        ('a'..='z').collect(),
        ('A'..='Z').collect(),
        ('0'..='9').collect(),
    ];
    let mut state = index.wrapping_add(1);
    (0..length)
        .map(|position| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let class = &classes[position % classes.len()];
            class[usize::try_from(state >> 33).unwrap_or_default() % class.len()]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_written_in_utc_reads_back_to_the_same_second() {
        for (at_ms, written) in [
            (0, "1970-01-01T00:00:00Z"),
            (8_200_000, "1970-01-01T02:16:40Z"),
            (951_868_799_999, "2000-02-29T23:59:59Z"),
            (951_868_800_000, "2000-03-01T00:00:00Z"),
            (1_798_761_599_999, "2026-12-31T23:59:59Z"),
        ] {
            assert_eq!(utc_time(at_ms), written, "{at_ms}");
            assert_eq!(rfc3339(written), Some(at_ms - at_ms % 1_000), "{written}");
        }
    }

    fn base64url(text: &str) -> String {
        let symbols: Vec<char> = ('A'..='Z')
            .chain('a'..='z')
            .chain('0'..='9')
            .chain(['-', '_'])
            .collect();
        text.as_bytes()
            .chunks(3)
            .flat_map(|chunk| {
                let bits = chunk
                    .iter()
                    .fold(0_u32, |bits, byte| (bits << 8) | u32::from(*byte))
                    << (8 * (3 - chunk.len()));
                (0..=chunk.len()).map(move |at| (bits >> (18 - 6 * at)) & 63)
            })
            .map(|index| symbols[index as usize])
            .collect()
    }

    #[test]
    fn a_made_up_value_is_the_same_for_the_same_index_and_mixes_every_class() {
        let value = made_up_value(7, 24);

        assert_eq!(value, made_up_value(7, 24));
        assert_ne!(value, made_up_value(8, 24));
        assert_eq!(value.len(), 24);
        assert_eq!(classes(&value), (true, true, true));
    }

    #[test]
    fn someone_elses_words_are_kept_to_one_bounded_line_without_credentials() {
        let text = plain(
            "npm error\n  fetch https://user:hunter2@registry.example/pkg failed\twith \
             Authorization: Bearer abc.def and OPENAI_API_KEY=sk-live-123 or sk-other",
        );

        assert_eq!(
            text,
            "npm error fetch https://[redacted]@registry.example/pkg failed with \
             Authorization: Bearer [redacted] and OPENAI_API_KEY=[redacted] or [redacted]"
        );
        assert_eq!(plain(&"é".repeat(2000)).chars().count(), MAX_MESSAGE + 3);
    }

    #[test]
    fn an_unknown_secret_in_someone_elses_words_never_reaches_the_record() {
        let signed_value = [r#"{"alg":"HS256"}"#, r#"{"sub":"owner"}"#, "signature"]
            .map(base64url)
            .join(".");
        let signed = signed_value.as_str();
        let leaked_id = ["akia", "notarealaccount1"].concat().to_ascii_uppercase();
        let access = leaked_id.as_str();
        let random_value = made_up_value(1, 32);
        let random = random_value.as_str();
        for (text, leaked) in [
            (
                "Open https://auth.example.com/device?code=ABCD-1234&state=s3cr3t to sign in",
                "ABCD-1234",
            ),
            (
                "Open https://auth.example.com/device?code=ABCD-1234&state=s3cr3t to sign in",
                "s3cr3t",
            ),
            (
                "fetch https://owner:hunter2@registry.example/pkg failed",
                "hunter2",
            ),
            (
                r#"config {"api_key": "plainvalue77"} was refused"#,
                "plainvalue77",
            ),
            (
                r#"config {"client_secret":"plainvalue77"} was refused"#,
                "plainvalue77",
            ),
            (&format!("token {signed} expired"), signed),
            (&format!("the agent printed {random} and stopped"), random),
            (&format!("access key {access} is not valid"), access),
        ] {
            let kept = plain(text);
            assert!(!kept.contains(leaked), "{leaked} kept in {kept}");
        }
    }

    #[test]
    fn a_secret_beside_an_address_spaced_from_its_name_or_short_never_reaches_the_record() {
        let hooked = made_up_value(2, 24);
        let flagged = made_up_value(3, 12);
        let segments = [
            made_up_value(4, 11),
            made_up_value(5, 12),
            made_up_value(6, 12),
        ];
        let short = made_up_value(7, 20);
        let letters: String = made_up_value(8, 60)
            .chars()
            .filter(char::is_ascii_alphabetic)
            .take(34)
            .collect();
        for (text, leaked) in [
            (
                r#"config {"u":"https://a","api_key":"abcdef12"} refused"#.to_owned(),
                "abcdef12",
            ),
            (
                "go to https://a.example/next=https://owner:hunter2@b.example/x now".to_owned(),
                "hunter2",
            ),
            (format!("hook https://hooks.example/T0/{hooked}"), &hooked),
            ("api_key=abc;url=https://a.example/".to_owned(), "=abc"),
            (
                "api_key = plainvalue77 was refused".to_owned(),
                "plainvalue77",
            ),
            (
                format!("ran login --password {flagged} --verbose"),
                &flagged,
            ),
            (
                format!("fetch https://hooks.example/{} failed", segments.join("/")),
                &segments[1],
            ),
            (r#""password" : "plainvalue77""#.to_owned(), "plainvalue77"),
            (format!("the agent printed {short} and stopped"), &short),
            (format!("the agent printed {letters} and stopped"), &letters),
        ] {
            let kept = plain(&text);
            assert!(!kept.contains(leaked), "{leaked} kept in {kept}");
        }
    }

    #[test]
    fn a_turn_failure_report_the_agent_could_rewrite_is_redacted_and_dated_when_the_engine_reads_it()
     {
        let printed = made_up_value(9, 32);
        let report = TurnFailureReport {
            turn_id: "turn-1".into(),
            failure: AgentFailure {
                category: FailureCategory::Other,
                message: format!("the agent printed {printed}"),
                retry_at_ms: None,
                at_ms: i64::MAX,
            },
        };

        let failure = report.into_failure(NOW);

        assert_eq!(failure.message, "the agent printed [redacted]");
        assert_eq!(failure.at_ms, NOW);
    }

    #[test]
    fn a_wait_stated_on_another_clock_starts_when_the_failure_is_recorded() {
        for (at_ms, retry_at_ms, expected) in [
            (5_000, Some(5_000 + HOUR), Some(NOW + HOUR)),
            (NOW + 7 * HOUR, Some(NOW + 9 * HOUR), Some(NOW + 2 * HOUR)),
            (0, Some(MAX_WAIT_MS), Some(NOW + MAX_WAIT_MS)),
            (0, Some(MAX_WAIT_MS + 1), None),
            (5_000, Some(5_000), None),
            (5_000, Some(4_000), None),
            (i64::MIN, Some(i64::MAX), None),
            (i64::MAX, Some(i64::MIN), None),
            (0, None, None),
        ] {
            let failure = AgentFailure {
                category: FailureCategory::UsageLimit,
                message: "Usage limit reached".into(),
                retry_at_ms,
                at_ms,
            }
            .recorded_at(NOW);

            assert_eq!(
                (failure.at_ms, failure.retry_at_ms),
                (NOW, expected),
                "{at_ms} {retry_at_ms:?}"
            );
        }
    }

    #[test]
    fn output_cut_inside_a_line_loses_that_line_not_its_secret_shape() {
        let value = made_up_value(10, 32);
        let printed = format!("export API_KEY={value}\nnpm error 404 Not Found\n");
        let cut = &printed[10..];

        let kept = plain(after_the_cut(cut));

        assert!(!kept.contains(&value[4..]), "{kept}");
        assert_eq!(kept, "npm error 404 Not Found");
        assert_eq!(
            after_the_cut("one long line without a break"),
            "long line without a break"
        );
    }

    #[test]
    fn plain_words_paths_and_addresses_without_secrets_stay_readable() {
        for text in [
            "Not logged in. Please run /login",
            "npm error 404 Not Found: @scope/fixture-agent@1.1.0 is not in the registry",
            "the program /home/owner/.local/share/goblins-v2/agents/fixture-agent/1.0.0/bin/agent exited",
            "You've hit your usage limit. Try again in 2 hours 5 minutes.",
            "see https://status.example.com/incidents for details",
            "Model claude-sonnet-4-5-20250929 is not available to this account",
            "gpt-4o-2024-08-06 refused the request",
            "see https://github.com/Org/RepoName/pull/123 for details",
        ] {
            assert_eq!(plain(text), text);
        }
        assert_eq!(
            plain("Open https://auth.example.com/device?code=ABCD-1234 to sign in"),
            "Open https://auth.example.com/device?[redacted] to sign in"
        );
    }

    const NOW: i64 = 1_798_000_000_000;
    const HOUR: i64 = 3_600_000;

    fn detailed(text: &str) -> Value {
        serde_json::json!({ "details": text })
    }

    #[test]
    fn a_missing_sign_in_is_known_by_the_protocol_code_or_by_the_words() {
        let by_code = from_agent(-32000, "Authentication required", None);
        let by_words = from_agent(
            -32603,
            "Internal error",
            Some(&detailed("Not logged in. Please run /login")),
        );
        let by_key = from_agent(-32603, "Internal error", Some(&"Invalid API key".into()));

        for failure in [by_code, by_words, by_key] {
            assert_eq!(failure.category, FailureCategory::NotSignedIn);
            assert_eq!(failure.retry_at_ms, None);
        }
    }

    #[test]
    fn a_usage_limit_is_known_by_the_words_and_keeps_the_stated_retry_time() {
        let failure = from_agent(
            -32603,
            "Internal error",
            Some(&detailed(
                "You've hit your usage limit. Try again in 2 hours 5 minutes.",
            )),
        );

        assert_eq!(failure.category, FailureCategory::UsageLimit);
        assert_eq!(
            failure.message,
            "Internal error: You've hit your usage limit. Try again in 2 hours 5 minutes."
        );
        assert_eq!(
            failure.retry_at_ms,
            Some(failure.at_ms + 2 * HOUR + 5 * 60_000)
        );
        for words in [
            "Rate limit exceeded",
            "429 Too Many Requests",
            "quota exhausted",
        ] {
            assert_eq!(
                from_agent(-32603, words, None).category,
                FailureCategory::UsageLimit,
                "{words}"
            );
        }
    }

    #[test]
    fn a_retry_time_is_read_from_the_forms_a_provider_states_it_in() {
        let reset = 1_798_859_045_000; // 2027-01-02T03:04:05Z
        for (words, data, expected) in [
            (
                "Try again in 2 hours 5 minutes.",
                None,
                NOW + 2 * HOUR + 300_000,
            ),
            ("limit resets in 3h 20m", None, NOW + 3 * HOUR + 1_200_000),
            ("retry in 45 seconds", None, NOW + 45_000),
            ("Your limit will reset at 2027-01-02T03:04:05Z", None, reset),
            ("resets 2027-01-02T05:04:05.250+02:00", None, reset + 250),
            ("Claude usage limit reached|1798859045", None, reset),
            (
                "limit",
                Some(serde_json::json!({"retryAfter": 90})),
                NOW + 90_000,
            ),
            (
                "limit",
                Some(serde_json::json!({"retry_after_ms": 1500})),
                NOW + 1_500,
            ),
            (
                "limit",
                Some(serde_json::json!({"resets_at": 1_798_859_045})),
                reset,
            ),
            (
                "limit",
                Some(serde_json::json!({"resetsAt": "2027-01-02T03:04:05Z"})),
                reset,
            ),
        ] {
            assert_eq!(
                retry_at(words, data.as_ref(), NOW),
                Some(expected),
                "{words} {data:?}"
            );
        }
    }

    #[test]
    fn a_time_that_is_not_stated_or_cannot_be_placed_is_not_guessed() {
        for (words, data) in [
            ("Your limit resets at 5pm (America/Chicago)", None),
            ("Model not found", None),
            ("it failed in 3 files", None),
            ("limit reset at 2020-01-02T03:04:05Z", None),
            ("try again in 900 days", None),
            ("limit", Some(serde_json::json!({"retryAfter": -5}))),
            ("limit", Some(serde_json::json!({"retryAfter": "soon"}))),
        ] {
            assert_eq!(
                retry_at(words, data.as_ref(), NOW),
                None,
                "{words} {data:?}"
            );
        }
        let other = from_agent(-32602, "Model not found", None);
        assert_eq!(other.category, FailureCategory::Other);
        assert_eq!(other.retry_at_ms, None);
    }

    #[test]
    fn a_failure_reads_as_one_plain_sentence() {
        let limit = from_agent(-32603, "Usage limit reached", None);
        let signed_out = from_agent(-32000, "Authentication required", None);

        assert_eq!(
            limit.sentence(),
            "The provider's usage limit was reached: Usage limit reached"
        );
        assert_eq!(
            signed_out.sentence(),
            "The agent is not signed in: Authentication required"
        );
    }
}
