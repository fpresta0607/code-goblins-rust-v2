use super::{
    Keyring, KeyringFuture, KeyringState, Result, SERVICE, SecretAddress, SecretError,
    SecretValue, StoredSecret,
};
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

const ITEM_NOT_FOUND: i32 = -25300;
const INTERACTION_NOT_ALLOWED: i32 = -25308;
const STATE_ACCOUNT: &str = "keychain-state";

pub(super) struct Keychain;

fn account(address: &SecretAddress) -> String {
    address
        .attributes()
        .iter()
        .filter(|(name, _)| name.as_str() != "service")
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(";")
}

fn failure(error: security_framework::base::Error) -> SecretError {
    if error.code() == INTERACTION_NOT_ALLOWED {
        SecretError::Locked
    } else {
        SecretError::Store(format!("Keychain error {}", error.code()))
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| SecretError::Store("a Keychain call stopped unexpectedly".into()))?
}

fn lookup(account: &str) -> Result<Option<Vec<u8>>> {
    match get_generic_password(SERVICE, account) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(failure(error)),
    }
}

impl Keyring for Keychain {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async {
            match blocking(|| lookup(STATE_ACCOUNT)).await {
                Ok(_) => Ok(KeyringState::Available),
                Err(SecretError::Locked) => Ok(KeyringState::Locked),
                Err(error) => Err(error),
            }
        })
    }

    fn find<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        let account = account(address);
        Box::pin(async move {
            Ok(blocking(move || lookup(&account))
                .await?
                .map(|_| StoredSecret { modified_ms: None }))
        })
    }

    fn read<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        let account = account(address);
        Box::pin(async move {
            let Some(bytes) = blocking(move || lookup(&account)).await? else {
                return Ok(None);
            };
            let text = String::from_utf8(bytes)
                .map_err(|_| SecretError::Invalid("a Keychain item is not UTF-8 text"))?;
            SecretValue::new(text).map(Some)
        })
    }

    fn write<'a>(
        &'a self,
        address: &'a SecretAddress,
        value: &'a SecretValue,
    ) -> KeyringFuture<'a, ()> {
        let account = account(address);
        let bytes = value.reveal_to_store_or_child().as_bytes().to_vec();
        Box::pin(async move {
            blocking(move || set_generic_password(SERVICE, &account, &bytes).map_err(failure))
                .await
        })
    }

    fn delete<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        let account = account(address);
        Box::pin(async move {
            blocking(move || match delete_generic_password(SERVICE, &account) {
                Ok(()) => Ok(true),
                Err(error) if error.code() == ITEM_NOT_FOUND => Ok(false),
                Err(error) => Err(failure(error)),
            })
            .await
        })
    }
}
