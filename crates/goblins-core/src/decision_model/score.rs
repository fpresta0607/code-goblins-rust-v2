use super::{
    Call, DecisionService, EngineFault, MAX_INPUT_BYTES, Outcome, ReasonCode, Use, digest,
    kind_question, read_ceiling,
    triage::TriageCase,
    wire::{self, Question},
    worst_case_micros,
};
use crate::{projects::validate_id, secrets::KeyringState};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, time::Instant};

const MAX_ITEMS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreItem {
    pub id: String,
    pub project_id: String,
    pub input: String,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoreLimits {
    pub budget_micros: u64,
    pub floor: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScoreReport {
    pub model: String,
    pub items: usize,
    pub answered: u32,
    pub abstained: u32,
    pub failed: u32,
    pub right_answered: u32,
    pub right_proposed: u32,
    pub proposed: u32,
    pub brier: f64,
    pub spent: f64,
    pub median_ms: u64,
    pub p90_ms: u64,
    pub unasked: usize,
    pub is_stopped_at_limit: bool,
}

fn question_for(use_: Use) -> Question {
    match use_ {
        Use::Kind => kind_question(),
        Use::Triage => super::triage::triage_question(),
    }
}

fn percentile(values: &[u64], rank: usize) -> u64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    match sorted.len() {
        0 => 0,
        count => sorted[((count * rank).div_ceil(100)).max(1) - 1],
    }
}

fn state_of(use_: Use, input: &str) -> Result<String> {
    Ok(match use_ {
        Use::Kind => crate::classification::task_ask(input),
        Use::Triage => serde_json::to_string(&serde_json::from_str::<TriageCase>(input)?)?,
    })
}

impl DecisionService {
    pub async fn score(
        &self,
        use_: Use,
        items: &[ScoreItem],
        limits: ScoreLimits,
    ) -> Result<ScoreReport> {
        ensure!(
            limits.budget_micros > 0,
            "a scoring run needs a budget above zero"
        );
        ensure!(
            limits.floor.is_finite() && (0.0..=1.0).contains(&limits.floor),
            "the floor is 0 to 1"
        );
        if items.is_empty() {
            bail!("the set has no items");
        }
        ensure!(
            items.len() <= MAX_ITEMS,
            "a scoring run takes at most {MAX_ITEMS} items, and this set has {}; split it",
            items.len()
        );
        let question = question_for(use_);
        let mut states = Vec::new();
        for item in items {
            ensure!(
                question
                    .options
                    .iter()
                    .any(|(value, _)| *value == item.label),
                "item {} has the label {}, which the {} question does not allow",
                item.id,
                item.label,
                use_.name()
            );
            validate_id(&item.project_id)
                .with_context(|| format!("item {} names no valid project", item.id))?;
            let state = state_of(use_, &item.input)
                .with_context(|| format!("item {} is not a {} input", item.id, use_.name()))?;
            ensure!(
                !state.trim().is_empty() && state.len() <= MAX_INPUT_BYTES,
                "item {} asks nothing or more than the {} bytes one ask may hold",
                item.id,
                MAX_INPUT_BYTES
            );
            states.push(state);
        }
        let settings = self.settings().await?;
        let is_used = match use_ {
            Use::Kind => settings.uses.kind,
            Use::Triage => settings.uses.triage,
        };
        ensure!(
            settings.enabled && is_used,
            "the decision model is off for {} questions, and it scores only while the owner has it on",
            use_.name()
        );
        let projects: BTreeSet<String> = items.iter().map(|item| item.project_id.clone()).collect();
        let (ceiling, ungranted, spent) = self
            .store
            .call(move |db, _| {
                let mut ungranted = Vec::new();
                for project in projects {
                    let is_granted: bool = db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM decision_disclosure_v1 WHERE project_id=?1)",
                        [&project],
                        |row| row.get(0),
                    )?;
                    if !is_granted {
                        ungranted.push(project);
                    }
                }
                let spent: i64 = db.query_row(
                    "SELECT COALESCE(sum(counted_micros),0) FROM decision_scores_v1",
                    [],
                    |row| row.get(0),
                )?;
                Ok((read_ceiling(db)?, ungranted, spent))
            })
            .await?;
        ensure!(
            ungranted.is_empty(),
            "the owner has not granted {} to the decision model",
            ungranted.join(", ")
        );
        let resolved = self
            .resolve(&settings, ceiling.as_ref())
            .context("no model is chosen or under the ceiling")?;
        let (model, provider_id) = (resolved.model.clone(), resolved.provider.id.clone());
        match self.secrets.state().await {
            Ok(KeyringState::Available | KeyringState::Missing) => {}
            Ok(KeyringState::Locked) => {
                return Err(EngineFault(
                    "the secret store is locked, so nothing is scored until the owner unlocks it"
                        .into(),
                )
                .into());
            }
            Err(error) => {
                return Err(anyhow::Error::from(error).context(EngineFault(
                    "the secret store cannot be read; the detail is in the engine's log".into(),
                )));
            }
        }
        ensure!(
            self.key_is_set(&provider_id).await,
            "no key is saved for this provider"
        );
        let worst = states
            .iter()
            .map(|state| {
                let (_, body) = wire::request(model.protocol, &model.id, &question, state);
                worst_case_micros(&model, body.to_string().len())
            })
            .collect::<Option<Vec<u64>>>()
            .context("the model has no listed price, so a scoring run cannot be held to a budget in money")?;
        let mut spent: u64 = spent.try_into()?;
        let mut report = ScoreReport {
            model: model.id.clone(),
            items: items.len(),
            answered: 0,
            abstained: 0,
            failed: 0,
            right_answered: 0,
            right_proposed: 0,
            proposed: 0,
            brier: 0.0,
            spent: 0.0,
            median_ms: 0,
            p90_ms: 0,
            unasked: 0,
            is_stopped_at_limit: false,
        };
        let mut times = Vec::new();
        for (index, ((item, state), worst)) in items.iter().zip(&states).zip(&worst).enumerate() {
            let key = format!(
                "{}{}",
                super::SCORED_ITEM,
                digest(&format!("{}\n{}\n{state}", use_.name(), model.id))
            );
            let known = self
                .decision(use_, &key)
                .await?
                .filter(|decision| decision.outcome.is_asked());
            let decision = match known {
                Some(decision) => decision,
                None => {
                    if spent.saturating_add(*worst) > limits.budget_micros {
                        report.unasked = items.len() - index;
                        report.is_stopped_at_limit = true;
                        break;
                    }
                    let started = Instant::now();
                    self.ask(Call {
                        use_,
                        item: key.clone(),
                        project_id: item.project_id.clone(),
                        input: state.clone(),
                        screened: item.input.clone(),
                        question: question_for(use_),
                        minimum_floor: 0.0,
                    })
                    .await?;
                    let decision = self
                        .decision(use_, &key)
                        .await?
                        .context("the scored call left no record")?;
                    if decision.outcome == Outcome::NotAsked
                        && decision.reason == ReasonCode::OverCap
                    {
                        report.unasked = items.len() - index;
                        report.is_stopped_at_limit = true;
                        break;
                    }
                    let ms: u64 = started.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
                    let counted = decision
                        .cost
                        .map_or(0, |cost| (cost * 1_000_000.0).round() as u64);
                    spent = spent.saturating_add(counted);
                    if decision.outcome.is_asked() {
                        times.push(ms);
                    }
                    let is_proposed = decision.proposed.is_some() && decision.confidence.is_some();
                    let (use_name, model_id, sent, item_id, proposed, confidence) = (
                        use_.name(),
                        model.id.clone(),
                        digest(state),
                        item.id.clone(),
                        decision.proposed.clone(),
                        decision.confidence,
                    );
                    self.store
                        .call(move |db, clock| {
                            db.execute(
                                "INSERT INTO decision_scores_v1(use,model_id,input_sha256,item,outcome,proposed,confidence,counted_micros,ms,at_ms)
                                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                                params![
                                    use_name,
                                    model_id,
                                    sent,
                                    item_id,
                                    if is_proposed { "proposed" } else { "failed" },
                                    proposed,
                                    confidence,
                                    i64::try_from(counted).unwrap_or(i64::MAX),
                                    i64::try_from(ms).unwrap_or(i64::MAX),
                                    clock.now_ms()
                                ],
                            )?;
                            Ok(())
                        })
                        .await?;
                    decision
                }
            };
            match (decision.proposed.as_deref(), decision.confidence) {
                (Some(proposed), Some(confidence)) => {
                    let is_right = proposed == item.label;
                    report.proposed += 1;
                    report.right_proposed += u32::from(is_right);
                    report.brier += (confidence - f64::from(u8::from(is_right))).powi(2);
                    if confidence >= limits.floor {
                        report.answered += 1;
                        report.right_answered += u32::from(is_right);
                    } else {
                        report.abstained += 1;
                    }
                }
                _ => report.failed += 1,
            }
        }
        if report.proposed > 0 {
            report.brier /= f64::from(report.proposed);
        }
        report.spent = spent as f64 / 1_000_000.0;
        report.median_ms = percentile(&times, 50);
        report.p90_ms = percentile(&times, 90);
        Ok(report)
    }
}
