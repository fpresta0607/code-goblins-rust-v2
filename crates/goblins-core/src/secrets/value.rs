use super::{Result, SecretError};
use serde::{Deserialize, Deserializer, Serialize};
use std::{fmt, process::Command};
use zeroize::Zeroizing;

pub(super) const MAX_SECRET_BYTES: usize = 32 * 1024;
const INVALID_SECRET: &str = "a secret must be 1 to 32768 bytes without NUL";
const LONGEST_JSON_ESCAPE: usize = r"\u0000".len();

fn json_object_capacity(field: &str, value: &str) -> usize {
    LONGEST_JSON_ESCAPE * (field.len() + value.len()) + "{\"\":\"\"}".len()
}

#[derive(Clone)]
pub struct SecretValue(Zeroizing<String>);

impl SecretValue {
    pub fn new(value: String) -> Result<Self> {
        let value = Zeroizing::new(value);
        if value.is_empty() || value.len() > MAX_SECRET_BYTES || value.contains('\0') {
            return Err(SecretError::Invalid(INVALID_SECRET));
        }
        Ok(Self(value))
    }

    pub fn is_single_word(&self) -> bool {
        !self
            .0
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    }

    pub fn json_object(&self, field: &str) -> Result<Zeroizing<Vec<u8>>> {
        let mut object = Zeroizing::new(Vec::with_capacity(json_object_capacity(field, &self.0)));
        let unwritable = |_| SecretError::Invalid("a secret could not be written as JSON");
        object.push(b'{');
        serde_json::to_writer(&mut *object, field).map_err(unwritable)?;
        object.push(b':');
        serde_json::to_writer(&mut *object, self.0.as_str()).map_err(unwritable)?;
        object.push(b'}');
        Ok(object)
    }

    pub(super) fn reveal(&self) -> &str {
        &self.0
    }

    pub(crate) fn squeezed(&self) -> Option<Self> {
        let kept: String = self
            .0
            .chars()
            .filter(|c| !crate::context::is_spacing(*c))
            .collect();
        (!kept.is_empty()).then(|| Self(Zeroizing::new(kept)))
    }

    pub(crate) fn set_in_environment(&self, command: &mut Command, name: &str) {
        command.env(name, self.0.as_str());
    }

    pub(crate) fn as_child_value(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SecretValue(..)")
    }
}

impl<'de> Deserialize<'de> for SecretValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::new(value).map_err(|_| serde::de::Error::custom(INVALID_SECRET))
    }
}

const _: fn() = || {
    trait ImplementedOnlyForTheFallback<Marker> {
        fn resolve() {}
    }
    impl<T: ?Sized> ImplementedOnlyForTheFallback<()> for T {}
    struct WouldSerialize;
    struct WouldDisplay;
    struct WouldCompare;
    impl<T: ?Sized + Serialize> ImplementedOnlyForTheFallback<WouldSerialize> for T {}
    impl<T: ?Sized + fmt::Display> ImplementedOnlyForTheFallback<WouldDisplay> for T {}
    impl<T: ?Sized + PartialEq> ImplementedOnlyForTheFallback<WouldCompare> for T {}
    let _ = <SecretValue as ImplementedOnlyForTheFallback<_>>::resolve;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_value_never_formats_its_contents() {
        let secret = SecretValue::new("sk-recognisable-0451".into()).unwrap();

        let printed = format!("{secret:?} {:?}", Some(&secret));

        assert!(!printed.contains("recognisable"));
    }

    #[test]
    fn a_rejected_secret_does_not_repeat_its_value() {
        let error = serde_json::from_str::<SecretValue>("\"bad\\u0000sk-recognisable-0451\"")
            .unwrap_err()
            .to_string();

        assert!(!error.contains("recognisable"));
        assert!(SecretValue::new(String::new()).is_err());
        assert!(SecretValue::new("x".repeat(MAX_SECRET_BYTES + 1)).is_err());
    }

    #[test]
    fn a_secret_is_written_as_one_json_field_without_growing_its_buffer() {
        for typed in [
            "sk-recognisable-0451",
            "quote\" backslash\\ tab\t bell\u{7} accent \u{e9}",
            "\u{1}\u{2}\u{1f}",
        ] {
            let secret = SecretValue::new(typed.into()).unwrap();

            let object = secret.json_object("secret").unwrap();

            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&object).unwrap(),
                serde_json::json!({"secret": typed})
            );
            assert_eq!(
                object.capacity(),
                Vec::<u8>::with_capacity(json_object_capacity("secret", typed)).capacity(),
                "{typed:?}"
            );
        }
    }

    #[test]
    fn a_secret_reaches_a_child_only_through_its_environment() {
        let secret = SecretValue::new("sk-recognisable-0451".into()).unwrap();
        let mut command = crate::agents::agent_process("/usr/bin/env");

        secret.set_in_environment(&mut command, "HANDED_OVER");
        let printed = String::from_utf8(command.output().unwrap().stdout).unwrap();

        assert!(
            printed
                .lines()
                .any(|line| line == "HANDED_OVER=sk-recognisable-0451")
        );
    }
}
