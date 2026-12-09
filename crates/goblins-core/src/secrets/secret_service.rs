use super::{
    Keyring, KeyringFuture, KeyringState, Result, SERVICE, SecretAddress, SecretError, SecretValue,
    StoredSecret,
};
use secret_service::{EncryptionType, Error as ServiceError, Item, SecretService};
use std::collections::HashMap;

pub(super) struct SecretServiceKeyring;

fn failure(error: ServiceError) -> SecretError {
    match error {
        ServiceError::Locked | ServiceError::Prompt | ServiceError::PromptDisconnected => {
            SecretError::Locked
        }
        ServiceError::Unavailable => {
            SecretError::Unreachable("no Secret Service answers on the session bus".into())
        }
        ServiceError::NoResult => {
            SecretError::Unreachable("the Secret Service has no default collection".into())
        }
        other => SecretError::Store(other.to_string()),
    }
}

async fn connect() -> Result<SecretService<'static>> {
    SecretService::connect(EncryptionType::Dh)
        .await
        .map_err(|error| SecretError::Unreachable(error.to_string()))
}

fn attributes(address: &SecretAddress) -> HashMap<&str, &str> {
    address
        .attributes()
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

async fn newest<'a>(items: Vec<Item<'a>>) -> Result<Option<(Item<'a>, u64)>> {
    let mut newest = None;
    for item in items {
        let modified = item.get_modified().await.map_err(failure)?;
        if newest
            .as_ref()
            .is_none_or(|(_, seen): &(Item<'a>, u64)| modified > *seen)
        {
            newest = Some((item, modified));
        }
    }
    Ok(newest)
}

fn milliseconds(seconds: u64) -> i64 {
    i64::try_from(seconds.saturating_mul(1000)).unwrap_or(i64::MAX)
}

impl SecretServiceKeyring {
    pub(super) async fn reachable() -> bool {
        match connect().await {
            Ok(service) => service.get_default_collection().await.is_ok(),
            Err(_) => false,
        }
    }
}

impl Keyring for SecretServiceKeyring {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async {
            let Ok(service) = connect().await else {
                return Ok(KeyringState::Missing);
            };
            let collection = match service.get_default_collection().await {
                Ok(collection) => collection,
                Err(ServiceError::NoResult) => return Ok(KeyringState::Missing),
                Err(error) => return Err(failure(error)),
            };
            Ok(if collection.is_locked().await.map_err(failure)? {
                KeyringState::Locked
            } else {
                KeyringState::Available
            })
        })
    }

    fn find<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        Box::pin(async move {
            let service = connect().await?;
            let found = service
                .search_items(attributes(address))
                .await
                .map_err(failure)?;
            if let Some((_, modified)) = newest(found.unlocked).await? {
                return Ok(Some(StoredSecret {
                    modified_ms: Some(milliseconds(modified)),
                }));
            }
            Ok((!found.locked.is_empty()).then_some(StoredSecret { modified_ms: None }))
        })
    }

    fn read<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        Box::pin(async move {
            let service = connect().await?;
            let found = service
                .search_items(attributes(address))
                .await
                .map_err(failure)?;
            let Some((item, _)) = newest(found.unlocked).await? else {
                return if found.locked.is_empty() {
                    Ok(None)
                } else {
                    Err(SecretError::Locked)
                };
            };
            let bytes = item.get_secret().await.map_err(failure)?;
            let text = String::from_utf8(bytes)
                .map_err(|_| SecretError::Invalid("a keyring item is not UTF-8 text"))?;
            SecretValue::new(text).map(Some)
        })
    }

    fn write<'a>(
        &'a self,
        address: &'a SecretAddress,
        value: &'a SecretValue,
    ) -> KeyringFuture<'a, ()> {
        Box::pin(async move {
            let service = connect().await?;
            let collection = service.get_default_collection().await.map_err(failure)?;
            if collection.is_locked().await.map_err(failure)? {
                return Err(SecretError::Locked);
            }
            let found = service
                .search_items(attributes(address))
                .await
                .map_err(failure)?;
            if !found.locked.is_empty() {
                return Err(SecretError::Locked);
            }
            let created = collection
                .create_item(
                    &address.label(),
                    attributes(address),
                    value.reveal().as_bytes(),
                    true,
                    "text/plain",
                )
                .await
                .map_err(failure)?;
            for item in found.unlocked {
                if item.item_path != created.item_path {
                    item.delete().await.map_err(failure)?;
                }
            }
            Ok(())
        })
    }

    fn delete<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        Box::pin(async move {
            let service = connect().await?;
            let found = service
                .search_items(attributes(address))
                .await
                .map_err(failure)?;
            if !found.locked.is_empty() {
                return Err(SecretError::Locked);
            }
            let deleted = !found.unlocked.is_empty();
            for item in found.unlocked {
                item.delete().await.map_err(failure)?;
            }
            Ok(deleted)
        })
    }

    fn addresses(&self) -> KeyringFuture<'_, Vec<SecretAddress>> {
        Box::pin(async {
            let service = connect().await?;
            let found = service
                .search_items(HashMap::from([("service", SERVICE)]))
                .await
                .map_err(failure)?;
            if !found.locked.is_empty() {
                return Err(SecretError::Locked);
            }
            let mut addresses = Vec::new();
            for item in found.unlocked {
                let attributes = item.get_attributes().await.map_err(failure)?;
                addresses.extend(SecretAddress::recognised(|name| {
                    attributes.get(name).map(String::as_str)
                }));
            }
            Ok(addresses)
        })
    }
}
