use crate::{
    checking::{self, CheckStage, CheckingTier, TierDecision, TierRequest},
    delivery_policy::classify,
    gates::GateRecord,
    projects::git_read,
    rules::{self, ChangedFile, RULES_EDIT_CHECK, RULES_PATH},
    state::{StateError, StateStore, migrate},
    tasks::{ReviewVerdict, TaskStepKind, TaskStepRecord, TaskStepState, parse_review},
};
use anyhow::{Context, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::Path,
};

const GATE_CHECK_NAME: &str = "Project checks";
const PROJECT_RULES_CHECK: &str = "project-rules";
const REVIEW_CHECK: &str = "independent-review";
const MAX_STATUS_BYTES: usize = 8 * 1024 * 1024;
const TIER_CHECKS: [(CheckStage, &str, &str); 5] = [
    (
        CheckStage::AcceptanceFirst,
        "acceptance-first",
        "Acceptance checks written first",
    ),
    (CheckStage::ProductTest, "product-test", "Product test"),
    (
        CheckStage::SecurityReview,
        "security-review",
        "Security review",
    ),
    (CheckStage::MergeTrain, "merge-train", "Merge train"),
    (
        CheckStage::OwnerApproval,
        "owner-approval",
        "Owner approval before merge",
    ),
];
pub(crate) const ENGINE_CHECK_IDS: [&str; 8] = [
    RULES_EDIT_CHECK,
    PROJECT_RULES_CHECK,
    REVIEW_CHECK,
    "acceptance-first",
    "product-test",
    "security-review",
    "merge-train",
    "owner-approval",
];
const MIGRATIONS: [&str; 1] = ["CREATE TABLE task_checks_v1(
        task_id TEXT NOT NULL,
        step_id TEXT NOT NULL,
        position INTEGER NOT NULL,
        check_id TEXT NOT NULL,
        receipt_id TEXT NOT NULL,
        record TEXT NOT NULL CHECK(json_valid(record)),
        recorded_at_ms INTEGER NOT NULL,
        PRIMARY KEY(task_id,step_id,check_id));
     CREATE INDEX task_checks_by_step_v1 ON task_checks_v1(task_id,step_id,position);"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RanBy {
    Engine,
    Goblin { step_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub receipt_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    pub findings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum CheckOutcome {
    Passed(Ran),
    Failed(Ran),
    NotRun,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestCheck {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub ran_by: RanBy,
    #[serde(flatten)]
    pub outcome: CheckOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestStage {
    pub step_id: String,
    pub kind: TaskStepKind,
    pub depends_on: Vec<String>,
    pub checks: Vec<QuestCheck>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestChecks {
    pub tier: CheckingTier,
    pub stages: Vec<QuestStage>,
}

pub(crate) struct CheckStore(StateStore);

impl CheckStore {
    pub(crate) async fn open(store: StateStore) -> Result<Self> {
        store
            .call(|db, _| {
                let tx = db.transaction()?;
                migrate(&tx, "task_checks_schema", &MIGRATIONS)?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(Self(store))
    }

    pub(crate) async fn write(
        &self,
        task_id: &str,
        step_id: &str,
        receipt_id: &str,
        checks: &[QuestCheck],
    ) -> Result<()> {
        let rows = checks
            .iter()
            .map(|check| Ok((check.id.clone(), serde_json::to_string(check)?)))
            .collect::<Result<Vec<_>>>()?;
        let (task_id, step_id, receipt_id) = (
            task_id.to_owned(),
            step_id.to_owned(),
            receipt_id.to_owned(),
        );
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                tx.execute(
                    "DELETE FROM task_checks_v1 WHERE task_id=?1 AND step_id=?2",
                    params![task_id, step_id],
                )?;
                for (position, (check_id, record)) in rows.into_iter().enumerate() {
                    tx.execute(
                        "INSERT INTO task_checks_v1(task_id,step_id,position,check_id,receipt_id,record,recorded_at_ms) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                        params![task_id, step_id, position as i64, check_id, receipt_id, record, clock.now_ms()],
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub(crate) async fn read(&self, task_id: &str) -> Result<BTreeMap<String, Vec<QuestCheck>>> {
        let task_id = task_id.to_owned();
        Ok(self
            .0
            .call(move |db, _| {
                let mut query = db.prepare(
                    "SELECT step_id,record FROM task_checks_v1 WHERE task_id=?1 ORDER BY step_id,position",
                )?;
                let mut written: BTreeMap<String, Vec<QuestCheck>> = BTreeMap::new();
                for row in query.query_map([task_id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })? {
                    let (step_id, record) = row?;
                    written
                        .entry(step_id)
                        .or_default()
                        .push(serde_json::from_str(&record).map_err(StateError::from)?);
                }
                Ok(written)
            })
            .await?)
    }
}

pub(crate) struct PassedGate<'a> {
    pub worktree: &'a Path,
    pub base: &'a str,
    pub instruction: &'a str,
    pub tiering: &'a TierRequest,
    pub gate: &'a GateRecord,
    pub approved: &'a BTreeSet<String>,
}

pub(crate) struct GateOutcome {
    pub decision: TierDecision,
    pub checks: Vec<QuestCheck>,
    pub failures: Vec<String>,
}

async fn read_worktree(root: &Path, path: &str) -> Result<Option<Vec<u8>>> {
    let full = root.join(path);
    let parent = full.parent().context("a changed path has no folder")?;
    let root = tokio::fs::canonicalize(root).await?;
    match tokio::fs::canonicalize(parent).await {
        Ok(parent) if parent.starts_with(&root) => {}
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    match tokio::fs::symlink_metadata(&full).await {
        Ok(metadata) if metadata.is_symlink() => Ok(Some(
            tokio::fs::read_link(&full)
                .await?
                .to_string_lossy()
                .into_owned()
                .into_bytes(),
        )),
        Ok(metadata) if metadata.is_file() => Ok(Some(tokio::fs::read(&full).await?)),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn clean_commit(worktree: &Path, gate: &GateRecord) -> Result<Option<String>> {
    let Some(head) = &gate.head else {
        return Ok(None);
    };
    let status = git_read(
        worktree,
        &["status", "--porcelain=v1", "-z", "--untracked-files=normal"],
        MAX_STATUS_BYTES,
    )
    .await?
    .checked()?;
    Ok(status.is_empty().then(|| head.clone()))
}

pub(crate) async fn check_passed_gate(input: PassedGate<'_>) -> Result<GateOutcome> {
    let changes = rules::changed_since(input.worktree, input.base).await?;
    let base_rules = match rules::read_at(input.worktree, input.base).await {
        Ok(bytes) => bytes.map(|bytes| rules::parse(&bytes)).transpose(),
        Err(error) => Err(error),
    };
    let mut risk_paths = input.tiering.risk_paths.clone();
    if let Ok(Some(file)) = &base_rules {
        risk_paths.extend(file.risk_patterns());
    }
    let decision = checking::decide_for_classes(
        classify(input.instruction),
        &input.tiering.classes,
        &changes.paths,
        changes.lines,
        &risk_paths,
    );
    let commit = clean_commit(input.worktree, input.gate).await?;
    let ran = |command: Option<Vec<String>>, findings: Vec<String>| Ran {
        commit: commit.clone(),
        evidence: Evidence {
            receipt_id: input.gate.id.clone(),
            command,
            output: None,
            findings,
        },
    };
    let mut checks = vec![QuestCheck {
        id: input.gate.id.clone(),
        name: GATE_CHECK_NAME.into(),
        summary: None,
        ran_by: RanBy::Engine,
        outcome: CheckOutcome::Passed(ran(Some(input.gate.command.clone()), Vec::new())),
    }];
    let mut failures = Vec::new();
    match base_rules {
        Err(error) => checks.push(QuestCheck {
            id: PROJECT_RULES_CHECK.into(),
            name: "Project rules".into(),
            summary: Some(format!(
                "{RULES_PATH} at the base commit could not be read, so no rule was checked: {error:#}"
            )),
            ran_by: RanBy::Engine,
            outcome: CheckOutcome::NotRun,
        }),
        Ok(base) => {
            let before = base.unwrap_or_default();
            let mut verdicts = Vec::new();
            let effective = if changes.paths.iter().any(|path| path == RULES_PATH) {
                let edited = read_worktree(input.worktree, RULES_PATH).await?;
                let edit = rules::review_rules_edit(&before, edited.as_deref(), input.approved);
                verdicts.push(edit.verdict);
                edit.effective
            } else {
                before.clone()
            };
            let mut paths: BTreeSet<String> = changes.paths.iter().cloned().collect();
            paths.extend(rules::counts_changed(&before, &effective));
            let mut files = Vec::new();
            for path in paths {
                files.push(ChangedFile {
                    content: read_worktree(input.worktree, &path).await?,
                    path,
                });
            }
            verdicts.extend(rules::evaluate(&effective, &files, input.approved));
            for verdict in verdicts {
                if !verdict.is_passed {
                    failures.extend(
                        verdict
                            .findings
                            .iter()
                            .map(|finding| format!("{}: {finding}", verdict.name)),
                    );
                }
                let ran = ran(None, verdict.findings);
                checks.push(QuestCheck {
                    id: verdict.id,
                    name: verdict.name,
                    summary: Some(verdict.summary),
                    ran_by: RanBy::Engine,
                    outcome: if verdict.is_passed {
                        CheckOutcome::Passed(ran)
                    } else {
                        CheckOutcome::Failed(ran)
                    },
                });
            }
        }
    }
    Ok(GateOutcome {
        decision,
        checks,
        failures,
    })
}

pub(crate) fn tier_checks(tier: CheckingTier) -> Vec<QuestCheck> {
    let required = checking::stages(tier);
    TIER_CHECKS
        .iter()
        .filter(|(stage, _, _)| required.contains(stage))
        .map(|(_, id, name)| QuestCheck {
            id: (*id).into(),
            name: (*name).into(),
            summary: Some(format!(
                "The {} tier requires this check, and the engine does not run it yet",
                tier.name()
            )),
            ran_by: RanBy::Engine,
            outcome: CheckOutcome::NotRun,
        })
        .collect()
}

fn derived_gate_check(step: &TaskStepRecord, gates: &BTreeMap<String, GateRecord>) -> QuestCheck {
    let not_run = |summary: String| QuestCheck {
        id: step.gate_id.clone().unwrap_or_else(|| step.id.clone()),
        name: GATE_CHECK_NAME.into(),
        summary: Some(summary),
        ran_by: RanBy::Engine,
        outcome: CheckOutcome::NotRun,
    };
    let Some(gate) = step.gate_id.as_ref().and_then(|id| gates.get(id)) else {
        return not_run("Verification has not started".into());
    };
    let ran = Ran {
        commit: None,
        evidence: Evidence {
            receipt_id: gate.id.clone(),
            command: Some(gate.command.clone()).filter(|command| !command.is_empty()),
            output: gate.error.clone(),
            findings: Vec::new(),
        },
    };
    let outcome = match gate.status.as_str() {
        "passed" => CheckOutcome::Passed(ran),
        "failed" => CheckOutcome::Failed(ran),
        status => return not_run(format!("Verification is {status}")),
    };
    QuestCheck {
        id: gate.id.clone(),
        name: GATE_CHECK_NAME.into(),
        summary: None,
        ran_by: RanBy::Engine,
        outcome,
    }
}

fn review_check(
    earlier: &[TaskStepRecord],
    step: &TaskStepRecord,
    written: &BTreeMap<String, Vec<QuestCheck>>,
) -> QuestCheck {
    let reviewed = earlier
        .iter()
        .rev()
        .find(|earlier| earlier.kind == TaskStepKind::Verify);
    let receipt = reviewed.and_then(|verify| verify.gate_id.clone());
    let commit = reviewed
        .and_then(|verify| {
            written
                .get(&verify.id)?
                .iter()
                .find(|check| Some(&check.id) == verify.gate_id.as_ref())
        })
        .and_then(|check| match &check.outcome {
            CheckOutcome::Passed(ran) => ran.commit.clone(),
            _ => None,
        });
    let is_finished = step.state == TaskStepState::Completed;
    let review = step
        .summary
        .as_deref()
        .filter(|_| is_finished)
        .and_then(|summary| parse_review(summary).ok());
    let check = |summary: String, outcome: CheckOutcome| QuestCheck {
        id: REVIEW_CHECK.into(),
        name: "Independent review".into(),
        summary: Some(summary),
        ran_by: RanBy::Goblin {
            step_id: step.id.clone(),
        },
        outcome,
    };
    match (review, receipt) {
        (Some(review), Some(receipt_id)) => {
            let ran = Ran {
                commit,
                evidence: Evidence {
                    receipt_id,
                    command: None,
                    output: None,
                    findings: review.findings,
                },
            };
            check(
                review.summary,
                match review.verdict {
                    ReviewVerdict::Approved => CheckOutcome::Passed(ran),
                    ReviewVerdict::ChangesRequested => CheckOutcome::Failed(ran),
                },
            )
        }
        _ if is_finished => check("The review gave no verdict".into(), CheckOutcome::NotRun),
        _ => check("The review has not finished".into(), CheckOutcome::NotRun),
    }
}

pub(crate) fn report(
    tier: CheckingTier,
    steps: &[TaskStepRecord],
    written: &BTreeMap<String, Vec<QuestCheck>>,
    gates: &BTreeMap<String, GateRecord>,
) -> QuestChecks {
    let stages = steps
        .iter()
        .enumerate()
        .map(|(index, step)| QuestStage {
            step_id: step.id.clone(),
            kind: step.kind,
            depends_on: index
                .checked_sub(1)
                .map(|previous| steps[previous].id.clone())
                .into_iter()
                .collect(),
            checks: match step.kind {
                TaskStepKind::Verify => written
                    .get(&step.id)
                    .cloned()
                    .unwrap_or_else(|| vec![derived_gate_check(step, gates)]),
                TaskStepKind::Review => vec![review_check(&steps[..index], step, written)],
                TaskStepKind::Plan | TaskStepKind::Implement | TaskStepKind::Repair => Vec::new(),
            },
        })
        .collect();
    QuestChecks { tier, stages }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, kind: TaskStepKind, state: TaskStepState) -> TaskStepRecord {
        TaskStepRecord {
            id: id.into(),
            kind,
            state,
            chat_id: None,
            turn_id: None,
            gate_id: (kind == TaskStepKind::Verify).then(|| format!("{id}-gate")),
            summary: None,
        }
    }

    #[test]
    fn every_check_a_tier_requires_that_the_engine_does_not_run_is_reported_not_run() {
        for tier in CheckingTier::ALL {
            let checks = tier_checks(tier);
            let required = checking::stages(tier);
            let expected = required
                .iter()
                .filter(|stage| {
                    !matches!(
                        stage,
                        CheckStage::ProjectChecks | CheckStage::IndependentReview
                    )
                })
                .count();
            assert_eq!(checks.len(), expected, "{tier:?}");
            assert!(
                checks
                    .iter()
                    .all(|check| check.outcome == CheckOutcome::NotRun
                        && check.summary.as_deref().unwrap().contains(tier.name()))
            );
        }
        assert!(tier_checks(CheckingTier::Mechanical).is_empty());
        assert_eq!(
            tier_checks(CheckingTier::Critical)
                .iter()
                .map(|check| check.id.as_str())
                .collect::<Vec<_>>(),
            [
                "acceptance-first",
                "product-test",
                "security-review",
                "merge-train",
                "owner-approval"
            ]
        );
    }

    #[test]
    fn a_check_serializes_with_its_result_beside_its_fields_and_reads_back() {
        let passed = QuestCheck {
            id: "rule".into(),
            name: "Rule".into(),
            summary: Some("Fine".into()),
            ran_by: RanBy::Goblin {
                step_id: "review".into(),
            },
            outcome: CheckOutcome::Passed(Ran {
                commit: Some("abc1234".into()),
                evidence: Evidence {
                    receipt_id: "gate".into(),
                    command: None,
                    output: None,
                    findings: vec!["note".into()],
                },
            }),
        };
        let value = serde_json::to_value(&passed).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"id":"rule","name":"Rule","summary":"Fine","ran_by":{"kind":"goblin","step_id":"review"},"result":"passed","commit":"abc1234","evidence":{"receipt_id":"gate","findings":["note"]}})
        );
        assert_eq!(serde_json::from_value::<QuestCheck>(value).unwrap(), passed);
        let not_run = QuestCheck {
            outcome: CheckOutcome::NotRun,
            summary: None,
            ran_by: RanBy::Engine,
            ..passed
        };
        assert_eq!(
            serde_json::to_value(&not_run).unwrap(),
            serde_json::json!({"id":"rule","name":"Rule","ran_by":{"kind":"engine"},"result":"not_run"})
        );
    }

    #[test]
    fn stages_follow_the_steps_in_order_and_unrecorded_gates_are_derived() {
        let steps = [
            step("plan", TaskStepKind::Plan, TaskStepState::Completed),
            step("verify", TaskStepKind::Verify, TaskStepState::Running),
            step("review", TaskStepKind::Review, TaskStepState::Pending),
        ];
        let report = report(
            CheckingTier::Standard,
            &steps,
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(report.stages.len(), 3);
        assert!(report.stages[0].depends_on.is_empty());
        assert_eq!(report.stages[1].depends_on, ["plan"]);
        assert_eq!(report.stages[2].depends_on, ["verify"]);
        assert_eq!(report.stages[1].checks[0].outcome, CheckOutcome::NotRun);
        assert_eq!(report.stages[1].checks[0].id, "verify-gate");
        assert_eq!(report.stages[2].checks[0].outcome, CheckOutcome::NotRun);
        assert_eq!(
            report.stages[2].checks[0].summary.as_deref(),
            Some("The review has not finished")
        );
    }
}
