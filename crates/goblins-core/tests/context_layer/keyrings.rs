use goblins_core::secrets::{
    Keyring, KeyringFuture, KeyringState, SecretAddress, SecretValue, StoredSecret,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;

#[derive(Default)]
pub struct TestKeyring {
    pub locked: AtomicBool,
    pub holding: AtomicBool,
    pub entered: Notify,
    pub release: Notify,
    secrets: Mutex<Vec<(SecretAddress, SecretValue)>>,
}

impl TestKeyring {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn hold(&self) {
        self.holding.store(true, Ordering::SeqCst);
    }

    pub fn open(&self) {
        self.holding.store(false, Ordering::SeqCst);
        self.release.notify_waiters();
    }

    fn stored(&self, address: &SecretAddress) -> Option<SecretValue> {
        self.secrets
            .lock()
            .unwrap()
            .iter()
            .find(|(held, _)| held == address)
            .map(|(_, value)| value.clone())
    }
}

impl Keyring for TestKeyring {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async {
            Ok(if self.locked.load(Ordering::SeqCst) {
                KeyringState::Locked
            } else {
                KeyringState::Available
            })
        })
    }

    fn find<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        Box::pin(async move {
            Ok(self
                .stored(address)
                .map(|_| StoredSecret { modified_ms: None }))
        })
    }

    fn read<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        Box::pin(async move {
            if self.holding.swap(false, Ordering::SeqCst) {
                let released = self.release.notified();
                self.entered.notify_one();
                released.await;
            }
            Ok(self.stored(address))
        })
    }

    fn write<'a>(
        &'a self,
        address: &'a SecretAddress,
        value: &'a SecretValue,
    ) -> KeyringFuture<'a, ()> {
        Box::pin(async move {
            let mut secrets = self.secrets.lock().unwrap();
            secrets.retain(|(held, _)| held != address);
            secrets.push((address.clone(), value.clone()));
            Ok(())
        })
    }

    fn delete<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        Box::pin(async move {
            let mut secrets = self.secrets.lock().unwrap();
            let before = secrets.len();
            secrets.retain(|(held, _)| held != address);
            Ok(secrets.len() != before)
        })
    }

    fn addresses(&self) -> KeyringFuture<'_, Vec<SecretAddress>> {
        Box::pin(async {
            Ok(self
                .secrets
                .lock()
                .unwrap()
                .iter()
                .map(|(address, _)| address.clone())
                .collect())
        })
    }
}
