use super::{EnvironmentError, Result};
use crate::integrations::variable_name;
use serde::Deserialize;
use std::collections::BTreeMap;

const PROVIDER_CATALOG: &str = include_str!("../../catalog/providers.json");

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    #[serde(rename = "env")]
    pub variables: Vec<String>,
}

pub(super) fn parse_providers(document: &str) -> Result<Vec<Provider>> {
    let catalog: BTreeMap<String, Provider> = serde_json::from_str(document)
        .map_err(|error| EnvironmentError::Invalid(format!("the provider catalog: {error}")))?;
    let mut providers = Vec::new();
    for (id, provider) in catalog {
        if provider.id != id || provider.name.is_empty() || provider.variables.is_empty() {
            return Err(EnvironmentError::Invalid(format!(
                "the provider catalog entry {id} needs its own ID, a name and a variable"
            )));
        }
        for name in &provider.variables {
            variable_name(name).map_err(|error| {
                EnvironmentError::Invalid(format!("the provider catalog entry {id}: {error}"))
            })?;
        }
        providers.push(provider);
    }
    Ok(providers)
}

pub(super) fn seeded_providers() -> Result<Vec<Provider>> {
    parse_providers(PROVIDER_CATALOG)
}

pub fn known_provider(id: &str) -> Option<Provider> {
    seeded_providers()
        .ok()?
        .into_iter()
        .find(|provider| provider.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seeded_catalog_names_each_providers_variables() {
        let providers = seeded_providers().unwrap();

        let openrouter = providers
            .iter()
            .find(|provider| provider.id == "openrouter")
            .unwrap();
        assert_eq!(openrouter.name, "OpenRouter");
        assert_eq!(openrouter.variables, ["OPENROUTER_API_KEY"]);
    }

    #[test]
    fn a_catalog_entry_with_an_unusable_variable_is_refused() {
        for document in [
            r#"{"x":{"id":"y","name":"X","env":["X_API_KEY"]}}"#,
            r#"{"x":{"id":"x","name":"X","env":[]}}"#,
            r#"{"x":{"id":"x","name":"X","env":["GOBLINS_TOKEN"]}}"#,
            r#"{"x":{"id":"x","name":"X","env":["1BAD"]}}"#,
        ] {
            assert!(parse_providers(document).is_err(), "{document}");
        }
    }
}
