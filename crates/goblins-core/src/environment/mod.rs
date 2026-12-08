mod delivery;
mod keys;
mod providers;
mod variables;

pub use delivery::{Delivery, ResolvedEnvironment};
pub use keys::KeyStatus;
pub use providers::Provider;
pub use variables::{Scope, Variable, VariableKind, VariableWrite, WrittenValue};

use crate::{
    controller::private_dir,
    projects::ProjectService,
    secrets::{KeyringState, SecretAddress, SecretError, SecretStore, StoreKind},
    state::{StateError, StateStore},
};
use rusqlite::params;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use thiserror::Error;
use tokio::sync::Mutex;

const MODULE_VERSION: i64 = 1;

pub type Result<T> = std::result::Result<T, EnvironmentError>;

#[derive(Debug, Error)]
pub enum EnvironmentError {
    #[error("invalid environment request: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unsupported environment schema {0}")]
    UnsupportedSchema(i64),
    #[error(transparent)]
    Secrets(#[from] SecretError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

pub struct EnvironmentService {
    store: StateStore,
    secrets: Arc<SecretStore>,
    projects: Arc<ProjectService>,
    agents_directory: PathBuf,
    providers: Vec<Provider>,
    writes: Mutex<()>,
}

fn agent_id(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || !value.as_bytes()[0].is_ascii_alphanumeric()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return Err(EnvironmentError::Invalid(
            "agent IDs are 1-64 letters, digits, underscores or hyphens".into(),
        ));
    }
    Ok(())
}

impl EnvironmentService {
    pub async fn open(
        store: StateStore,
        secrets: Arc<SecretStore>,
        projects: Arc<ProjectService>,
        state_dir: &Path,
    ) -> Result<Arc<Self>> {
        let agents_directory = state_dir.join("agents");
        private_dir(&agents_directory)?;
        let agents_directory = agents_directory
            .canonicalize()
            .map_err(anyhow::Error::from)?;
        let version = store
            .call(|connection, _| {
                let tx = connection.transaction()?;
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS environment_schema(singleton INTEGER PRIMARY KEY CHECK(singleton=1),version INTEGER NOT NULL);
                     INSERT INTO environment_schema(singleton,version) SELECT 1,1 WHERE NOT EXISTS(SELECT 1 FROM environment_schema);",
                )?;
                let version: i64 = tx.query_row(
                    "SELECT version FROM environment_schema WHERE singleton=1",
                    [],
                    |row| row.get(0),
                )?;
                if version == MODULE_VERSION {
                    tx.execute_batch(
                        "CREATE TABLE IF NOT EXISTS environment_variables(scope TEXT NOT NULL,name TEXT NOT NULL,is_secret INTEGER NOT NULL CHECK(is_secret IN (0,1)),value TEXT,agent_ids TEXT NOT NULL CHECK(json_valid(agent_ids)),updated_at_ms INTEGER NOT NULL,PRIMARY KEY(scope,name),CHECK((is_secret=1 AND value IS NULL) OR (is_secret=0 AND value IS NOT NULL)));
                         CREATE TABLE IF NOT EXISTS provider_key_agents(provider TEXT NOT NULL,agent_id TEXT NOT NULL,signed_in_at_ms INTEGER NOT NULL,PRIMARY KEY(provider,agent_id));
                         CREATE TABLE IF NOT EXISTS provider_key_refusals(provider TEXT NOT NULL,agent_id TEXT NOT NULL,refused_at_ms INTEGER NOT NULL,PRIMARY KEY(provider,agent_id));
                         CREATE TABLE IF NOT EXISTS environment_events(seq INTEGER PRIMARY KEY AUTOINCREMENT,kind TEXT NOT NULL,subject TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),created_at_ms INTEGER NOT NULL);
                         CREATE TRIGGER IF NOT EXISTS environment_events_no_update BEFORE UPDATE ON environment_events BEGIN SELECT RAISE(ABORT,'environment events are append-only'); END;
                         CREATE TRIGGER IF NOT EXISTS environment_events_no_delete BEFORE DELETE ON environment_events BEGIN SELECT RAISE(ABORT,'environment events are append-only'); END;",
                    )?;
                }
                tx.commit()?;
                Ok(version)
            })
            .await?;
        if version != MODULE_VERSION {
            return Err(EnvironmentError::UnsupportedSchema(version));
        }
        Ok(Arc::new(Self {
            store,
            secrets,
            projects,
            agents_directory,
            providers: providers::seeded_providers()?,
            writes: Mutex::new(()),
        }))
    }

    pub async fn keyring_state(&self) -> Result<KeyringState> {
        Ok(self.secrets.state().await?)
    }

    pub async fn store_kind(&self) -> Result<Option<StoreKind>> {
        Ok(self.secrets.kind().await?)
    }

    pub async fn move_secrets(&self, to: StoreKind) -> Result<()> {
        let _writing = self.writes.lock().await;
        let mut addresses: Vec<SecretAddress> = self
            .providers
            .iter()
            .map(|provider| SecretAddress::provider(&provider.id))
            .collect();
        addresses.extend(self.secret_addresses().await?);
        self.secrets.switch(to, &addresses).await?;
        self.journal(
            "store.switched",
            match to {
                StoreKind::System => "system".to_owned(),
                StoreKind::File => "file".to_owned(),
            },
            serde_json::json!({"secrets": addresses.len()}),
        )
        .await
    }

    pub fn providers(&self) -> &[Provider] {
        &self.providers
    }

    pub fn provider(&self, id: &str) -> Result<&Provider> {
        self.providers
            .iter()
            .find(|provider| provider.id == id)
            .ok_or_else(|| EnvironmentError::NotFound(format!("provider {id}")))
    }

    async fn writable(&self) -> Result<()> {
        if self.secrets.state().await? == KeyringState::Locked {
            return Err(SecretError::Locked.into());
        }
        Ok(())
    }

    async fn journal(&self, kind: &'static str, subject: String, data: Value) -> Result<()> {
        let data = data.to_string();
        self.store
            .call(move |connection, clock| {
                connection.execute(
                    "INSERT INTO environment_events(kind,subject,data,created_at_ms) VALUES(?1,?2,?3,?4)",
                    params![kind, subject, data, clock.now_ms()],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub fn agent_of(&self, executable: &Path) -> Option<String> {
        let agent = executable
            .strip_prefix(&self.agents_directory)
            .ok()?
            .components()
            .next()?
            .as_os_str()
            .to_str()?
            .to_owned();
        agent_id(&agent).ok().map(|_| agent)
    }
}
