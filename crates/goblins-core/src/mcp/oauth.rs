mod protocol;
#[cfg(test)]
mod tests;

use super::{Connection, McpService, McpTransport, check_scope};
use crate::{
    secrets::{Keyring, SecretAddress, SecretError, SecretStore, SecretValue},
    state::now_ms,
};
use anyhow::{Context, Result, anyhow, ensure};
use protocol::{Network, endpoint};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const LIFETIME: Duration = Duration::from_secs(300);
const SIGN_IN: &str = "Sign in to this connector in Connections";
const INVALID_CALLBACK: &str = "This sign-in link is invalid or has expired";

#[derive(Default)]
pub(super) struct OAuth {
    pub(super) network: Network,
    pub(super) secrets: Option<Arc<SecretStore>>,
    pending: Mutex<BTreeMap<String, Pending>>,
}

impl OAuth {
    pub(super) fn new(secrets: Option<Arc<SecretStore>>) -> Self {
        Self {
            secrets,
            ..Self::default()
        }
    }
}

#[derive(Clone, PartialEq)]
struct Scope {
    project: String,
    server: String,
    resource: String,
}

impl Scope {
    fn address(&self) -> SecretAddress {
        SecretAddress::connector(&self.project, &self.server)
    }
}

struct Pending {
    scope: Scope,
    issued: Instant,
    authorization: Option<Authorization>,
}

struct Authorization {
    callback: String,
    verifier: String,
    issuer: String,
    requires_issuer: bool,
    client_id: String,
    token_endpoint: String,
}

#[derive(Serialize, Deserialize)]
struct Grant {
    issuer: String,
    resource: String,
    client_id: String,
    token_endpoint: String,
    expires: Option<i64>,
    access: String,
    refresh: Option<String>,
}

impl Grant {
    async fn save(&self, keyring: &dyn Keyring, address: &SecretAddress) -> Result<()> {
        let value = SecretValue::new(serde_json::to_string(self)?)?;
        keyring.write(address, &value).await.map_err(keyring_error)
    }
}

fn keyring_error(error: SecretError) -> anyhow::Error {
    match error {
        SecretError::Locked => anyhow!("Unlock the system keyring to use this connector"),
        _ => anyhow!("Connector sign-in needs an available keyring"),
    }
}

#[derive(Serialize)]
pub struct ConnectorAccount {
    project_id: String,
    signed_in: bool,
    needs_encrypted_store_approval: bool,
}

type Connections = BTreeMap<String, Arc<Connection>>;

pub(super) fn evict(connections: &mut Connections, project: &str, server: &str) {
    let prefix = format!("{project}:{server}:");
    connections.retain(|key, connection| {
        if key.starts_with(&prefix) {
            connection.peer.cancellation_token().cancel();
            return false;
        }
        true
    });
}

impl McpService {
    fn secret_store(&self) -> Result<&SecretStore> {
        self.oauth
            .secrets
            .as_deref()
            .context("Connector sign-in needs an available keyring")
    }

    async fn keyring(&self) -> Result<Arc<dyn Keyring>> {
        self.secret_store()?
            .connector_keyring()
            .await
            .map_err(keyring_error)
    }

    async fn oauth_scope(&self, project: &str, server: &str) -> Result<Scope> {
        let (_, definition, _, _) = self.configuration(project, server).await?;
        let McpTransport::Http { url } = definition.transport else {
            anyhow::bail!("Only HTTPS connectors support sign-in");
        };
        ensure!(
            definition.auth_profile_id.is_none() && definition.environment_id.is_none(),
            "This connector already has a credential profile"
        );
        endpoint(&url)?;
        Ok(Scope {
            project: project.into(),
            server: server.into(),
            resource: url,
        })
    }

    async fn binding(&self, project: &str, server: &str) -> Result<Option<bool>> {
        let (project, server) = (project.to_owned(), server.to_owned());
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT signed_in FROM mcp_oauth_v1 WHERE project_id=?1 AND server_id=?2",
                        params![project, server],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await?)
    }

    async fn set_binding(&self, project: &str, server: &str, signed_in: bool) -> Result<()> {
        let (project, server) = (project.to_owned(), server.to_owned());
        self.store.call(move |db, _| {
            db.execute("INSERT OR REPLACE INTO mcp_oauth_v1(project_id,server_id,signed_in) VALUES(?1,?2,?3)",
                params![project, server, signed_in])?;
            Ok(())
        }).await?;
        Ok(())
    }

    async fn grant(keyring: &dyn Keyring, scope: &Scope) -> Result<Option<Grant>> {
        let Some(value) = keyring
            .read(&scope.address())
            .await
            .map_err(keyring_error)?
        else {
            return Ok(None);
        };
        let grant: Grant =
            serde_json::from_str(value.as_child_value()).map_err(|_| anyhow!(SIGN_IN))?;
        Ok((grant.resource == scope.resource).then_some(grant))
    }

    pub async fn connector_accounts(&self, server: &str) -> Result<Vec<ConnectorAccount>> {
        let catalog = self.catalog.catalog().await?;
        let definition = catalog
            .document
            .mcp_servers
            .iter()
            .find(|s| s.id == server && s.enabled)
            .context("MCP server is not enabled")?;
        let McpTransport::Http { url } = &definition.transport else {
            return Ok(vec![]);
        };
        if definition.auth_profile_id.is_some()
            || definition.environment_id.is_some()
            || endpoint(url).is_err()
        {
            return Ok(vec![]);
        }
        let mut accounts = Vec::new();
        for project in self.projects.list().await? {
            let roots = self.projects.authorization_roots(&project.id).await?;
            if check_scope(&roots, &definition.project_roots).is_err() {
                continue;
            }
            let mut signed_in = false;
            if self.binding(&project.id, server).await? == Some(true) {
                let keyring = self.keyring().await?;
                let scope = Scope {
                    project: project.id.clone(),
                    server: server.into(),
                    resource: url.clone(),
                };
                signed_in = Self::grant(keyring.as_ref(), &scope)
                    .await?
                    .is_some_and(|grant| {
                        grant.refresh.is_some()
                            || grant.expires.is_none_or(|expiry| expiry > now_ms())
                    });
            }
            accounts.push(ConnectorAccount {
                project_id: project.id,
                signed_in,
                needs_encrypted_store_approval: self.secret_store()?.uses_wsl_keyring(),
            });
        }
        Ok(accounts)
    }

    pub async fn start_connector_sign_in(
        &self,
        project: &str,
        server: &str,
        callback: String,
        approve_encrypted_store: bool,
    ) -> Result<String> {
        let scope = self.oauth_scope(project, server).await?;
        ensure!(
            !self.secret_store()?.uses_wsl_keyring() || approve_encrypted_store,
            "Approve the encrypted store on this computer first"
        );
        self.keyring().await?;
        let state = protocol::random()?;
        {
            let mut pending = self.oauth.pending.lock().await;
            pending.retain(|_, item| item.issued.elapsed() < LIFETIME && item.scope != scope);
            ensure!(
                pending.len() < 32,
                "Too many connector sign-ins in progress"
            );
            pending.insert(
                state.clone(),
                Pending {
                    scope: scope.clone(),
                    issued: Instant::now(),
                    authorization: None,
                },
            );
        }
        let discovered = self.oauth.network.discover(&scope, callback, &state).await;
        let mut pending = self.oauth.pending.lock().await;
        let (link, authorization) = match discovered {
            Ok(pair) => pair,
            Err(error) => {
                pending.remove(&state);
                return Err(error);
            }
        };
        pending
            .get_mut(&state)
            .context(INVALID_CALLBACK)?
            .authorization = Some(authorization);
        Ok(link)
    }

    pub async fn finish_connector_sign_in(
        &self,
        callback: &str,
        state: &str,
        issuer: Option<&str>,
        code: Option<&str>,
    ) -> Result<()> {
        let (scope, item) = {
            let mut pending = self.oauth.pending.lock().await;
            let slot = pending.get_mut(state).context(INVALID_CALLBACK)?;
            let item = slot.authorization.take().context(INVALID_CALLBACK)?;
            ensure!(
                slot.issued.elapsed() < LIFETIME && item.callback == callback,
                INVALID_CALLBACK
            );
            ensure!(
                issuer.map_or(!item.requires_issuer, |value| value == item.issuer),
                INVALID_CALLBACK
            );
            (slot.scope.clone(), item)
        };
        let code = code
            .filter(|code| !code.is_empty() && code.len() <= 8192)
            .context(INVALID_CALLBACK)?;
        ensure!(
            scope == self.oauth_scope(&scope.project, &scope.server).await?,
            INVALID_CALLBACK
        );
        let mut grant = Grant {
            issuer: item.issuer,
            resource: scope.resource.clone(),
            client_id: item.client_id,
            token_endpoint: item.token_endpoint,
            expires: None,
            access: String::new(),
            refresh: None,
        };
        self.oauth
            .network
            .exchange(
                &mut grant,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("code_verifier", &item.verifier),
                    ("redirect_uri", callback),
                ],
            )
            .await?;
        let mut pending = self.oauth.pending.lock().await;
        let slot = pending.remove(state).context(INVALID_CALLBACK)?;
        ensure!(slot.issued.elapsed() < LIFETIME, INVALID_CALLBACK);
        let mut connections = self.connections.lock().await;
        ensure!(
            scope == self.oauth_scope(&scope.project, &scope.server).await?,
            INVALID_CALLBACK
        );
        let keyring = self.keyring().await?;
        evict(&mut connections, &scope.project, &scope.server);
        grant.save(keyring.as_ref(), &scope.address()).await?;
        self.set_binding(&scope.project, &scope.server, true).await
    }

    pub async fn connector_sign_out(&self, project: &str, server: &str) -> Result<()> {
        let scope = self.oauth_scope(project, server).await?;
        let mut pending = self.oauth.pending.lock().await;
        pending.retain(|_, item| item.scope != scope);
        let mut connections = self.connections.lock().await;
        evict(&mut connections, project, server);
        self.revoke(project, server).await
    }

    pub(super) async fn connector_access(
        &self,
        project: &str,
        server: &str,
        resource: &str,
    ) -> Result<Option<String>> {
        let Some(signed_in) = self.binding(project, server).await? else {
            return Ok(None);
        };
        ensure!(signed_in, SIGN_IN);
        let keyring = self.keyring().await?;
        let scope = Scope {
            project: project.into(),
            server: server.into(),
            resource: resource.into(),
        };
        let mut grant = Self::grant(keyring.as_ref(), &scope)
            .await?
            .context(SIGN_IN)?;
        if let Some(expiry) = grant.expires
            && expiry <= now_ms() + 60_000
        {
            if let Some(refresh) = grant.refresh.take() {
                let result = self
                    .oauth
                    .network
                    .exchange(
                        &mut grant,
                        &[("grant_type", "refresh_token"), ("refresh_token", &refresh)],
                    )
                    .await;
                if let Err(error) = result {
                    self.set_binding(project, server, false).await?;
                    keyring
                        .delete(&scope.address())
                        .await
                        .map_err(keyring_error)?;
                    return Err(error);
                }
                grant.refresh.get_or_insert(refresh);
                grant.save(keyring.as_ref(), &scope.address()).await?;
            } else {
                ensure!(expiry > now_ms(), SIGN_IN);
            }
        }
        Ok(Some(grant.access))
    }

    pub(super) async fn check_revocation(
        &self,
        project: &str,
        server: &str,
        connection: &Arc<Connection>,
    ) -> Result<()> {
        if connection.revoked.is_cancelled() {
            let mut connections = self.connections.lock().await;
            if connections
                .values()
                .any(|current| Arc::ptr_eq(current, connection))
            {
                evict(&mut connections, project, server);
                self.revoke(project, server).await?;
            }
            anyhow::bail!(SIGN_IN);
        }
        Ok(())
    }

    pub(super) async fn revoke(&self, project: &str, server: &str) -> Result<()> {
        self.set_binding(project, server, false).await?;
        self.keyring()
            .await?
            .delete(&SecretAddress::connector(project, server))
            .await
            .map_err(keyring_error)?;
        Ok(())
    }
}
