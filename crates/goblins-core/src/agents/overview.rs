//! The one read behind the first-run screen and Settings: every installed
//! agent with its state, its version and the version the registry offers, and
//! every agent that could be installed. Both lists keep the registry's own
//! order, so the first starter agent is the first one shown.

use super::{
    AgentError, AgentFailure, AgentReport, AgentService, AgentState, Billing, Candidate,
    ConfigOption, FIRST_ACCOUNT, FailureCategory, PendingSignIn, Result, Stage, UpdateRecord,
    install, safe_id,
};
use super::defaults::{AgentDefaults, startable_effort};
use crate::{
    decision_model::{CatalogModel, CatalogProvider, ModelCatalog, PriceList},
    harness::SandboxStatus,
    integrations::host_platform,
};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct AgentOverview {
    /// Agents with an installed version.
    pub agents: Vec<InstalledAgent>,
    /// Registry agents with no installed version.
    pub available: Vec<AvailableAgent>,
    pub registry: RegistrySource,
    pub sandbox: SandboxStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegistrySource {
    /// `live`, or `starter` when the registry could not be fetched.
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstalledAgent {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub state: AgentState,
    /// The version the catalog profile runs.
    pub version: String,
    /// The version the registry lists now, when it lists this agent.
    pub offered_version: Option<String>,
    pub update_available: bool,
    pub reason: Option<AgentFailure>,
    pub sign_in: Option<PendingSignIn>,
    /// The version that ran before the last update, still on disk.
    pub previous_version: Option<String>,
    pub stage: Stage,
    pub candidate: Option<Candidate>,
    /// What the last update did, and why when it did not take over.
    pub update: Option<UpdateRecord>,
    /// What the running version said about itself at its last probe.
    pub report: Option<AgentReport>,
    pub probed_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AvailableAgent {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub distributions: Vec<&'static str>,
    /// `not_installed`, or `failed` when the last install did not finish.
    pub state: AgentState,
    /// Whether this build can install the agent on this platform.
    pub installable: bool,
    pub unavailable_reason: Option<String>,
    /// Why the last install failed.
    pub reason: Option<AgentFailure>,
}

/// A model, mode or effort level as the agent named it.
#[derive(Debug, Clone, Serialize)]
pub struct ReportedChoice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SelectedOptions {
    pub model: Option<String>,
    pub mode: Option<String>,
    pub effort: Option<String>,
}

/// What an installed agent offered when a session was last set up. Prices and
/// context sizes are not part of what an agent reports.
#[derive(Debug, Clone, Serialize)]
pub struct AgentModels {
    pub agent_id: String,
    pub version: String,
    pub models: Vec<ReportedChoice>,
    pub modes: Vec<ReportedChoice>,
    pub efforts: Vec<ReportedChoice>,
    pub selected: SelectedOptions,
    pub reported_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PricedChoice {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_price: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountModels {
    pub agent_id: String,
    pub account_id: String,
    pub version: String,
    pub models: Vec<PricedChoice>,
    pub modes: Vec<ReportedChoice>,
    pub efforts: Vec<ReportedChoice>,
    pub selected: SelectedOptions,
    pub reported_at_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_list: Option<PriceList>,
    /// The efforts a new session of the agent can be started at.
    pub settable_efforts: Vec<String>,
    pub defaults: AgentDefaults,
}

fn reported(
    agent_id: &str,
    version: String,
    options: Option<Vec<ConfigOption>>,
    reported_at_ms: Option<i64>,
) -> AgentModels {
    let mut models = AgentModels {
        agent_id: agent_id.to_owned(),
        version,
        models: Vec::new(),
        modes: Vec::new(),
        efforts: Vec::new(),
        selected: SelectedOptions::default(),
        reported_at_ms,
    };
    for option in options.unwrap_or_default() {
        let (choices, selected) = match option.category.as_str() {
            "model" => (&mut models.models, &mut models.selected.model),
            "mode" => (&mut models.modes, &mut models.selected.mode),
            "thought_level" => (&mut models.efforts, &mut models.selected.effort),
            _ => continue,
        };
        *selected = Some(option.selected);
        *choices = option
            .choices
            .into_iter()
            .map(|choice| ReportedChoice {
                id: choice.value,
                name: choice.name,
            })
            .collect();
    }
    models
}

/// The catalog entry for a model an agent offered on an account of `provider`:
/// listed by that provider under its id or its name, or, for an id written as
/// `maker/model`, by the maker under the rest of the id.
pub(super) fn listed<'a>(
    catalog: &'a ModelCatalog,
    provider: &str,
    id: &str,
    name: &str,
) -> Option<(&'a CatalogProvider, &'a CatalogModel)> {
    let own = catalog.provider(provider);
    own.and_then(|own| Some((own, own.model(id)?)))
        .or_else(|| {
            let (maker, rest) = id.split_once('/')?;
            let maker = catalog.provider(maker)?;
            Some((maker, maker.model(rest)?))
        })
        .or_else(|| {
            let own = own?;
            let model = own
                .models
                .iter()
                .find(|model| model.name.eq_ignore_ascii_case(name.trim()))?;
            Some((own, model))
        })
}

/// The price per million tokens in and out of a listed model, with the list
/// it comes from, when that list names its source and currency.
pub(super) fn listed_price(
    provider: &CatalogProvider,
    model: &CatalogModel,
) -> Option<((f64, f64), PriceList)> {
    Some((
        model.prices()?,
        PriceList {
            source: provider.price_source.clone()?,
            dated_ms: model.dated_ms,
            currency: provider.currency.clone()?,
        },
    ))
}

pub fn priced(
    reported: AgentModels,
    account_id: &str,
    provider: &str,
    catalog: &ModelCatalog,
) -> AccountModels {
    let mut price_list: Option<PriceList> = None;
    let models = reported
        .models
        .into_iter()
        .map(|choice| {
            let found = listed(catalog, provider, &choice.id, &choice.name);
            let prices = found
                .and_then(|(provider, model)| listed_price(provider, model))
                .filter(|(_, list)| {
                    price_list.as_ref().is_none_or(|shown| {
                        shown.source == list.source && shown.currency == list.currency
                    })
                })
                .map(|(prices, list)| {
                    let shown = price_list.get_or_insert_with(|| list.clone());
                    shown.dated_ms = shown.dated_ms.min(list.dated_ms);
                    prices
                });
            PricedChoice {
                id: choice.id,
                name: choice.name,
                context_tokens: found
                    .and_then(|(_, model)| model.context_tokens)
                    .filter(|tokens| *tokens > 0),
                input_price: prices.map(|(input, _)| input),
                output_price: prices.map(|(_, output)| output),
            }
        })
        .collect();
    AccountModels {
        agent_id: reported.agent_id,
        account_id: account_id.to_owned(),
        version: reported.version,
        models,
        settable_efforts: reported
            .efforts
            .iter()
            .filter(|choice| startable_effort(&choice.id).is_some())
            .map(|choice| choice.id.clone())
            .collect(),
        modes: reported.modes,
        efforts: reported.efforts,
        selected: reported.selected,
        reported_at_ms: reported.reported_at_ms,
        price_list,
        defaults: AgentDefaults::default(),
    }
}

impl AgentService {
    pub async fn overview(&self) -> Result<AgentOverview> {
        let registry = self.registry().await?;
        let statuses = self.statuses().await?;
        let sandbox = self.chats.sandbox().status().clone();
        let held = match &sandbox {
            SandboxStatus::Unavailable { reason, .. } => {
                Some(AgentFailure::new(FailureCategory::NoSandbox, reason))
            }
            SandboxStatus::Ready => None,
        };
        let position = |id: &str| registry.agents.iter().position(|agent| agent.id == id);
        let mut agents = Vec::new();
        for status in &statuses {
            let Some(version) = &status.version else {
                continue;
            };
            let record = self.install_record(&status.id, version).await?;
            let listed = position(&status.id).map(|index| &registry.agents[index]);
            agents.push(InstalledAgent {
                id: status.id.clone(),
                name: status.name.clone(),
                description: listed.map(|agent| agent.description.clone()),
                state: if held.is_some() {
                    AgentState::Failed
                } else {
                    status.state
                },
                version: version.clone(),
                offered_version: listed.map(|agent| agent.version.clone()),
                update_available: listed.is_some_and(|agent| agent.version != *version),
                reason: held.clone().or_else(|| status.reason.clone()),
                sign_in: status.sign_in.clone(),
                previous_version: status.previous_version.clone(),
                stage: super::stage(status),
                candidate: status.candidate.clone(),
                update: status.update.clone(),
                report: record.as_ref().and_then(|record| record.report.clone()),
                probed_at_ms: record.and_then(|record| record.probed_at_ms),
            });
        }
        // The registry's order, then any agent it no longer lists, by ID.
        agents.sort_by_key(|agent| position(&agent.id).unwrap_or(usize::MAX));
        let platform = host_platform();
        let available = registry
            .agents
            .iter()
            .filter(|agent| !agents.iter().any(|installed| installed.id == agent.id))
            .map(|agent| {
                let attempted = statuses.iter().find(|status| status.id == agent.id);
                let unavailable = install::plan(agent, &platform).err();
                AvailableAgent {
                    id: agent.id.clone(),
                    name: agent.name.clone(),
                    version: agent.version.clone(),
                    description: agent.description.clone(),
                    distributions: agent.distribution.kinds(),
                    state: match attempted {
                        Some(status) if status.state == AgentState::Failed => AgentState::Failed,
                        _ => AgentState::NotInstalled,
                    },
                    installable: unavailable.is_none(),
                    unavailable_reason: unavailable.map(|error| error.to_string()),
                    reason: attempted.and_then(|status| status.reason.clone()),
                }
            })
            .collect();
        Ok(AgentOverview {
            agents,
            available,
            registry: RegistrySource {
                source: registry.source,
            },
            sandbox,
        })
    }

    /// The models, modes and effort levels the running version reported, by
    /// the category of the session config option that listed them.
    pub async fn models(&self, agent_id: &str) -> Result<AgentModels> {
        safe_id(agent_id)?;
        let status = self.status(agent_id).await?;
        let version = status
            .version
            .ok_or_else(|| AgentError::NotFound(format!("{agent_id} is not installed")))?;
        let report = self
            .install_record(agent_id, &version)
            .await?
            .and_then(|record| record.report);
        let reported_at_ms = report.as_ref().map(|report| report.reported_at_ms);
        Ok(reported(
            agent_id,
            version,
            report.and_then(|report| report.config_options),
            reported_at_ms,
        ))
    }

    pub async fn account_models(
        &self,
        agent_id: &str,
        account_id: &str,
        catalog: &ModelCatalog,
    ) -> Result<AccountModels> {
        safe_id(agent_id)?;
        let view = self
            .accounts()
            .await?
            .into_iter()
            .find(|view| view.agent_id == agent_id && view.id == account_id)
            .ok_or_else(|| {
                AgentError::NotFound(format!("{agent_id} has no account {account_id}"))
            })?;
        let named = account_id
            .strip_prefix(agent_id)
            .and_then(|rest| rest.strip_prefix('.'))
            .filter(|name| view.billing == Billing::Plan && *name != FIRST_ACCOUNT);
        let offered = match named {
            Some(name) => {
                let running = self.models(agent_id).await?.version;
                let account = self.load_account(agent_id, name).await?;
                let (options, at, recorded) = account
                    .map(|account| {
                        (
                            account.config_options,
                            account.reported_at_ms,
                            account.reported_version,
                        )
                    })
                    .unwrap_or_default();
                reported(agent_id, recorded.unwrap_or(running), options, at)
            }
            None => self.models(agent_id).await?,
        };
        Ok(AccountModels {
            defaults: self.defaults(agent_id).await?,
            ..priced(offered, account_id, &view.provider, catalog)
        })
    }
}
