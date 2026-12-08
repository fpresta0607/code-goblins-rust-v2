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
    /// The registry's icon address, when it is a plain HTTPS one.
    #[serde(skip_serializing_if = "Option::is_none")]
    icon_url: Option<String>,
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
    let mut entries: Vec<_> = parse_registry(body)?
        .into_iter()
        .map(|agent| AgentListing {
            distributions: agent.distribution.kinds(),
            icon_url: agent.icon_url(),
            id: agent.id,
            name: agent.name,
            version: agent.version,
            description: agent.description,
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

    #[test]
    fn an_icon_is_passed_through_only_as_an_https_address() {
        let entry = |id: &str, icon: &str| serde_json::json!({"id": id, "name": id, "version": "1", "icon": icon, "distribution": {}});
        let document = serde_json::json!({"version": "1.0.0", "agents": [
            entry("a-linked", "https://cdn.example.invalid/a.svg"),
            entry("b-inline", "data:image/svg+xml;base64,PHN2Zy8+"),
            entry("c-plain", "http://cdn.example.invalid/c.svg"),
            entry("d-keyed", "https://user:secret@cdn.example.invalid/d.svg"),
            {"id": "e-none", "name": "e-none", "version": "1", "distribution": {}}
        ]});

        let listing =
            serde_json::to_value(parse(document.to_string().as_bytes()).unwrap()).unwrap();

        assert_eq!(listing[0]["icon_url"], "https://cdn.example.invalid/a.svg");
        for unlinked in 1..5 {
            assert!(listing[unlinked].get("icon_url").is_none(), "{unlinked}");
        }
    }
}
