//! Explicit local integration configuration and capability-based routing.
//!
//! Catalog records contain public configuration and credential references,
//! never resolved credentials. Registering a profile does not execute it or
//! establish that a login, MCP server, or controlled browser is operational.

mod agents;
pub use agents::{
    AgentBinary, AgentDistribution, AgentManifest, AgentPackage, DistributionChoice,
    agent_environment_id, harness_profile, host_platform, parse_registry, seeded_agents,
};
pub mod ssh;
mod types;
pub use types::*;
mod validate;
pub use validate::{
    environment_literal as plain_variable, loads_code as variable_loads_code,
    looks_like_credential as value_looks_like_credential, safe_http_url,
    secret_name as sensitive_variable_name, validate_catalog_document, variable as variable_name,
};
mod providers;
pub use providers::{ExecutionProvider, HarnessProvider, LocalHerdrProvider};
mod dispatch;
mod route;
pub use route::diagnose_acp_profiles;

use crate::state::{StateError, StateStore};
use rusqlite::params;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, RwLock},
};

const MODULE_VERSION: u32 = 1;

pub struct IntegrationService {
    store: StateStore,
    runtime: RwLock<RuntimeSupport>,
    agents: RwLock<BTreeMap<String, AgentReadiness>>,
}

impl IntegrationService {
    pub async fn open(store: StateStore) -> Result<Arc<Self>> {
        let mut document = seeded_catalog()?;
        validate_catalog_document(&mut document)?;
        let seed = serde_json::to_string(&document)?;
        let version=store.call(move |connection,clock| {
            let tx=connection.transaction()?;
            let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='integration_schema')",[],|row|row.get(0))?;
            if exists {
                let version:i64=tx.query_row("SELECT version FROM integration_schema WHERE singleton=1",[],|row|row.get(0))?;
                return Ok(version);
            }
            let conflicting:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name IN ('integration_catalog','integration_events'))",[],|row|row.get(0))?;
            if conflicting { return Err(StateError::InvalidInput("unversioned integration tables cannot be adopted".into())); }
            tx.execute_batch("CREATE TABLE integration_schema(singleton INTEGER PRIMARY KEY CHECK(singleton=1),version INTEGER NOT NULL);
                CREATE TABLE integration_catalog(singleton INTEGER PRIMARY KEY CHECK(singleton=1),revision INTEGER NOT NULL CHECK(revision>0),document TEXT NOT NULL CHECK(json_valid(document)));
                CREATE TABLE integration_events(seq INTEGER PRIMARY KEY AUTOINCREMENT,revision INTEGER NOT NULL,kind TEXT NOT NULL,created_at_ms INTEGER NOT NULL);
                CREATE TRIGGER integration_events_no_update BEFORE UPDATE ON integration_events BEGIN SELECT RAISE(ABORT,'integration events are append-only'); END;
                CREATE TRIGGER integration_events_no_delete BEFORE DELETE ON integration_events BEGIN SELECT RAISE(ABORT,'integration events are append-only'); END;")?;
            tx.execute("INSERT INTO integration_schema(singleton,version) VALUES(1,?1)",[i64::from(MODULE_VERSION)])?;
            tx.execute("INSERT INTO integration_catalog(singleton,revision,document) VALUES(1,1,?1)",[seed])?;
            tx.execute("INSERT INTO integration_events(revision,kind,created_at_ms) VALUES(1,'catalog.initialized',?1)",[clock.now_ms()])?;
            tx.commit()?;
            Ok(i64::from(MODULE_VERSION))
        }).await?;
        if version != i64::from(MODULE_VERSION) {
            return Err(IntegrationError::UnsupportedSchema(version));
        }
        Ok(Arc::new(Self {
            store,
            runtime: RwLock::new(RuntimeSupport::default()),
            agents: RwLock::new(BTreeMap::new()),
        }))
    }

    /// What the agent service's probes established, by profile ID. Like the
    /// runtime support this is server wiring: no request can declare an agent
    /// ready.
    pub fn set_agent_readiness(&self, agents: BTreeMap<String, AgentReadiness>) {
        *self
            .agents
            .write()
            .unwrap_or_else(|error| error.into_inner()) = agents;
    }

    fn snapshot(&self, revision: u64, document: CatalogDocument) -> CatalogSnapshot {
        CatalogSnapshot {
            schema_version: MODULE_VERSION,
            revision,
            document,
            runtime: self
                .runtime
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .clone(),
            agents: self
                .agents
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .clone(),
        }
    }

    /// Registration is trusted server wiring. There is deliberately no runtime
    /// support field in catalog replacement or route request DTOs.
    pub fn set_runtime_support(&self, support: RuntimeSupport) -> Result<()> {
        validate::runtime(&support)?;
        *self
            .runtime
            .write()
            .unwrap_or_else(|error| error.into_inner()) = support;
        Ok(())
    }

    pub async fn catalog(&self) -> Result<CatalogSnapshot> {
        let (revision, document) = self
            .store
            .call(|connection, _| {
                let (revision, document): (i64, String) = connection.query_row(
                    "SELECT revision,document FROM integration_catalog WHERE singleton=1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                let revision = u64::try_from(revision)
                    .map_err(|_| StateError::InvalidInput("invalid catalog revision".into()))?;
                let document: CatalogDocument = serde_json::from_str(&document)?;
                Ok((revision, document))
            })
            .await?;
        Ok(self.snapshot(revision, document))
    }

    /// The exported representation is the same reference-only public catalog.
    /// It never resolves an environment variable, token file or login store.
    pub async fn export(&self) -> Result<CatalogSnapshot> {
        self.catalog().await
    }

    pub async fn replace(
        &self,
        expected_revision: u64,
        mut document: CatalogDocument,
    ) -> Result<CatalogSnapshot> {
        if expected_revision == 0 || expected_revision >= i64::MAX as u64 {
            return Err(IntegrationError::Invalid(
                "expected catalog revision is out of range".into(),
            ));
        }
        validate_catalog_document(&mut document)?;
        let encoded = serde_json::to_string(&document)?;
        let updated=self.store.call(move |connection,clock| {
            let tx=connection.transaction()?;
            let changed=tx.execute("UPDATE integration_catalog SET revision=revision+1,document=?2 WHERE singleton=1 AND revision=?1",params![expected_revision as i64,encoded])?;
            if changed==0 { return Ok(false); }
            tx.execute("INSERT INTO integration_events(revision,kind,created_at_ms) VALUES(?1,'catalog.replaced',?2)",params![expected_revision as i64+1,clock.now_ms()])?;
            tx.commit()?;
            Ok(true)
        }).await?;
        if !updated {
            return Err(IntegrationError::Conflict);
        }
        // Return this mutation's exact document/revision, not a later writer's.
        Ok(self.snapshot(expected_revision + 1, document))
    }

    /// Put an installed agent's profile in the catalog, new or existing. What
    /// the owner set on an earlier profile of the same ID is kept; the program,
    /// its arguments and its distribution variables come from the install.
    pub async fn merge_agent(
        &self,
        profile: HarnessProfile,
        environment: Option<EnvironmentProfile>,
    ) -> Result<CatalogSnapshot> {
        let environment_id = agent_environment_id(&profile.id);
        // Another writer can replace the catalog between the read and the
        // write. The merge is recomputed from the newer document, a few times.
        for _ in 0..5 {
            let snapshot = self.catalog().await?;
            let mut document = snapshot.document;
            let mut merged = profile.clone();
            if let Some(index) = document.harnesses.iter().position(|h| h.id == merged.id) {
                let previous = document.harnesses.remove(index);
                if previous.protocol != HarnessProtocol::Acp {
                    return Err(IntegrationError::Invalid(format!(
                        "catalog profile {} is not an ACP agent and cannot be replaced by one",
                        merged.id
                    )));
                }
                merged.enabled = previous.enabled;
                merged.rank = previous.rank;
                merged.project_roots = previous.project_roots.clone();
                merged.auth_profile_id = previous.auth_profile_id.clone();
                merged.mcp_server_ids = previous.mcp_server_ids.clone();
                merged.browser_profile_id = previous.browser_profile_id.clone();
                let kept_environment = document
                    .environments
                    .iter()
                    .find(|existing| existing.id == environment_id);
                if serde_json::to_value(&previous)? == serde_json::to_value(&merged)?
                    && serde_json::to_value(kept_environment)?
                        == serde_json::to_value(environment.as_ref())?
                {
                    return self.catalog().await;
                }
            }
            document.harnesses.push(merged);
            document.environments.retain(|e| e.id != environment_id);
            document.environments.extend(environment.clone());
            match self.replace(snapshot.revision, document).await {
                Err(IntegrationError::Conflict) => continue,
                result => return result,
            }
        }
        Err(IntegrationError::Conflict)
    }

    pub async fn route(&self, request: &RouteRequest) -> Result<RouteDecision> {
        route::decide(&self.catalog().await?, request)
    }

    /// Evaluate only owner-managed ACP lane opt-ins against one catalog snapshot.
    /// The normal route API retains its explicit ACP selection requirement.
    pub async fn route_for_policy(
        &self,
        request: &RouteRequest,
        approved_profiles: &BTreeSet<String>,
    ) -> Result<RouteDecision> {
        route::decide_for_policy(&self.catalog().await?, request, approved_profiles)
    }

    pub async fn resolve(&self, request: &ResolveRequest) -> Result<ResolvedIntegration> {
        let snapshot = self.catalog().await?;
        if snapshot.revision != request.catalog_revision {
            return Err(IntegrationError::Conflict);
        }
        route::resolve(&snapshot, request)
    }
}

/// No provider flags, keys, bypass modes, detected logins or installed claims
/// are invented. Filesystem inspection and registered transports decide use.
/// An ACP agent joins a catalog when it is installed from the registry, so no
/// agent is listed here as runnable before its files exist.
pub fn seeded_catalog() -> Result<CatalogDocument> {
    let mut document = CatalogDocument::default();
    document.environments.push(EnvironmentProfile {
        id: "local".into(),
        label: "Local Herdr environment".into(),
        enabled: true,
        backend: EnvironmentBackend::LocalHerdr,
        mode: EnvironmentMode::InheritCore,
        inherit: Vec::new(),
        set: BTreeMap::new(),
        unset: Vec::new(),
        project_roots: Vec::new(),
    });
    for (id, label, vendor, executable) in [
        (
            "claude-code",
            "Claude Code",
            HarnessVendor::ClaudeCode,
            "claude",
        ),
        ("codex", "Codex", HarnessVendor::Codex, "codex"),
        ("pi", "Pi", HarnessVendor::Pi, "pi"),
    ] {
        let auth_id = format!("{id}-login");
        document.auth_profiles.push(AuthProfile {
            id: auth_id.clone(),
            label: format!("{label} existing login"),
            enabled: true,
            kind: AuthKind::ExternalLogin,
            readiness: AuthReadiness::Unchecked,
            credential: None,
            environment_variable: None,
            login_url: None,
            project_roots: Vec::new(),
        });
        for protocol in [HarnessProtocol::JsonLines, HarnessProtocol::Terminal] {
            let terminal = protocol == HarnessProtocol::Terminal;
            document.harnesses.push(HarnessProfile {
                id: if terminal {
                    format!("{id}-terminal")
                } else {
                    id.into()
                },
                label: if terminal {
                    format!("{label} terminal")
                } else {
                    label.into()
                },
                vendor,
                enabled: true,
                executable: PathBuf::from(executable),
                arguments: Vec::new(),
                protocol,
                capabilities: if terminal {
                    BTreeSet::from([
                        Capability::Terminal,
                        Capability::Coding,
                        Capability::Streaming,
                    ])
                } else {
                    BTreeSet::from([
                        Capability::Coding,
                        Capability::Review,
                        Capability::StructuredChat,
                        Capability::Streaming,
                        Capability::Resume,
                        Capability::McpTools,
                        Capability::BrowserControl,
                    ])
                },
                rank: 0,
                project_roots: Vec::new(),
                environment_id: Some("local".into()),
                auth_profile_id: Some(auth_id.clone()),
                mcp_server_ids: Vec::new(),
                browser_profile_id: None,
            });
        }
    }
    document.harnesses.push(HarnessProfile {
        id: "shell".into(),
        label: "Local shell".into(),
        vendor: HarnessVendor::Custom,
        enabled: true,
        executable: PathBuf::from("/bin/sh"),
        arguments: Vec::new(),
        protocol: HarnessProtocol::Terminal,
        capabilities: BTreeSet::from([Capability::Terminal, Capability::Streaming]),
        rank: -100,
        project_roots: Vec::new(),
        environment_id: Some("local".into()),
        auth_profile_id: None,
        mcp_server_ids: Vec::new(),
        browser_profile_id: None,
    });
    Ok(document)
}
