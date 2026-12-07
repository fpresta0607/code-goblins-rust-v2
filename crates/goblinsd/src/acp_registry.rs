//! Public discovery metadata. Registry entries never install or launch programs.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

const REGISTRY: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Registry {
    version: String,
    agents: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: String,
    distribution: BTreeMap<String, serde_json::Value>,
}

#[derive(Serialize)]
pub struct AgentListing {
    id: String,
    name: String,
    version: String,
    description: String,
    distributions: Vec<String>,
}

pub async fn discover() -> Result<Vec<AgentListing>> {
    let client = reqwest_registry::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest_registry::redirect::Policy::none())
        .build()?;
    let mut response = client.get(REGISTRY).send().await?.error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            chunk.len() <= LIMIT - body.len(),
            "ACP registry response exceeds 4 MiB"
        );
        body.extend_from_slice(&chunk);
    }
    parse(&body)
}

fn parse(body: &[u8]) -> Result<Vec<AgentListing>> {
    let registry: Registry = serde_json::from_slice(body)?;
    ensure!(
        registry.version.starts_with("1."),
        "unsupported ACP registry format"
    );
    let mut entries: Vec<_> = registry
        .agents
        .into_iter()
        .map(|agent| AgentListing {
            id: agent.id,
            name: agent.name,
            version: agent.version,
            description: agent.description,
            distributions: agent.distribution.into_keys().collect(),
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_exposes_metadata_only() {
        let result = parse(br#"{"version":"1.0.0","agents":[{"id":"example","name":"Example","version":"3","distribution":{"npx":{"package":"example@3","args":["private-arg"]}}}]}"#).unwrap();
        let listing = serde_json::to_value(result).unwrap();
        assert_eq!(listing[0]["distributions"][0], "npx");
        assert!(!listing.to_string().contains("private-arg"));
        assert!(parse(br#"{"version":"2","agents":[]}"#).is_err());
    }
}
