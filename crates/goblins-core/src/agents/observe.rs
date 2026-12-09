//! What the controller notices between owner requests: a turn that failed
//! for a stated reason, a usage limit whose stated time has passed, and a
//! login terminal that has ended. Each failure is journaled once as a typed
//! event and, when it means the agent cannot work, reflected in its state.

use super::{
    AgentFailure, AgentService, AgentState, AgentStatus, Event, FIRST_ACCOUNT, FailureCategory,
    Result, TurnOutcome, life, safe_id,
};
use crate::harness::{FinishedTurn, TurnAccount};
use rusqlite::params;
use serde::Serialize;
use serde_json::{Value, json};

/// One entry of an agent's journal.
#[derive(Debug, Clone, Serialize)]
pub struct AgentEvent {
    pub seq: i64,
    pub version: Option<String>,
    pub kind: String,
    pub data: Value,
    pub created_at_ms: i64,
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
        for turn in self.chats.finished_turns(&seen).await? {
            seen.clone_from(&turn.position);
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
