//! ACP agents as data, in the shape of the public agent registry manifest.
//! The embedded starter set and a fetched registry document are read by one
//! parser, and an installed entry becomes a catalog profile through one
//! function, so a new agent needs new data and no new code. Nothing here
//! installs or runs it.

use super::{types::*, validate};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const SEED_DOCUMENT: &str = include_str!("../../agents/registry-seed.json");

/// Fields the engine reads from a registry entry. Others are ignored, so a
/// manifest that gains fields still loads.
#[derive(Debug, Clone, Deserialize)]
pub struct AgentManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon: Option<String>,
    pub distribution: AgentDistribution,
}

impl AgentManifest {
    /// The registry's icon, passed on only as a credential-free HTTPS address
    /// and never as inline content.
    pub fn icon_url(&self) -> Option<String> {
        let icon = self.icon.as_deref()?;
        let url = url::Url::parse(icon).ok()?;
        (url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && icon.len() <= 2048)
            .then(|| url.to_string())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AgentDistribution {
    /// Keyed by registry platform, such as `linux-x86_64`.
    #[serde(default)]
    pub binary: BTreeMap<String, AgentBinary>,
    pub npx: Option<AgentPackage>,
    pub uvx: Option<AgentPackage>,
}

/// The one distribution of an entry that this platform would use.
#[derive(Debug, Clone, Copy)]
pub enum DistributionChoice<'a> {
    Binary(&'a AgentBinary),
    Npx(&'a AgentPackage),
    Uvx(&'a AgentPackage),
}

impl AgentDistribution {
    pub fn kinds(&self) -> Vec<&'static str> {
        [
            (!self.binary.is_empty()).then_some("binary"),
            self.npx.as_ref().map(|_| "npx"),
            self.uvx.as_ref().map(|_| "uvx"),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// A binary built for the platform is preferred, because it needs no
    /// package runner; otherwise the package the manifest names.
    pub fn choose(&self, platform: &str) -> Option<DistributionChoice<'_>> {
        self.binary
            .get(platform)
            .map(DistributionChoice::Binary)
            .or(self.npx.as_ref().map(DistributionChoice::Npx))
            .or(self.uvx.as_ref().map(DistributionChoice::Uvx))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AgentBinary {
    #[serde(default)]
    pub archive: Option<String>,
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AgentPackage {
    pub package: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Registry {
    version: String,
    agents: Vec<AgentManifest>,
}

pub fn parse_registry(document: &[u8]) -> Result<Vec<AgentManifest>> {
    let registry: Registry = serde_json::from_slice(document)?;
    if !registry.version.starts_with("1.") {
        return Err(IntegrationError::Invalid(
            "unsupported ACP registry format".into(),
        ));
    }
    let mut ids = BTreeSet::new();
    for agent in &registry.agents {
        if !ids.insert(agent.id.as_str()) {
            return Err(IntegrationError::Invalid(format!(
                "ACP registry repeats agent ID {}",
                agent.id
            )));
        }
    }
    Ok(registry.agents)
}

pub fn seeded_agents() -> Result<Vec<AgentManifest>> {
    parse_registry(SEED_DOCUMENT.as_bytes())
}

/// The registry's platform key for this build, such as `linux-x86_64`.
pub fn host_platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    format!("{os}-{}", std::env::consts::ARCH)
}

/// The catalog ID of the environment profile that carries an agent's
/// distribution variables.
pub fn agent_environment_id(agent_id: &str) -> String {
    format!("{agent_id}-env")
}

/// The one way an installed registry agent becomes a catalog profile. Its
/// program is the absolute path inside the agent's own install folder, never a
/// name looked up on PATH, and the variables its distribution sets travel in
/// an environment profile of their own.
pub fn harness_profile(
    agent_id: &str,
    label: &str,
    program: &Path,
    arguments: &[String],
    environment: &BTreeMap<String, String>,
) -> Result<(HarnessProfile, Option<EnvironmentProfile>)> {
    validate::id(agent_id)?;
    let invalid =
        |reason: &str| IntegrationError::Invalid(format!("ACP agent {agent_id}: {reason}"));
    if !program.is_absolute() {
        return Err(invalid("its program is not an absolute installed path"));
    }
    validate::executable(program)?;
    let environment = if environment.is_empty() {
        None
    } else {
        let id = agent_environment_id(agent_id);
        validate::id(&id).map_err(|_| invalid("its ID is too long to carry an environment"))?;
        for (name, value) in environment {
            validate::environment_literal(name, value)
                .map_err(|error| invalid(&format!("its distribution variable {name}: {error}")))?;
        }
        Some(EnvironmentProfile {
            id,
            label: format!("{label} distribution variables"),
            enabled: true,
            backend: EnvironmentBackend::LocalHerdr,
            mode: EnvironmentMode::InheritCore,
            inherit: Vec::new(),
            set: environment
                .iter()
                .map(|(name, value)| {
                    (
                        name.clone(),
                        EnvironmentValue::Literal {
                            value: value.clone(),
                        },
                    )
                })
                .collect(),
            unset: Vec::new(),
            project_roots: Vec::new(),
        })
    };
    let profile = HarnessProfile {
        id: agent_id.to_owned(),
        label: label.to_owned(),
        vendor: HarnessVendor::Custom,
        enabled: true,
        executable: program.to_owned(),
        arguments: arguments
            .iter()
            .map(|value| ArgumentTemplate::Literal {
                value: value.clone(),
            })
            .collect(),
        protocol: HarnessProtocol::Acp,
        capabilities: BTreeSet::from([
            Capability::Coding,
            Capability::Review,
            Capability::StructuredChat,
            Capability::Streaming,
            Capability::Resume,
            Capability::McpTools,
        ]),
        rank: 0,
        project_roots: Vec::new(),
        environment_id: environment.as_ref().map(|profile| profile.id.clone()),
        auth_profile_id: None,
        mcp_server_ids: Vec::new(),
        browser_profile_id: None,
    };
    Ok((profile, environment))
}
