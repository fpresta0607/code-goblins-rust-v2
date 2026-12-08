mod encrypted_file;
#[cfg(target_os = "macos")]
mod keychain;
mod scrubber;
#[cfg(target_os = "linux")]
mod secret_service;
mod value;

pub use encrypted_file::EncryptedFile;
pub use scrubber::{HeldText, REDACTED, Scrubber};
pub use value::SecretValue;

use crate::controller::write_json;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};
use thiserror::Error;
use tokio::sync::Mutex;

pub const SERVICE: &str = "goblins-v2";
const MAX_RECORD_BYTES: u64 = 64 * 1024;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyringState {
    Available,
    Locked,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreKind {
    System,
    File,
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

impl StoreLocation {
    fn kind(&self) -> StoreKind {
        match self {
            Self::System => StoreKind::System,
            Self::File { .. } => StoreKind::File,
        }
    }
}

#[derive(Clone)]
pub enum StoreChoice {
    Recorded { fallback: PathBuf, record: PathBuf },
    File { directory: PathBuf },
    Supplied(Arc<dyn Keyring>),
}

#[derive(Clone)]
struct OpenedStore {
    keyring: Arc<dyn Keyring>,
    location: Option<StoreLocation>,
}

pub struct SecretStore {
    choice: StoreChoice,
    opened: Mutex<Option<OpenedStore>>,
}

fn read_record(record: &Path) -> Result<Option<StoreLocation>> {
    let file = match std::fs::File::open(record) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(file, MAX_RECORD_BYTES), &mut bytes)?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| SecretError::Corrupt("the record of which secret store is used is unreadable"))
}

fn open(location: &StoreLocation) -> Result<OpenedStore> {
    Ok(OpenedStore {
        keyring: match location {
            StoreLocation::System => system_keyring()?,
            StoreLocation::File { directory } => Arc::new(EncryptedFile::open(directory.clone())?),
        },
        location: Some(location.clone()),
    })
}

impl SecretStore {
    pub fn new(choice: StoreChoice) -> Self {
        Self {
            choice,
            opened: Mutex::new(None),
        }
    }

    async fn recorded(&self) -> Result<Option<OpenedStore>> {
        let mut opened = self.opened.lock().await;
        if let Some(store) = &*opened {
            return Ok(Some(store.clone()));
        }
        let store = match &self.choice {
            StoreChoice::Supplied(keyring) => Some(OpenedStore {
                keyring: keyring.clone(),
                location: None,
            }),
            StoreChoice::File { directory } => Some(open(&StoreLocation::File {
                directory: directory.clone(),
            })?),
            StoreChoice::Recorded { record, .. } => read_record(record)?
                .map(|location| open(&location))
                .transpose()?,
        };
        opened.clone_from(&store);
        Ok(store)
    }

    async fn adopt(&self, location: StoreLocation) -> Result<OpenedStore> {
        let StoreChoice::Recorded { record, .. } = &self.choice else {
            return Err(SecretError::Invalid(
                "this secret store has no record to change",
            ));
        };
        let store = open(&location)?;
        write_json(record, &location).map_err(|error| SecretError::Store(error.to_string()))?;
        *self.opened.lock().await = Some(store.clone());
        Ok(store)
    }

    async fn readable(&self) -> Result<Option<Arc<dyn Keyring>>> {
        if let Some(store) = self.recorded().await? {
            return Ok(Some(store.keyring));
        }
        Ok(reachable_keyring().await)
    }

    async fn writable(&self) -> Result<OpenedStore> {
        if let Some(store) = self.recorded().await? {
            return Ok(store);
        }
        let StoreChoice::Recorded { fallback, .. } = &self.choice else {
            return Err(SecretError::Invalid(
                "this secret store has no record to change",
            ));
        };
        let location = match reachable_keyring().await {
            Some(_) => StoreLocation::System,
            None => StoreLocation::File {
                directory: fallback.clone(),
            },
        };
        self.adopt(location).await
    }

    pub async fn open_location(location: &StoreLocation) -> Result<Arc<dyn Keyring>> {
        if *location == StoreLocation::System && reachable_keyring().await.is_none() {
            return Err(SecretError::Unreachable(
                "the session cannot reach the system keyring".into(),
            ));
        }
        Ok(open(location)?.keyring)
    }

    pub async fn kind(&self) -> Result<Option<StoreKind>> {
        Ok(self
            .recorded()
            .await?
            .and_then(|store| store.location)
            .map(|location| location.kind()))
    }

    pub async fn location(&self) -> Result<Option<StoreLocation>> {
        if let Some(store) = self.recorded().await? {
            return Ok(store.location);
        }
        if reachable_keyring().await.is_some() {
            return Ok(self.adopt(StoreLocation::System).await?.location);
        }
        Ok(None)
    }

    pub async fn keyring(&self) -> Result<Arc<dyn Keyring>> {
        self.readable().await?.ok_or_else(|| {
            SecretError::Unreachable("no secret store has been used on this installation".into())
        })
    }

    pub async fn state(&self) -> Result<KeyringState> {
        match self.readable().await? {
            Some(keyring) => keyring.state().await,
            None => Ok(KeyringState::Missing),
        }
    }

    pub async fn find(&self, address: &SecretAddress) -> Result<Option<StoredSecret>> {
        match self.readable().await? {
            Some(keyring) => keyring.find(address).await,
            None => Ok(None),
        }
    }

    pub async fn read(&self, address: &SecretAddress) -> Result<Option<SecretValue>> {
        match self.readable().await? {
            Some(keyring) => keyring.read(address).await,
            None => Ok(None),
        }
    }

    pub async fn write(&self, address: &SecretAddress, value: &SecretValue) -> Result<()> {
        self.writable().await?.keyring.write(address, value).await
    }

    pub async fn delete(&self, address: &SecretAddress) -> Result<bool> {
        match self.readable().await? {
            Some(keyring) => keyring.delete(address).await,
            None => Ok(false),
        }
    }

    pub async fn switch(&self, to: StoreKind, addresses: &[SecretAddress]) -> Result<()> {
        let StoreChoice::Recorded { fallback, .. } = &self.choice else {
            return Err(SecretError::Invalid("this secret store cannot be switched"));
        };
        let current = self.recorded().await?;
        if current
            .as_ref()
            .and_then(|store| store.location.as_ref())
            .is_some_and(|location| location.kind() == to)
        {
            return Ok(());
        }
        let target = match to {
            StoreKind::System => {
                let keyring = reachable_keyring()
                    .await
                    .ok_or_else(|| SecretError::Unreachable("no system keyring answers".into()))?;
                if keyring.state().await? == KeyringState::Locked {
                    return Err(SecretError::Locked);
                }
                StoreLocation::System
            }
            StoreKind::File => StoreLocation::File {
                directory: fallback.clone(),
            },
        };
        let source = match current {
            Some(store) => Some(store.keyring),
            None => reachable_keyring().await,
        };
        let destination = open(&target)?.keyring;
        if let Some(source) = &source {
            for address in addresses {
                if let Some(value) = source.read(address).await? {
                    destination.write(address, &value).await?;
                }
            }
        }
        self.adopt(target).await?;
        if let Some(source) = &source {
            for address in addresses {
                source.delete(address).await?;
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn system_keyring() -> Result<Arc<dyn Keyring>> {
    Ok(Arc::new(secret_service::SecretServiceKeyring))
}

#[cfg(target_os = "macos")]
fn system_keyring() -> Result<Arc<dyn Keyring>> {
    Ok(Arc::new(keychain::Keychain))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn system_keyring() -> Result<Arc<dyn Keyring>> {
    Err(SecretError::Unreachable(
        "this platform has no supported system keyring".into(),
    ))
}

#[cfg(target_os = "linux")]
async fn reachable_keyring() -> Option<Arc<dyn Keyring>> {
    secret_service::SecretServiceKeyring::reachable()
        .await
        .then(|| Arc::new(secret_service::SecretServiceKeyring) as Arc<dyn Keyring>)
}

#[cfg(not(target_os = "linux"))]
async fn reachable_keyring() -> Option<Arc<dyn Keyring>> {
    system_keyring().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[tokio::test]
    async fn an_installation_recorded_as_using_the_file_keeps_using_it() {
        let root = tempfile::tempdir().unwrap();
        let record = root.path().join("secret-store.json");
        let fallback = root.path().join("secrets");
        write_json(
            &record,
            &StoreLocation::File {
                directory: fallback.clone(),
            },
        )
        .unwrap();
        let store = SecretStore::new(StoreChoice::Recorded {
            fallback: fallback.clone(),
            record,
        });
        let secret = SecretValue::new("sk-recognisable-0451".into()).unwrap();

        store
            .write(&SecretAddress::provider("openrouter"), &secret)
            .await
            .unwrap();

        assert_eq!(store.kind().await.unwrap(), Some(StoreKind::File));
        assert_eq!(store.state().await.unwrap(), KeyringState::Missing);
        assert!(fallback.join("secrets.json").exists());
    }

    #[test]
    fn an_unreadable_record_is_reported_and_never_replaced() {
        let root = tempfile::tempdir().unwrap();
        let record = root.path().join("secret-store.json");
        std::fs::write(&record, "not a record").unwrap();

        assert!(matches!(read_record(&record), Err(SecretError::Corrupt(_))));
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "not a record");
    }
}
