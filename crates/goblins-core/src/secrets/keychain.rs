use super::{
    Keyring, KeyringFuture, KeyringState, Result, SERVICE, SecretAddress, SecretError, SecretValue,
    StoredSecret,
};
use security_framework::{
    item::{ItemClass, ItemSearchOptions, Limit, SearchResult},
    os::macos::keychain::SecKeychain,
    passwords::{delete_generic_password, get_generic_password, set_generic_password},
};
use std::collections::HashMap;
use zeroize::Zeroizing;

const ITEM_NOT_FOUND: i32 = -25300;
const INTERACTION_NOT_ALLOWED: i32 = -25308;
const STATE_ACCOUNT: &str = "keychain-state";
const ACCOUNT_ATTRIBUTE: &str = "acct";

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

async fn without_prompts<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(move || {
        let _no_dialogs = SecKeychain::disable_user_interaction().map_err(failure)?;
        work()
    })
    .await
    .map_err(|_| SecretError::Store("a Keychain call stopped unexpectedly".into()))?
}

fn exists(account: &str) -> Result<bool> {
    match ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(SERVICE)
        .account(account)
        .load_attributes(true)
        .limit(Limit::Max(1))
        .search()
    {
        Ok(found) => Ok(!found.is_empty()),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(false),
        Err(error) => Err(failure(error)),
    }
}

fn lookup(account: &str) -> Result<Option<Zeroizing<Vec<u8>>>> {
    match get_generic_password(SERVICE, account) {
        Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(failure(error)),
    }
}

impl Keyring for Keychain {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async {
            match without_prompts(|| lookup(STATE_ACCOUNT).map(|_| ())).await {
                Ok(()) => Ok(KeyringState::Available),
                Err(SecretError::Locked) => Ok(KeyringState::Locked),
                Err(error) => Err(error),
            }
        })
    }

    fn find<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        let account = account(address);
        Box::pin(async move {
            Ok(without_prompts(move || exists(&account))
                .await?
                .then_some(StoredSecret { modified_ms: None }))
        })
    }

    fn read<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        let account = account(address);
        Box::pin(async move {
            let Some(bytes) = without_prompts(move || lookup(&account)).await? else {
                return Ok(None);
            };
            let text = String::from_utf8(bytes.to_vec())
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
        let bytes = Zeroizing::new(value.reveal().as_bytes().to_vec());
        Box::pin(async move {
            without_prompts(move || {
                set_generic_password(SERVICE, &account, &bytes).map_err(failure)
            })
            .await
        })
    }

    fn delete<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        let account = account(address);
        Box::pin(async move {
            without_prompts(move || match delete_generic_password(SERVICE, &account) {
                Ok(()) => Ok(true),
                Err(error) if error.code() == ITEM_NOT_FOUND => Ok(false),
                Err(error) => Err(failure(error)),
            })
            .await
        })
    }

    fn addresses(&self) -> KeyringFuture<'_, Vec<SecretAddress>> {
        Box::pin(async { without_prompts(listed).await })
    }
}

fn listed() -> Result<Vec<SecretAddress>> {
    let found = match ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(SERVICE)
        .load_attributes(true)
        .limit(Limit::All)
        .search()
    {
        Ok(found) => found,
        Err(error) if error.code() == ITEM_NOT_FOUND => return Ok(Vec::new()),
        Err(error) => return Err(failure(error)),
    };
    Ok(found
        .iter()
        .filter_map(SearchResult::simplify_dict)
        .filter_map(|attributes| {
            let pairs: HashMap<&str, &str> = attributes
                .get(ACCOUNT_ATTRIBUTE)?
                .split(';')
                .map(|pair| pair.split_once('='))
                .collect::<Option<_>>()?;
            SecretAddress::recognised(|name| pairs.get(name).copied())
        })
        .collect())
}
