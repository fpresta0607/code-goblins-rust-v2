use super::{
    AgentError, AgentFailure, AgentService, AgentState, AgentStatus, ConfigOption, FailureCategory,
    InstallRecord, Result,
    failure::utc_time,
    life::{self, Finding},
    probe::Negotiation,
};
use crate::state::{StateError, StateStore};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub const FIRST_ACCOUNT: &str = "default";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    SignedIn,
    SignedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Billing {
    Plan,
    PerUse,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountView {
    pub id: String,
    pub agent_id: String,
    pub provider: String,
    pub provider_name: String,
    pub billing: Billing,
    pub state: AccountState,
    #[serde(skip)]
    pub limit: Option<AgentFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAccount {
    pub agent_id: String,
    pub id: String,
    pub state: Option<AccountState>,
    pub limit: Option<AgentFailure>,
    pub checked_at_ms: Option<i64>,
    pub created_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_options: Option<Vec<ConfigOption>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_version: Option<String>,
}

const WINDOWS_DEVICE_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];

pub(super) fn account_name(value: &str) -> Result<()> {
    let is_plain = !value.is_empty()
        && value.len() <= 64
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_-".contains(&byte)
        });
    let is_windows_device = WINDOWS_DEVICE_NAMES.contains(&value)
        || matches!(
            value.as_bytes(),
            [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']
        );
    if !is_plain || is_windows_device {
        return Err(AgentError::Invalid(format!(
            "account names are 1-64 lowercase letters, digits, underscores or hyphens, starting with a letter or digit; {FIRST_ACCOUNT} is the first account, and a Windows device name such as con or com1 is refused"
        )));
    }
    Ok(())
}

pub(super) fn held_by_its_account(status: &AgentStatus) -> bool {
    life::catalog_version(status).is_some()
        && match status.state {
            AgentState::NeedsSignIn => true,
            AgentState::Failed => status.reason.as_ref().is_some_and(life::names_the_account),
            _ => false,
        }
}

fn named_accounts_in(
    connection: &Connection,
    agent_id: &str,
) -> std::result::Result<Vec<AgentAccount>, StateError> {
    let mut statement = connection.prepare(
        "SELECT record FROM agent_accounts WHERE agent_id=?1
         ORDER BY json_extract(record,'$.created_at_ms'),account_id",
    )?;
    let rows = statement
        .query_map([agent_id], |row| row.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    rows.iter()
        .map(|row| Ok(serde_json::from_str(row)?))
        .collect()
}

pub(crate) enum AccountChoice {
    Free(String),
    EveryAccountHeld(String),
}

pub(super) fn held_reason(status: &AgentStatus, named: &[AgentAccount]) -> String {
    let held: Vec<String> = std::iter::once(&AgentAccount::first(status))
        .chain(named)
        .map(AgentAccount::held_for)
        .collect();
    format!(
        "every account of {} is held: {}",
        status.name,
        held.join("; ")
    )
}

pub(crate) async fn account_for_new_session(
    store: &StateStore,
    agent_id: String,
) -> std::result::Result<AccountChoice, StateError> {
    store
        .call(move |connection, _| {
            let status: Option<String> = connection
                .query_row(
                    "SELECT record FROM agent_status WHERE agent_id=?1",
                    [&agent_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(status) = status else {
                return Ok(AccountChoice::Free(FIRST_ACCOUNT.to_owned()));
            };
            let status: AgentStatus = serde_json::from_str(&status)?;
            if life::routable(&status) || !held_by_its_account(&status) {
                return Ok(AccountChoice::Free(FIRST_ACCOUNT.to_owned()));
            }
            let named = named_accounts_in(connection, &agent_id)?;
            Ok(match named.iter().find(|account| account.is_available()) {
                Some(account) => AccountChoice::Free(account.id.clone()),
                None => AccountChoice::EveryAccountHeld(held_reason(&status, &named)),
            })
        })
        .await
}

impl AgentAccount {
    pub(super) fn opened(agent_id: &str, id: &str, now: i64) -> Self {
        Self {
            agent_id: agent_id.to_owned(),
            id: id.to_owned(),
            state: None,
            limit: None,
            checked_at_ms: None,
            created_at_ms: now,
            config_options: None,
            reported_at_ms: None,
            reported_version: None,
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
            config_options: None,
            reported_at_ms: None,
            reported_version: None,
        }
    }

    pub fn is_available(&self) -> bool {
        self.state == Some(AccountState::SignedIn) && self.limit.is_none()
    }

    fn held_for(&self) -> String {
        let id = &self.id;
        match (&self.limit, self.state) {
            (Some(limit), _) => match limit.retry_at_ms {
                Some(resets) => format!("{id} is at its usage limit until {}", utc_time(resets)),
                None => {
                    format!("{id} is at its usage limit and its provider stated no time it resets")
                }
            },
            (None, Some(AccountState::SignedOut)) => format!("{id} needs a sign-in"),
            (None, _) => format!("{id} has not finished a sign-in"),
        }
    }

    fn turn_ended(&mut self, failure: Option<&AgentFailure>) {
        match failure.map(|failure| failure.category) {
            None => {
                self.state = Some(AccountState::SignedIn);
                self.limit = None;
            }
            Some(FailureCategory::UsageLimit) => {
                self.state = Some(AccountState::SignedIn);
                self.limit = failure.cloned();
            }
            Some(FailureCategory::NotSignedIn) => {
                self.state = Some(AccountState::SignedOut);
                self.limit = None;
            }
            Some(_) => {}
        }
    }

    fn limit_has_passed(&self, now: i64) -> bool {
        self.limit
            .as_ref()
            .and_then(|limit| limit.retry_at_ms)
            .is_some_and(|resets| resets <= now)
    }

    pub(super) fn checked(&mut self, found: &Negotiation, version: &str, now: i64) {
        match &found.finding {
            Finding::Passed => {
                self.state = Some(AccountState::SignedIn);
                self.limit = None;
                let report = found.report.as_ref();
                self.config_options = report.and_then(|report| report.config_options.clone());
                self.reported_at_ms = report.map(|report| report.reported_at_ms);
                self.reported_version = report.map(|_| version.to_owned());
            }
            Finding::RefusedForSignIn(_) => self.state = Some(AccountState::SignedOut),
            Finding::Failed(_) => return,
        }
        self.checked_at_ms = Some(now);
    }
}

impl AgentService {
    fn plan_provider(&self, status: &AgentStatus) -> (String, String) {
        let read = self.variables_read.get(&status.id);
        let mut owners = self.environment.providers().iter().filter(|provider| {
            read.is_some_and(|names| provider.variables.iter().any(|name| names.contains(name)))
        });
        match (owners.next(), owners.next()) {
            (Some(only), None) => (only.id.clone(), only.name.clone()),
            _ => (status.id.clone(), status.name.clone()),
        }
    }

    pub async fn accounts(&self) -> Result<Vec<AccountView>> {
        let mut keyed = Vec::new();
        for provider in self.environment.providers() {
            keyed.push((provider, self.environment.signed_in_by(&provider.id).await?));
        }
        let mut views = Vec::new();
        for status in self.statuses().await? {
            if status.version.is_none() {
                continue;
            }
            let (provider, provider_name) = self.plan_provider(&status);
            let plan = |id: &str, state, limit| AccountView {
                id: format!("{}.{id}", status.id),
                agent_id: status.id.clone(),
                provider: provider.clone(),
                provider_name: provider_name.clone(),
                billing: Billing::Plan,
                state,
                limit,
            };
            let first = AgentAccount::first(&status);
            let keys: Vec<_> = keyed
                .iter()
                .filter(|(_, agents)| agents.contains(&status.id))
                .map(|(key, _)| *key)
                .collect();
            if let Some(state) = first.state {
                if keys.is_empty() {
                    views.push(plan(FIRST_ACCOUNT, state, first.limit.clone()));
                }
                views.extend(keys.into_iter().map(|key| AccountView {
                    id: format!("{}.key.{}", status.id, key.id),
                    provider: key.id.clone(),
                    provider_name: key.name.clone(),
                    billing: Billing::PerUse,
                    ..plan(FIRST_ACCOUNT, state, first.limit.clone())
                }));
            }
            for account in self.named_accounts(&status.id).await? {
                if let Some(state) = account.state {
                    views.push(plan(&account.id, state, account.limit));
                }
            }
        }
        Ok(views)
    }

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

    pub(super) async fn named_accounts(&self, agent_id: &str) -> Result<Vec<AgentAccount>> {
        let agent_id = agent_id.to_owned();
        Ok(self
            .store
            .call(move |connection, _| named_accounts_in(connection, &agent_id))
            .await?)
    }

    pub(super) async fn account_turn_ended(
        &self,
        agent_id: &str,
        account_id: &str,
        failure: Option<&AgentFailure>,
    ) -> Result<()> {
        let Some(mut account) = self.load_account(agent_id, account_id).await? else {
            return Ok(());
        };
        let checked_since = failure.is_some_and(|failure| {
            account
                .checked_at_ms
                .is_some_and(|checked| checked > failure.at_ms)
        });
        let before = account.clone();
        account.turn_ended(failure);
        if checked_since || account == before {
            return Ok(());
        }
        self.save_account(&account).await
    }

    pub(super) async fn release_passed_limits(&self) -> Result<()> {
        let now = self.store.now_ms();
        for status in self.statuses().await? {
            for mut account in self.named_accounts(&status.id).await? {
                if account.limit_has_passed(now) {
                    account.limit = None;
                    self.save_account(&account).await?;
                }
            }
        }
        Ok(())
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
            let opened = AgentAccount::opened(agent_id, account_id, self.store.now_ms());
            self.save_account(&opened).await?;
        }
        Ok(())
    }

    pub(super) async fn check_held_accounts(&self, record: &InstallRecord) -> Result<()> {
        for account in self.named_accounts(&record.agent_id).await? {
            if account.is_available() {
                continue;
            }
            let found = self.negotiate_with(record, None, None, &account.id).await?;
            self.account_checked(&record.agent_id, &account.id, &record.version, &found)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn account_checked(
        &self,
        agent_id: &str,
        account_id: &str,
        version: &str,
        found: &Negotiation,
    ) -> Result<()> {
        let mut account = self
            .load_account(agent_id, account_id)
            .await?
            .unwrap_or_else(|| AgentAccount::opened(agent_id, account_id, self.store.now_ms()));
        account.checked(found, version, self.store.now_ms());
        self.save_account(&account).await
    }
}
