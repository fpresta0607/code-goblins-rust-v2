use crate::{
    harness::{ChatService, HarnessError},
    state::{StateError, StateStore},
    tasks::EntryState,
};
use serde::Serialize;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::watch;

const TURN_STATES: &str = "'queued','running','cancelling','uncertain'";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Stop {
    Stopping,
    Waiting { waiting_for: Vec<String> },
}

#[derive(Clone)]
pub struct StopWhenQuiet(Arc<Inner>);

struct Inner {
    is_asked: AtomicBool,
    is_checking: AtomicBool,
    stop: watch::Sender<bool>,
}

pub struct CheckClaim(Arc<Inner>);

impl Drop for CheckClaim {
    fn drop(&mut self) {
        self.0.is_checking.store(false, Ordering::Release);
    }
}

impl Default for StopWhenQuiet {
    fn default() -> Self {
        Self(Arc::new(Inner {
            is_asked: AtomicBool::new(false),
            is_checking: AtomicBool::new(false),
            stop: watch::Sender::new(false),
        }))
    }
}

impl StopWhenQuiet {
    pub fn is_asked(&self) -> bool {
        self.0.is_asked.load(Ordering::Acquire)
    }

    pub fn is_stopping(&self) -> bool {
        *self.0.stop.borrow()
    }

    pub async fn stopped(&self) {
        let mut stop = self.0.stop.subscribe();
        let _ = stop.wait_for(|is_stopping| *is_stopping).await;
    }

    pub fn claim(&self) -> Option<CheckClaim> {
        if !self.is_asked() || self.is_stopping() {
            return None;
        }
        let is_free = self
            .0
            .is_checking
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        is_free.then(|| CheckClaim(self.0.clone()))
    }

    pub async fn ask(&self, chats: &ChatService, store: &StateStore) -> Result<Stop, HarnessError> {
        self.0.is_asked.store(true, Ordering::Release);
        self.check(chats, store).await
    }

    pub async fn check(
        &self,
        chats: &ChatService,
        store: &StateStore,
    ) -> Result<Stop, HarnessError> {
        if !self.is_asked() {
            return Ok(Stop::Waiting {
                waiting_for: vec!["no one asked this engine to stop".into()],
            });
        }
        if self.is_stopping() {
            return Ok(Stop::Stopping);
        }
        chats
            .when_quiet(Path::new("/"), |_| async move {
                let waiting_for = in_flight(store).await?;
                if waiting_for.is_empty() {
                    self.0.stop.send_replace(true);
                    Ok(Stop::Stopping)
                } else {
                    Ok(Stop::Waiting { waiting_for })
                }
            })
            .await
    }
}

fn quoted(states: impl IntoIterator<Item = String>) -> String {
    states
        .into_iter()
        .map(|state| format!("'{state}'"))
        .collect::<Vec<_>>()
        .join(",")
}

fn landing_states() -> Result<String, StateError> {
    let states = EntryState::ACTIVE
        .iter()
        .map(|state| {
            serde_json::to_value(state).map(|state| state.as_str().unwrap_or_default().to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(quoted(states))
}

pub async fn in_flight(store: &StateStore) -> Result<Vec<String>, StateError> {
    let landings = landing_states()?;
    store
        .call(move |db, _| {
            let mut waiting_for = Vec::new();
            let mut turns = db.prepare(&format!(
                "SELECT chat_id,id,json_extract(stored,'$.record.state') FROM harness_turns
                 WHERE json_extract(stored,'$.record.state') IN ({TURN_STATES}) ORDER BY chat_id,ordinal"
            ))?;
            for row in turns.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })? {
                let (chat, turn, state) = row?;
                let owner = if state == "uncertain" {
                    "; reconcile or cancel it"
                } else {
                    ""
                };
                waiting_for.push(format!("turn {turn} of chat {chat} is {state}{owner}"));
            }
            let mut landing = db.prepare(&format!(
                "SELECT id,task_id,state FROM merge_train_v1 WHERE state IN ({landings}) ORDER BY project_id,position"
            ))?;
            for row in landing.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })? {
                let (entry, task, state) = row?;
                waiting_for.push(format!("landing {entry} of task {task} is {state}"));
            }
            let mut installs = db.prepare(
                "SELECT agent_id,kind FROM agent_operations WHERE state='running'
                 UNION ALL SELECT agent_id,'install of '||version FROM agent_installs
                 WHERE json_extract(record,'$.state')='installing' ORDER BY 1,2",
            )?;
            for row in installs.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })? {
                let (agent, kind) = row?;
                waiting_for.push(format!("the {kind} of agent {agent} is under way"));
            }
            Ok(waiting_for)
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, StateStore) {
        let folder = tempfile::tempdir().unwrap();
        let store = StateStore::open(folder.path().join("state.sqlite3")).unwrap();
        (folder, store)
    }

    async fn run(store: &StateStore, statement: &'static str) {
        store
            .call(move |db, _| Ok(db.execute_batch(statement)?))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn an_empty_state_has_nothing_in_flight() {
        let (_folder, store) = store();

        assert_eq!(in_flight(&store).await.unwrap(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn turns_landings_and_installs_in_flight_are_each_named_and_settled_ones_are_not() {
        let (_folder, store) = store();
        run(
            &store,
            r#"INSERT INTO harness_chats(id,stored) VALUES('c1','{}');
               INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES
                 ('c1','t1',1,'{"record":{"state":"completed","updated_at_ms":1}}'),
                 ('c1','t2',2,'{"record":{"state":"running","updated_at_ms":1}}'),
                 ('c1','t3',3,'{"record":{"state":"uncertain","updated_at_ms":1}}');
               INSERT INTO merge_train_v1(id,project_id,position,task_id,state,data) VALUES
                 ('l1','p',1,'task-1','landed','{}'),
                 ('l2','p',2,'task-2','merging','{}');
               INSERT INTO agent_operations(operation_id,agent_id,kind,request,state,outcome,created_at_ms,updated_at_ms) VALUES
                 ('o1','codex','update','{}','running','null',1,1),
                 ('o2','codex','install','{}','uncertain','null',1,1);
               INSERT INTO agent_installs(agent_id,version,record) VALUES
                 ('pi','1.0.0','{"state":"installing"}'),
                 ('pi','0.9.0','{"state":"installed"}');"#,
        )
        .await;

        let waiting_for = in_flight(&store).await.unwrap();

        assert_eq!(
            waiting_for,
            [
                "turn t2 of chat c1 is running",
                "turn t3 of chat c1 is uncertain; reconcile or cancel it",
                "landing l2 of task task-2 is merging",
                "the update of agent codex is under way",
                "the install of 1.0.0 of agent pi is under way",
            ]
        );
    }

    #[test]
    fn the_landing_states_are_the_landing_trains_active_ones() {
        assert_eq!(
            landing_states().unwrap(),
            "'committing','updating','verifying','shipping','merging','requested','uncertain'"
        );
    }

    #[test]
    fn a_check_is_claimed_only_once_asked_and_only_once_at_a_time() {
        let stop = StopWhenQuiet::default();

        let unasked = stop.claim().is_some();
        stop.0.is_asked.store(true, Ordering::Release);
        let first = stop.claim();
        let second = stop.claim().is_some();
        drop(first);
        let after = stop.claim().is_some();
        stop.0.stop.send_replace(true);
        let stopping = stop.claim().is_some();

        assert!(!unasked);
        assert!(!second);
        assert!(after);
        assert!(!stopping);
    }
}
