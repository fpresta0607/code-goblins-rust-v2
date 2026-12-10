use super::Effect;
use crate::{
    checking::CheckingTier,
    classification::{Assessment, TaskClass},
    delivery_policy::DispatchPolicy,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassBy {
    Rules,
    DecisionModel,
    Playbook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LaneRank {
    Light,
    Default,
    Escalated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settled {
    pub assessment: Assessment,
    pub class_by: ClassBy,
    pub effect: Option<Effect>,
}

#[derive(Clone, Copy)]
pub struct Settling<'a> {
    pub rules: Assessment,
    pub declared: Option<TaskClass>,
    pub answered: Option<TaskClass>,
    pub lane_may_go_down: bool,
    pub tier: CheckingTier,
    pub policy: Option<&'a DispatchPolicy>,
}

pub fn lane_rank(policy: Option<&DispatchPolicy>, assessment: Assessment) -> LaneRank {
    let is_light_class = assessment.is_narrow || assessment.class == TaskClass::Mechanical;
    match policy {
        Some(policy) => {
            let lane = policy.wanted(assessment);
            if lane == policy.escalation_lane {
                LaneRank::Escalated
            } else if policy.mechanical_lane.as_deref() == Some(lane)
                || (lane != policy.default_lane && is_light_class)
            {
                LaneRank::Light
            } else {
                LaneRank::Default
            }
        }
        None if assessment.escalates() => LaneRank::Escalated,
        None if is_light_class => LaneRank::Light,
        None => LaneRank::Default,
    }
}

pub fn settle(input: Settling<'_>) -> Settled {
    let (base_class, base_by) = match input.declared {
        Some(declared) => (declared, ClassBy::Playbook),
        None => (input.rules.class, ClassBy::Rules),
    };
    let base = Assessment {
        class: base_class,
        ..input.rules
    };
    let Some(answer) = input.answered else {
        return Settled {
            assessment: base,
            class_by: base_by,
            effect: None,
        };
    };
    let proposed = Assessment {
        class: answer,
        ..input.rules
    };
    let by_model = |effect| Settled {
        assessment: proposed,
        class_by: ClassBy::DecisionModel,
        effect: Some(effect),
    };
    let (from, to) = (
        lane_rank(input.policy, base),
        lane_rank(input.policy, proposed),
    );
    if to < from {
        let is_guarded = input.tier >= CheckingTier::Deep && to < LaneRank::Default;
        if !input.lane_may_go_down || is_guarded {
            return Settled {
                assessment: base,
                class_by: base_by,
                effect: Some(Effect::KeptRules),
            };
        }
        return by_model(Effect::LaneDown);
    }
    if to > from || answer.minimum_tier() > base_class.minimum_tier() {
        by_model(Effect::Raised)
    } else {
        by_model(Effect::Same)
    }
}

pub fn tier_classes(
    declared: Option<TaskClass>,
    settled: TaskClass,
    answered: Option<TaskClass>,
) -> Vec<TaskClass> {
    let mut classes: Vec<TaskClass> = declared
        .into_iter()
        .chain([settled])
        .chain(answered)
        .collect();
    classes.sort_unstable();
    classes.dedup();
    classes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checking::tier_at_creation;
    use serde_json::json;

    fn policy() -> DispatchPolicy {
        serde_json::from_value(json!({
            "default_lane": "build", "escalation_lane": "deep", "review_lane": "verify", "mechanical_lane": "small",
            "lanes": {
                "build": {"profile_id": "a", "model": "lead"},
                "deep": {"profile_id": "a", "model": "deep"},
                "small": {"profile_id": "a", "model": "small"},
                "verify": {"profile_id": "b", "model": "review"},
                "review": {"profile_id": "b", "model": "review"}
            }
        }))
        .unwrap()
    }

    fn assessments() -> Vec<Assessment> {
        TaskClass::ALL
            .into_iter()
            .flat_map(|class| {
                [(false, false), (true, false), (false, true)].map(|(is_narrow, is_deep_work)| {
                    Assessment {
                        class,
                        is_narrow,
                        is_deep_work,
                    }
                })
            })
            .collect()
    }

    fn every_answer() -> Vec<Option<TaskClass>> {
        std::iter::once(None)
            .chain(TaskClass::ALL.into_iter().map(Some))
            .collect()
    }

    #[test]
    fn settle_never_lowers_a_tier() {
        let policy = policy();
        for rules in assessments() {
            for declared in every_answer() {
                for answered in every_answer() {
                    for lane_may_go_down in [false, true] {
                        for policy in [None, Some(&policy)] {
                            let before = tier_at_creation(
                                rules.class,
                                &declared.into_iter().collect::<Vec<_>>(),
                                &[],
                                None,
                                &[],
                            )
                            .tier;
                            let settled = settle(Settling {
                                rules,
                                declared,
                                answered,
                                lane_may_go_down,
                                tier: before,
                                policy,
                            });

                            let classes =
                                tier_classes(declared, settled.assessment.class, answered);
                            let after =
                                tier_at_creation(rules.class, &classes, &[], None, &[]).tier;

                            assert!(after >= before, "{rules:?} {declared:?} {answered:?}");
                            assert!(
                                answered.is_none_or(|answer| after >= answer.minimum_tier()),
                                "{rules:?} {answered:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_lane_goes_down_only_when_allowed_and_never_below_default_at_deep_or_critical() {
        let policy = policy();
        for rules in assessments() {
            for answered in every_answer() {
                for lane_may_go_down in [false, true] {
                    for tier in CheckingTier::ALL {
                        for policy in [None, Some(&policy)] {
                            let settled = settle(Settling {
                                rules,
                                declared: None,
                                answered,
                                lane_may_go_down,
                                tier,
                                policy,
                            });

                            let from = lane_rank(policy, rules);
                            let to = lane_rank(policy, settled.assessment);

                            if !lane_may_go_down {
                                assert!(to >= from, "{rules:?} {answered:?}");
                            }
                            if tier >= CheckingTier::Deep {
                                assert!(
                                    to >= from.min(LaneRank::Default),
                                    "{rules:?} {answered:?} {tier:?}"
                                );
                            }
                            assert_eq!(
                                settled.effect == Some(Effect::LaneDown),
                                to < from,
                                "{rules:?} {answered:?}"
                            );
                            assert_eq!(
                                settled.class_by == ClassBy::DecisionModel,
                                answered.is_some() && settled.effect != Some(Effect::KeptRules)
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_task_is_classed_with_the_model_off() {
        for rules in assessments() {
            for declared in every_answer() {
                let settled = settle(Settling {
                    rules,
                    declared,
                    answered: None,
                    lane_may_go_down: true,
                    tier: CheckingTier::Standard,
                    policy: None,
                });

                assert_eq!(settled.assessment.class, declared.unwrap_or(rules.class));
                assert_eq!(settled.effect, None);
                assert_eq!(
                    settled.class_by,
                    if declared.is_some() {
                        ClassBy::Playbook
                    } else {
                        ClassBy::Rules
                    }
                );
            }
        }
    }
}
