mod protocol;
#[cfg(test)]
mod tests;

use super::{Connection, McpService, McpTransport, check_scope};
use crate::{
    integrations::{CatalogDocument, CatalogSnapshot},
    secrets::{Keyring, SecretAddress, SecretError, SecretStore, SecretValue},
    state::now_ms,
};
use anyhow::{Context, Result, anyhow, ensure};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use protocol::{Network, endpoint};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
    installation: String,
    pending: Mutex<BTreeMap<String, Pending>>,
}

impl OAuth {
    pub(super) fn new(store: Option<(Arc<SecretStore>, &str)>) -> Self {
        let (secrets, installation) = store.unzip();
        Self {
            secrets,
            installation: installation.unwrap_or_default().to_owned(),
            ..Self::default()
        }
    }

    fn address(&self, project: &str, server: &str) -> SecretAddress {
        SecretAddress::connector(&self.installation, project, server)
    }
}

#[derive(PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorOrigins {
    resource_origin: String,
    issuer_origin: String,
}

#[derive(Serialize)]
pub struct ConnectorSignIn {
    #[serde(flatten)]
    origins: ConnectorOrigins,
    link: Option<String>,
}

#[derive(Clone, PartialEq)]
struct Scope {
    project: String,
    server: String,
    resource: String,
}

struct Pending {
    state: String,
    scope: Scope,
    issued: Instant,
    authorization: Option<Authorization>,
}

struct Authorization {
    callback: String,
    verifier: String,
    issuer: String,
    revocation_endpoint: Option<String>,
    client_id: String,
    token_endpoint: String,
}

#[derive(Serialize, Deserialize)]
struct Grant {
    issuer: String,
    resource: String,
    client_id: String,
    token_endpoint: String,
    revocation_endpoint: Option<String>,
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

    async fn grant(
        &self,
        keyring: &dyn Keyring,
        project: &str,
        server: &str,
    ) -> Result<Option<Grant>> {
        let Some(value) = keyring
            .read(&self.oauth.address(project, server))
            .await
            .map_err(keyring_error)?
        else {
            return Ok(None);
        };
        let grant: Grant =
            serde_json::from_str(value.as_child_value()).map_err(|_| anyhow!(SIGN_IN))?;
        Ok(Some(grant))
    }

    pub async fn connector_accounts(&self, server: &str) -> Result<Vec<ConnectorAccount>> {
        let catalog = self.catalog.catalog().await?;
        let definition = catalog
            .document
            .mcp_servers
            .iter()
            .find(|s| s.id == server)
            .context("MCP server is missing")?;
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
                signed_in = self
                    .grant(keyring.as_ref(), &project.id, server)
                    .await?
                    .filter(|grant| grant.resource == *url)
                    .is_some_and(|grant| {
                        grant.refresh.is_some()
                            || grant.expires.is_none_or(|expiry| expiry > now_ms())
                    });
            }
            if !definition.enabled && !signed_in {
                continue;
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
        confirm: Option<&ConnectorOrigins>,
    ) -> Result<ConnectorSignIn> {
        let scope = self.oauth_scope(project, server).await?;
        ensure!(
            !self.secret_store()?.uses_wsl_keyring() || approve_encrypted_store,
            "Approve the encrypted store on this computer first"
        );
        self.keyring().await?;
        let state = protocol::random()?;
        let digest = hex::encode(Sha256::digest(&state));
        {
            let mut pending = self.oauth.pending.lock().await;
            pending.retain(|_, item| item.issued.elapsed() < LIFETIME && item.scope != scope);
            ensure!(
                pending.len() < 32,
                "Too many connector sign-ins in progress"
            );
            pending.insert(
                digest.clone(),
                Pending {
                    state: state.clone(),
                    scope: scope.clone(),
                    issued: Instant::now(),
                    authorization: None,
                },
            );
        }
        let discovered = self
            .oauth
            .network
            .discover(&scope, callback, &state, confirm)
            .await;
        let mut pending = self.oauth.pending.lock().await;
        let (sign_in, authorization) = match discovered {
            Ok(pair) => pair,
            Err(error) => {
                pending.remove(&digest);
                return Err(error);
            }
        };
        let slot = pending.get_mut(&digest).context(INVALID_CALLBACK)?;
        if authorization.is_some() {
            slot.authorization = authorization;
        } else {
            pending.remove(&digest);
        }
        Ok(sign_in)
    }

    pub async fn finish_connector_sign_in(
        &self,
        callback: &str,
        state: &str,
        issuer: Option<&str>,
        code: Option<&str>,
    ) -> Result<()> {
        let digest = hex::encode(Sha256::digest(state));
        let (scope, item) = {
            let mut pending = self.oauth.pending.lock().await;
            let slot = pending.get_mut(&digest).context(INVALID_CALLBACK)?;
            ensure!(
                verify_slices_are_equal(slot.state.as_bytes(), state.as_bytes()).is_ok(),
                INVALID_CALLBACK
            );
            let item = slot.authorization.take().context(INVALID_CALLBACK)?;
            ensure!(
                slot.issued.elapsed() < LIFETIME && item.callback == callback,
                INVALID_CALLBACK
            );
            ensure!(issuer == Some(item.issuer.as_str()), INVALID_CALLBACK);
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
            revocation_endpoint: item.revocation_endpoint,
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
        let slot = pending.remove(&digest).context(INVALID_CALLBACK)?;
        ensure!(slot.issued.elapsed() < LIFETIME, INVALID_CALLBACK);
        let mut connections = self.connections.lock().await;
        ensure!(
            scope == self.oauth_scope(&scope.project, &scope.server).await?,
            INVALID_CALLBACK
        );
        let keyring = self.keyring().await?;
        evict(&mut connections, &scope.project, &scope.server);
        grant
            .save(
                keyring.as_ref(),
                &self.oauth.address(&scope.project, &scope.server),
            )
            .await?;
        self.set_binding(&scope.project, &scope.server, true).await
    }

    pub async fn connector_sign_out(&self, project: &str, server: &str) -> Result<()> {
        let mut pending = self.oauth.pending.lock().await;
        let count = pending.len();
        pending.retain(|_, item| item.scope.project != project || item.scope.server != server);
        let mut connections = self.connections.lock().await;
        let binding = self.binding(project, server).await?;
        ensure!(
            binding.is_some() || pending.len() < count,
            "No sign-in for this project and connector"
        );
        evict(&mut connections, project, server);
        if binding.is_none() {
            return Ok(());
        }
        let keyring = self.keyring().await?;
        let grant = self.remove_grant(keyring.as_ref(), project, server).await?;
        drop(connections);
        drop(pending);
        if let Some(grant) = grant {
            self.oauth
                .network
                .revoke(&grant)
                .await
                .context("Signed out locally. Revoke access in the provider's account settings.")?;
        }
        Ok(())
    }

    async fn remove_grant(
        &self,
        keyring: &dyn Keyring,
        project: &str,
        server: &str,
    ) -> Result<Option<Grant>> {
        let grant = self.grant(keyring, project, server).await?;
        keyring
            .delete(&self.oauth.address(project, server))
            .await
            .map_err(keyring_error)?;
        self.set_binding(project, server, false).await?;
        Ok(grant)
    }

    pub async fn replace_catalog(
        &self,
        revision: u64,
        document: CatalogDocument,
    ) -> Result<CatalogSnapshot> {
        let mut pending = self.oauth.pending.lock().await;
        let mut connections = self.connections.lock().await;
        let mut bindings = self
            .store
            .call(|db, _| {
                let mut query =
                    db.prepare("SELECT project_id,server_id,signed_in FROM mcp_oauth_v1")?;
                Ok(query
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, bool>(2)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            })
            .await?;
        bindings.retain(|(_, server, _)| !document.mcp_servers.iter().any(|s| s.id == *server));
        let keyring = if bindings.iter().any(|(_, _, signed_in)| *signed_in) {
            Some(self.keyring().await?)
        } else {
            None
        };
        let snapshot = self.catalog.replace(revision, document).await?;
        pending.retain(|_, item| {
            snapshot
                .document
                .mcp_servers
                .iter()
                .any(|s| s.id == item.scope.server)
        });
        for (_, connection) in std::mem::take(&mut *connections) {
            connection.peer.cancellation_token().cancel();
        }
        let mut grants = Vec::new();
        for (project, server, signed_in) in bindings {
            if signed_in
                && let Some(keyring) = &keyring
                && let Some(grant) = self
                    .remove_grant(keyring.as_ref(), &project, &server)
                    .await?
            {
                grants.push(grant);
            }
            self.store
                .call(move |db, _| {
                    db.execute(
                        "DELETE FROM mcp_oauth_v1 WHERE project_id=?1 AND server_id=?2",
                        params![project, server],
                    )?;
                    Ok(())
                })
                .await?;
        }
        drop(connections);
        drop(pending);
        let mut failed = false;
        for grant in grants {
            failed |= self.oauth.network.revoke(&grant).await.is_err();
        }
        ensure!(
            !failed,
            "Catalog saved and signed out locally. Revoke access in the provider's account settings."
        );
        Ok(snapshot)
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
        let address = self.oauth.address(project, server);
        let mut grant = self
            .grant(keyring.as_ref(), project, server)
            .await?
            .filter(|grant| grant.resource == resource)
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
                    keyring.delete(&address).await.map_err(keyring_error)?;
                    return Err(error);
                }
                grant.refresh.get_or_insert(refresh);
                grant.save(keyring.as_ref(), &address).await?;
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
            .delete(&self.oauth.address(project, server))
            .await
            .map_err(keyring_error)?;
        Ok(())
    }
}
