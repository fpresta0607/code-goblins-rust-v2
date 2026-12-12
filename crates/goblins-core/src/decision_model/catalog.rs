use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::IpAddr, sync::OnceLock};

const PROVIDER_CATALOG: &str = include_str!("../../catalog/providers.json");
const MAX_MODELS: usize = 64;
const MAX_PRICE_PER_MILLION: f64 = 1000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    ChatSchema,
    SystemOne,
}

impl Protocol {
    pub fn name(self) -> &'static str {
        match self {
            Self::ChatSchema => "chat_schema",
            Self::SystemOne => "system_one",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogModel {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    #[serde(default)]
    pub input_price: Option<f64>,
    #[serde(default)]
    pub output_price: Option<f64>,
    #[serde(default)]
    pub context_tokens: Option<u64>,
    pub tool_call: bool,
    pub structured_output: bool,
    pub open_weights: bool,
    pub dated_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CatalogProvider {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub api: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub price_source: Option<String>,
    #[serde(default)]
    pub models: Vec<CatalogModel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ceiling {
    pub per_million: f64,
    pub currency: String,
}

impl Ceiling {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.per_million.is_finite()
                && self.per_million > 0.0
                && self.per_million <= MAX_PRICE_PER_MILLION,
            "the price ceiling is above zero and at most {MAX_PRICE_PER_MILLION} per million tokens"
        );
        ensure!(
            is_currency(&self.currency),
            "a currency is three capital letters"
        );
        Ok(())
    }
}

fn is_currency(value: &str) -> bool {
    value.len() == 3 && value.bytes().all(|byte| byte.is_ascii_uppercase())
}

pub fn is_allowed_address(address: &str) -> bool {
    let Ok(parsed) = url::Url::parse(address) else {
        return false;
    };
    let is_loopback = match parsed.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip).is_loopback(),
        Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip).is_loopback(),
        None => return false,
    };
    parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.query().is_none()
        && parsed.fragment().is_none()
        && (parsed.scheme() == "https" || (parsed.scheme() == "http" && is_loopback))
}

impl CatalogModel {
    pub fn prices(&self) -> Option<(f64, f64)> {
        Some((self.input_price?, self.output_price?))
    }

    pub fn is_over(&self, ceiling: Option<&Ceiling>, currency: Option<&str>) -> bool {
        let Some(ceiling) = ceiling else {
            return false;
        };
        match (self.prices(), currency) {
            (Some((input, output)), Some(currency)) if currency == ceiling.currency => {
                input.max(output) > ceiling.per_million
            }
            _ => true,
        }
    }

    pub fn price_words(&self, currency: Option<&str>, ceiling: Option<&Ceiling>) -> String {
        let Some((input, output)) = self.prices() else {
            return format!(
                "{}, which has no listed price, so what it spends cannot be bounded in money",
                self.name
            );
        };
        let amount = |price: f64| match currency {
            Some(currency) => format!("{price} {currency}"),
            None => price.to_string(),
        };
        let words = format!(
            "{} at {} in and {} out per million tokens",
            self.name,
            amount(input),
            amount(output)
        );
        match ceiling {
            Some(ceiling) if currency != Some(ceiling.currency.as_str()) => format!(
                "{words}, whose currency is not the price ceiling's, so it cannot be held to the ceiling of {} {} per million tokens",
                ceiling.per_million, ceiling.currency
            ),
            Some(ceiling) if self.is_over(Some(ceiling), currency) => format!(
                "{words}, which is over the price ceiling of {} {} per million tokens",
                ceiling.per_million, ceiling.currency
            ),
            _ => words,
        }
    }

    pub fn cost_micros(&self, input_tokens: u64, output_tokens: u64) -> Option<u64> {
        let (input, output) = self.prices()?;
        Some((input_tokens as f64 * input + output_tokens as f64 * output).ceil() as u64)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelCatalog {
    providers: Vec<CatalogProvider>,
}

impl ModelCatalog {
    pub fn provider_or_first(&self, id: Option<&str>) -> Option<&CatalogProvider> {
        match id {
            Some(id) => self.provider(id),
            None => self.callable().next(),
        }
    }

    pub fn parse(document: &str) -> Result<Self> {
        let entries: BTreeMap<String, CatalogProvider> =
            serde_json::from_str(document).context("the provider catalog")?;
        let mut providers = Vec::new();
        for (id, provider) in entries {
            ensure!(
                provider.id == id,
                "the provider catalog entry {id} names another ID"
            );
            if let Some(api) = &provider.api {
                ensure!(
                    is_allowed_address(api),
                    "the provider {id} needs an https address"
                );
            }
            ensure!(
                provider.models.len() <= MAX_MODELS,
                "the provider {id} lists too many models"
            );
            let mut seen = std::collections::BTreeSet::new();
            for model in &provider.models {
                ensure!(
                    !model.id.trim().is_empty()
                        && model.id.len() <= 256
                        && !model.name.trim().is_empty()
                        && seen.insert(model.id.as_str()),
                    "the provider {id} lists a model without a unique ID and a name"
                );
                ensure!(
                    model.input_price.is_some() == model.output_price.is_some()
                        && model.prices().is_none_or(|(input, output)| {
                            [input, output].iter().all(|price| {
                                price.is_finite() && (0.0..=MAX_PRICE_PER_MILLION).contains(price)
                            })
                        }),
                    "the model {} has both prices or neither, each from 0 to {MAX_PRICE_PER_MILLION}",
                    model.id
                );
                ensure!(
                    model.prices().is_none()
                        || provider.currency.as_deref().is_some_and(is_currency),
                    "the provider {id} prices models without a currency"
                );
                ensure!(
                    model.protocol != Protocol::ChatSchema || model.structured_output,
                    "the model {} is asked through a JSON schema it does not support",
                    model.id
                );
            }
            providers.push(provider);
        }
        Ok(Self { providers })
    }

    pub fn embedded() -> &'static Self {
        static CATALOG: OnceLock<ModelCatalog> = OnceLock::new();
        CATALOG.get_or_init(|| {
            Self::parse(PROVIDER_CATALOG).expect("the embedded provider catalog parses")
        })
    }

    pub fn providers(&self) -> &[CatalogProvider] {
        &self.providers
    }

    pub fn provider(&self, id: &str) -> Option<&CatalogProvider> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    pub fn callable(&self) -> impl Iterator<Item = &CatalogProvider> {
        self.providers
            .iter()
            .filter(|provider| provider.api.is_some() && !provider.models.is_empty())
    }

    pub fn default_model<'a>(
        &self,
        provider: &'a CatalogProvider,
        ceiling: Option<&Ceiling>,
    ) -> Option<&'a CatalogModel> {
        provider
            .models
            .iter()
            .filter(|model| {
                model.open_weights
                    && model.structured_output
                    && model.protocol == Protocol::ChatSchema
                    && model.prices().is_some()
                    && !model.is_over(ceiling, provider.currency.as_deref())
            })
            .min_by(|left, right| {
                let total = |model: &CatalogModel| {
                    model
                        .prices()
                        .map_or(f64::INFINITY, |(input, output)| input + output)
                };
                total(left)
                    .total_cmp(&total(right))
                    .then_with(|| left.id.cmp(&right.id))
            })
    }
}

impl CatalogProvider {
    pub fn model(&self, id: &str) -> Option<&CatalogModel> {
        self.models.iter().find(|model| model.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usd(per_million: f64) -> Ceiling {
        Ceiling {
            per_million,
            currency: "USD".into(),
        }
    }

    fn catalog() -> ModelCatalog {
        ModelCatalog::parse(
            r#"{"p":{"id":"p","name":"P","env":["P_API_KEY"],"api":"https://p.test/v1","currency":"USD","models":[
                {"id":"open-cheap","name":"A","protocol":"chat_schema","input_price":0.1,"output_price":0.3,"tool_call":true,"structured_output":true,"open_weights":true,"dated_ms":1},
                {"id":"open-dear","name":"B","protocol":"chat_schema","input_price":1.0,"output_price":4.0,"tool_call":true,"structured_output":true,"open_weights":true,"dated_ms":1},
                {"id":"closed-cheapest","name":"C","protocol":"chat_schema","input_price":0.01,"output_price":0.02,"tool_call":true,"structured_output":true,"open_weights":false,"dated_ms":1},
                {"id":"unpriced","name":"D","protocol":"system_one","tool_call":false,"structured_output":false,"open_weights":true,"dated_ms":1}
            ]}}"#,
        )
        .unwrap()
    }

    #[test]
    fn the_default_is_the_cheapest_open_weight_with_structured_output_under_the_ceiling() {
        let catalog = catalog();
        let provider = catalog.provider("p").unwrap();

        let unbounded = catalog.default_model(provider, None).map(|m| m.id.as_str());
        let wide = catalog
            .default_model(provider, Some(&usd(5.0)))
            .map(|m| m.id.as_str());
        let narrow = catalog
            .default_model(provider, Some(&usd(0.05)))
            .map(|m| m.id.as_str());

        assert_eq!(unbounded, Some("open-cheap"));
        assert_eq!(wide, Some("open-cheap"));
        assert_eq!(narrow, None);
    }

    #[test]
    fn a_model_is_over_a_ceiling_by_its_dearer_price_and_unpriced_is_over() {
        let catalog = catalog();
        let provider = catalog.provider("p").unwrap();
        let currency = provider.currency.as_deref();

        let cheap = provider.model("open-cheap").unwrap();
        let unpriced = provider.model("unpriced").unwrap();

        assert!(!cheap.is_over(Some(&usd(0.3)), currency));
        assert!(cheap.is_over(Some(&usd(0.29)), currency));
        assert!(cheap.is_over(
            Some(&Ceiling {
                per_million: 9.0,
                currency: "EUR".into()
            }),
            currency
        ));
        assert!(unpriced.is_over(Some(&usd(1000.0)), currency));
        assert!(!unpriced.is_over(None, currency));
    }

    #[test]
    fn the_embedded_catalog_parses_with_an_https_address_for_every_priced_provider() {
        let catalog = ModelCatalog::embedded();

        let callable: Vec<_> = catalog.callable().collect();

        assert!(!callable.is_empty());
        for provider in callable {
            let api = provider.api.as_deref().unwrap();
            assert!(api.starts_with("https://"), "{api}");
            assert!(catalog.default_model(provider, None).is_some());
        }
    }

    #[test]
    fn a_provider_without_an_address_lists_prices_but_is_never_called() {
        let catalog = ModelCatalog::parse(
            r#"{"p":{"id":"p","name":"P","currency":"USD","price_source":"models.dev","models":[
                {"id":"m","name":"M","protocol":"chat_schema","input_price":1,"output_price":5,"context_tokens":200000,"tool_call":true,"structured_output":true,"open_weights":true,"dated_ms":1}
            ]}}"#,
        )
        .unwrap();

        let listed = catalog.provider("p").unwrap().model("m").unwrap();

        assert_eq!(listed.prices(), Some((1.0, 5.0)));
        assert_eq!(catalog.callable().count(), 0);
        assert!(catalog.provider_or_first(None).is_none());
    }

    #[test]
    fn the_embedded_catalog_prices_each_listed_model_with_its_source_and_date() {
        let catalog = ModelCatalog::embedded();

        let price_only: Vec<_> = catalog
            .providers()
            .iter()
            .filter(|provider| provider.api.is_none() && !provider.models.is_empty())
            .collect();

        assert!(price_only.len() >= 3);
        for provider in price_only {
            assert!(provider.price_source.is_some() && provider.currency.is_some());
            for model in &provider.models {
                assert!(
                    model.prices().is_some()
                        && model.context_tokens.is_some_and(|tokens| tokens > 0),
                    "{}",
                    model.id
                );
                assert!(model.dated_ms > 0, "{}", model.id);
            }
        }
    }

    #[test]
    fn an_address_is_https_or_plain_only_on_this_machine() {
        for (address, is_allowed) in [
            ("https://api.example.test/v1", true),
            ("http://127.0.0.1:9/v1", true),
            ("http://[::1]:9/v1", true),
            ("http://localhost:9", true),
            ("http://api.example.test/v1", false),
            ("https://user:pass@api.example.test/v1", false),
            ("https://api.example.test/v1?x=1", false),
            ("ftp://api.example.test", false),
            ("not an address", false),
        ] {
            assert_eq!(is_allowed_address(address), is_allowed, "{address}");
        }
    }

    #[test]
    fn a_catalog_that_breaks_its_rules_is_refused() {
        for document in [
            r#"{"p":{"id":"q","name":"P"}}"#,
            r#"{"p":{"id":"p","name":"P","api":"http://p.test"}}"#,
            r#"{"p":{"id":"p","name":"P","api":"https://p.test","models":[{"id":"m","name":"M","protocol":"chat_schema","input_price":1,"output_price":1,"tool_call":false,"structured_output":true,"open_weights":false,"dated_ms":1}]}}"#,
            r#"{"p":{"id":"p","name":"P","api":"https://p.test","currency":"USD","models":[{"id":"m","name":"M","protocol":"chat_schema","input_price":1,"tool_call":false,"structured_output":true,"open_weights":false,"dated_ms":1}]}}"#,
            r#"{"p":{"id":"p","name":"P","api":"https://p.test","currency":"USD","models":[{"id":"m","name":"M","protocol":"chat_schema","input_price":1,"output_price":1,"tool_call":false,"structured_output":false,"open_weights":false,"dated_ms":1}]}}"#,
        ] {
            assert!(ModelCatalog::parse(document).is_err(), "{document}");
        }
    }
}
