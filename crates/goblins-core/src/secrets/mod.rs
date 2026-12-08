mod encrypted_file;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(target_os = "linux")]
mod secret_service;

pub use encrypted_file::EncryptedFile;

use serde::{Deserialize, Deserializer, Serialize};
use std::{collections::BTreeMap, fmt, future::Future, path::PathBuf, pin::Pin, sync::Arc};
use thiserror::Error;
use tokio::sync::OnceCell;

pub const SERVICE: &str = "goblins-v2";
const MAX_SECRET_BYTES: usize = 32 * 1024;
const INVALID_SECRET: &str = "a secret must be 1 to 32768 bytes without NUL";
const REDACTED: &str = "[redacted]";

pub type Result<T> = std::result::Result<T, SecretError>;
pub type KeyringFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("the system keyring is locked; unlock it and try again")]
    Locked,
    #[error("the system keyring cannot be reached: {0}")]
    Unreachable(String),
    #[error("a stored secret is no longer in the secret store: {0}")]
    Missing(String),
    #[error("the encrypted secret file cannot be read: {0}")]
    Corrupt(&'static str),
    #[error("invalid secret: {0}")]
    Invalid(&'static str),
    #[error("the secret store failed: {0}")]
    Store(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Clone)]
pub struct SecretValue(String);

impl SecretValue {
    pub fn new(value: String) -> Result<Self> {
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

    pub(crate) fn reveal_to_store_or_child(&self) -> &str {
        &self.0
    }

    pub fn scrub(&self, text: &str) -> String {
        text.replace(&self.0, REDACTED)
    }

    pub fn scrub_json(&self, value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(text) => {
                if text.contains(&self.0) {
                    *text = self.scrub(text);
                }
            }
            serde_json::Value::Array(values) => {
                values.iter_mut().for_each(|value| self.scrub_json(value))
            }
            serde_json::Value::Object(values) => {
                values.values_mut().for_each(|value| self.scrub_json(value))
            }
            _ => {}
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyringState {
    Available,
    Locked,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SecretAddress(BTreeMap<String, String>);

impl SecretAddress {
    pub fn provider(provider: &str) -> Self {
        Self::from_pairs([("service", SERVICE), ("provider", provider)])
    }

    pub fn variable(scope: &str, name: &str) -> Self {
        Self::from_pairs([("service", SERVICE), ("scope", scope), ("variable", name)])
    }

    fn from_pairs<const N: usize>(pairs: [(&str, &str); N]) -> Self {
        Self(
            pairs
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
        )
    }

    pub fn attributes(&self) -> &BTreeMap<String, String> {
        &self.0
    }

    pub fn label(&self) -> String {
        let described = self
            .0
            .iter()
            .filter(|(name, _)| name.as_str() != "service")
            .map(|(name, value)| format!("{name} {value}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("Goblins: {described}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredSecret {
    pub modified_ms: Option<i64>,
}

pub trait Keyring: Send + Sync {
    fn state(&self) -> KeyringFuture<'_, KeyringState>;
    fn find<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>>;
    fn read<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>>;
    fn write<'a>(
        &'a self,
        address: &'a SecretAddress,
        value: &'a SecretValue,
    ) -> KeyringFuture<'a, ()>;
    fn delete<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, bool>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoreLocation {
    System,
    File { directory: PathBuf },
}

#[derive(Clone)]
pub enum StoreChoice {
    SystemOrFile { fallback: PathBuf },
    File { directory: PathBuf },
    Supplied(Arc<dyn Keyring>),
}

struct OpenedStore {
    keyring: Arc<dyn Keyring>,
    location: Option<StoreLocation>,
}

pub struct SecretStore {
    choice: StoreChoice,
    opened: OnceCell<OpenedStore>,
}

impl SecretStore {
    pub fn new(choice: StoreChoice) -> Self {
        Self {
            choice,
            opened: OnceCell::new(),
        }
    }

    async fn opened(&self) -> Result<&OpenedStore> {
        self.opened
            .get_or_try_init(|| async {
                Ok(match &self.choice {
                    StoreChoice::Supplied(keyring) => OpenedStore {
                        keyring: keyring.clone(),
                        location: None,
                    },
                    StoreChoice::File { directory } => OpenedStore {
                        keyring: Arc::new(EncryptedFile::open(directory.clone())?),
                        location: Some(StoreLocation::File {
                            directory: directory.clone(),
                        }),
                    },
                    StoreChoice::SystemOrFile { fallback } => match system_keyring().await {
                        Some(keyring) => OpenedStore {
                            keyring,
                            location: Some(StoreLocation::System),
                        },
                        None => OpenedStore {
                            keyring: Arc::new(EncryptedFile::open(fallback.clone())?),
                            location: Some(StoreLocation::File {
                                directory: fallback.clone(),
                            }),
                        },
                    },
                })
            })
            .await
    }

    pub async fn open_location(location: &StoreLocation) -> Result<Arc<dyn Keyring>> {
        match location {
            StoreLocation::File { directory } => {
                Ok(Arc::new(EncryptedFile::open(directory.clone())?))
            }
            StoreLocation::System => system_keyring().await.ok_or_else(|| {
                SecretError::Unreachable("the session cannot reach the system keyring".into())
            }),
        }
    }

    pub async fn location(&self) -> Result<Option<StoreLocation>> {
        Ok(self.opened().await?.location.clone())
    }

    pub async fn keyring(&self) -> Result<Arc<dyn Keyring>> {
        Ok(self.opened().await?.keyring.clone())
    }

    pub async fn state(&self) -> Result<KeyringState> {
        self.opened().await?.keyring.state().await
    }

    pub async fn find(&self, address: &SecretAddress) -> Result<Option<StoredSecret>> {
        self.opened().await?.keyring.find(address).await
    }

    pub async fn read(&self, address: &SecretAddress) -> Result<Option<SecretValue>> {
        self.opened().await?.keyring.read(address).await
    }

    pub async fn write(&self, address: &SecretAddress, value: &SecretValue) -> Result<()> {
        self.opened().await?.keyring.write(address, value).await
    }

    pub async fn delete(&self, address: &SecretAddress) -> Result<bool> {
        self.opened().await?.keyring.delete(address).await
    }
}

#[cfg(target_os = "linux")]
async fn system_keyring() -> Option<Arc<dyn Keyring>> {
    secret_service::SecretServiceKeyring::reachable()
        .await
        .then(|| Arc::new(secret_service::SecretServiceKeyring) as Arc<dyn Keyring>)
}

#[cfg(target_os = "macos")]
async fn system_keyring() -> Option<Arc<dyn Keyring>> {
    Some(Arc::new(keychain::Keychain))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn system_keyring() -> Option<Arc<dyn Keyring>> {
    None
}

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
    fn scrubbing_replaces_every_copy_of_the_value() {
        let secret = SecretValue::new("sk-recognisable-0451".into()).unwrap();
        let mut value = serde_json::json!({"a": ["x sk-recognisable-0451 y"], "b": "sk-recognisable-0451"});

        secret.scrub_json(&mut value);

        assert!(!value.to_string().contains("recognisable"));
        assert_eq!(secret.scrub("[sk-recognisable-0451]"), "[[redacted]]");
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
    fn an_address_keeps_the_attributes_an_owner_saves_by_hand() {
        let address = SecretAddress::provider("openrouter");

        assert_eq!(
            address.attributes(),
            &BTreeMap::from([
                ("provider".to_owned(), "openrouter".to_owned()),
                ("service".to_owned(), "goblins-v2".to_owned()),
            ])
        );
    }
}
