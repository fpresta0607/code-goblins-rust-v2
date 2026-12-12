mod delivery;
mod held;
mod keys;
mod providers;
mod variables;

pub use delivery::{Delivery, ResolvedEnvironment};
pub use keys::KeyStatus;
pub(crate) use providers::seeded_providers;
pub use providers::{Provider, known_provider};
pub use variables::{Scope, Variable, VariableKind, VariableWrite, WrittenValue};

use crate::{
    controller::private_dir,
    projects::ProjectService,
    secrets::{KeyringState, SecretAddress, SecretError, SecretStore, StoreKind, Switched},
    state::{Schema, StateError, StateStore},
};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use thiserror::Error;
use tokio::sync::Mutex;

pub(crate) const SCHEMA: Schema = Schema {
    module: "environment",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS environment_variables(scope TEXT NOT NULL,name TEXT NOT NULL,is_secret INTEGER NOT NULL CHECK(is_secret IN (0,1)),value TEXT,agent_ids TEXT NOT NULL CHECK(json_valid(agent_ids)),updated_at_ms INTEGER NOT NULL,PRIMARY KEY(scope,name),CHECK((is_secret=1 AND value IS NULL) OR (is_secret=0 AND value IS NOT NULL)));
                         CREATE TABLE IF NOT EXISTS provider_key_agents(provider TEXT NOT NULL,agent_id TEXT NOT NULL,signed_in_at_ms INTEGER NOT NULL,PRIMARY KEY(provider,agent_id));
                         CREATE TABLE IF NOT EXISTS provider_key_refusals(provider TEXT NOT NULL,agent_id TEXT NOT NULL,refused_at_ms INTEGER NOT NULL,PRIMARY KEY(provider,agent_id));
                         CREATE TABLE IF NOT EXISTS environment_events(seq INTEGER PRIMARY KEY AUTOINCREMENT,kind TEXT NOT NULL,subject TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),created_at_ms INTEGER NOT NULL);
                         CREATE TRIGGER IF NOT EXISTS environment_events_no_update BEFORE UPDATE ON environment_events BEGIN SELECT RAISE(ABORT,'environment events are append-only'); END;
                         CREATE TRIGGER IF NOT EXISTS environment_events_no_delete BEFORE DELETE ON environment_events BEGIN SELECT RAISE(ABORT,'environment events are append-only'); END;",
        "CREATE TABLE credential_generations_v1(address TEXT PRIMARY KEY NOT NULL,generation INTEGER NOT NULL,ready INTEGER NOT NULL);",
    ],
};

pub type Result<T> = std::result::Result<T, EnvironmentError>;

#[derive(Debug, Error)]
pub enum EnvironmentError {
    #[error("invalid environment request: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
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

pub(crate) fn is_entitled(
    db: &Connection,
    agent: Option<&str>,
    address: &SecretAddress,
) -> crate::state::Result<bool> {
    let fields = address.attributes();
    if let Some(provider) = fields.get("provider") {
        return Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM provider_key_agents WHERE provider=?1 AND agent_id=?2)",
            params![provider, agent],
            |row| row.get(0),
        )?);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM environment_variables WHERE scope=?1 AND name=?2 AND is_secret
         AND (json_array_length(agent_ids)=0 OR ?3 IN (SELECT value FROM json_each(agent_ids))))",
        params![fields.get("scope"), fields.get("variable"), agent],
        |row| row.get(0),
    )?)
}

fn retire_withdrawn(
    db: &Connection,
    address: &SecretAddress,
    now: i64,
) -> crate::state::Result<()> {
    let mut requests = db.prepare(
        "SELECT id,agent_id FROM spend_requests_v1 WHERE state IN ('approved','pending') AND EXISTS(
            SELECT 1 FROM json_each(CASE WHEN json_valid(credential_revision) THEN credential_revision ELSE '[]' END) source
            WHERE json_extract(source.value,'$[0]')=?1)",
    )?;
    let affected = requests
        .query_map([serde_json::to_string(address)?], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, agent) in affected {
        if !is_entitled(db, Some(&agent), address)? {
            db.execute(
                "DELETE FROM spend_requests_v1 WHERE id=?1 AND state='pending'",
                [&id],
            )?;
            db.execute(
                "UPDATE spend_requests_v1 SET state='consumed',consumed_at_ms=?2 WHERE id=?1 AND state='approved'",
                params![id,now],
            )?;
        }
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

    pub fn keyring_left_behind(&self) -> Result<bool> {
        Ok(self.secrets.keyring_left_behind()?)
    }

    pub async fn move_secrets(&self, to: StoreKind) -> Result<Switched> {
        let _writing = self.writes.lock().await;
        let switched = self.secrets.switch(to).await?;
        self.journal(
            "store.switched",
            match to {
                StoreKind::System => "system".to_owned(),
                StoreKind::File => "file".to_owned(),
            },
            serde_json::json!({
                "secrets": switched.moved,
                "left_in_previous_store": switched.left_in_previous_store.len(),
            }),
        )
        .await?;
        Ok(switched)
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

    async fn change_secret(
        &self,
        address: &crate::secrets::SecretAddress,
        value: Option<&crate::secrets::SecretValue>,
    ) -> Result<bool> {
        self.writable().await?;
        let key = serde_json::to_string(address).map_err(StateError::from)?;
        let changing = key.clone();
        self.store
            .call(move |db, _| {
                let tx=db.transaction()?;
                tx.execute(
                    "INSERT INTO credential_generations_v1(address,generation,ready) VALUES(?1,1,0)
                     ON CONFLICT(address) DO UPDATE SET generation=generation+1,ready=0",
                    [&changing],
                )?;
                tx.execute(
                    "DELETE FROM spend_requests_v1 WHERE state='pending' AND EXISTS(
                        SELECT 1 FROM json_each(CASE WHEN json_valid(credential_revision) THEN credential_revision ELSE '[]' END) source
                        WHERE json_extract(source.value,'$[0]')=?1)",
                    [changing],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        let is_present = match value {
            Some(value) => {
                self.secrets.write(address, value).await?;
                true
            }
            None => self.secrets.delete(address).await?,
        };
        self.store
            .call(move |db, _| {
                db.execute(
                    "UPDATE credential_generations_v1 SET ready=1 WHERE address=?1",
                    [key],
                )?;
                Ok(())
            })
            .await?;
        Ok(is_present)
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
        agent_in(&self.agents_directory, executable)
    }
}

pub(crate) fn agent_in(agents_directory: &Path, executable: &Path) -> Option<String> {
    let agent = executable
        .strip_prefix(agents_directory)
        .ok()?
        .components()
        .next()?
        .as_os_str()
        .to_str()?
        .to_owned();
    agent_id(&agent).ok().map(|_| agent)
}
