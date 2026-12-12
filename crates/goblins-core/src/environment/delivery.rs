use super::{EnvironmentError, EnvironmentService, Result, Scope, VariableKind};
use crate::secrets::{
    Host, Keyring, KeyringState, Scrubber, SecretAddress, SecretError, SecretStore, SecretValue,
    StoreLocation,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, process::Command};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    #[serde(default)]
    pub plain: BTreeMap<String, String>,
    #[serde(default)]
    pub secrets: BTreeMap<String, SecretAddress>,
    #[serde(default)]
    pub store: Option<StoreLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) spend_database: Option<std::path::PathBuf>,
}

#[derive(Debug, Default)]
pub struct ResolvedEnvironment {
    plain: BTreeMap<String, String>,
    secrets: Vec<(String, SecretValue)>,
    scrubber: Scrubber,
}

impl ResolvedEnvironment {
    fn new(plain: BTreeMap<String, String>, secrets: Vec<(String, SecretValue)>) -> Self {
        let scrubber = Scrubber::new(secrets.iter().map(|(_, value)| value));
        Self {
            plain,
            secrets,
            scrubber,
        }
    }

    pub(crate) fn apply(&self, command: &mut Command) {
        command.envs(&self.plain);
        for (name, value) in &self.secrets {
            value.set_in_environment(command, name);
        }
    }

    pub fn scrubber(&self) -> &Scrubber {
        &self.scrubber
    }

    pub fn into_secret_values(self) -> Vec<SecretValue> {
        self.secrets.into_iter().map(|(_, value)| value).collect()
    }

    pub(crate) fn variables(&self) -> Vec<(&str, &str)> {
        self.plain
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .chain(
                self.secrets
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_child_value())),
            )
            .collect()
    }
}

async fn read_secrets(
    named: &BTreeMap<String, SecretAddress>,
    keyring: &dyn Keyring,
) -> Result<Vec<(String, SecretValue)>> {
    let mut secrets = Vec::new();
    for (name, address) in named {
        let value = keyring
            .read(address)
            .await?
            .ok_or_else(|| SecretError::Missing(name.clone()))?;
        secrets.push((name.clone(), value));
    }
    Ok(secrets)
}

impl Delivery {
    pub fn names_secrets(&self) -> bool {
        !self.secrets.is_empty()
    }

    pub async fn resolve(&self) -> Result<ResolvedEnvironment> {
        let names = self.plain.keys().chain(self.secrets.keys());
        if let Some(name) = names
            .into_iter()
            .find(|name| crate::child_process::steers_the_loader(name) || *name == "PATH")
        {
            return Err(EnvironmentError::Invalid(format!(
                "{name} changes what the loader or the shell runs, so it is never delivered"
            )));
        }
        let mut secrets = Vec::new();
        if self.names_secrets() {
            let location = self.store.as_ref().ok_or_else(|| {
                EnvironmentError::Invalid(
                    "the delivery names secrets but no store holds them".into(),
                )
            })?;
            let keyring =
                SecretStore::open_location(location, Host::running().map_err(SecretError::from)?)
                    .await?;
            secrets = read_secrets(&self.secrets, keyring.as_ref()).await?;
        }
        Ok(ResolvedEnvironment::new(self.plain.clone(), secrets))
    }
}

impl EnvironmentService {
    async fn delivery(
        &self,
        agent: Option<&str>,
        project: Option<&str>,
        candidate: Option<&str>,
        should_deliver_keys: bool,
    ) -> Result<Delivery> {
        let mut scopes = vec![Scope::AllProjects.key()];
        scopes.extend(project.map(|id| Scope::Project(id.to_owned()).key()));
        let mut chosen = BTreeMap::new();
        for variable in self.scope_variables(scopes).await? {
            chosen.insert(variable.name.clone(), variable);
        }
        let mut delivery = Delivery::default();
        if let Some(agent) = agent.filter(|_| should_deliver_keys) {
            let mut providers = self.providers_signing_in(agent).await?;
            providers.extend(candidate.map(str::to_owned));
            for provider in providers {
                let provider = self.provider(&provider)?;
                for name in &provider.variables {
                    delivery
                        .secrets
                        .insert(name.clone(), SecretAddress::provider(&provider.id));
                }
            }
        }
        for variable in chosen
            .into_values()
            .filter(|variable| variable.reaches(agent))
        {
            delivery.secrets.remove(&variable.name);
            match variable.kind {
                VariableKind::Plain { value } => {
                    delivery.plain.insert(variable.name, value);
                }
                VariableKind::Secret => {
                    let address = SecretAddress::variable(&variable.scope, &variable.name);
                    delivery.secrets.insert(variable.name, address);
                }
            }
        }
        Ok(delivery)
    }

    async fn located(&self, mut delivery: Delivery) -> Result<Delivery> {
        if !delivery.names_secrets() {
            return Ok(delivery);
        }
        if self.secrets.state().await? == KeyringState::Locked {
            return Err(SecretError::Locked.into());
        }
        delivery.store = Some(self.secrets.location().await?.ok_or_else(|| {
            EnvironmentError::Invalid(
                "this secret store cannot be opened by an agent's session".into(),
            )
        })?);
        Ok(delivery)
    }

    pub async fn session_delivery(
        &self,
        executable: &Path,
        cwd: &Path,
        should_deliver_keys: bool,
    ) -> Result<Delivery> {
        let agent = self.agent_of(executable);
        let project = self.projects.owner_of(cwd).await?;
        let delivery = self
            .delivery(
                agent.as_deref(),
                project.as_deref(),
                None,
                should_deliver_keys,
            )
            .await?;
        self.located(delivery).await
    }

    pub async fn login_delivery(&self, agent: &str, should_deliver_keys: bool) -> Result<Delivery> {
        let delivery = self
            .delivery(Some(agent), None, None, should_deliver_keys)
            .await?;
        self.located(delivery).await
    }

    pub async fn agent_environment(
        &self,
        agent: &str,
        candidate: Option<&str>,
        should_deliver_keys: bool,
    ) -> Result<ResolvedEnvironment> {
        let delivery = self
            .delivery(Some(agent), None, candidate, should_deliver_keys)
            .await?;
        let mut secrets = Vec::new();
        if delivery.names_secrets() {
            if self.secrets.state().await? == KeyringState::Locked {
                return Err(SecretError::Locked.into());
            }
            let keyring = self.secrets.keyring().await?;
            secrets = read_secrets(&delivery.secrets, keyring.as_ref()).await?;
        }
        Ok(ResolvedEnvironment::new(delivery.plain, secrets))
    }
}
