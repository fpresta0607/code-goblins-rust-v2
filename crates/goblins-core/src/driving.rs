use serde::Serialize;
use std::{collections::BTreeSet, sync::Arc};
use tokio::sync::{Mutex, OwnedMutexGuard, watch};

pub const TAKE_CONTROL: &str = "Taking control stops the goblin's goblins_computer actions until you release it. Programs the goblin already started keep running and can still draw on this screen and act on it.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Driver {
    Goblin,
    Owner,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DriverState {
    pub who: Driver,
    pub chat_id: Option<String>,
    pub tool: Option<String>,
    pub refused: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerDrives;

pub struct GoblinTurn {
    _turn: OwnedMutexGuard<()>,
}

pub struct Driving {
    turn: Arc<Mutex<()>>,
    state: watch::Sender<DriverState>,
    refused: std::sync::Mutex<BTreeSet<String>>,
}

impl Default for Driving {
    fn default() -> Self {
        Self {
            turn: Arc::new(Mutex::new(())),
            state: watch::Sender::new(DriverState {
                who: Driver::Goblin,
                chat_id: None,
                tool: None,
                refused: 0,
            }),
            refused: std::sync::Mutex::new(BTreeSet::new()),
        }
    }
}

impl Driving {
    pub async fn goblin(&self, chat_id: &str, tool: &str) -> Result<GoblinTurn, OwnerDrives> {
        let turn = self.turn.clone().lock_owned().await;
        if self.state.borrow().who == Driver::Owner {
            let refused = {
                let mut refused = self.refused.lock().unwrap_or_else(|held| held.into_inner());
                refused.insert(chat_id.to_owned());
                u32::try_from(refused.len()).unwrap_or(u32::MAX)
            };
            self.state.send_modify(|state| state.refused = refused);
            return Err(OwnerDrives);
        }
        self.state.send_modify(|state| {
            state.chat_id = Some(chat_id.to_owned());
            state.tool = Some(tool.to_owned());
        });
        Ok(GoblinTurn { _turn: turn })
    }

    pub async fn take(&self) -> Result<(), OwnerDrives> {
        let _turn = self.turn.lock().await;
        if self.state.borrow().who == Driver::Owner {
            return Err(OwnerDrives);
        }
        self.state.send_modify(|state| {
            state.who = Driver::Owner;
            state.chat_id = None;
            state.tool = None;
            state.refused = 0;
        });
        Ok(())
    }

    pub async fn release(&self) -> Vec<String> {
        let _turn = self.turn.lock().await;
        let refused =
            std::mem::take(&mut *self.refused.lock().unwrap_or_else(|held| held.into_inner()));
        self.state.send_modify(|state| {
            state.who = Driver::Goblin;
            state.refused = 0;
        });
        refused.into_iter().collect()
    }

    pub fn is_owner(&self) -> bool {
        self.state.borrow().who == Driver::Owner
    }

    pub fn watch(&self) -> watch::Receiver<DriverState> {
        self.state.subscribe()
    }
}
