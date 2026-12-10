use super::{EnvironmentService, Result, Scope};
use crate::secrets::{KeyringState, SecretError, SecretValue};

impl EnvironmentService {
    pub async fn change_count(&self) -> Result<i64> {
        Ok(self
            .store
            .call(|db, _| {
                Ok(db.query_row(
                    "SELECT coalesce(max(seq),0) FROM environment_events",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await?)
    }

    pub async fn held_secrets(&self, project_id: &str) -> Result<Vec<SecretValue>> {
        if self.secrets.state().await? == KeyringState::Locked {
            return Err(SecretError::Locked.into());
        }
        let keyring = match self.secrets.keyring().await {
            Ok(keyring) => keyring,
            Err(SecretError::Unreachable(_)) => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let scopes = [
            Scope::AllProjects.key(),
            Scope::Project(project_id.to_owned()).key(),
        ];
        let mut held = Vec::new();
        for address in keyring.addresses().await? {
            let attributes = address.attributes();
            let is_held_here = attributes.contains_key("provider")
                || attributes
                    .get("scope")
                    .is_some_and(|scope| scopes.contains(scope));
            if is_held_here && let Some(value) = keyring.read(&address).await? {
                held.push(value);
            }
        }
        Ok(held)
    }
}
