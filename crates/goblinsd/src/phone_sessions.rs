use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct PhoneSessions {
    handles: Mutex<HashMap<String, CancellationToken>>,
}

impl PhoneSessions {
    pub fn handle(&self, device_id: &str) -> CancellationToken {
        self.handles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(device_id.to_owned())
            .or_default()
            .clone()
    }

    pub fn end(&self, device_id: &str) {
        self.handle(device_id).cancel();
    }
}
