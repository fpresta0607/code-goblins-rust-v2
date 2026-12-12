mod encrypted_file;
mod host;
#[cfg(target_os = "macos")]
mod keychain;
mod scrubber;
#[cfg(target_os = "linux")]
mod secret_service;
mod terminal;
mod value;

pub use encrypted_file::EncryptedFile;
pub use host::Host;
pub use scrubber::{HeldText, REDACTED, Scrubber};
pub use terminal::read_from_terminal;
pub use value::SecretValue;

use crate::controller::write_json;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    future::Future,
    io::{ErrorKind, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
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
    #[error(
        "on Windows, Goblins keeps keys in its own encrypted file and never uses the Linux keyring"
    )]
    KeyringNotUsedOnWindows,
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

    pub(crate) fn connector(installation: &str, project: &str, server: &str) -> Self {
        Self::from_pairs([
            ("service", SERVICE),
            ("installation", installation),
            ("project", project),
            ("connector", server),
        ])
    }

    fn recognised<'a>(attribute: impl Fn(&'static str) -> Option<&'a str>) -> Option<Self> {
        match (
            attribute("provider"),
            attribute("scope"),
            attribute("variable"),
        ) {
            (Some(provider), None, None) => Some(Self::provider(provider)),
            (None, Some(scope), Some(name)) => Some(Self::variable(scope, name)),
            _ => None,
        }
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
    fn addresses(&self) -> KeyringFuture<'_, Vec<SecretAddress>>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Switched {
    pub moved: usize,
    pub left_in_previous_store: Vec<SecretAddress>,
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
    Recorded {
        fallback: PathBuf,
        record: PathBuf,
        host: Host,
    },
    File {
        directory: PathBuf,
    },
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

pub fn read_owner_only(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.permissions().mode() & 0o077 != 0
    {
        return Err(SecretError::Corrupt(
            "a private file must be a regular file owned by this account with mode 0600",
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(SecretError::Corrupt(
            "a private file is larger than its limit",
        ));
    }
    Ok(Some(bytes))
}

fn read_record(record: &Path) -> Result<Option<StoreLocation>> {
    let Some(bytes) = read_owner_only(record, MAX_RECORD_BYTES)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| SecretError::Corrupt("the record of which secret store is used is unreadable"))
}

async fn remove_copies(keyring: &dyn Keyring, addresses: &[SecretAddress]) -> usize {
    let mut left = 0;
    for address in addresses {
        if keyring.delete(address).await.is_err() {
            left += 1;
        }
    }
    left
}

fn not_switched(error: SecretError, copies_left: usize) -> SecretError {
    if copies_left == 0 {
        return error;
    }
    SecretError::Store(format!(
        "the secret store was not switched ({error}), and {copies_left} copies could not be removed from the store that was not adopted"
    ))
}

fn file_location(directory: &Path) -> StoreLocation {
    StoreLocation::File {
        directory: directory.to_owned(),
    }
}

fn open_file(directory: &Path) -> Result<OpenedStore> {
    Ok(OpenedStore {
        keyring: Arc::new(EncryptedFile::open(directory.to_owned())?),
        location: Some(file_location(directory)),
    })
}

fn open(location: &StoreLocation, host: Host) -> Result<OpenedStore> {
    match location {
        StoreLocation::System => Ok(OpenedStore {
            keyring: system_keyring(host)?,
            location: Some(StoreLocation::System),
        }),
        StoreLocation::File { directory } => open_file(directory),
    }
}

fn system_keyring(host: Host) -> Result<Arc<dyn Keyring>> {
    match host {
        Host::Wsl => Err(SecretError::KeyringNotUsedOnWindows),
        Host::Other => platform_keyring(),
    }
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
            StoreChoice::File { directory } => Some(open_file(directory)?),
            StoreChoice::Recorded {
                fallback,
                host: Host::Wsl,
                ..
            } => Some(open_file(fallback)?),
            StoreChoice::Recorded {
                record,
                host: Host::Other,
                ..
            } => read_record(record)?
                .map(|location| open(&location, Host::Other))
                .transpose()?,
        };
        opened.clone_from(&store);
        Ok(store)
    }

    async fn adopt(&self, location: StoreLocation) -> Result<OpenedStore> {
        let StoreChoice::Recorded { record, host, .. } = &self.choice else {
            return Err(SecretError::Invalid(
                "this secret store has no record to change",
            ));
        };
        let store = open(&location, *host)?;
        write_json(record, &location).map_err(|error| SecretError::Store(error.to_string()))?;
        *self.opened.lock().await = Some(store.clone());
        Ok(store)
    }

    async fn readable(&self) -> Result<Option<Arc<dyn Keyring>>> {
        if let Some(store) = self.recorded().await? {
            return Ok(Some(store.keyring));
        }
        let StoreChoice::Recorded { host, .. } = &self.choice else {
            return Ok(None);
        };
        Ok(reachable_keyring(*host).await)
    }

    async fn writable(&self) -> Result<OpenedStore> {
        if let Some(store) = self.recorded().await? {
            return Ok(store);
        }
        let StoreChoice::Recorded { fallback, host, .. } = &self.choice else {
            return Err(SecretError::Invalid(
                "this secret store has no record to change",
            ));
        };
        let location = match reachable_keyring(*host).await {
            Some(_) => StoreLocation::System,
            None => file_location(fallback),
        };
        self.adopt(location).await
    }

    pub fn keyring_left_behind(&self) -> Result<bool> {
        match &self.choice {
            StoreChoice::Recorded {
                record,
                host: Host::Wsl,
                ..
            } => Ok(read_record(record)? == Some(StoreLocation::System)),
            StoreChoice::Recorded {
                host: Host::Other, ..
            }
            | StoreChoice::File { .. }
            | StoreChoice::Supplied(_) => Ok(false),
        }
    }

    fn replace_the_keyring_record_with_the_file(&self) -> Result<()> {
        let StoreChoice::Recorded {
            fallback, record, ..
        } = &self.choice
        else {
            return Ok(());
        };
        write_json(record, &file_location(fallback))
            .map_err(|error| SecretError::Store(error.to_string()))
    }

    pub async fn open_location(location: &StoreLocation, host: Host) -> Result<Arc<dyn Keyring>> {
        let opened = open(location, host)?;
        if *location == StoreLocation::System && reachable_keyring(host).await.is_none() {
            return Err(SecretError::Unreachable(
                "the session cannot reach the system keyring".into(),
            ));
        }
        Ok(opened.keyring)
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
        let StoreChoice::Recorded { host, .. } = &self.choice else {
            return Ok(None);
        };
        if reachable_keyring(*host).await.is_some() {
            return Ok(self.adopt(StoreLocation::System).await?.location);
        }
        Ok(None)
    }

    pub(crate) fn uses_wsl_keyring(&self) -> bool {
        matches!(
            self.choice,
            StoreChoice::Recorded {
                host: Host::Wsl,
                ..
            }
        )
    }

    pub(crate) async fn connector_keyring(&self) -> Result<Arc<dyn Keyring>> {
        if self.uses_wsl_keyring() {
            return self.keyring().await;
        }
        let keyring = match &self.choice {
            StoreChoice::Supplied(keyring) => keyring.clone(),
            StoreChoice::Recorded { host, .. } => system_keyring(*host)?,
            StoreChoice::File { .. } => {
                return Err(SecretError::Unreachable(
                    "OAuth needs a system keyring".into(),
                ));
            }
        };
        match keyring.state().await? {
            KeyringState::Available => Ok(keyring),
            KeyringState::Locked => Err(SecretError::Locked),
            KeyringState::Missing => Err(SecretError::Unreachable(
                "OAuth needs a system keyring".into(),
            )),
        }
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
        let is_keyring_left_behind = self.keyring_left_behind()?;
        self.writable().await?.keyring.write(address, value).await?;
        if is_keyring_left_behind {
            self.replace_the_keyring_record_with_the_file()?;
        }
        Ok(())
    }

    pub async fn delete(&self, address: &SecretAddress) -> Result<bool> {
        match self.readable().await? {
            Some(keyring) => keyring.delete(address).await,
            None => Ok(false),
        }
    }

    pub async fn switch(&self, to: StoreKind) -> Result<Switched> {
        let StoreChoice::Recorded { fallback, host, .. } = &self.choice else {
            return Err(SecretError::Invalid("this secret store cannot be switched"));
        };
        if *host == Host::Wsl && to == StoreKind::System {
            return Err(SecretError::KeyringNotUsedOnWindows);
        }
        let unchanged = Switched {
            moved: 0,
            left_in_previous_store: Vec::new(),
        };
        let current = self.recorded().await?;
        if current
            .as_ref()
            .and_then(|store| store.location.as_ref())
            .is_some_and(|location| location.kind() == to)
        {
            return Ok(unchanged);
        }
        let target = match to {
            StoreKind::System => {
                let keyring = reachable_keyring(*host)
                    .await
                    .ok_or_else(|| SecretError::Unreachable("no system keyring answers".into()))?;
                if keyring.state().await? == KeyringState::Locked {
                    return Err(SecretError::Locked);
                }
                StoreLocation::System
            }
            StoreKind::File => file_location(fallback),
        };
        let source = match current {
            Some(store) => Some(store.keyring),
            None => reachable_keyring(*host).await,
        };
        let Some(source) = source else {
            self.adopt(target).await?;
            return Ok(unchanged);
        };
        let addresses: BTreeSet<SecretAddress> = source.addresses().await?.into_iter().collect();
        let destination = open(&target, *host)?.keyring;
        let mut copied = Vec::new();
        for address in &addresses {
            let copy = match source.read(address).await {
                Ok(Some(value)) => destination.write(address, &value).await,
                Ok(None) => continue,
                Err(error) => Err(error),
            };
            if let Err(error) = copy {
                copied.push(address.clone());
                let copies_left = remove_copies(destination.as_ref(), &copied).await;
                return Err(not_switched(error, copies_left));
            }
            copied.push(address.clone());
        }
        if let Err(error) = self.adopt(target).await {
            let copies_left = remove_copies(destination.as_ref(), &copied).await;
            return Err(not_switched(error, copies_left));
        }
        let mut left_in_previous_store = Vec::new();
        for address in &copied {
            if source.delete(address).await.is_err() {
                left_in_previous_store.push(address.clone());
            }
        }
        Ok(Switched {
            moved: copied.len(),
            left_in_previous_store,
        })
    }
}

#[cfg(target_os = "linux")]
fn platform_keyring() -> Result<Arc<dyn Keyring>> {
    Ok(Arc::new(secret_service::SecretServiceKeyring))
}

#[cfg(target_os = "macos")]
fn platform_keyring() -> Result<Arc<dyn Keyring>> {
    Ok(Arc::new(keychain::Keychain))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn platform_keyring() -> Result<Arc<dyn Keyring>> {
    Err(SecretError::Unreachable(
        "this platform has no supported system keyring".into(),
    ))
}

#[cfg(target_os = "linux")]
async fn reachable_keyring(host: Host) -> Option<Arc<dyn Keyring>> {
    match host {
        Host::Wsl => None,
        Host::Other => secret_service::SecretServiceKeyring::reachable()
            .await
            .then(|| Arc::new(secret_service::SecretServiceKeyring) as Arc<dyn Keyring>),
    }
}

#[cfg(not(target_os = "linux"))]
async fn reachable_keyring(host: Host) -> Option<Arc<dyn Keyring>> {
    system_keyring(host).ok()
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
            host: Host::Other,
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
        std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o600)).unwrap();

        assert!(matches!(read_record(&record), Err(SecretError::Corrupt(_))));
        assert_eq!(std::fs::read_to_string(&record).unwrap(), "not a record");
    }

    #[test]
    fn a_record_others_can_change_or_a_link_to_one_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let record = root.path().join("secret-store.json");
        let elsewhere = root.path().join("elsewhere.json");
        write_json(&elsewhere, &StoreLocation::System).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &record).unwrap();

        let linked = read_record(&record);
        std::fs::remove_file(&record).unwrap();
        write_json(&record, &StoreLocation::System).unwrap();
        std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o620)).unwrap();
        let shared = read_record(&record);

        assert!(linked.is_err(), "{linked:?}");
        assert!(matches!(shared, Err(SecretError::Corrupt(_))), "{shared:?}");
        assert_eq!(
            read_record(&elsewhere).unwrap(),
            Some(StoreLocation::System)
        );
    }

    fn owner_only_record(record: &Path, location: &StoreLocation) {
        write_json(record, location).unwrap();
        std::fs::set_permissions(record, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn under_wsl(root: &Path) -> SecretStore {
        SecretStore::new(StoreChoice::Recorded {
            fallback: root.join("secrets"),
            record: root.join("secret-store.json"),
            host: Host::Wsl,
        })
    }

    #[tokio::test]
    async fn under_wsl_the_store_is_the_engines_file_whatever_an_earlier_record_says() {
        for earlier in [
            None,
            Some(StoreLocation::System),
            Some(StoreLocation::File {
                directory: PathBuf::from("/elsewhere/secrets"),
            }),
        ] {
            let root = tempfile::tempdir().unwrap();
            let record = root.path().join("secret-store.json");
            if let Some(earlier) = &earlier {
                owner_only_record(&record, earlier);
            }
            let file = StoreLocation::File {
                directory: root.path().join("secrets"),
            };
            let store = under_wsl(root.path());
            let provider = SecretAddress::provider("openrouter");

            let left_behind = store.keyring_left_behind().unwrap();
            let location = store.location().await.unwrap();
            let kind = store.kind().await.unwrap();
            let state = store.state().await.unwrap();
            let found = store.find(&provider).await.unwrap();
            store
                .write(
                    &provider,
                    &SecretValue::new("sk-recognisable-0451".into()).unwrap(),
                )
                .await
                .unwrap();

            assert_eq!(
                left_behind,
                earlier == Some(StoreLocation::System),
                "{earlier:?}"
            );
            assert_eq!(location, Some(file.clone()), "{earlier:?}");
            assert_eq!(kind, Some(StoreKind::File), "{earlier:?}");
            assert_eq!(state, KeyringState::Missing, "{earlier:?}");
            assert!(found.is_none(), "{earlier:?}");
            assert!(store.read(&provider).await.unwrap().is_some());
            assert!(root.path().join("secrets/secrets.json").exists());
            assert!(!store.keyring_left_behind().unwrap(), "{earlier:?}");
            let recorded_after = read_record(&record).unwrap();
            match earlier {
                Some(StoreLocation::System) => assert_eq!(recorded_after, Some(file)),
                unchanged => assert_eq!(recorded_after, unchanged),
            }
        }
    }

    #[tokio::test]
    async fn under_wsl_a_switch_to_the_system_keyring_is_refused_in_one_plain_sentence() {
        let root = tempfile::tempdir().unwrap();
        let record = root.path().join("secret-store.json");
        owner_only_record(&record, &StoreLocation::System);
        let store = under_wsl(root.path());

        let refused = store.switch(StoreKind::System).await;
        let to_file = store.switch(StoreKind::File).await.unwrap();

        let refused = refused.unwrap_err();
        assert!(matches!(refused, SecretError::KeyringNotUsedOnWindows));
        assert_eq!(
            refused.to_string(),
            "on Windows, Goblins keeps keys in its own encrypted file and never uses the Linux keyring"
        );
        assert_eq!(
            to_file,
            Switched {
                moved: 0,
                left_in_previous_store: Vec::new(),
            }
        );
        assert_eq!(read_record(&record).unwrap(), Some(StoreLocation::System));
        assert!(store.keyring_left_behind().unwrap());
    }

    #[tokio::test]
    async fn under_wsl_a_record_others_can_change_is_reported_before_anything_is_saved() {
        let root = tempfile::tempdir().unwrap();
        let record = root.path().join("secret-store.json");
        owner_only_record(&record, &StoreLocation::System);
        std::fs::set_permissions(&record, std::fs::Permissions::from_mode(0o644)).unwrap();
        let store = under_wsl(root.path());

        let written = store
            .write(
                &SecretAddress::provider("openrouter"),
                &SecretValue::new("sk-recognisable-0451".into()).unwrap(),
            )
            .await;

        assert!(
            matches!(written, Err(SecretError::Corrupt(_))),
            "{written:?}"
        );
        assert!(!root.path().join("secrets/secrets.json").exists());
    }

    #[tokio::test]
    async fn under_wsl_a_delivery_naming_the_system_keyring_is_refused() {
        let refused = SecretStore::open_location(&StoreLocation::System, Host::Wsl)
            .await
            .err();

        assert!(
            matches!(refused, Some(SecretError::KeyringNotUsedOnWindows)),
            "{refused:?}"
        );
    }
}
