//! Public discovery metadata. Registry entries never install or launch programs.
use anyhow::{Result, ensure};
use goblins_core::integrations::parse_registry;
use serde::Serialize;
use std::time::Duration;

const REGISTRY: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Serialize)]
pub struct AgentListing {
    id: String,
    name: String,
    version: String,
    description: String,
    distributions: Vec<&'static str>,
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

// The same parser reads the embedded starter set, so a listed agent and a
// seeded one share one manifest type and one path to a catalog profile.
fn parse(body: &[u8]) -> Result<Vec<AgentListing>> {
    Ok(listings(parse_registry(body)?))
}

pub(crate) fn listings(
    agents: Vec<goblins_core::integrations::AgentManifest>,
) -> Vec<AgentListing> {
    let mut entries: Vec<_> = agents
        .into_iter()
        .map(|agent| AgentListing {
            distributions: agent.distribution.kinds(),
            id: agent.id,
            name: agent.name,
            version: agent.version,
            description: agent.description,
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    entries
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

    #[test]
    fn an_icon_on_another_site_is_never_passed_on() {
        let entry = |id: &str, icon: &str| serde_json::json!({"id": id, "name": id, "version": "1", "icon": icon, "distribution": {}});
        let document = serde_json::json!({"version": "1.0.0", "agents": [
            entry("a-linked", "https://cdn.example.invalid/a.svg"),
            entry("b-inline", "data:image/svg+xml;base64,PHN2Zy8+"),
        ]});

        let listing =
            serde_json::to_value(parse(document.to_string().as_bytes()).unwrap()).unwrap();

        for index in 0..2 {
            assert!(listing[index].get("icon_url").is_none(), "{listing}");
        }
        assert!(!listing.to_string().contains("cdn.example.invalid"));
    }
}
