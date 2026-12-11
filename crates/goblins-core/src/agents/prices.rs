use super::{AgentError, AgentService, Result, failure::plain};
use crate::controller::write_json;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const SNAPSHOT: &str = include_str!("../../catalog/model-prices.json");
pub const PRICE_CATALOG_URL: &str = "https://models.dev/api.json";
const SOURCE: &str = "models.dev";
const CURRENCY: &str = "USD";
const CACHED: &str = "model-prices.json";
const MAX_CATALOG: u64 = 32 * 1024 * 1024;
const MAX_PRICE_PER_MILLION: f64 = 10_000.0;
const PROVIDERS: [&str; 10] = [
    "openrouter",
    "anthropic",
    "openai",
    "google",
    "zai",
    "alibaba",
    "deepseek",
    "mistral",
    "xai",
    "moonshotai",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PricedModel {
    pub name: String,
    pub context: u64,
    pub input: f64,
    pub output: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PricedProvider {
    pub name: String,
    pub models: BTreeMap<String, PricedModel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceCatalog {
    pub source: String,
    pub url: String,
    pub taken_at_ms: i64,
    pub currency: String,
    pub providers: BTreeMap<String, PricedProvider>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PriceList {
    pub source: String,
    pub dated_ms: i64,
    pub currency: String,
}

impl PriceCatalog {
    pub fn snapshot() -> Self {
        let catalog: Self =
            serde_json::from_str(SNAPSHOT).expect("the committed price catalog parses");
        catalog
            .validate()
            .expect("the committed price catalog is valid");
        catalog
    }

    fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            self.source == SOURCE && self.currency == CURRENCY && self.taken_at_ms > 0,
            "the price catalog names its source, its currency and when it was taken"
        );
        ensure!(
            !self.providers.is_empty(),
            "the price catalog lists no provider"
        );
        for (id, provider) in &self.providers {
            for (model_id, model) in &provider.models {
                ensure!(
                    model.context > 0
                        && [model.input, model.output].iter().all(|price| {
                            price.is_finite() && (0.0..=MAX_PRICE_PER_MILLION).contains(price)
                        }),
                    "the model {id}/{model_id} has no context size or a price out of range"
                );
            }
        }
        Ok(())
    }

    pub fn from_models_dev(document: &[u8], taken_at_ms: i64) -> anyhow::Result<Self> {
        let document: BTreeMap<String, Value> =
            serde_json::from_slice(document).context("the catalog is not JSON")?;
        let mut providers = BTreeMap::new();
        for id in PROVIDERS {
            let Some(provider) = document.get(id) else {
                continue;
            };
            let mut models = BTreeMap::new();
            for (model_id, model) in provider["models"].as_object().into_iter().flatten() {
                let writes_text = model["modalities"]["output"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "text"));
                let (Some(name), Some(context), Some(input), Some(output)) = (
                    model["name"].as_str(),
                    model["limit"]["context"].as_u64(),
                    model["cost"]["input"].as_f64(),
                    model["cost"]["output"].as_f64(),
                ) else {
                    continue;
                };
                if writes_text && context > 0 {
                    models.insert(
                        model_id.clone(),
                        PricedModel {
                            name: name.to_owned(),
                            context,
                            input,
                            output,
                        },
                    );
                }
            }
            let name = provider["name"].as_str().unwrap_or(id).to_owned();
            providers.insert(id.to_owned(), PricedProvider { name, models });
        }
        let catalog = Self {
            source: SOURCE.into(),
            url: PRICE_CATALOG_URL.into(),
            taken_at_ms,
            currency: CURRENCY.into(),
            providers,
        };
        catalog.validate()?;
        ensure!(
            catalog
                .providers
                .values()
                .any(|provider| !provider.models.is_empty()),
            "the catalog lists no priced model"
        );
        Ok(catalog)
    }

    pub fn find(&self, id: &str, name: &str, provider: &str) -> Option<&PricedModel> {
        let order: Vec<&PricedProvider> = self
            .providers
            .get(provider)
            .into_iter()
            .chain(
                self.providers
                    .iter()
                    .filter(|(key, _)| *key != provider)
                    .map(|(_, listed)| listed),
            )
            .collect();
        let routed = id.split_once('/').map_or(id, |(_, rest)| rest);
        let bare = id.rsplit('/').next().unwrap_or(id);
        [id, routed, bare]
            .into_iter()
            .find_map(|key| order.iter().find_map(|listed| listed.models.get(key)))
            .or_else(|| {
                order.iter().find_map(|listed| {
                    listed
                        .models
                        .values()
                        .find(|model| model.name.eq_ignore_ascii_case(name.trim()))
                })
            })
    }

    pub fn price_list(&self) -> PriceList {
        PriceList {
            source: self.source.clone(),
            dated_ms: self.taken_at_ms,
            currency: self.currency.clone(),
        }
    }
}

impl AgentService {
    pub async fn price_catalog(&self) -> Result<PriceCatalog> {
        let path = self.directory.join(CACHED);
        let cached = tokio::fs::read(&path).await.ok().and_then(|bytes| {
            serde_json::from_slice::<PriceCatalog>(&bytes)
                .ok()
                .filter(|catalog| catalog.validate().is_ok())
        });
        Ok(cached.unwrap_or_else(PriceCatalog::snapshot))
    }

    pub async fn refresh_prices(&self) -> Result<PriceCatalog> {
        let kept = self.price_catalog().await?;
        let download = self
            .directory
            .join(format!(".prices-{}", uuid::Uuid::new_v4()));
        let fetched = async {
            self.config
                .fetch
                .fetch(PRICE_CATALOG_URL, &download, MAX_CATALOG)
                .await?;
            let document = tokio::fs::read(&download).await?;
            PriceCatalog::from_models_dev(&document, self.store.now_ms())
        }
        .await;
        let _ = tokio::fs::remove_file(&download).await;
        match fetched {
            Ok(catalog) => {
                write_json(&self.directory.join(CACHED), &catalog)?;
                Ok(catalog)
            }
            Err(error) => Err(AgentError::Failed(format!(
                "The price list could not be refreshed, so the one of {} stays: {}",
                &super::utc_time(kept.taken_at_ms)[..10],
                plain(&format!("{error:#}"))
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn listed(models: Value) -> Vec<u8> {
        json!({
            "openai": {"name": "OpenAI", "models": models},
            "elsewhere": {"name": "Elsewhere", "models": {"m": {
                "name": "M", "limit": {"context": 10}, "cost": {"input": 1, "output": 2},
                "modalities": {"output": ["text"]}
            }}}
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn the_committed_catalog_is_valid_and_dated() {
        let catalog = PriceCatalog::snapshot();

        assert_eq!(catalog.source, "models.dev");
        assert_eq!(
            &super::super::utc_time(catalog.taken_at_ms)[..10],
            "2026-12-11"
        );
        assert!(
            catalog
                .providers
                .keys()
                .all(|id| PROVIDERS.contains(&id.as_str()))
        );
    }

    #[test]
    fn only_text_models_with_a_context_and_both_prices_of_known_providers_are_kept() {
        let document = listed(json!({
            "gpt-a": {"name": "GPT A", "limit": {"context": 400000}, "cost": {"input": 1.25, "output": 10},
                      "modalities": {"output": ["text"]}},
            "gpt-image": {"name": "Image", "limit": {"context": 1000}, "cost": {"input": 5, "output": 40},
                          "modalities": {"output": ["image"]}},
            "gpt-free": {"name": "No price", "limit": {"context": 1000}, "modalities": {"output": ["text"]}},
            "gpt-blind": {"name": "No context", "cost": {"input": 1, "output": 1}, "modalities": {"output": ["text"]}}
        }));

        let catalog = PriceCatalog::from_models_dev(&document, 7).unwrap();

        assert_eq!(catalog.taken_at_ms, 7);
        assert_eq!(catalog.providers.keys().collect::<Vec<_>>(), ["openai"]);
        assert_eq!(
            catalog.providers["openai"].models,
            BTreeMap::from([(
                "gpt-a".to_owned(),
                PricedModel {
                    name: "GPT A".into(),
                    context: 400_000,
                    input: 1.25,
                    output: 10.0
                }
            )])
        );
    }

    #[test]
    fn a_document_that_is_not_a_priced_catalog_is_refused() {
        for document in [
            b"<html>".to_vec(),
            b"[]".to_vec(),
            listed(json!({})),
            listed(
                json!({"x": {"name": "X", "limit": {"context": 5}, "cost": {"input": -1, "output": 1},
                                "modalities": {"output": ["text"]}}}),
            ),
        ] {
            assert!(
                PriceCatalog::from_models_dev(&document, 1).is_err(),
                "{}",
                String::from_utf8_lossy(&document)
            );
        }
    }

    #[test]
    fn a_choice_is_found_by_its_id_its_bare_id_or_its_name_on_its_own_provider_first() {
        let catalog = PriceCatalog::snapshot();
        let find = |id: &str, name: &str, provider: &str| {
            catalog
                .find(id, name, provider)
                .map(|model| model.name.clone())
        };

        assert_eq!(
            find("claude-opus-5-5", "Opus", "claude-code").as_deref(),
            Some("Claude Opus 5.5")
        );
        assert_eq!(
            find("anthropic/claude-opus-5-5", "", "anthropic").as_deref(),
            Some("Claude Opus 5.5")
        );
        assert_eq!(
            find("default", "Claude Opus 5.5", "claude-code").as_deref(),
            Some("Claude Opus 5.5")
        );
        assert_eq!(
            find("default", "Default (recommended)", "claude-code"),
            None
        );
        let (routed, listed) = catalog.providers["openrouter"]
            .models
            .iter()
            .find(|(id, _)| id.contains('/'))
            .expect("OpenRouter lists models under their makers");
        for id in [routed.clone(), format!("openrouter/{routed}")] {
            assert_eq!(catalog.find(&id, "", "openrouter"), Some(listed), "{id}");
        }
    }
}
