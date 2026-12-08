use super::{
    Keyring, KeyringFuture, KeyringState, Result, SecretAddress, SecretError, SecretValue,
    StoredSecret,
};
use crate::{
    controller::{private_dir, write_json},
    state::now_ms,
};
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
    sync::Mutex,
};
use zeroize::{Zeroize, Zeroizing};

const KEY_FILE: &str = "file-key";
const DATA_FILE: &str = "secrets.json";
const KEY_BYTES: usize = 32;
const FORMAT_VERSION: u32 = 1;
const MAX_DATA_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    entries: Vec<SealedEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SealedEntry {
    address: SecretAddress,
    nonce: String,
    sealed: String,
    modified_ms: i64,
}

pub struct EncryptedFile {
    directory: PathBuf,
    owner_uid: u32,
    writing: Mutex<()>,
}

fn unreadable(reason: &'static str) -> SecretError {
    SecretError::Corrupt(reason)
}

impl EncryptedFile {
    pub fn open(directory: PathBuf) -> Result<Self> {
        private_dir(&directory).map_err(|error| SecretError::Store(error.to_string()))?;
        let owner_uid = std::fs::metadata(&directory)?.uid();
        Ok(Self {
            directory,
            owner_uid,
            writing: Mutex::new(()),
        })
    }

    fn read_private(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(self.directory.join(name))
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let metadata = file.metadata()?;
        if !metadata.is_file()
            || metadata.uid() != self.owner_uid
            || metadata.permissions().mode() & 0o077 != 0
        {
            return Err(unreadable(
                "the secret files must be regular files owned by this account with mode 0600",
            ));
        }
        let mut bytes = Vec::new();
        file.take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(unreadable("the secret file is larger than its limit"));
        }
        Ok(Some(bytes))
    }

    fn create_key(&self) -> Result<Zeroizing<Vec<u8>>> {
        let mut key = Zeroizing::new(vec![0_u8; KEY_BYTES]);
        aws_lc_rs::rand::fill(&mut key).map_err(|_| unreadable("no random key could be made"))?;
        let unfinished = self
            .directory
            .join(format!(".{KEY_FILE}-{}", uuid::Uuid::new_v4()));
        let written = (|| {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                .open(&unfinished)?;
            file.write_all(&key)?;
            file.sync_all()?;
            std::fs::hard_link(&unfinished, self.directory.join(KEY_FILE))
        })();
        let removed = std::fs::remove_file(&unfinished);
        written?;
        removed?;
        File::open(&self.directory)?.sync_all()?;
        Ok(key)
    }

    fn key(&self, create: bool) -> Result<Option<LessSafeKey>> {
        let bytes = match self.read_private(KEY_FILE, KEY_BYTES as u64)? {
            Some(bytes) => Zeroizing::new(bytes),
            None if create => self.create_key()?,
            None => return Ok(None),
        };
        if bytes.len() != KEY_BYTES {
            return Err(unreadable("the file key has the wrong length"));
        }
        let key = UnboundKey::new(&AES_256_GCM, &bytes)
            .map_err(|_| unreadable("the file key is not a usable key"))?;
        Ok(Some(LessSafeKey::new(key)))
    }

    fn load(&self) -> Result<Document> {
        let Some(bytes) = self.read_private(DATA_FILE, MAX_DATA_BYTES)? else {
            return Ok(Document {
                version: FORMAT_VERSION,
                entries: Vec::new(),
            });
        };
        let document: Document = serde_json::from_slice(&bytes)
            .map_err(|_| unreadable("the encrypted file is not in its expected format"))?;
        if document.version != FORMAT_VERSION {
            return Err(unreadable("the encrypted file has an unsupported version"));
        }
        Ok(document)
    }

    fn save(&self, document: &Document) -> Result<()> {
        write_json(&self.directory.join(DATA_FILE), document)
            .map_err(|error| SecretError::Store(error.to_string()))
    }

    fn associated_data(address: &SecretAddress) -> Result<Vec<u8>> {
        serde_json::to_vec(address).map_err(|_| unreadable("an address cannot be encoded"))
    }

    fn seal(
        key: &LessSafeKey,
        address: &SecretAddress,
        value: &SecretValue,
    ) -> Result<SealedEntry> {
        let mut nonce = [0_u8; NONCE_LEN];
        aws_lc_rs::rand::fill(&mut nonce)
            .map_err(|_| unreadable("no random nonce could be made"))?;
        let associated = Aad::from(Self::associated_data(address)?);
        let mut sealed = value.reveal().as_bytes().to_vec();
        if key
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), associated, &mut sealed)
            .is_err()
        {
            sealed.zeroize();
            return Err(unreadable("the secret could not be sealed"));
        }
        Ok(SealedEntry {
            address: address.clone(),
            nonce: hex::encode(nonce),
            sealed: hex::encode(&sealed),
            modified_ms: now_ms(),
        })
    }

    fn unseal(key: &LessSafeKey, entry: &SealedEntry) -> Result<SecretValue> {
        let tampered = || unreadable("a sealed secret does not match its key or its name");
        let nonce: [u8; NONCE_LEN] = hex::decode(&entry.nonce)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(tampered)?;
        let mut sealed = Zeroizing::new(hex::decode(&entry.sealed).map_err(|_| tampered())?);
        let opened = key
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(Self::associated_data(&entry.address)?),
                sealed.as_mut_slice(),
            )
            .map_err(|_| tampered())?;
        let text = String::from_utf8(opened.to_vec()).map_err(|_| tampered())?;
        SecretValue::new(text)
    }

    fn find_entry<'a>(document: &'a Document, address: &SecretAddress) -> Option<&'a SealedEntry> {
        document
            .entries
            .iter()
            .find(|entry| &entry.address == address)
    }

    fn written(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.writing
            .lock()
            .map_err(|_| SecretError::Store("an earlier write to the encrypted file failed".into()))
    }

    fn find_now(&self, address: &SecretAddress) -> Result<Option<StoredSecret>> {
        Ok(
            Self::find_entry(&self.load()?, address).map(|entry| StoredSecret {
                modified_ms: Some(entry.modified_ms),
            }),
        )
    }

    fn read_now(&self, address: &SecretAddress) -> Result<Option<SecretValue>> {
        let document = self.load()?;
        let Some(entry) = Self::find_entry(&document, address) else {
            return Ok(None);
        };
        let key = self
            .key(false)?
            .ok_or_else(|| unreadable("the file key is missing"))?;
        Self::unseal(&key, entry).map(Some)
    }

    fn write_now(&self, address: &SecretAddress, value: &SecretValue) -> Result<()> {
        let _written = self.written()?;
        let key = self
            .key(true)?
            .ok_or_else(|| unreadable("the file key is missing"))?;
        let mut document = self.load()?;
        document.entries.retain(|entry| &entry.address != address);
        document.entries.push(Self::seal(&key, address, value)?);
        self.save(&document)
    }

    fn delete_now(&self, address: &SecretAddress) -> Result<bool> {
        let _written = self.written()?;
        let mut document = self.load()?;
        let before = document.entries.len();
        document.entries.retain(|entry| &entry.address != address);
        if document.entries.len() == before {
            return Ok(false);
        }
        self.save(&document)?;
        Ok(true)
    }
}

impl Keyring for EncryptedFile {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async { Ok(KeyringState::Missing) })
    }

    fn find<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        Box::pin(async move { self.find_now(address) })
    }

    fn read<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        Box::pin(async move { self.read_now(address) })
    }

    fn write<'a>(
        &'a self,
        address: &'a SecretAddress,
        value: &'a SecretValue,
    ) -> KeyringFuture<'a, ()> {
        Box::pin(async move { self.write_now(address, value) })
    }

    fn delete<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        Box::pin(async move { self.delete_now(address) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const RECOGNISABLE: &str = "sk-recognisable-file-0451";

    fn secret() -> SecretValue {
        SecretValue::new(RECOGNISABLE.into()).unwrap()
    }

    fn every_file(directory: &Path) -> Vec<u8> {
        let mut bytes = Vec::new();
        for entry in std::fs::read_dir(directory).unwrap() {
            bytes.extend(std::fs::read(entry.unwrap().path()).unwrap());
        }
        bytes
    }

    #[tokio::test]
    async fn a_key_file_left_half_written_by_a_crash_is_never_taken_for_the_key() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("secrets");
        let file = EncryptedFile::open(directory.clone()).unwrap();
        let abandoned = directory.join(format!(".{KEY_FILE}-abandoned"));
        std::fs::write(&abandoned, b"short").unwrap();
        std::fs::set_permissions(&abandoned, std::fs::Permissions::from_mode(0o600)).unwrap();
        let address = SecretAddress::provider("openrouter");

        file.write(&address, &secret()).await.unwrap();

        assert_eq!(
            std::fs::metadata(directory.join(KEY_FILE)).unwrap().len(),
            KEY_BYTES as u64
        );
        assert!(file.read(&address).await.unwrap().is_some());
        let unfinished: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| {
                name.to_string_lossy().starts_with(&format!(".{KEY_FILE}-"))
                    && *name != abandoned.file_name().unwrap()
            })
            .collect();
        assert!(unfinished.is_empty(), "{unfinished:?}");
    }

    #[tokio::test]
    async fn a_saved_secret_reads_back_and_is_never_written_in_the_clear() {
        let root = tempfile::tempdir().unwrap();
        let file = EncryptedFile::open(root.path().join("secrets")).unwrap();
        let address = SecretAddress::provider("openrouter");

        file.write(&address, &secret()).await.unwrap();
        let reopened = EncryptedFile::open(root.path().join("secrets")).unwrap();
        let read = reopened.read(&address).await.unwrap().unwrap();

        assert_eq!(
            crate::secrets::Scrubber::new([&read]).scrub(RECOGNISABLE),
            "[redacted]"
        );
        assert!(
            reopened
                .find(&address)
                .await
                .unwrap()
                .unwrap()
                .modified_ms
                .is_some()
        );
        assert_eq!(reopened.state().await.unwrap(), KeyringState::Missing);
        let stored = every_file(&root.path().join("secrets"));
        assert!(
            !stored
                .windows(RECOGNISABLE.len())
                .any(|window| window == RECOGNISABLE.as_bytes())
        );
    }

    #[tokio::test]
    async fn the_key_and_the_data_are_owner_only() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("secrets");
        let file = EncryptedFile::open(directory.clone()).unwrap();

        file.write(&SecretAddress::provider("openrouter"), &secret())
            .await
            .unwrap();

        for name in [KEY_FILE, DATA_FILE] {
            let mode = std::fs::metadata(directory.join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{name}");
        }
        let mode = std::fs::metadata(&directory).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[tokio::test]
    async fn a_file_others_can_read_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("secrets");
        let file = EncryptedFile::open(directory.clone()).unwrap();
        let address = SecretAddress::provider("openrouter");
        file.write(&address, &secret()).await.unwrap();

        std::fs::set_permissions(
            directory.join(KEY_FILE),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();

        assert!(matches!(
            file.read(&address).await,
            Err(SecretError::Corrupt(_))
        ));
    }

    #[tokio::test]
    async fn a_sealed_secret_cannot_be_moved_to_another_name() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("secrets");
        let file = EncryptedFile::open(directory.clone()).unwrap();
        file.write(&SecretAddress::provider("openrouter"), &secret())
            .await
            .unwrap();

        let mut document = file.load().unwrap();
        document.entries[0].address = SecretAddress::provider("anthropic");
        file.save(&document).unwrap();
        let moved = file.read(&SecretAddress::provider("anthropic")).await;

        let error = moved.unwrap_err().to_string();
        assert!(error.contains("does not match"));
        assert!(!error.contains(RECOGNISABLE));
    }

    #[tokio::test]
    async fn deleting_removes_only_the_named_secret() {
        let root = tempfile::tempdir().unwrap();
        let file = EncryptedFile::open(root.path().join("secrets")).unwrap();
        let kept = SecretAddress::variable("all_projects", "REGISTRY_TOKEN");
        let removed = SecretAddress::provider("openrouter");
        file.write(&kept, &secret()).await.unwrap();
        file.write(&removed, &secret()).await.unwrap();

        assert!(file.delete(&removed).await.unwrap());
        assert!(!file.delete(&removed).await.unwrap());

        assert!(file.read(&removed).await.unwrap().is_none());
        assert!(file.read(&kept).await.unwrap().is_some());
    }
}
