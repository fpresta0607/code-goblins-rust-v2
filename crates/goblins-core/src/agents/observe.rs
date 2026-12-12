//! What the controller notices between owner requests: a turn that failed
//! for a stated reason, a usage limit whose stated time has passed, and a
//! login terminal that has ended. Each failure is journaled once as a typed
//! event and, when it means the agent cannot work, reflected in its state.

use super::{
    AgentFailure, AgentService, AgentState, AgentStatus, Event, FIRST_ACCOUNT, FailureCategory,
    Result, TurnOutcome, life, safe_id,
};
use crate::{
    harness::{FinishedTurn, TurnAccount, TurnPosition, TurnRecord},
    state::StateError,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

/// One entry of an agent's journal.
#[derive(Debug, Clone, Serialize)]
pub struct AgentEvent {
    pub seq: i64,
    pub version: Option<String>,
    pub kind: String,
    pub data: Value,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct TurnsSeen {
    pub(super) updated_at_ms: i64,
    pub(super) chat_id: String,
    pub(super) turn_id: String,
}

#[derive(Deserialize)]
struct EndedTurn {
    record: TurnRecord,
    #[serde(default)]
    account: TurnAccount,
}

const ENDED: &str = "SELECT t.chat_id,t.ordinal,t.id,t.stored,
       COALESCE(json_extract(t.stored,'$.program'),json_extract(c.stored,'$.spec.executable')) AS program,
       json_extract(t.stored,'$.record.updated_at_ms') AS updated_at_ms
     FROM harness_turns t JOIN harness_chats c ON c.id=t.chat_id
     WHERE (json_extract(t.stored,'$.record.failure') IS NOT NULL OR json_extract(t.stored,'$.record.state')='completed')";

fn ended_turns_after(
    db: &Connection,
    after: &TurnsSeen,
    limit: i64,
) -> std::result::Result<Vec<FinishedTurn>, StateError> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT chat_id,ordinal,stored,program FROM (
           SELECT * FROM ({ENDED} AND json_extract(t.stored,'$.record.updated_at_ms')=?1
             AND (t.chat_id,t.id)>(?2,?3) ORDER BY t.chat_id,t.id LIMIT ?4)
           UNION ALL
           SELECT * FROM ({ENDED} AND json_extract(t.stored,'$.record.updated_at_ms')>?1
             ORDER BY json_extract(t.stored,'$.record.updated_at_ms'),t.chat_id,t.id LIMIT ?4))
         ORDER BY updated_at_ms,chat_id,id LIMIT ?4"
    ))?;
    let rows = statement
        .query_map(
            params![after.updated_at_ms, after.chat_id, after.turn_id, limit],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(chat_id, ordinal, stored, program)| {
            let turn: EndedTurn = serde_json::from_str(&stored)?;
            Ok(FinishedTurn {
                position: TurnPosition {
                    updated_at_ms: turn.record.updated_at_ms,
                    chat_id,
                    ordinal,
                },
                turn_id: turn.record.id,
                executable: program.map(PathBuf::from).unwrap_or_default(),
                account: turn.account,
                failure: turn.record.failure,
            })
        })
        .collect()
}

impl AgentService {
    /// The latest entries of one agent's journal, oldest first.
    pub async fn events(&self, agent_id: &str, limit: usize) -> Result<Vec<AgentEvent>> {
        safe_id(agent_id)?;
        let agent_id = agent_id.to_owned();
        let limit = limit.clamp(1, 500) as i64;
        let mut events: Vec<AgentEvent> = self
            .store
            .call(move |connection, _| {
                let mut statement = connection.prepare(
                    "SELECT seq,version,kind,data,created_at_ms FROM agent_events
                     WHERE agent_id=?1 ORDER BY seq DESC LIMIT ?2",
                )?;
                let rows = statement
                    .query_map(params![agent_id, limit], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, i64>(4)?,
                        ))
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows.into_iter()
                    .map(|(seq, version, kind, data, created_at_ms)| {
                        Ok(AgentEvent {
                            seq,
                            version,
                            kind,
                            data: serde_json::from_str(&data)?,
                            created_at_ms,
                        })
                    })
                    .collect()
            })
            .await?;
        events.reverse();
        Ok(events)
    }

    /// Journal one failure of an agent: its category, the agent's or
    /// provider's own words, and the retry time when one was stated. A turn's
    /// failure is journaled once however often it is seen. Returns whether
    /// this call wrote the entry.
    pub(super) async fn journal_failure(
        &self,
        agent_id: &str,
        version: &str,
        failure: &AgentFailure,
        turn: Option<&FinishedTurn>,
    ) -> Result<bool> {
        let mut data = json!({
            "category": failure.category,
            "message": failure.message,
            "retry_at_ms": failure.retry_at_ms,
            "source": if turn.is_some() { "turn" } else { "probe" }
        });
        if let Some(turn) = turn {
            data["chat_id"] = turn.position.chat_id.clone().into();
            data["turn_id"] = turn.turn_id.clone().into();
            data["finished_at_ms"] = turn.position.updated_at_ms.into();
            if let TurnAccount::Account(account) = &turn.account {
                data["account"] = account.clone().into();
            }
        }
        let (agent_id, version) = (agent_id.to_owned(), version.to_owned());
        let turn = turn.map(|turn| (turn.position.chat_id.clone(), turn.turn_id.clone()));
        let data = data.to_string();
        Ok(self
            .store
            .call(move |connection, clock| {
                let (chat_id, turn_id) = turn.unzip();
                let written = connection.execute(
                    "INSERT INTO agent_events(agent_id,version,kind,data,created_at_ms)
                     SELECT ?1,?2,'agent.failure',?3,?4 WHERE ?5 IS NULL OR NOT EXISTS(
                       SELECT 1 FROM agent_events WHERE kind='agent.failure'
                       AND json_extract(data,'$.chat_id')=?5 AND json_extract(data,'$.turn_id')=?6)",
                    params![agent_id, version, data, clock.now_ms(), chat_id, turn_id],
                )?;
                Ok(written == 1)
            })
            .await?)
    }

    /// The finish time of the newest turn failure already journaled, so a
    /// restart resumes where the controller stopped looking.
    pub(super) async fn journaled_turns_until(&self) -> Result<i64> {
        Ok(self
            .store
            .call(|connection, _| {
                Ok(connection.query_row(
                    "SELECT COALESCE(MAX(json_extract(data,'$.finished_at_ms')),0) FROM agent_events
                     WHERE kind='agent.failure' AND json_extract(data,'$.source')='turn'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await?)
    }

    /// Journal the turns that failed for a stated reason since the last look,
    /// and take an agent out of routing when the reason means it cannot work.
    async fn observe_turns(&self) -> Result<()> {
        let mut seen = self.turns_seen_until.lock().await;
        let after = seen.clone();
        let finished = self
            .store
            .call(move |db, _| ended_turns_after(db, &after, 256))
            .await?;
        for turn in finished {
            *seen = TurnsSeen {
                updated_at_ms: turn.position.updated_at_ms,
                chat_id: turn.position.chat_id.clone(),
                turn_id: turn.turn_id.clone(),
            };
            let Ok(inside) = turn.executable.strip_prefix(&self.directory) else {
                continue;
            };
            let mut parts = inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned());
            let (Some(agent_id), Some(version)) = (parts.next(), parts.next()) else {
                continue;
            };
            let Some(status) = self.load_status(&agent_id).await? else {
                continue;
            };
            let (outcome, probed_since) = match &turn.failure {
                Some(failure) => {
                    let probed_since = self
                        .install_record(&agent_id, &version)
                        .await?
                        .and_then(|record| record.probed_at_ms)
                        .is_some_and(|probed| probed > failure.at_ms);
                    self.journal_failure(&agent_id, &version, failure, Some(&turn))
                        .await?;
                    (TurnOutcome::Failed(failure.clone()), probed_since)
                }
                None => (TurnOutcome::Completed, false),
            };
            let names_the_account = turn.failure.as_ref().is_some_and(life::names_the_account);
            match &turn.account {
                TurnAccount::NoAccount if names_the_account => continue,
                TurnAccount::Account(account) if account != FIRST_ACCOUNT => {
                    self.account_turn_ended(&agent_id, account, turn.failure.as_ref())
                        .await?;
                    if names_the_account {
                        continue;
                    }
                }
                _ => {}
            }
            if probed_since {
                continue;
            }
            self.record_event(
                &agent_id,
                &status.name,
                &Event::TurnEnded { version, outcome },
            )
            .await?;
        }
        Ok(())
    }

    /// Probe an agent whose stated usage limit has passed, or a new version in
    /// doubt. A probe sends no prompt, so it cannot hit the limit again.
    async fn probe_when_due(&self, status: &AgentStatus) -> Result<()> {
        let limit_passed = status.state == AgentState::Failed
            && status.reason.as_ref().is_some_and(|reason| {
                reason.category == FailureCategory::UsageLimit
                    && reason
                        .retry_at_ms
                        .is_some_and(|at| at <= self.store.now_ms())
            });
        if limit_passed || life::in_doubt(status) {
            self.probe_locked(&status.id).await?;
        }
        Ok(())
    }

    /// The controller's periodic step. It never repeats an install or a
    /// sign-in; it only looks at what has already happened.
    pub async fn tick(&self) -> Result<()> {
        // An install or a sign-in holds the lock for a while; the next tick
        // looks again.
        let Ok(_guard) = self.mutations.try_lock() else {
            return Ok(());
        };
        let mut failed = self.observe_turns().await.err();
        if let Err(error) = self.release_passed_limits().await {
            failed.get_or_insert(error);
        }
        for status in self.statuses().await? {
            if let Err(error) = self.look_after(&status).await {
                failed.get_or_insert(error);
            }
        }
        failed.map_or(Ok(()), Err)
    }

    async fn look_after(&self, status: &AgentStatus) -> Result<()> {
        self.probe_when_due(status).await?;
        self.finish_update(&status.id).await?;
        self.finish_login(&status.id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::StateStore;

    fn ended(db: &Connection, chat: &str, turn: &str, ordinal: i64, at: i64) {
        db.execute(
            "INSERT OR IGNORE INTO harness_chats(id,stored) VALUES(?1,'{\"spec\":{\"executable\":\"/agents/fixture/1/run\"}}')",
            [chat],
        )
        .unwrap();
        let record = json!({"record": {"id": turn, "session_id": "session", "state": "completed", "text": "",
            "provider_session_id": null, "exit_code": 0, "error": null, "created_at_ms": at, "updated_at_ms": at}});
        db.execute(
            "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES(?1,?2,?3,?4)",
            params![chat, turn, ordinal, record.to_string()],
        )
        .unwrap();
    }

    async fn look(store: &StateStore, after: &TurnsSeen, limit: i64) -> Vec<FinishedTurn> {
        let after = after.clone();
        store
            .call(move |db, _| ended_turns_after(db, &after, limit))
            .await
            .unwrap()
    }

    fn seen(turn: &FinishedTurn) -> TurnsSeen {
        TurnsSeen {
            updated_at_ms: turn.position.updated_at_ms,
            chat_id: turn.position.chat_id.clone(),
            turn_id: turn.turn_id.clone(),
        }
    }

    #[tokio::test]
    async fn a_turn_tied_in_time_with_the_last_one_seen_is_read_after_its_ordinal_is_lowered() {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        store
            .call(|db, _| {
                ended(db, "ceo", "turn-a", 7, 1_000);
                ended(db, "ceo", "turn-b", 8, 1_000);
                Ok(())
            })
            .await
            .unwrap();

        let first = look(&store, &TurnsSeen::default(), 1).await;
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].turn_id, "turn-a");
        assert_eq!(first[0].position.ordinal, 7);
        assert_eq!(
            first[0].executable,
            std::path::Path::new("/agents/fixture/1/run")
        );
        store
            .call(|db, _| {
                db.execute(
                    "UPDATE harness_turns SET ordinal=-1-ordinal WHERE chat_id='ceo'",
                    [],
                )?;
                db.execute(
                    "UPDATE harness_turns SET ordinal=CASE id WHEN 'turn-b' THEN 0 ELSE 1 END WHERE chat_id='ceo'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let second = look(&store, &seen(&first[0]), 256).await;

        assert_eq!(
            second
                .iter()
                .map(|turn| (turn.turn_id.as_str(), turn.position.ordinal))
                .collect::<Vec<_>>(),
            [("turn-b", 0)]
        );
        assert!(look(&store, &seen(&second[0]), 256).await.is_empty());
    }

    async fn steps_of_a_look_behind(finished: usize) -> u64 {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        store
            .call(move |db, _| {
                for number in 0..finished {
                    ended(db, &format!("finished-{number}"), "turn", 0, number as i64);
                }
                ended(db, "latest", "turn", 0, 1_000_000);
                Ok(())
            })
            .await
            .unwrap();
        let after = TurnsSeen {
            updated_at_ms: 1_000_000,
            chat_id: "latest".into(),
            turn_id: "turn".into(),
        };
        let before = store.steps();
        assert!(look(&store, &after, 256).await.is_empty());
        store.steps() - before
    }

    #[tokio::test]
    async fn a_look_reads_no_turn_that_finished_before_the_last_one_seen() {
        let few = steps_of_a_look_behind(100).await;
        let many = steps_of_a_look_behind(5_000).await;

        assert!(
            many <= few + 64,
            "SQLite steps of a look behind 100 and 5000 older turns: {few}, {many}"
        );
    }
}
