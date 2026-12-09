use super::{
    AgentError, AgentFailure, AgentService, AgentState, AgentStatus, FailureCategory, Result,
    life::Finding,
};
use crate::state::now_ms;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub const FIRST_ACCOUNT: &str = "default";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    SignedIn,
    SignedOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAccount {
    pub agent_id: String,
    pub id: String,
    pub state: Option<AccountState>,
    pub limit: Option<AgentFailure>,
    pub checked_at_ms: Option<i64>,
    pub created_at_ms: i64,
}

pub(super) fn account_name(value: &str) -> Result<()> {
    let is_plain = !value.is_empty()
        && value.len() <= 64
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte));
    if !is_plain {
        return Err(AgentError::Invalid(
            "account names are 1-64 letters, digits, underscores or hyphens, starting with a letter or digit".into(),
        ));
    }
    Ok(())
}

impl AgentAccount {
    fn opened(agent_id: &str, id: &str) -> Self {
        Self {
            agent_id: agent_id.to_owned(),
            id: id.to_owned(),
            state: None,
            limit: None,
            checked_at_ms: None,
            created_at_ms: now_ms(),
        }
    }

    pub(super) fn first(status: &AgentStatus) -> Self {
        let reason = status.reason.as_ref();
        let says = |category| reason.is_some_and(|reason| reason.category == category);
        let (state, limit) = match status.state {
            AgentState::Ready => (Some(AccountState::SignedIn), None),
            AgentState::NeedsSignIn => (Some(AccountState::SignedOut), None),
            AgentState::Failed if says(FailureCategory::UsageLimit) => {
                (Some(AccountState::SignedIn), reason.cloned())
            }
            AgentState::Failed if says(FailureCategory::NotSignedIn) => {
                (Some(AccountState::SignedOut), None)
            }
            _ => (None, None),
        };
        Self {
            agent_id: status.id.clone(),
            id: FIRST_ACCOUNT.to_owned(),
            state,
            limit,
            checked_at_ms: None,
            created_at_ms: 0,
        }
    }

    pub fn is_available(&self) -> bool {
        self.state == Some(AccountState::SignedIn) && self.limit.is_none()
    }

    fn checked(&mut self, finding: &Finding, now: i64) {
        match finding {
            Finding::Passed => {
                self.state = Some(AccountState::SignedIn);
                self.limit = None;
            }
            Finding::RefusedForSignIn(_) => self.state = Some(AccountState::SignedOut),
            Finding::Failed(_) => return,
        }
        self.checked_at_ms = Some(now);
    }
}

impl AgentService {
    pub async fn account(&self, agent_id: &str, account_id: &str) -> Result<AgentAccount> {
        account_name(account_id)?;
        let status = self.status(agent_id).await?;
        if account_id == FIRST_ACCOUNT {
            return Ok(AgentAccount::first(&status));
        }
        self.load_account(agent_id, account_id)
            .await?
            .ok_or_else(|| AgentError::NotFound(format!("{agent_id} has no account {account_id}")))
    }

    pub(super) async fn load_account(
        &self,
        agent_id: &str,
        account_id: &str,
    ) -> Result<Option<AgentAccount>> {
        let (agent_id, account_id) = (agent_id.to_owned(), account_id.to_owned());
        Ok(self
            .store
            .call(move |connection, _| {
                let record: Option<String> = connection
                    .query_row(
                        "SELECT record FROM agent_accounts WHERE agent_id=?1 AND account_id=?2",
                        params![agent_id, account_id],
                        |row| row.get(0),
                    )
                    .optional()?;
                record
                    .map(|record| Ok(serde_json::from_str(&record)?))
                    .transpose()
            })
            .await?)
    }

    pub(super) async fn save_account(&self, account: &AgentAccount) -> Result<()> {
        let encoded = serde_json::to_string(account)?;
        let (agent_id, account_id) = (account.agent_id.clone(), account.id.clone());
        self.store
            .call(move |connection, _| {
                connection.execute(
                    "INSERT INTO agent_accounts(agent_id,account_id,record) VALUES(?1,?2,?3)
                     ON CONFLICT(agent_id,account_id) DO UPDATE SET record=excluded.record",
                    params![agent_id, account_id, encoded],
                )?;
                Ok(())
            })
            .await?;
        self.publish().await
    }

    pub(super) async fn open_account(&self, agent_id: &str, account_id: &str) -> Result<()> {
        if self.load_account(agent_id, account_id).await?.is_none() {
            self.save_account(&AgentAccount::opened(agent_id, account_id))
                .await?;
        }
        Ok(())
    }

    pub(super) async fn account_checked(
        &self,
        agent_id: &str,
        account_id: &str,
        finding: &Finding,
    ) -> Result<()> {
        let mut account = self
            .load_account(agent_id, account_id)
            .await?
            .unwrap_or_else(|| AgentAccount::opened(agent_id, account_id));
        account.checked(finding, now_ms());
        self.save_account(&account).await
    }
}
