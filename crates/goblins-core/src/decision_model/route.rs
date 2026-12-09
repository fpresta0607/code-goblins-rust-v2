use super::{CatalogModel, Decision, Effect, ModelCatalog, Outcome, settle::ClassBy};
use crate::{
    checking::{CheckingTier, TaskTier},
    classification::{Assessment, TaskClass},
    delivery_policy::{DispatchChoice, DispatchPolicy, Effort},
    tasks::TaskStepKind,
};
use serde::Serialize;
use std::collections::BTreeMap;

const STAGES: [(&str, Option<TaskStepKind>); 4] = [
    ("plan", None),
    ("implement", Some(TaskStepKind::Implement)),
    ("repair", Some(TaskStepKind::Repair)),
    ("review", Some(TaskStepKind::Review)),
];
const PRICE_SCALE_PER_MILLION: f64 = 10.0;
const CONTEXT_SCALE_TOKENS: f64 = 1_000_000.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Need {
    pub axis: &'static str,
    pub need: f64,
    pub model: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StageRoute {
    pub stage: String,
    pub lane_wanted: String,
    pub lane: String,
    pub agent: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    pub fallback: Vec<String>,
    pub reason: String,
    pub needs: Vec<Need>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RaisedBy {
    Rules,
    DecisionModel,
    Playbook,
    RiskPath,
    Gate,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TierRaiseView {
    pub from: CheckingTier,
    pub to: CheckingTier,
    pub by: RaisedBy,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuestRoute {
    pub class: TaskClass,
    pub class_by: ClassBy,
    pub rules_class: TaskClass,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    pub stages: Vec<StageRoute>,
    pub tier: CheckingTier,
    pub tier_raises: Vec<TierRaiseView>,
}

pub struct RouteFacts<'a> {
    pub decision: Decision,
    pub routing: &'a BTreeMap<String, DispatchChoice>,
    pub checking: &'a TaskTier,
    pub policy: Option<&'a DispatchPolicy>,
    pub catalog: &'a ModelCatalog,
}

fn fit(model: Option<&CatalogModel>, axis: &str) -> Option<f64> {
    let model = model?;
    match axis {
        "cost" => model
            .prices()
            .map(|(input, output)| 1.0 - (input.max(output) / PRICE_SCALE_PER_MILLION).min(1.0)),
        "context" => model
            .context_tokens
            .map(|tokens| (tokens as f64 / CONTEXT_SCALE_TOKENS).min(1.0)),
        "tools" => Some(if model.tool_call { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn floor_reason(class: TaskClass) -> String {
    format!(
        "the {} class asks for {} checking at least",
        class.name(),
        class.minimum_tier().name()
    )
}

fn tier_raises(
    rules_class: TaskClass,
    class: TaskClass,
    class_by: ClassBy,
    answered: Option<TaskClass>,
    checking: &TaskTier,
) -> Vec<TierRaiseView> {
    let created = checking
        .raises
        .first()
        .map_or(checking.tier, |raise| raise.from);
    let mut steps = vec![(
        rules_class.minimum_tier(),
        RaisedBy::Rules,
        floor_reason(rules_class),
    )];
    match class_by {
        ClassBy::DecisionModel => steps.push((
            class.minimum_tier(),
            RaisedBy::DecisionModel,
            floor_reason(class),
        )),
        ClassBy::Playbook => steps.push((
            class.minimum_tier(),
            RaisedBy::Playbook,
            floor_reason(class),
        )),
        ClassBy::Rules => {}
    }
    if let Some(answer) = answered {
        steps.push((
            answer.minimum_tier(),
            RaisedBy::DecisionModel,
            floor_reason(answer),
        ));
    }
    let named = |words: &str| {
        checking
            .reasons
            .iter()
            .find(|reason| reason.starts_with(words))
    };
    let (by, reason) = match (named("risk path "), named("the playbook's floor")) {
        (Some(reason), _) => (RaisedBy::RiskPath, reason.clone()),
        (None, Some(reason)) => (RaisedBy::Playbook, reason.clone()),
        (None, None) => (RaisedBy::Rules, checking.reasons.join("; ")),
    };
    steps.push((created, by, reason));
    let mut tier = CheckingTier::Mechanical;
    let mut raises = Vec::new();
    for (to, by, reason) in steps {
        if to > tier {
            raises.push(TierRaiseView {
                from: tier,
                to,
                by,
                reason,
            });
            tier = to;
        }
    }
    raises.extend(checking.raises.iter().map(|raise| TierRaiseView {
        from: raise.from,
        to: raise.to,
        by: RaisedBy::Gate,
        reason: raise.reasons.join("; "),
    }));
    raises
}

pub fn quest_route(facts: RouteFacts<'_>) -> Option<QuestRoute> {
    let rules_class = facts.decision.rules_class?;
    let class = facts.decision.class.unwrap_or(rules_class);
    let class_by = match facts.decision.effect {
        Some(Effect::Same | Effect::Raised | Effect::LaneDown) => ClassBy::DecisionModel,
        _ if class != rules_class => ClassBy::Playbook,
        _ => ClassBy::Rules,
    };
    let answered = match (facts.decision.outcome, facts.decision.proposed.as_deref()) {
        (Outcome::Answered, Some(proposed)) => TaskClass::ALL
            .into_iter()
            .find(|candidate| candidate.name() == proposed),
        _ => None,
    };
    let lead = facts.routing.get("plan");
    let stages = STAGES
        .iter()
        .filter_map(|(stage, kind)| {
            let choice = facts.routing.get(*stage)?;
            let order = match (facts.policy, kind, lead) {
                (Some(policy), None, _) => policy.lead_order(Assessment::of(class)),
                (Some(policy), Some(kind), Some(lead)) => policy.role_order(lead, *kind),
                _ => Vec::new(),
            };
            let model = facts
                .catalog
                .providers()
                .iter()
                .flat_map(|provider| &provider.models)
                .find(|model| model.id == choice.model);
            Some(StageRoute {
                stage: (*stage).to_owned(),
                lane_wanted: choice.wanted.clone(),
                lane: choice.selected.clone(),
                agent: choice.profile_id.clone(),
                model: choice.model.clone(),
                effort: choice.effort,
                fallback: order
                    .into_iter()
                    .filter(|lane| *lane != choice.selected)
                    .collect(),
                reason: choice.notes.last().cloned().unwrap_or_default(),
                needs: class
                    .needs()
                    .into_iter()
                    .map(|(axis, need)| Need {
                        axis,
                        need,
                        model: fit(model, axis),
                    })
                    .collect(),
            })
        })
        .collect();
    Some(QuestRoute {
        class,
        class_by,
        rules_class,
        tier: facts.checking.tier,
        tier_raises: tier_raises(rules_class, class, class_by, answered, facts.checking),
        decision: Some(facts.decision),
        stages,
    })
}
