use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::PublicKey;
use serde_json::Value;
use std::fmt;

pub const PLACEHOLDER: &str = "replace-with-the-owners-tauri-updater-public-key";

pub struct UpdateKey {
    pub(crate) public: PublicKey,
}

impl fmt::Debug for UpdateKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("UpdateKey")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyProblem {
    Placeholder,
    Missing,
    NotAKey(String),
}

impl fmt::Display for KeyProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Placeholder => formatter.write_str(
                "this build carries the placeholder update public key, so it takes no update; a release carries the owner's key",
            ),
            Self::Missing => {
                formatter.write_str("this build's configuration names no update public key")
            }
            Self::NotAKey(why) => write!(
                formatter,
                "this build's update public key is not a minisign public key: {why}"
            ),
        }
    }
}

pub fn from_config(config: &str) -> Result<UpdateKey, KeyProblem> {
    let config: Value =
        serde_json::from_str(config).map_err(|error| KeyProblem::NotAKey(error.to_string()))?;
    let encoded = config
        .pointer("/plugins/updater/pubkey")
        .and_then(Value::as_str)
        .ok_or(KeyProblem::Missing)?;
    from_encoded(encoded)
}

pub fn from_encoded(encoded: &str) -> Result<UpdateKey, KeyProblem> {
    if encoded.trim() == PLACEHOLDER {
        return Err(KeyProblem::Placeholder);
    }
    let text = STANDARD
        .decode(encoded.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| KeyProblem::NotAKey("it is not base64-encoded text".into()))?;
    let public =
        PublicKey::decode(&text).map_err(|error| KeyProblem::NotAKey(error.to_string()))?;
    Ok(UpdateKey { public })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHELL_CONFIG: &str = include_str!("../../src-tauri/tauri.conf.json");
    const MINISIGN_REFERENCE_KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";

    fn config_with(pubkey: &str) -> String {
        serde_json::json!({ "plugins": { "updater": { "pubkey": pubkey } } }).to_string()
    }

    fn encoded(text: &str) -> String {
        STANDARD.encode(text)
    }

    #[test]
    fn the_shell_config_holds_either_the_placeholder_or_a_minisign_key_and_nothing_else() {
        let read = from_config(SHELL_CONFIG);

        assert!(
            matches!(read, Ok(_) | Err(KeyProblem::Placeholder)),
            "{read:?}"
        );
    }

    #[test]
    fn the_placeholder_is_refused_with_a_reason_the_owner_can_act_on() {
        let read = from_config(&config_with(PLACEHOLDER));

        assert_eq!(read.unwrap_err(), KeyProblem::Placeholder);
        assert!(KeyProblem::Placeholder.to_string().contains("placeholder"));
    }

    #[test]
    fn a_minisign_public_key_in_the_config_is_read() {
        let key = encoded(&format!(
            "untrusted comment: minisign public key\n{MINISIGN_REFERENCE_KEY}\n"
        ));

        let read = from_config(&config_with(&key));

        assert!(read.is_ok(), "{read:?}");
    }

    #[test]
    fn a_config_without_a_key_or_with_something_else_is_refused() {
        let cases = [
            ("no updater", r#"{"plugins":{}}"#.to_string()),
            ("not JSON", "plugins".to_string()),
            ("not base64", config_with("not base64 at all")),
            ("base64 of other text", config_with(&encoded("hello"))),
            (
                "a key of the wrong length",
                config_with(&encoded("untrusted comment: x\nRWQf6LRCGA9i\n")),
            ),
        ];

        for (case, config) in cases {
            let read = from_config(&config);

            assert!(
                matches!(read, Err(KeyProblem::Missing | KeyProblem::NotAKey(_))),
                "{case}: {read:?}"
            );
        }
    }
}
