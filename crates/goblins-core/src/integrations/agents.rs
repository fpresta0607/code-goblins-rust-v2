//! ACP agents as data, in the shape of the public agent registry manifest.
//! The embedded starter set and a fetched registry document are read by one
//! parser, and an entry becomes a catalog profile through one function, so a
//! new agent needs new data and no new code. Nothing here installs or runs it.

use super::{types::*, validate};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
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
    pub distribution: AgentDistribution,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct AgentDistribution {
    /// Keyed by registry platform, such as `linux-x86_64`.
    #[serde(default)]
    pub binary: BTreeMap<String, AgentBinary>,
    pub npx: Option<AgentPackage>,
    pub uvx: Option<AgentPackage>,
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
}

#[derive(Debug, Clone, Deserialize)]
pub struct AgentBinary {
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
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

/// The one way a registry agent becomes a catalog profile. A binary for the
/// platform is named by its program, resolved on PATH when routed; otherwise
/// the package runner the manifest names is used with its exact package.
pub fn harness_profile(agent: &AgentManifest, platform: &str) -> Result<HarnessProfile> {
    validate::id(&agent.id)?;
    let invalid =
        |reason: String| IntegrationError::Invalid(format!("ACP agent {}: {reason}", agent.id));
    let distribution = &agent.distribution;
    let (program, package, arguments, env) = if let Some(binary) = distribution.binary.get(platform)
    {
        let program = binary.cmd.rsplit(['/', '\\']).next().unwrap_or_default();
        validate::executable(Path::new(program))
            .map_err(|_| invalid("its binary names no program".into()))?;
        (program, None, &binary.args, &binary.env)
    } else {
        let (runner, target) = match (&distribution.npx, &distribution.uvx) {
            (Some(target), _) => ("npx", target),
            (None, Some(target)) => ("uvx", target),
            (None, None) => return Err(invalid(format!("has no distribution for {platform}"))),
        };
        // The package follows the runner on its command line, so it must not
        // be readable as one of the runner's own options.
        let name = &target.package;
        if name.is_empty()
            || name.len() > 256
            || name.starts_with('-')
            || name.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(invalid(format!("its {runner} package name is not usable")));
        }
        (runner, Some(name), &target.args, &target.env)
    };
    if !env.is_empty() {
        return Err(invalid(
            "its distribution sets environment variables, which a harness profile cannot carry yet"
                .into(),
        ));
    }
    Ok(HarnessProfile {
        id: agent.id.clone(),
        label: agent.name.clone(),
        vendor: HarnessVendor::Custom,
        enabled: true,
        executable: PathBuf::from(program),
        arguments: package
            .into_iter()
            .chain(arguments)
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
        environment_id: None,
        auth_profile_id: None,
        mcp_server_ids: Vec::new(),
        browser_profile_id: None,
    })
}
