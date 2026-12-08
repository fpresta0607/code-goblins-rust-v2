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
    InstallFailed,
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
}

const AUTH_REQUIRED: i32 = -32000;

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

/// Read an error an agent returned over ACP.
pub(crate) fn from_agent(code: i32, message: &str, data: Option<&Value>) -> AgentFailure {
    let category = if code == AUTH_REQUIRED {
        FailureCategory::NotSignedIn
    } else {
        FailureCategory::Other
    };
    AgentFailure::new(category, &words(message, data))
}

fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "key",
        "token",
        "secret",
        "password",
        "passwd",
        "credential",
        "authorization",
        "cookie",
    ]
    .iter()
    .any(|part| name.contains(part))
}

fn redact_word(word: &str, after_bearer: bool) -> Option<String> {
    let bare = word.trim_start_matches(['"', '\'', '(', '[', '<', '`']);
    let lower = bare.to_ascii_lowercase();
    if after_bearer
        || [
            "sk-",
            "ghp_",
            "gho_",
            "github_pat_",
            "xoxb-",
            "xoxp-",
            "npm_",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return Some("[redacted]".into());
    }
    if let Some((name, value)) = bare.split_once(['=', ':'])
        && !value.is_empty()
        && !value.starts_with("//")
        && secret_name(name)
    {
        return Some(format!("{name}=[redacted]"));
    }
    // A URL that carries a user name or password before its host.
    if let Some((scheme, rest)) = bare.split_once("://")
        && let Some((userinfo, host)) = rest.split_once('@')
        && !userinfo.contains('/')
    {
        return Some(format!("{scheme}://[redacted]@{host}"));
    }
    None
}

/// One bounded line of someone else's words, safe to store and show.
pub(crate) fn plain(text: &str) -> String {
    let mut words = Vec::new();
    let mut after_bearer = false;
    for word in text.split(|c: char| c.is_whitespace() || c.is_control()) {
        if word.is_empty() {
            continue;
        }
        words.push(redact_word(word, after_bearer).unwrap_or_else(|| word.to_owned()));
        after_bearer = word.eq_ignore_ascii_case("bearer");
    }
    let line = words.join(" ");
    match line.char_indices().nth(MAX_MESSAGE) {
        Some((end, _)) => format!("{}...", &line[..end]),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
