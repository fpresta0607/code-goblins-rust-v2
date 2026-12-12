use crate::{
    checking::{self, CheckStage, CheckingTier, SkippedStage, TierDecision, TierRequest},
    delivery_policy::classify,
    gates::GateRecord,
    projects::git_read,
    rules::{
        self, ChangedFile, DecisionNeeded, FileState, MAX_CHECKED_FILE_BYTES,
        MAX_CHECKED_TOTAL_BYTES, MAX_RULE_MATCH_WORK, RULES_EDIT_CHECK, RULES_PATH, RuleVerdict,
    },
    state::{Schema, StateError, StateStore},
    tasks::{
        Entry, EntryState, ReviewVerdict, TaskReview, TaskStepKind, TaskStepRecord, TaskStepState,
        parse_review,
    },
    workspace::Repo,
};
use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const GATE_CHECK_NAME: &str = "Project checks";
const MAX_STATUS_BYTES: usize = 8 * 1024 * 1024;
const ACCEPTANCE_CHECK_ID: &str = "acceptance-first";
const ACCEPTANCE_CHECK_NAME: &str = "Acceptance checks written first and answered";
const ACCEPTANCE_HEADING: &str = "acceptance checks";
const TIER_CHECKS: [(CheckStage, &str, &str); 2] = [
    (CheckStage::MergeTrain, "merge-train", "Merge train"),
    (
        CheckStage::OwnerApproval,
        "owner-approval",
        "Owner approval before merge",
    ),
];
pub(crate) const SCHEMA: Schema = Schema {
    module: "task_checks",
    migrations: &["CREATE TABLE task_checks_v1(
        written_order INTEGER PRIMARY KEY,
        task_id TEXT NOT NULL,
        step_id TEXT NOT NULL,
        receipt_id TEXT NOT NULL,
        check_id TEXT NOT NULL,
        record TEXT NOT NULL CHECK(json_valid(record)),
        recorded_at_ms INTEGER NOT NULL,
        UNIQUE(task_id,receipt_id,check_id));
     CREATE INDEX task_checks_by_step_v1 ON task_checks_v1(task_id,step_id,written_order);"],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CheckSource<'a> {
    Gate(&'a str),
    Rule(&'a str),
    Engine(&'a str),
    Tier(&'a str),
    Review(TaskStepKind),
}

impl CheckSource<'_> {
    fn id(self) -> String {
        match self {
            Self::Gate(id) => format!("gate:{id}"),
            Self::Rule(id) => format!("rule:{id}"),
            Self::Engine(id) => format!("engine:{id}"),
            Self::Tier(id) => format!("tier:{id}"),
            Self::Review(kind) => format!(
                "review:{}",
                kind.name().to_ascii_lowercase().replace(' ', "-")
            ),
        }
    }
}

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions_needed: Vec<DecisionNeeded>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentDigest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentDigest {
    pub name: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_picture: bool,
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
    pub tier: Option<CheckingTier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<SkippedStage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acceptance_checks: Vec<String>,
    pub stages: Vec<QuestStage>,
}

pub(crate) struct CheckStore(StateStore);

impl CheckStore {
    pub(crate) async fn open(store: StateStore) -> Result<Self> {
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
                    "DELETE FROM task_checks_v1 WHERE task_id=?1 AND receipt_id=?2",
                    params![task_id, receipt_id],
                )?;
                for (check_id, record) in rows {
                    tx.execute(
                        "INSERT INTO task_checks_v1(task_id,step_id,receipt_id,check_id,record,recorded_at_ms) VALUES(?1,?2,?3,?4,?5,?6)",
                        params![task_id, step_id, receipt_id, check_id, record, clock.now_ms()],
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
                    "SELECT step_id,record FROM task_checks_v1 WHERE task_id=?1 ORDER BY step_id,written_order",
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
    pub repo: &'a Repo,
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

async fn clean_commit(repo: &Repo, gate: &GateRecord) -> Result<Option<String>> {
    let Some(head) = &gate.head else {
        return Ok(None);
    };
    let status = git_read(
        repo,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=normal",
            "--ignore-submodules=all",
        ],
        MAX_STATUS_BYTES,
    )
    .await?
    .checked()?;
    Ok(status.is_empty().then(|| head.clone()))
}

struct Recorder<'a> {
    gate: &'a GateRecord,
    commit: Option<String>,
    checks: Vec<QuestCheck>,
    failures: Vec<String>,
}

impl Recorder<'_> {
    fn ran(
        &self,
        command: Option<Vec<String>>,
        findings: Vec<String>,
        decisions_needed: Vec<DecisionNeeded>,
    ) -> Ran {
        Ran {
            commit: self.commit.clone(),
            evidence: Evidence {
                receipt_id: self.gate.id.clone(),
                command,
                output: None,
                findings,
                decisions_needed,
                attachments: Vec::new(),
            },
        }
    }

    fn record(&mut self, source: CheckSource<'_>, verdict: RuleVerdict) {
        if !verdict.is_passed {
            self.failures.extend(
                verdict
                    .findings
                    .iter()
                    .map(|finding| format!("{}: {finding}", rules::shown(&verdict.name))),
            );
        }
        let ran = self.ran(None, verdict.findings, verdict.decisions);
        self.checks.push(QuestCheck {
            id: source.id(),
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

    fn fail(&mut self, id: &str, name: &str, summary: &str, findings: Vec<String>) {
        self.record(
            CheckSource::Engine(id),
            RuleVerdict {
                id: id.into(),
                name: name.into(),
                is_passed: false,
                summary: summary.into(),
                findings,
                decisions: Vec::new(),
            },
        );
    }
}

pub(crate) async fn check_passed_gate(input: PassedGate<'_>) -> Result<GateOutcome> {
    let changes = rules::changed_since(input.repo, input.base).await?;
    let base_rules = match rules::read_at(input.repo, input.base).await {
        Ok(Some(file)) => rules::parse(&file.bytes).map(|parsed| Some((file.blob, parsed))),
        Ok(None) => Ok(None),
        Err(error) => Err(error),
    };
    let mut risk_paths = input.tiering.risk_paths.clone();
    if let Ok(Some((_, file))) = &base_rules {
        risk_paths.extend(file.risk_patterns());
    }
    let mut decision = checking::decide_for_classes(
        classify(input.instruction),
        &input.tiering.classes,
        &changes.paths,
        changes.lines,
        &risk_paths,
    );
    if changes.has_uncountable_changes
        && !crate::delivery_policy::tier_policy(decision.tier).allows_uncountable_changes
        && let Some(tier) = CheckingTier::ALL.into_iter().find(|tier| {
            *tier > decision.tier
                && crate::delivery_policy::tier_policy(*tier).allows_uncountable_changes
        })
    {
        decision = TierDecision {
            tier,
            reasons: vec!["the diff includes a binary file or one too large to measure".into()],
        };
    }
    let mut recorder = Recorder {
        gate: input.gate,
        commit: clean_commit(input.repo, input.gate).await?,
        checks: Vec::new(),
        failures: Vec::new(),
    };
    let gate_ran = recorder.ran(Some(input.gate.command.clone()), Vec::new(), Vec::new());
    recorder.checks.push(QuestCheck {
        id: CheckSource::Gate(&input.gate.id).id(),
        name: GATE_CHECK_NAME.into(),
        summary: None,
        ran_by: RanBy::Engine,
        outcome: CheckOutcome::Passed(gate_ran),
    });
    if !changes.nested_repositories.is_empty() {
        recorder.fail(
            "nested-repositories",
            "Nested repositories",
            "A nested Git repository is neither checked nor delivered",
            changes
                .nested_repositories
                .iter()
                .map(|folder| {
                    format!("{} is a nested Git repository; remove it or its .git so its files are checked and delivered", rules::shown(folder))
                })
                .collect(),
        );
    }
    let (base_blob, before) = match base_rules {
        Err(error) => {
            recorder.fail(
                "project-rules",
                "Project rules",
                "The project's rules at the base commit could not be read",
                vec![format!(
                    "{RULES_PATH} at the base commit could not be read: {}",
                    rules::shown(&format!("{error:#}"))
                )],
            );
            return Ok(GateOutcome {
                decision,
                checks: recorder.checks,
                failures: recorder.failures,
            });
        }
        Ok(Some((blob, file))) => (Some(blob), file),
        Ok(None) => (None, rules::RulesFile::default()),
    };
    let effective = if changes.paths.iter().any(|path| path == RULES_PATH) {
        let edited =
            rules::read_worktree(input.repo.path(), RULES_PATH, MAX_CHECKED_FILE_BYTES).await?;
        let edit = rules::review_rules_edit(&before, base_blob.as_deref(), &edited, input.approved);
        recorder.record(CheckSource::Engine(RULES_EDIT_CHECK), edit.verdict);
        edit.effective
    } else {
        before.clone()
    };
    let mut paths: BTreeSet<String> = changes.paths.iter().cloned().collect();
    paths.extend(rules::counts_changed(&before, &effective));
    let mut unread = MAX_CHECKED_TOTAL_BYTES;
    let mut files = Vec::new();
    for path in paths {
        let state =
            rules::read_worktree(input.repo.path(), &path, unread.min(MAX_CHECKED_FILE_BYTES))
                .await?;
        if let FileState::Present { content, .. } = &state {
            unread -= content.len() as u64;
        }
        files.push(ChangedFile {
            state,
            base_blob: changes.base_blobs.get(&path).cloned(),
            path,
        });
    }
    let approved = input.approved.clone();
    let verdicts = tokio::task::spawn_blocking(move || {
        rules::evaluate(&effective, &files, &approved, MAX_RULE_MATCH_WORK)
    })
    .await?;
    for verdict in verdicts {
        let id = verdict.id.clone();
        recorder.record(CheckSource::Rule(&id), verdict);
    }
    Ok(GateOutcome {
        decision,
        checks: recorder.checks,
        failures: recorder.failures,
    })
}

pub(crate) struct Landing {
    pub entry: Entry,
    pub decision: Option<String>,
    pub is_approved: bool,
}

fn landing_ran(entry: &Entry, receipt_id: String, findings: Vec<String>) -> Ran {
    Ran {
        commit: entry.head.clone(),
        evidence: Evidence {
            receipt_id,
            command: None,
            output: None,
            findings,
            decisions_needed: Vec::new(),
            attachments: Vec::new(),
        },
    }
}

fn merge_train_outcome(landing: Option<&Landing>) -> (String, CheckOutcome) {
    let Some(Landing { entry, .. }) = landing else {
        return (
            "The task has not been put on the merge train".into(),
            CheckOutcome::NotRun,
        );
    };
    let receipt = entry.gate_id.clone().unwrap_or_else(|| entry.id.clone());
    match entry.state {
        EntryState::Landed => (
            format!(
                "Landing {} merged its head after verification on the default branch's tip",
                entry.id
            ),
            CheckOutcome::Passed(landing_ran(entry, receipt, Vec::new())),
        ),
        EntryState::Failed => (
            format!("Landing {} did not land", entry.id),
            CheckOutcome::Failed(landing_ran(
                entry,
                receipt,
                entry.reason.iter().cloned().collect(),
            )),
        ),
        EntryState::Queued => (
            format!(
                "Landing {} waits at position {} on the merge train",
                entry.id, entry.position
            ),
            CheckOutcome::NotRun,
        ),
        EntryState::AwaitingOwner => (
            format!(
                "Landing {} was verified on the default branch's tip and waits for the owner's approval",
                entry.id
            ),
            CheckOutcome::NotRun,
        ),
        EntryState::Uncertain => (
            format!(
                "Landing {} has an outcome that could not be confirmed: {}",
                entry.id,
                entry.reason.as_deref().unwrap_or("it was not reported")
            ),
            CheckOutcome::NotRun,
        ),
        EntryState::Removed => (
            format!(
                "The owner removed landing {} from the merge train",
                entry.id
            ),
            CheckOutcome::NotRun,
        ),
        state => (
            format!(
                "Landing {} is on the merge train, {}",
                entry.id,
                serde_json::to_value(state)
                    .ok()
                    .and_then(|state| state.as_str().map(str::to_owned))
                    .unwrap_or_default()
            ),
            CheckOutcome::NotRun,
        ),
    }
}

fn owner_approval_outcome(landing: Option<&Landing>) -> (String, CheckOutcome) {
    match landing {
        Some(landing @ Landing { entry, .. })
            if entry.state == EntryState::Landed || landing.is_approved =>
        {
            (
                format!(
                    "The owner approved head {}",
                    entry.head.as_deref().unwrap_or_default()
                ),
                CheckOutcome::Passed(landing_ran(
                    entry,
                    landing.decision.clone().unwrap_or_else(|| entry.id.clone()),
                    Vec::new(),
                )),
            )
        }
        Some(Landing {
            entry,
            decision: Some(decision),
            ..
        }) if entry.state == EntryState::AwaitingOwner => (
            format!(
                "The owner approves head {} in the Command Center by recording decision {decision}",
                entry.head.as_deref().unwrap_or_default()
            ),
            CheckOutcome::NotRun,
        ),
        _ => (
            "The owner approves the exact head that merges, and no head waits for him yet".into(),
            CheckOutcome::NotRun,
        ),
    }
}

pub(crate) fn landing_checks(tier: CheckingTier, landing: Option<&Landing>) -> Vec<QuestCheck> {
    let required = checking::stages(tier);
    TIER_CHECKS
        .iter()
        .filter(|(stage, _, _)| required.contains(stage))
        .map(|(stage, id, name)| {
            let (summary, outcome) = match stage {
                CheckStage::OwnerApproval => owner_approval_outcome(landing),
                _ => merge_train_outcome(landing),
            };
            QuestCheck {
                id: CheckSource::Tier(id).id(),
                name: (*name).into(),
                summary: Some(summary),
                ran_by: RanBy::Engine,
                outcome,
            }
        })
        .collect()
}

fn heading_words(line: &str) -> String {
    line.chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn list_item(line: &str) -> Option<&str> {
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let text = match line.strip_prefix(['-', '*']) {
        Some(text) => text,
        None if digits > 0 => line[digits..].strip_prefix(['.', ')'])?,
        None => return None,
    };
    text.starts_with(' ')
        .then(|| text.trim())
        .filter(|text| !text.is_empty())
}

pub(crate) fn acceptance_checks(plan: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = plan.lines().map(str::trim).collect();
    let heading = lines
        .iter()
        .rposition(|line| heading_words(line) == ACCEPTANCE_HEADING)?;
    Some(
        lines[heading + 1..]
            .iter()
            .filter(|line| !line.is_empty())
            .map_while(|line| list_item(line))
            .take(checking::MAX_ACCEPTANCE_CHECKS + 1)
            .map(str::to_owned)
            .collect(),
    )
    .filter(|checks: &Vec<String>| !checks.is_empty())
}

fn acceptance_check(
    tier: CheckingTier,
    step: &TaskStepRecord,
    review: Option<(&TaskStepRecord, &TaskReview)>,
) -> Option<QuestCheck> {
    let wanted = checking::acceptance_checks_wanted(tier)?;
    let check = |summary: String, outcome: CheckOutcome| QuestCheck {
        id: CheckSource::Tier(ACCEPTANCE_CHECK_ID).id(),
        name: ACCEPTANCE_CHECK_NAME.into(),
        summary: Some(summary),
        ran_by: RanBy::Goblin {
            step_id: step.id.clone(),
        },
        outcome,
    };
    if step.state == TaskStepState::Failed {
        return Some(check(
            step.summary
                .clone()
                .unwrap_or_else(|| "Planning stopped".into()),
            CheckOutcome::NotRun,
        ));
    }
    let Some(plan) = step
        .summary
        .as_deref()
        .filter(|_| step.state == TaskStepState::Completed)
    else {
        return Some(check(
            "The plan has not finished".into(),
            CheckOutcome::NotRun,
        ));
    };
    let Some(written) = acceptance_checks(plan) else {
        return Some(check(
            "The plan wrote no acceptance checks".into(),
            CheckOutcome::NotRun,
        ));
    };
    let count = written.len();
    let ran = |receipt_id: &str, output: String, findings: Vec<String>| Ran {
        commit: None,
        evidence: Evidence {
            receipt_id: receipt_id.into(),
            command: None,
            output: Some(output),
            findings,
            decisions_needed: Vec::new(),
            attachments: Vec::new(),
        },
    };
    if !wanted.contains(&count) {
        return Some(check(
            format!("The plan wrote {count} acceptance checks before implementation"),
            CheckOutcome::Failed(ran(
                &step.id,
                written.join("\n"),
                vec![format!(
                    "The plan wrote {count} acceptance checks where the {} tier asks for {} to {}",
                    tier.name(),
                    wanted.start(),
                    wanted.end()
                )],
            )),
        ));
    }
    let Some((review_step, review)) = review else {
        return Some(check(
            format!(
                "The plan wrote {count} acceptance checks, and no independent review has answered them yet"
            ),
            CheckOutcome::NotRun,
        ));
    };
    let answer = |written: &str| {
        review
            .acceptance
            .iter()
            .find(|answer| answer.check.trim() == written)
    };
    let unanswered: Vec<&String> = written
        .iter()
        .filter(|written| {
            answer(written).is_none_or(|answer| answer.met && answer.evidence.trim().is_empty())
        })
        .collect();
    if !unanswered.is_empty() {
        return Some(check(
            format!(
                "The review left {} of the {count} acceptance checks without an answer and what it rests on",
                unanswered.len()
            ),
            CheckOutcome::NotRun,
        ));
    }
    let unmet: Vec<String> = written
        .iter()
        .filter(|written| answer(written).is_some_and(|answer| !answer.met))
        .map(|written| format!("Not met: {written}"))
        .collect();
    let output = written
        .iter()
        .filter_map(|written| answer(written))
        .map(|answer| format!("{}: {}", answer.check.trim(), answer.evidence.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    Some(check(
        format!(
            "The plan wrote {count} acceptance checks before implementation, and the independent review answered each"
        ),
        if unmet.is_empty() {
            CheckOutcome::Passed(ran(&review_step.id, output, Vec::new()))
        } else {
            CheckOutcome::Failed(ran(&review_step.id, output, unmet))
        },
    ))
}

fn latest_review(steps: &[TaskStepRecord]) -> Option<(&TaskStepRecord, TaskReview)> {
    let last_verify = steps
        .iter()
        .rposition(|step| step.kind == TaskStepKind::Verify)?;
    steps[last_verify..]
        .iter()
        .rfind(|step| step.kind == TaskStepKind::Review && step.state == TaskStepState::Completed)
        .and_then(|step| Some((step, parse_review(step.summary.as_deref()?).ok()?)))
}

fn derived_gate_check(step: &TaskStepRecord, gates: &BTreeMap<String, GateRecord>) -> QuestCheck {
    let id = CheckSource::Gate(step.gate_id.as_deref().unwrap_or(&step.id)).id();
    let not_run = |summary: String| QuestCheck {
        id: id.clone(),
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
            decisions_needed: Vec::new(),
            attachments: Vec::new(),
        },
    };
    let outcome = match gate.status.as_str() {
        "passed" => CheckOutcome::Passed(ran),
        "failed" | "product_unavailable" => CheckOutcome::Failed(ran),
        status => return not_run(format!("Verification is {status}")),
    };
    QuestCheck {
        id: id.clone(),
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
            let gate_check = CheckSource::Gate(verify.gate_id.as_deref()?).id();
            written
                .get(&verify.id)?
                .iter()
                .find(|check| check.id == gate_check)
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
    let review = match review {
        Some(_) if step.kind == TaskStepKind::ProductTest => {
            Err("The product test has no validated run receipt".into())
        }
        Some(review)
            if review
                .attachments
                .iter()
                .any(|attachment| attachment.picture.is_some()) =>
        {
            Err("The review picture has no validated provenance".into())
        }
        review => Ok(review),
    };
    verified_review_check(step, receipt, commit, review)
}

pub(crate) fn verified_review_check(
    step: &TaskStepRecord,
    receipt: Option<String>,
    commit: Option<String>,
    review: Result<Option<TaskReview>, String>,
) -> QuestCheck {
    let is_finished = step.state == TaskStepState::Completed;
    let check = |summary: String, outcome: CheckOutcome| QuestCheck {
        id: CheckSource::Review(step.kind).id(),
        name: step.kind.name().into(),
        summary: Some(summary),
        ran_by: RanBy::Goblin {
            step_id: step.id.clone(),
        },
        outcome,
    };
    match (review, receipt) {
        (Err(reason), Some(receipt_id)) => check(
            reason.clone(),
            CheckOutcome::Failed(Ran {
                commit,
                evidence: Evidence {
                    receipt_id,
                    command: None,
                    output: None,
                    findings: vec![reason],
                    decisions_needed: Vec::new(),
                    attachments: Vec::new(),
                },
            }),
        ),
        (Ok(Some(review)), Some(_))
            if step.kind == TaskStepKind::ProductTest
                && review.verdict == ReviewVerdict::Approved
                && review.attachments.is_empty() =>
        {
            check(
                "The product test passed without attachments, so it counts as not run".into(),
                CheckOutcome::NotRun,
            )
        }
        (Ok(Some(review)), Some(receipt_id)) => {
            let ran = Ran {
                commit,
                evidence: Evidence {
                    receipt_id,
                    command: None,
                    output: None,
                    findings: review.findings,
                    decisions_needed: Vec::new(),
                    attachments: review
                        .attachments
                        .into_iter()
                        .map(|attachment| match attachment.picture {
                            Some(picture) => AttachmentDigest {
                                name: attachment.name,
                                sha256: picture,
                                is_picture: true,
                            },
                            None => AttachmentDigest {
                                name: attachment.name,
                                sha256: hex::encode(Sha256::digest(
                                    attachment.text.unwrap_or_default().as_bytes(),
                                )),
                                is_picture: false,
                            },
                        })
                        .collect(),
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
    tier: Option<CheckingTier>,
    skipped: &[SkippedStage],
    steps: &[TaskStepRecord],
    written: &BTreeMap<String, Vec<QuestCheck>>,
    gates: &BTreeMap<String, GateRecord>,
    landing: Option<&Landing>,
) -> QuestChecks {
    let review = latest_review(steps);
    let last_verify = steps
        .iter()
        .rposition(|step| step.kind == TaskStepKind::Verify);
    let tier_ids: Vec<String> = TIER_CHECKS
        .iter()
        .map(|(_, id, _)| CheckSource::Tier(id).id())
        .collect();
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
                TaskStepKind::Verify => {
                    let mut checks: Vec<QuestCheck> = written
                        .get(&step.id)
                        .cloned()
                        .unwrap_or_else(|| vec![derived_gate_check(step, gates)])
                        .into_iter()
                        .filter(|check| !tier_ids.contains(&check.id))
                        .collect();
                    if let (Some(tier), Some(last)) = (tier, last_verify)
                        && last == index
                    {
                        checks.extend(landing_checks(tier, landing));
                    }
                    checks
                }
                kind if kind.is_review() => written
                    .get(&step.id)
                    .cloned()
                    .unwrap_or_else(|| vec![review_check(&steps[..index], step, written)]),
                TaskStepKind::Plan => tier
                    .and_then(|tier| {
                        acceptance_check(
                            tier,
                            step,
                            review.as_ref().map(|(step, review)| (*step, review)),
                        )
                    })
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            },
        })
        .collect();
    QuestChecks {
        tier,
        tier_note: tier
            .is_none()
            .then(|| "This task was created before checking tiers, so no tier was recorded".into()),
        skipped: skipped.to_vec(),
        acceptance_checks: steps
            .iter()
            .find(|step| step.kind == TaskStepKind::Plan && step.state == TaskStepState::Completed)
            .and_then(|step| step.summary.as_deref())
            .and_then(acceptance_checks)
            .unwrap_or_default(),
        stages,
    }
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
            let checks = landing_checks(tier, None);
            let expected = checking::stages(tier)
                .iter()
                .filter(|stage| {
                    !matches!(
                        stage,
                        CheckStage::ProjectChecks
                            | CheckStage::AcceptanceFirst
                            | CheckStage::IndependentReview
                            | CheckStage::ProductTest
                            | CheckStage::SecurityReview
                            | CheckStage::AdversarialTest
                    )
                })
                .count();
            assert_eq!(checks.len(), expected, "{tier:?}");
            assert!(
                checks
                    .iter()
                    .all(|check| check.outcome == CheckOutcome::NotRun && check.summary.is_some())
            );
            assert_eq!(
                checking::acceptance_checks_wanted(tier).is_some(),
                checking::stages(tier).contains(&CheckStage::AcceptanceFirst),
                "{tier:?}"
            );
        }
        assert!(landing_checks(CheckingTier::Mechanical, None).is_empty());
        assert!(landing_checks(CheckingTier::Standard, None).is_empty());
        assert_eq!(
            landing_checks(CheckingTier::Critical, None)
                .iter()
                .map(|check| check.id.as_str())
                .collect::<Vec<_>>(),
            ["tier:merge-train", "tier:owner-approval"]
        );
    }

    fn completed_plan(text: &str) -> TaskStepRecord {
        TaskStepRecord {
            summary: Some(text.into()),
            ..step("plan", TaskStepKind::Plan, TaskStepState::Completed)
        }
    }

    #[test]
    fn acceptance_checks_are_read_from_the_last_heading_of_the_plan_as_a_list() {
        let cases: [(&str, Option<&[&str]>); 8] = [
            ("Change the parser.", None),
            ("Acceptance checks:\n\nNone yet.", None),
            (
                "Plan.\n\n## Acceptance checks\n- empty input answers 400\n* a long input is cut\n3. the log names the file\nLater prose.\n- not a check",
                Some(&[
                    "empty input answers 400",
                    "a long input is cut",
                    "the log names the file",
                ]),
            ),
            (
                "**Acceptance checks:**\n1) one\n2) two",
                Some(&["one", "two"]),
            ),
            (
                "Acceptance checks:\n- draft\nAcceptance checks:\n- final",
                Some(&["final"]),
            ),
            ("Acceptance checks:\n-tight\n- loose", None),
            ("Acceptance checks:\n-   \n- real", None),
            (
                "ACCEPTANCE   CHECKS\n\n- spaced\n\n- apart",
                Some(&["spaced", "apart"]),
            ),
        ];
        for (plan, expected) in cases {
            let found = acceptance_checks(plan);

            assert_eq!(
                found,
                expected.map(|checks| checks.iter().map(|check| (*check).to_owned()).collect()),
                "{plan:?}"
            );
        }
    }

    #[test]
    fn the_acceptance_check_on_the_plan_counts_what_the_tier_asks_for() {
        let listed = |count: usize| {
            let lines: Vec<String> = (0..count).map(|n| format!("- check {n}")).collect();
            format!("Plan.\nAcceptance checks:\n{}", lines.join("\n"))
        };
        let cases = [
            (CheckingTier::Standard, 2, "failed"),
            (CheckingTier::Standard, 3, "passed"),
            (CheckingTier::Standard, 5, "passed"),
            (CheckingTier::Standard, 6, "failed"),
            (CheckingTier::Deep, 2, "failed"),
            (CheckingTier::Deep, 12, "passed"),
            (
                CheckingTier::Critical,
                checking::MAX_ACCEPTANCE_CHECKS,
                "passed",
            ),
            (
                CheckingTier::Critical,
                checking::MAX_ACCEPTANCE_CHECKS + 5,
                "failed",
            ),
        ];
        for (tier, count, result) in cases {
            let answers: Vec<String> = (0..count).map(|n| format!("check {n}")).collect();
            let review = answered(&answers, &[]);
            let check = acceptance_check(
                tier,
                &completed_plan(&listed(count)),
                Some((&review_step(), &review)),
            )
            .unwrap();

            let value = serde_json::to_value(&check).unwrap();
            assert_eq!(value["result"], result, "{tier:?} {count}: {value}");
            assert_eq!(value["id"], "tier:acceptance-first");
            assert_eq!(value["ran_by"]["step_id"], "plan");
        }
        assert!(
            acceptance_check(CheckingTier::Mechanical, &completed_plan(&listed(4)), None).is_none()
        );
        for (plan, summary) in [
            (
                step("plan", TaskStepKind::Plan, TaskStepState::Running),
                "The plan has not finished",
            ),
            (
                completed_plan("Just do it."),
                "The plan wrote no acceptance checks",
            ),
        ] {
            let check = acceptance_check(CheckingTier::Standard, &plan, None).unwrap();
            assert_eq!(check.outcome, CheckOutcome::NotRun);
            assert_eq!(check.summary.as_deref(), Some(summary));
        }
    }

    fn review_step() -> TaskStepRecord {
        step("review", TaskStepKind::Review, TaskStepState::Completed)
    }

    fn answered(met: &[String], unmet: &[String]) -> TaskReview {
        let answer = |check: &String, is_met: bool| crate::tasks::AcceptanceAnswer {
            check: check.clone(),
            met: is_met,
            evidence: format!("read for {check}"),
        };
        TaskReview {
            verdict: if unmet.is_empty() {
                ReviewVerdict::Approved
            } else {
                ReviewVerdict::ChangesRequested
            },
            summary: "Reviewed.".into(),
            findings: unmet.iter().map(|check| format!("{check} fails")).collect(),
            attachments: Vec::new(),
            acceptance: met
                .iter()
                .map(|check| answer(check, true))
                .chain(unmet.iter().map(|check| answer(check, false)))
                .collect(),
        }
    }

    #[test]
    fn the_acceptance_check_passes_only_when_the_review_answers_each_with_evidence() {
        let plan = completed_plan("Plan.\nAcceptance checks:\n- one\n- two\n- three");
        let checks = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        let cases = [
            (None, "not_run"),
            (Some(answered(&checks(&["one", "two"]), &[])), "not_run"),
            (
                Some(answered(&checks(&["one", "two"]), &checks(&["three"]))),
                "failed",
            ),
            (
                Some(answered(&checks(&["three", "two", "one", "four"]), &[])),
                "passed",
            ),
        ];
        let step = review_step();
        for (review, result) in cases {
            let check = acceptance_check(
                CheckingTier::Standard,
                &plan,
                review.as_ref().map(|review| (&step, review)),
            )
            .unwrap();

            let value = serde_json::to_value(&check).unwrap();
            assert_eq!(value["result"], result, "{value}");
            if result == "passed" {
                assert_eq!(value["evidence"]["receipt_id"], "review");
                assert_eq!(
                    value["evidence"]["output"],
                    "one: read for one\ntwo: read for two\nthree: read for three"
                );
            }
        }
    }

    #[test]
    fn check_ids_are_namespaced_so_a_rule_can_never_take_a_gates_id() {
        let ids = [
            CheckSource::Gate("same").id(),
            CheckSource::Rule("same").id(),
            CheckSource::Engine("same").id(),
            CheckSource::Tier("same").id(),
            CheckSource::Review(TaskStepKind::Review).id(),
            CheckSource::Review(TaskStepKind::ProductTest).id(),
            CheckSource::Review(TaskStepKind::SecurityReview).id(),
            CheckSource::Review(TaskStepKind::AdversarialTest).id(),
        ];
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
        assert_eq!(ids[4], "review:independent-review");
    }

    #[test]
    fn a_check_serializes_with_its_result_beside_its_fields_and_reads_back() {
        let passed = QuestCheck {
            id: "rule:rule".into(),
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
                    decisions_needed: Vec::new(),
                    attachments: Vec::new(),
                },
            }),
        };
        let value = serde_json::to_value(&passed).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"id":"rule:rule","name":"Rule","summary":"Fine","ran_by":{"kind":"goblin","step_id":"review"},"result":"passed","commit":"abc1234","evidence":{"receipt_id":"gate","findings":["note"]}})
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
            serde_json::json!({"id":"rule:rule","name":"Rule","ran_by":{"kind":"engine"},"result":"not_run"})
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
            Some(CheckingTier::Standard),
            &[],
            &steps,
            &BTreeMap::new(),
            &BTreeMap::new(),
            None,
        );
        assert_eq!(report.stages.len(), 3);
        assert!(report.tier_note.is_none());
        assert!(report.stages[0].depends_on.is_empty());
        assert_eq!(report.stages[1].depends_on, ["plan"]);
        assert_eq!(report.stages[2].depends_on, ["verify"]);
        assert_eq!(report.stages[1].checks[0].outcome, CheckOutcome::NotRun);
        assert_eq!(report.stages[1].checks[0].id, "gate:verify-gate");
        assert_eq!(report.stages[2].checks[0].outcome, CheckOutcome::NotRun);
        assert_eq!(
            report.stages[2].checks[0].summary.as_deref(),
            Some("The review has not finished")
        );
    }

    #[test]
    fn a_task_without_a_recorded_tier_answers_and_says_so() {
        let report = report(None, &[], &[], &BTreeMap::new(), &BTreeMap::new(), None);
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["tier"], serde_json::Value::Null);
        assert!(
            value["tier_note"]
                .as_str()
                .unwrap()
                .contains("no tier was recorded")
        );
    }

    #[tokio::test]
    async fn rows_are_kept_per_receipt_so_an_earlier_result_survives() {
        let directory = tempfile::tempdir().unwrap();
        let store = CheckStore::open(StateStore::open(directory.path().join("state")).unwrap())
            .await
            .unwrap();
        let check = |id: &str| QuestCheck {
            id: id.into(),
            name: "Check".into(),
            summary: None,
            ran_by: RanBy::Engine,
            outcome: CheckOutcome::NotRun,
        };
        store
            .write("task", "verify", "z-first", &[check("gate:z-first")])
            .await
            .unwrap();
        store
            .write("task", "verify", "a-later", &[check("gate:a-later")])
            .await
            .unwrap();
        store
            .write(
                "task",
                "verify",
                "a-later",
                &[check("gate:a-later"), check("rule:a")],
            )
            .await
            .unwrap();

        let written = store.read("task").await.unwrap();

        assert_eq!(
            written["verify"]
                .iter()
                .map(|check| check.id.as_str())
                .collect::<Vec<_>>(),
            ["gate:z-first", "gate:a-later", "rule:a"]
        );
    }
}
