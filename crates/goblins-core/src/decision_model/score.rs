use super::{
    CostSource, DecisionService, MAX_INPUT_BYTES, Use, counted_micros, digest, kind_question,
    triage::TriageCase,
    wire::{self, Question},
};
use crate::secrets::Scrubber;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::time::Instant;

const MAX_ITEMS: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreItem {
    pub id: String,
    pub input: String,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoreLimits {
    pub budget_micros: u64,
    pub worst_micros: u64,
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

struct Scored {
    proposed: Option<String>,
    confidence: Option<f64>,
    ms: u64,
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
            limits.budget_micros > 0 && limits.worst_micros > 0,
            "a scoring run needs a budget and a worst case above zero"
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
        let ceiling = self
            .store
            .call(|db, _| Ok(super::read_ceiling(db)?))
            .await?;
        let resolved = self
            .resolve(&settings, ceiling.as_ref())
            .context("no model is chosen or under the ceiling")?;
        let api = resolved
            .provider
            .api
            .clone()
            .context("the catalog records no address")?;
        ensure!(
            settings.address.as_deref() == Some(api.as_str()),
            "the provider's address is not confirmed; confirm it in Settings first"
        );
        let key = self
            .key(&resolved.provider.id)
            .await
            .context("no key is saved for this provider")?;
        let secrets = self
            .stored_secrets()
            .await
            .context("the stored secrets cannot be read to check the inputs")?;
        let scrubber = Scrubber::new(&secrets);
        let model = resolved.model.clone();
        let (path, _) = wire::request(model.protocol, &model.id, &question, "");
        let url = format!("{}/{path}", api.trim_end_matches('/'));
        let mut spent: u64 = self
            .store
            .call(|db, _| {
                Ok(db.query_row(
                    "SELECT COALESCE(sum(counted_micros),0) FROM decision_scores_v1",
                    [],
                    |row| row.get::<_, i64>(0),
                )?)
            })
            .await?
            .try_into()?;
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
        for (index, (item, state)) in items.iter().zip(&states).enumerate() {
            let sent = digest(&serde_json::to_string(&(
                question.instructions,
                &question.options,
                state,
            ))?);
            let (use_name, model_id, known_digest) = (use_.name(), model.id.clone(), sent.clone());
            let known: Option<(Option<String>, Option<f64>, i64)> = self
                .store
                .call(move |db, _| {
                    Ok(db
                        .query_row(
                            "SELECT proposed,confidence,ms FROM decision_scores_v1
                             WHERE use=?1 AND model_id=?2 AND input_sha256=?3 AND outcome!='failed' ORDER BY seq DESC LIMIT 1",
                            params![use_name, model_id, known_digest],
                            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                        )
                        .optional()?)
                })
                .await?;
            let scored = match known {
                Some((proposed, confidence, ms)) => Scored {
                    proposed,
                    confidence,
                    ms: ms.try_into().unwrap_or(0),
                },
                None => {
                    if spent.saturating_add(limits.worst_micros) > limits.budget_micros {
                        report.unasked = items.len() - index;
                        report.is_stopped_at_limit = true;
                        break;
                    }
                    let (scored, counted, outcome) = if scrubber.scrub(&item.input) != item.input
                        || crate::integrations::holds_credential(&item.input)
                    {
                        (
                            Scored {
                                proposed: None,
                                confidence: None,
                                ms: 0,
                            },
                            0,
                            "failed",
                        )
                    } else {
                        let (_, body) = wire::request(model.protocol, &model.id, &question, state);
                        let started = Instant::now();
                        let posted = wire::post(&self.client, &url, &key, &body).await;
                        let ms = started.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
                        let reply = posted
                            .ok()
                            .map(|bytes| wire::read_reply(model.protocol, &question, &bytes));
                        let counted = match counted_micros(
                            &model,
                            reply.as_ref().and_then(|reply| reply.usage),
                            body.to_string().len(),
                        ) {
                            (Some(micros), CostSource::ReportedTokens) => micros,
                            (computed, _) => computed.unwrap_or(0).max(limits.worst_micros),
                        };
                        match reply.map(|reply| reply.choice) {
                            Some(Ok((proposed, confidence))) => (
                                Scored {
                                    proposed: Some(proposed.to_owned()),
                                    confidence: Some(confidence),
                                    ms,
                                },
                                counted,
                                "proposed",
                            ),
                            _ => (
                                Scored {
                                    proposed: None,
                                    confidence: None,
                                    ms,
                                },
                                counted,
                                "failed",
                            ),
                        }
                    };
                    spent = spent.saturating_add(counted);
                    let (use_name, model_id, item_id, stored, confidence, ms) = (
                        use_.name(),
                        model.id.clone(),
                        item.id.clone(),
                        scored.proposed.clone(),
                        scored.confidence,
                        scored.ms,
                    );
                    let sent = sent.clone();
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
                                    outcome,
                                    stored,
                                    confidence,
                                    i64::try_from(counted).unwrap_or(i64::MAX),
                                    i64::try_from(ms).unwrap_or(i64::MAX),
                                    clock.now_ms()
                                ],
                            )?;
                            Ok(())
                        })
                        .await?;
                    scored
                }
            };
            times.push(scored.ms);
            match (scored.proposed.as_deref(), scored.confidence) {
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
