//! Owner-authorized portfolio DAGs over the existing TaskService. A claim is
//! durable before dispatch, and its task is created under the claim's own ID.
//! No provider credentials, remote execution, or independent process launcher.
use crate::{
    decided_by::{self, Client, Decision},
    harness::{ChatService, TurnRequest},
    overlap::{Admission, Assignment, AssignmentChoice, Claim, MAX_CLAIMS, parse_claims},
    projects::validate_id,
    state::{Result, Schema, StateError, StateStore, now_ms},
    tasks::{FIRST_STAGE, FOLLOW_UP_STAGE, TaskState, TaskStepKind},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub(crate) const SCHEMA: Schema = Schema {
    module: "portfolio_queue",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS portfolio_plans_v1(id TEXT PRIMARY KEY,body TEXT NOT NULL CHECK(json_valid(body)));
                CREATE TABLE IF NOT EXISTS portfolio_proposals_v1(id TEXT PRIMARY KEY,body TEXT NOT NULL CHECK(json_valid(body)));
                CREATE TABLE IF NOT EXISTS portfolio_proposal_resolutions_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,proposal_id TEXT NOT NULL UNIQUE REFERENCES portfolio_proposals_v1(id),decision TEXT NOT NULL CHECK(decision IN ('approved','declined')),note TEXT,resolved_at_ms INTEGER NOT NULL);
                CREATE INDEX IF NOT EXISTS portfolio_open_plans_v1 ON portfolio_plans_v1(id) WHERE json_extract(body,'$.record.finished_at_ms') IS NULL;
                CREATE INDEX IF NOT EXISTS portfolio_finished_plans_v1 ON portfolio_plans_v1(json_extract(body,'$.record.finished_at_ms')) WHERE json_extract(body,'$.record.finished_at_ms') IS NOT NULL;
                CREATE TABLE IF NOT EXISTS portfolio_stalls_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,plan_id TEXT NOT NULL,node_id TEXT NOT NULL,project_id TEXT NOT NULL,title TEXT NOT NULL,reason TEXT NOT NULL,created_at_ms INTEGER NOT NULL);",
        "CREATE TABLE IF NOT EXISTS portfolio_proposal_revisions_v1(proposal_id TEXT NOT NULL REFERENCES portfolio_proposals_v1(id),revision INTEGER NOT NULL CHECK(revision>=1),operation_id TEXT NOT NULL,digest TEXT NOT NULL,created_at_ms INTEGER NOT NULL,PRIMARY KEY(proposal_id,revision),UNIQUE(proposal_id,operation_id));",
    ],
};

const MAX_OPEN_PLANS: usize = 64;
const MAX_PENDING_PROPOSALS: usize = 64;
const MAX_LISTED_HISTORY: usize = 64;
const MAX_PROPOSAL_BYTES: usize = 64 * 1024;
const MAX_DECLINE_NOTE_BYTES: usize = 512;
pub(crate) const MAX_NODES: usize = 32;
const MAX_RUNS: u32 = 16;
const MAX_QUESTIONS: usize = 8;
const MAX_QUESTION_BYTES: usize = 300;
const MAX_OPTION_LABEL_BYTES: usize = 120;
const OPTIONS_PER_QUESTION: std::ops::RangeInclusive<usize> = 2..=8;
const MAX_PLAN_NOTES: usize = 16;
const MAX_NOTE_BYTES: usize = 2048;
const MAX_QUOTE_BYTES: usize = 512;
const STAGES_COMPONENT: &str = "stages";
const CHANGED_SINCE_SHOWN: &str = "the plan changed since it was shown; read it again";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlanSpec {
    pub id: String,
    pub title: String,
    pub max_active: usize,
    pub nodes: Vec<NodeSpec>,
    #[serde(default)]
    pub not_before_ms: Option<i64>,
    #[serde(default)]
    pub deadline_ms: Option<i64>,
    #[serde(default)]
    pub repeat: Option<Repeat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<PlanQuestion>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlanQuestion {
    pub id: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    pub node_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviseRequest {
    pub operation_id: String,
    pub revision: u32,
    pub notes: Vec<PlanNote>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanNote {
    pub anchor: NoteAnchor,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NoteAnchor {
    Phrase {
        component_id: String,
        start: u32,
        end: u32,
        quote: String,
    },
    Part {
        component_id: String,
        part_id: String,
    },
    Point {
        component_id: String,
        x: f64,
        y: f64,
    },
    Question {
        question_id: String,
        option_id: String,
    },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct RevisedProposal {
    pub id: String,
    #[serde(flatten)]
    pub status: ProposalStatus,
    pub revision: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NodeSpec {
    pub id: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub priority: i32,
    /// TaskRequest without its id. The application validates the typed request
    /// at submission and routes it again at dispatch using current policy.
    pub task: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignment: Option<Assignment>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    pub runs: u32,
    pub interval_seconds: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Pending,
    Dispatching,
    Linked,
    Uncertain,
    Stopped,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct NodeRecord {
    pub id: String,
    pub task_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    pub project_id: String,
    pub title: String,
    pub priority: i32,
    pub depends_on: Vec<String>,
    pub phase: Phase,
    pub task_state: Option<TaskState>,
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_stage: Option<TaskStepKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignment: Option<Assignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RunRecord {
    pub number: u32,
    pub due_at_ms: i64,
    pub completed_at_ms: Option<i64>,
    pub nodes: Vec<NodeRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PlanRecord {
    pub id: String,
    pub title: String,
    pub max_active: usize,
    pub deadline_ms: Option<i64>,
    pub total_runs: u32,
    pub stopped: bool,
    #[serde(default)]
    pub finished_at_ms: Option<i64>,
    pub runs: Vec<RunRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredPlan {
    spec: PlanSpec,
    record: PlanRecord,
}

#[derive(Debug)]
pub struct Dispatch {
    pub plan_id: String,
    pub task_id: String,
    pub follows: Option<String>,
    pub task: Value,
    pub after: Vec<Predecessor>,
    pub base: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Predecessor {
    pub stage: String,
    pub task_id: String,
    pub verified_head: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageStart {
    Heads {
        heads: BTreeMap<String, String>,
        base: String,
    },
    Refused {
        heads: BTreeMap<String, String>,
        reason: String,
    },
}

#[derive(Debug)]
pub struct Tracked {
    pub task_id: String,
    pub follows: Option<String>,
}

#[derive(Debug, Default)]
pub struct Observed {
    pub tasks: BTreeMap<String, TaskState>,
    pub follow_ups: BTreeSet<String>,
    pub session_limit: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GraphChoice {
    pub catalog_revision: String,
    pub playbook_id: Option<String>,
    pub reason: String,
}

/// A CEO-authored graph is a proposal only. Its immutable task templates do
/// not create reservations, grant credentials, or authorize execution.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PlanProposal {
    pub id: String,
    pub chat_id: String,
    pub created_at_ms: i64,
    pub spec: PlanSpec,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choice: Option<GraphChoice>,
    pub revision: u32,
    #[serde(flatten)]
    pub status: ProposalStatus,
    pub decided_by: Option<Client>,
}

fn first_revision() -> u32 {
    1
}

#[derive(Serialize, Deserialize)]
struct StoredProposal {
    id: String,
    chat_id: String,
    created_at_ms: i64,
    spec: PlanSpec,
    choice: Option<GraphChoice>,
    #[serde(default = "first_revision")]
    revision: u32,
}

/// The owner's answer to a proposal; approved and declined never change afterwards.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ProposalStatus {
    Pending,
    Revising,
    Approved {
        resolved_at_ms: i64,
    },
    Declined {
        resolved_at_ms: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProposalDecision {
    Approve,
    Decline { note: Option<String> },
}

#[derive(Clone, Debug, Serialize)]
pub struct ProposalOutcome {
    pub proposal: PlanProposal,
    /// The submitted plan of an approved proposal.
    pub plan: Option<PlanRecord>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProposalSummary {
    pub id: String,
    pub chat_id: String,
    pub created_at_ms: i64,
    pub plan_id: String,
    pub title: String,
    pub node_count: usize,
    pub project_ids: BTreeSet<String>,
    pub revision: u32,
    #[serde(flatten)]
    pub status: ProposalStatus,
    pub decided_by: Option<Client>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WaitingNode {
    pub plan_id: String,
    pub node_id: String,
    pub project_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    pub reason: Option<String>,
}

pub struct PortfolioQueue(StateStore);

fn invalid(message: &str) -> StateError {
    StateError::InvalidInput(message.into())
}

fn active(state: TaskState) -> bool {
    matches!(
        state,
        TaskState::Preparing
            | TaskState::Planning
            | TaskState::Implementing
            | TaskState::Verifying
            | TaskState::Repairing
            | TaskState::Reviewing
            | TaskState::Cancelling
    )
}

fn validate(spec: &PlanSpec) -> Result<()> {
    validate_id(&spec.id).map_err(|_| invalid("invalid plan ID"))?;
    if spec.title.trim().is_empty()
        || spec.title.len() > 128
        || spec.title.contains('\0')
        || spec.max_active == 0
        || spec.max_active > MAX_NODES
        || spec.nodes.is_empty()
        || spec.nodes.len() > MAX_NODES
        || spec.not_before_ms.is_some_and(|time| time < 0)
        || spec
            .deadline_ms
            .is_some_and(|time| time < 0 || time <= spec.not_before_ms.unwrap_or(0))
        || spec.repeat.as_ref().is_some_and(|r| {
            r.runs < 2 || r.runs > MAX_RUNS || !(60..=31_536_000).contains(&r.interval_seconds)
        })
        || spec.nodes.len() * spec.repeat.as_ref().map_or(1, |r| r.runs as usize) > 256
        || serde_json::to_vec(spec)?.len() > 512 * 1024
    {
        return Err(invalid(
            "invalid portfolio plan limits, timing, or recurrence",
        ));
    }
    let ids: BTreeSet<_> = spec.nodes.iter().map(|node| node.id.as_str()).collect();
    if ids.len() != spec.nodes.len() {
        return Err(invalid("duplicate portfolio node ID"));
    }
    for node in &spec.nodes {
        validate_id(&node.id).map_err(|_| invalid("invalid node ID"))?;
        if let Some(held) = &node.follows
            && (validate_id(held).is_err()
                || spec.repeat.is_some()
                || node.task.as_object().is_none_or(|task| {
                    task.len() != 3
                        || task
                            .get("instruction")
                            .and_then(Value::as_str)
                            .is_none_or(|text| text.trim().is_empty())
                }))
        {
            return Err(invalid(
                "a follow-up names one existing task, carries only project_id, title and instruction, and cannot repeat",
            ));
        }
        if !(-1000..=1000).contains(&node.priority)
            || node
                .task
                .as_object()
                .is_none_or(|task| task.contains_key("id"))
            || node.task["project_id"]
                .as_str()
                .is_none_or(|id| validate_id(id).is_err())
            || node.task["title"]
                .as_str()
                .is_none_or(|title| title.trim().is_empty() || title.len() > 128)
            || node.depends_on.len() > MAX_NODES
            || node.depends_on.iter().collect::<BTreeSet<_>>().len() != node.depends_on.len()
            || node
                .depends_on
                .iter()
                .any(|id| id == &node.id || !ids.contains(id.as_str()))
        {
            return Err(invalid(
                "invalid portfolio node, task template, or dependency",
            ));
        }
        if let Some(assignment) = &node.assignment {
            crate::overlap::validate_assignment(assignment, node.follows.as_deref())
                .map_err(invalid)?;
        }
        if let Some(touches) = node.task.get("touches")
            && touches.as_array().is_none_or(|touches| {
                touches.len() > MAX_CLAIMS
                    || touches.iter().any(|touch| {
                        touch
                            .as_str()
                            .is_none_or(|touch| crate::rules::validate_claim(touch).is_err())
                    })
            })
        {
            return Err(invalid(
                "a node's touches lists at most 32 folders, files or feature:<name> claims",
            ));
        }
    }
    validate_questions(&spec.questions, &ids)?;
    let mut resolved = BTreeSet::new();
    loop {
        let before = resolved.len();
        for node in &spec.nodes {
            if node
                .depends_on
                .iter()
                .all(|id| resolved.contains(id.as_str()))
            {
                resolved.insert(node.id.as_str());
            }
        }
        if resolved.len() == ids.len() {
            break;
        }
        if resolved.len() == before {
            return Err(invalid("portfolio dependency cycle"));
        }
    }
    Ok(())
}

fn is_short_text(text: &str, max_bytes: usize) -> bool {
    !text.trim().is_empty() && text.len() <= max_bytes && !text.contains('\0')
}

fn validate_questions(questions: &[PlanQuestion], node_ids: &BTreeSet<&str>) -> Result<()> {
    let question_ids: BTreeSet<_> = questions.iter().map(|q| q.id.as_str()).collect();
    if questions.len() > MAX_QUESTIONS || question_ids.len() != questions.len() {
        return Err(invalid(
            "a plan asks at most 8 questions, each with its own id",
        ));
    }
    for question in questions {
        let option_ids: BTreeSet<_> = question.options.iter().map(|o| o.id.as_str()).collect();
        if validate_id(&question.id).is_err()
            || !is_short_text(&question.question, MAX_QUESTION_BYTES)
            || !node_ids.contains(question.node_id.as_str())
            || !OPTIONS_PER_QUESTION.contains(&question.options.len())
            || option_ids.len() != question.options.len()
            || question.options.iter().any(|option| {
                validate_id(&option.id).is_err()
                    || !is_short_text(&option.label, MAX_OPTION_LABEL_BYTES)
            })
            || question
                .recommended
                .as_deref()
                .is_some_and(|recommended| !option_ids.contains(recommended))
        {
            return Err(invalid(
                "a plan question has 1 to 300 bytes of text, names a node of the plan, and offers 2 to 8 options of 1 to 120 bytes with their own ids; a recommendation is one of them",
            ));
        }
    }
    Ok(())
}

fn new_run(spec: &PlanSpec, number: u32, due_at_ms: i64) -> RunRecord {
    RunRecord {
        number,
        due_at_ms,
        completed_at_ms: None,
        nodes: spec
            .nodes
            .iter()
            .map(|node| NodeRecord {
                id: node.id.clone(),
                task_id: format!("portfolio-{}", Uuid::new_v4().simple()),
                follows: node.follows.clone(),
                project_id: node.task["project_id"].as_str().unwrap().into(),
                title: node.task["title"].as_str().unwrap().into(),
                priority: node.priority,
                depends_on: node.depends_on.clone(),
                phase: Phase::Pending,
                task_state: None,
                reason: None,
                first_stage: Some(if node.follows.is_some() {
                    FOLLOW_UP_STAGE
                } else {
                    FIRST_STAGE
                }),
                assignment: node.assignment.clone(),
                waits_for: None,
                verified_head: None,
                base: None,
            })
            .collect(),
    }
}

fn claims_of(task: &Value) -> Vec<Claim> {
    let touches: Vec<String> = task["touches"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    parse_claims(&touches)
}

fn queued_behind(node: &NodeRecord, tasks: &BTreeMap<String, TaskState>) -> Option<String> {
    let assignment = node
        .assignment
        .as_ref()
        .filter(|assignment| assignment.choice == AssignmentChoice::Queue)?;
    let behind = assignment.behind.as_ref()?;
    tasks
        .get(behind)
        .is_some_and(|state| active(*state))
        .then(|| behind.clone())
}

const HELD_BY_A_QUESTION: &str = "waiting for an answer to the question its goblin asked the owner";

fn held_by_questions(db: &Connection) -> Result<BTreeSet<String>> {
    Ok(db
        .prepare(
            "SELECT DISTINCT w.task_id FROM owner_questions q INDEXED BY owner_questions_open_v1
             JOIN ceo_wake_worker_questions_v1 w ON w.project_id=q.project_id AND w.question_id=q.id
             JOIN autonomous_tasks_v1 t ON t.id=w.task_id
             WHERE q.answer IS NULL
               AND w.stage_count=json_array_length(t.stored,'$.record.steps')
               AND json_extract(t.stored,'$.record.state')<>'cancelling'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

const OPEN: &str = "json_extract(body,'$.record.finished_at_ms') IS NULL";

fn open_plans(db: &Connection) -> Result<Vec<StoredPlan>> {
    let mut stmt = db.prepare(&format!(
        "SELECT body FROM portfolio_plans_v1 WHERE {OPEN} ORDER BY id"
    ))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
}

fn is_finished(record: &PlanRecord) -> bool {
    record
        .runs
        .iter()
        .flat_map(|run| &run.nodes)
        .all(|node| match node.phase {
            Phase::Stopped => true,
            Phase::Pending | Phase::Dispatching => false,
            Phase::Uncertain => record.stopped,
            Phase::Linked => match node.task_state {
                Some(TaskState::Ready | TaskState::Cancelled) => true,
                Some(state) => record.stopped && !active(state),
                None => false,
            },
        })
}

fn load(db: &Connection, id: &str) -> Result<Option<StoredPlan>> {
    let body: Option<String> = db
        .query_row(
            "SELECT body FROM portfolio_plans_v1 WHERE id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(body.as_deref().map(serde_json::from_str).transpose()?)
}

fn save(db: &Connection, plan: &StoredPlan) -> Result<()> {
    db.execute("INSERT INTO portfolio_plans_v1(id,body) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
        params![plan.spec.id, serde_json::to_string(plan)?])?;
    Ok(())
}

fn tracked_nodes(plans: &[StoredPlan]) -> Vec<Tracked> {
    plans
        .iter()
        .flat_map(|plan| &plan.record.runs)
        .flat_map(|run| &run.nodes)
        .filter(|node| match node.phase {
            Phase::Stopped => false,
            Phase::Pending => node.follows.is_some(),
            Phase::Dispatching | Phase::Linked | Phase::Uncertain => true,
        })
        .map(|node| Tracked {
            task_id: node.task_id.clone(),
            follows: node.follows.clone(),
        })
        .collect()
}

fn why_a_follow_up_cannot_run(held: Option<&TaskState>) -> Option<&'static str> {
    match held {
        None => Some("the task it follows up no longer exists; propose new work instead"),
        Some(TaskState::Cancelled) => {
            Some("the task it follows up was cancelled; propose new work instead")
        }
        Some(TaskState::NeedsAttention) => Some(
            "the task it follows up needs attention; propose the follow-up again once it is ready",
        ),
        Some(TaskState::Uncertain) => {
            Some("the task it follows up is uncertain; inspect it before proposing new work")
        }
        Some(_) => None,
    }
}

fn record_stall(db: &Connection, now: i64, plan_id: &str, node: &NodeRecord) -> Result<()> {
    db.execute(
        "INSERT INTO portfolio_stalls_v1(plan_id,node_id,project_id,title,reason,created_at_ms) VALUES(?1,?2,?3,?4,?5,?6)",
        params![plan_id, node.id, node.project_id, node.title, node.reason, now],
    )?;
    Ok(())
}

/// The one admission path for a plan, shared by a direct owner submission and
/// an approved proposal. The caller owns the transaction.
fn submit_plan(db: &Connection, now: i64, spec: PlanSpec) -> Result<PlanRecord> {
    validate(&spec)?;
    if let Some(existing) = load(db, &spec.id)? {
        if existing.spec != spec {
            return Err(invalid("plan ID already describes different work"));
        }
        return Ok(existing.record);
    }
    let open: i64 = db.query_row(
        &format!("SELECT count(*) FROM portfolio_plans_v1 WHERE {OPEN}"),
        [],
        |r| r.get(0),
    )?;
    if open >= MAX_OPEN_PLANS as i64 {
        return Err(invalid(
            "too many portfolio plans are still open; stop one or let one finish",
        ));
    }
    if spec.deadline_ms.is_some_and(|deadline| deadline <= now) {
        return Err(invalid("portfolio deadline has already passed"));
    }
    let record = PlanRecord {
        id: spec.id.clone(),
        title: spec.title.clone(),
        max_active: spec.max_active,
        deadline_ms: spec.deadline_ms,
        total_runs: spec.repeat.as_ref().map_or(1, |r| r.runs),
        stopped: false,
        finished_at_ms: None,
        runs: vec![new_run(&spec, 1, spec.not_before_ms.unwrap_or(now))],
    };
    save(
        db,
        &StoredPlan {
            spec,
            record: record.clone(),
        },
    )?;
    Ok(record)
}

const NOTED_REVISION: &str =
    "(SELECT max(v.revision) FROM portfolio_proposal_revisions_v1 v WHERE v.proposal_id=p.id)";

fn read_proposal(db: &Connection, row: &rusqlite::Row<'_>) -> Result<PlanProposal> {
    let stored: StoredProposal = serde_json::from_str(&row.get::<_, String>(0)?)?;
    let decision: Option<String> = row.get(1)?;
    let noted_revision: Option<u32> = row.get(4)?;
    let status = match (decision.as_deref(), row.get::<_, Option<i64>>(3)?) {
        (None, None) if noted_revision == Some(stored.revision) => ProposalStatus::Revising,
        (None, None) => ProposalStatus::Pending,
        (Some("approved"), Some(resolved_at_ms)) => ProposalStatus::Approved { resolved_at_ms },
        (Some("declined"), Some(resolved_at_ms)) => ProposalStatus::Declined {
            resolved_at_ms,
            note: row.get(2)?,
        },
        _ => return Err(invalid("stored proposal resolution is invalid")),
    };
    let decided_by = decided_by::read(db, Decision::Proposal, &[&stored.id])?;
    Ok(PlanProposal {
        id: stored.id,
        chat_id: stored.chat_id,
        created_at_ms: stored.created_at_ms,
        spec: stored.spec,
        choice: stored.choice,
        revision: stored.revision,
        status,
        decided_by,
    })
}

pub(crate) fn load_proposal(db: &Connection, id: &str) -> Result<Option<PlanProposal>> {
    let mut statement = db.prepare(&format!(
        "SELECT p.body,r.decision,r.note,r.resolved_at_ms,{NOTED_REVISION} FROM portfolio_proposals_v1 p LEFT JOIN portfolio_proposal_resolutions_v1 r ON r.proposal_id=p.id WHERE p.id=?1"
    ))?;
    let mut rows = statement.query([id])?;
    rows.next()?.map(|row| read_proposal(db, row)).transpose()
}

pub(crate) fn resolve_in(
    db: &Connection,
    id: &str,
    decision: &ProposalDecision,
    shown_revision: Option<u32>,
    now: i64,
) -> Result<ProposalOutcome> {
    let mut proposal =
        load_proposal(db, id)?.ok_or_else(|| invalid("unknown portfolio proposal"))?;
    if shown_revision.is_some_and(|revision| revision != proposal.revision) {
        return Err(StateError::Conflict(CHANGED_SINCE_SHOWN.into()));
    }
    match (&proposal.status, decision) {
        (ProposalStatus::Revising, ProposalDecision::Approve) => {
            return Err(StateError::Conflict(
                "the plan is being revised; approve the revision the CEO proposes next".into(),
            ));
        }
        (ProposalStatus::Pending, ProposalDecision::Approve) => {
            db.execute(
                "INSERT INTO portfolio_proposal_resolutions_v1(proposal_id,decision,resolved_at_ms) VALUES(?1,'approved',?2)",
                params![id, now],
            )?;
            proposal.status = ProposalStatus::Approved {
                resolved_at_ms: now,
            };
        }
        (
            ProposalStatus::Pending | ProposalStatus::Revising,
            ProposalDecision::Decline { note },
        ) => {
            db.execute(
                "INSERT INTO portfolio_proposal_resolutions_v1(proposal_id,decision,note,resolved_at_ms) VALUES(?1,'declined',?2,?3)",
                params![id, note, now],
            )?;
            proposal.status = ProposalStatus::Declined {
                resolved_at_ms: now,
                note: note.clone(),
            };
        }
        (ProposalStatus::Approved { .. }, ProposalDecision::Approve) => {}
        (ProposalStatus::Declined { note: recorded, .. }, ProposalDecision::Decline { note }) => {
            if recorded != note {
                return Err(invalid(
                    "proposal was already declined with a different note",
                ));
            }
        }
        (ProposalStatus::Approved { .. }, ProposalDecision::Decline { .. }) => {
            return Err(invalid("proposal was already approved"));
        }
        (ProposalStatus::Declined { .. }, ProposalDecision::Approve) => {
            return Err(invalid("proposal was already declined"));
        }
    }
    let plan = match decision {
        ProposalDecision::Approve => Some(submit_plan(db, now, proposal.spec.clone())?),
        ProposalDecision::Decline { .. } => None,
    };
    Ok(ProposalOutcome { proposal, plan })
}

fn outside_the_plan() -> StateError {
    invalid("a note names a part of the plan that is not in it")
}

fn node_of_component<'a>(spec: &'a PlanSpec, component_id: &str) -> Result<&'a NodeSpec> {
    component_id
        .rsplit_once(':')
        .filter(|(_, index)| !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|(node_id, _)| spec.nodes.iter().find(|node| node.id == node_id))
        .ok_or_else(outside_the_plan)
}

fn note_line(spec: &PlanSpec, note: &PlanNote) -> Result<String> {
    let place = match &note.anchor {
        NoteAnchor::Phrase {
            component_id,
            start,
            end,
            quote,
        } => {
            let node = node_of_component(spec, component_id)?;
            let is_in_instruction = node.task["instruction"]
                .as_str()
                .is_some_and(|instruction| instruction.contains(quote.as_str()));
            if !is_short_text(quote, MAX_QUOTE_BYTES)
                || start >= end
                || (end - start) as usize != quote.encode_utf16().count()
                || !is_in_instruction
            {
                return Err(outside_the_plan());
            }
            format!("In stage {}, on \"{quote}\"", node.id)
        }
        NoteAnchor::Part {
            component_id,
            part_id,
        } => {
            if component_id != STAGES_COMPONENT
                || !spec.nodes.iter().any(|node| &node.id == part_id)
            {
                return Err(outside_the_plan());
            }
            format!("On stage {part_id}")
        }
        NoteAnchor::Point { component_id, x, y } => {
            let node = node_of_component(spec, component_id)?;
            if !(0.0..=1.0).contains(x) || !(0.0..=1.0).contains(y) {
                return Err(outside_the_plan());
            }
            format!(
                "In stage {}, on the picture {:.0}% across and {:.0}% down",
                node.id,
                x * 100.0,
                y * 100.0
            )
        }
        NoteAnchor::Question {
            question_id,
            option_id,
        } => {
            let question = spec
                .questions
                .iter()
                .find(|question| &question.id == question_id)
                .ok_or_else(outside_the_plan)?;
            let option = question
                .options
                .iter()
                .find(|option| &option.id == option_id)
                .ok_or_else(outside_the_plan)?;
            if note.text != option.label {
                return Err(invalid(
                    "an answer's text is the label of the option it picks",
                ));
            }
            return Ok(format!(
                "Question \"{}\": the owner chose \"{}\"",
                question.question, option.label
            ));
        }
    };
    Ok(format!("{place}: {}", note.text))
}

fn record_revision(
    db: &Connection,
    id: &str,
    revision: u32,
    operation_id: &str,
    digest: &str,
) -> Result<()> {
    let proposal = load_proposal(db, id)?.ok_or_else(|| invalid("unknown portfolio proposal"))?;
    if proposal.status != ProposalStatus::Pending || proposal.revision != revision {
        return Err(StateError::Conflict(CHANGED_SINCE_SHOWN.into()));
    }
    db.execute(
        "INSERT INTO portfolio_proposal_revisions_v1(proposal_id,revision,operation_id,digest,created_at_ms) VALUES(?1,?2,?3,?4,?5)",
        params![id, revision, operation_id, digest, now_ms()],
    )?;
    Ok(())
}

impl PortfolioQueue {
    pub async fn open(store: StateStore) -> Result<Self> {
        Ok(Self(store))
    }

    /// The MCP caller must verify that the source is the currently bound
    /// CEO chat. This service only persists a proposal. `submit` and `resolve`
    /// are separate owner operations even if an agent asks to run the graph.
    pub async fn propose(
        &self,
        id: String,
        chat_id: String,
        spec: PlanSpec,
        choice: Option<GraphChoice>,
    ) -> Result<PlanProposal> {
        validate_id(&id).map_err(|_| invalid("invalid proposal ID"))?;
        validate_id(&chat_id).map_err(|_| invalid("invalid proposal chat ID"))?;
        validate(&spec)?;
        if serde_json::to_vec(&(&spec, &choice))?.len() > MAX_PROPOSAL_BYTES {
            return Err(invalid("portfolio proposal exceeds 64 KiB"));
        }
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                if let Some(mut proposal) = load_proposal(&tx, &id)? {
                    if proposal.chat_id != chat_id {
                        return Err(invalid("proposal ID already identifies another graph"));
                    }
                    if proposal.status == ProposalStatus::Revising {
                        let stored = StoredProposal {
                            id,
                            chat_id,
                            created_at_ms: proposal.created_at_ms,
                            spec,
                            choice,
                            revision: proposal.revision + 1,
                        };
                        tx.execute(
                            "UPDATE portfolio_proposals_v1 SET body=?2 WHERE id=?1",
                            params![stored.id, serde_json::to_string(&stored)?],
                        )?;
                        crate::away::route_while_silenced(
                            &tx,
                            crate::away::RoutedKind::Proposal,
                            "",
                            &stored.id,
                            None,
                        )?;
                        tx.commit()?;
                        proposal.spec = stored.spec;
                        proposal.choice = stored.choice;
                        proposal.revision = stored.revision;
                        proposal.status = ProposalStatus::Pending;
                        return Ok(proposal);
                    }
                    if proposal.spec != spec || proposal.choice != choice {
                        return Err(invalid("proposal ID already identifies another graph"));
                    }
                    return Ok(proposal);
                }
                let pending: i64 = tx.query_row(
                    "SELECT (SELECT count(*) FROM portfolio_proposals_v1)-(SELECT count(*) FROM portfolio_proposal_resolutions_v1)",
                    [],
                    |r| r.get(0),
                )?;
                if pending >= MAX_PENDING_PROPOSALS as i64 {
                    return Err(invalid(
                        "too many portfolio proposals await the owner's answer",
                    ));
                }
                let stored = StoredProposal {
                    id,
                    chat_id,
                    created_at_ms: clock.now_ms(),
                    spec,
                    choice,
                    revision: first_revision(),
                };
                tx.execute(
                    "INSERT INTO portfolio_proposals_v1(id,body) VALUES(?1,?2)",
                    params![stored.id, serde_json::to_string(&stored)?],
                )?;
                crate::away::route_while_silenced(
                    &tx,
                    crate::away::RoutedKind::Proposal,
                    "",
                    &stored.id,
                    None,
                )?;
                tx.commit()?;
                Ok(PlanProposal {
                    id: stored.id,
                    chat_id: stored.chat_id,
                    created_at_ms: stored.created_at_ms,
                    spec: stored.spec,
                    choice: stored.choice,
                    revision: stored.revision,
                    status: ProposalStatus::Pending,
                    decided_by: None,
                })
            })
            .await
    }

    /// The owner's answer to a stored proposal. Approval admits exactly the
    /// stored plan in the transaction that records the answer; a decline admits
    /// nothing. An identical repeat returns the recorded outcome.
    pub async fn resolve(
        &self,
        id: String,
        decision: ProposalDecision,
        shown_revision: Option<u32>,
        client: Client,
    ) -> Result<ProposalOutcome> {
        if let ProposalDecision::Decline { note: Some(note) } = &decision
            && (note.trim().is_empty()
                || note.len() > MAX_DECLINE_NOTE_BYTES
                || note.contains('\0'))
        {
            return Err(invalid(
                "decline note must contain 1 to 512 bytes of text without NUL",
            ));
        }
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                crate::away::require_readable(&tx)?;
                let was_pending = load_proposal(&tx, &id)?.is_some_and(|proposal| {
                    matches!(
                        proposal.status,
                        ProposalStatus::Pending | ProposalStatus::Revising
                    )
                });
                let mut outcome = resolve_in(&tx, &id, &decision, shown_revision, clock.now_ms())?;
                if was_pending {
                    decided_by::record(&tx, Decision::Proposal, &[&id], &client, clock.now_ms())?;
                    outcome.proposal.decided_by = Some(client);
                    crate::away::record_act(
                        &tx,
                        &crate::away::Act::ResolvedProposal {
                            proposal_id: id,
                            decision: match decision {
                                ProposalDecision::Approve => "approved".into(),
                                ProposalDecision::Decline { .. } => "declined".into(),
                            },
                        },
                        clock.now_ms(),
                    )?;
                }
                tx.commit()?;
                Ok(outcome)
            })
            .await
    }

    pub async fn revise(
        &self,
        chats: &ChatService,
        id: String,
        request: ReviseRequest,
    ) -> anyhow::Result<RevisedProposal> {
        validate_id(&request.operation_id)?;
        let answers = request
            .notes
            .iter()
            .filter(|note| matches!(note.anchor, NoteAnchor::Question { .. }))
            .count();
        if request.notes.is_empty()
            || request.notes.len() - answers > MAX_PLAN_NOTES
            || answers > MAX_QUESTIONS
            || request
                .notes
                .iter()
                .any(|note| !is_short_text(&note.text, MAX_NOTE_BYTES))
        {
            return Err(invalid(
                "send 1 to 16 notes and at most 8 answers, each with 1 to 2048 bytes of text",
            )
            .into());
        }
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let key = (id, request.operation_id.clone());
        let (proposal, recorded) = self
            .0
            .call(move |db, _| {
                crate::away::require_readable(db)?;
                let recorded: Option<(String, u32)> = db
                    .query_row(
                        "SELECT digest,revision FROM portfolio_proposal_revisions_v1 WHERE proposal_id=?1 AND operation_id=?2",
                        params![key.0, key.1],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                Ok((load_proposal(db, &key.0)?, recorded))
            })
            .await?;
        let proposal = proposal.ok_or_else(|| invalid("unknown portfolio proposal"))?;
        let revising = |revision| RevisedProposal {
            id: proposal.id.clone(),
            status: ProposalStatus::Revising,
            revision,
        };
        if let Some((recorded_digest, revision)) = recorded {
            if recorded_digest != digest {
                return Err(
                    StateError::Conflict("this operation already sent other notes".into()).into(),
                );
            }
            return Ok(revising(revision));
        }
        if proposal.status != ProposalStatus::Pending || proposal.revision != request.revision {
            return Err(StateError::Conflict(CHANGED_SINCE_SHOWN.into()).into());
        }
        let lines = request
            .notes
            .iter()
            .enumerate()
            .map(|(index, note)| {
                Ok(format!(
                    "{}. {}",
                    index + 1,
                    note_line(&proposal.spec, note)?
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let text = format!(
            "Goblins plan notes: the owner sent back revision {} of the plan \"{}\" (plan {}, proposal {}) with these notes. Change the plan and propose it again under the same id; it becomes revision {}, and nothing runs until the owner approves it.\n{}",
            proposal.revision,
            proposal.spec.title,
            proposal.spec.id,
            proposal.id,
            proposal.revision + 1,
            lines.join("\n")
        );
        let message_id = format!(
            "plan-notes-{}",
            &hex::encode(Sha256::digest(format!(
                "{}\0{}",
                proposal.id, request.operation_id
            )))[..48]
        );
        let (proposal_id, operation_id) = (proposal.id.clone(), request.operation_id.clone());
        let revision = request.revision;
        chats
            .enqueue_guarded(
                &proposal.chat_id,
                TurnRequest {
                    id: message_id,
                    text,
                },
                move |db| {
                    crate::away::require_readable(db)?;
                    record_revision(db, &proposal_id, revision, &operation_id, &digest)?;
                    crate::away::record_act(
                        db,
                        &crate::away::Act::RevisedProposal {
                            proposal_id,
                            revision,
                        },
                        now_ms(),
                    )
                },
            )
            .await?;
        Ok(revising(revision))
    }

    pub async fn proposals(&self) -> Result<Vec<ProposalSummary>> {
        self.0
            .call(|db, _| {
                let mut stmt = db.prepare(&format!(
                    "SELECT body,decision,note,resolved_at_ms,noted_revision FROM (
                        SELECT p.body,NULL AS decision,NULL AS note,NULL AS resolved_at_ms,{NOTED_REVISION} AS noted_revision FROM portfolio_proposals_v1 p
                        WHERE NOT EXISTS(SELECT 1 FROM portfolio_proposal_resolutions_v1 r WHERE r.proposal_id=p.id))
                     UNION ALL
                     SELECT body,decision,note,resolved_at_ms,noted_revision FROM (
                        SELECT p.body,r.decision,r.note,r.resolved_at_ms,{NOTED_REVISION} AS noted_revision FROM portfolio_proposal_resolutions_v1 r
                        JOIN portfolio_proposals_v1 p ON p.id=r.proposal_id
                        ORDER BY r.seq DESC LIMIT {MAX_LISTED_HISTORY})"
                ))?;
                let routed_to_ceo =
                    crate::away::silenced_items(db, &[crate::away::RoutedKind::Proposal])?;
                let mut rows = stmt.query([])?;
                let mut proposals = Vec::new();
                while let Some(row) = rows.next()? {
                    let proposal = read_proposal(db, row)?;
                    if routed_to_ceo.contains(&(String::new(), proposal.id.clone())) {
                        continue;
                    }
                    proposals.push(ProposalSummary {
                        id: proposal.id,
                        chat_id: proposal.chat_id,
                        created_at_ms: proposal.created_at_ms,
                        plan_id: proposal.spec.id,
                        title: proposal.spec.title,
                        node_count: proposal.spec.nodes.len(),
                        project_ids: proposal
                            .spec
                            .nodes
                            .iter()
                            .filter_map(|node| node.task["project_id"].as_str().map(str::to_owned))
                            .collect(),
                        revision: proposal.revision,
                        status: proposal.status,
                        decided_by: proposal.decided_by,
                    });
                }
                proposals
                    .sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms).then(a.id.cmp(&b.id)));
                Ok(proposals)
            })
            .await
    }

    pub async fn proposal_status(&self, id: String) -> Result<Option<ProposalStatus>> {
        self.0
            .call(move |db, _| Ok(load_proposal(db, &id)?.map(|proposal| proposal.status)))
            .await
    }

    pub async fn proposal(&self, id: String) -> Result<PlanProposal> {
        self.0
            .call(move |db, _| {
                load_proposal(db, &id)?.ok_or_else(|| invalid("unknown portfolio proposal"))
            })
            .await
    }

    pub async fn submit(&self, spec: PlanSpec) -> Result<PlanRecord> {
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let record = submit_plan(&tx, clock.now_ms(), spec)?;
                tx.commit()?;
                Ok(record)
            })
            .await
    }

    pub async fn list(&self) -> Result<Vec<PlanRecord>> {
        self.0
            .call(|db, _| {
                let mut plans = open_plans(db)?;
                let mut stmt = db.prepare(&format!(
                    "SELECT body FROM portfolio_plans_v1 WHERE json_extract(body,'$.record.finished_at_ms') IS NOT NULL
                     ORDER BY json_extract(body,'$.record.finished_at_ms') DESC LIMIT {MAX_LISTED_HISTORY}"
                ))?;
                for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
                    plans.push(serde_json::from_str(&row?)?);
                }
                Ok(plans.into_iter().map(|plan| plan.record).collect())
            })
            .await
    }

    pub async fn waiting(&self) -> Result<Vec<WaitingNode>> {
        self.0
            .call(|db, _| {
                let mut waiting = Vec::new();
                for plan in open_plans(db)? {
                    let record = plan.record;
                    for node in record.runs.into_iter().flat_map(|run| run.nodes) {
                        if node.phase == Phase::Pending {
                            waiting.push(WaitingNode {
                                plan_id: record.id.clone(),
                                node_id: node.id,
                                project_id: node.project_id,
                                title: node.title,
                                follows: node.follows,
                                reason: node.reason,
                            });
                        }
                    }
                }
                Ok(waiting)
            })
            .await
    }

    /// Stops future dispatch and recurrence only. Already claimed or linked
    /// tasks are retained and must be cancelled through their own owner.
    pub async fn stop(&self, id: String) -> Result<PlanRecord> {
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let mut plan = load(&tx, &id)?.ok_or_else(|| invalid("unknown portfolio plan"))?;
                plan.record.stopped = true;
                for node in &mut plan.record.runs.last_mut().unwrap().nodes {
                    if node.phase == Phase::Pending {
                        node.phase = Phase::Stopped;
                        node.reason = Some("future dispatch stopped by owner".into());
                        record_stall(&tx, clock.now_ms(), &id, node)?;
                    }
                }
                save(&tx, &plan)?;
                tx.commit()?;
                Ok(plan.record)
            })
            .await
    }

    /// Reconcile observed durable tasks and claim at most one dependency-ready
    /// node across plans. Caller is the sole scheduler and must await dispatch
    /// before the next advance. The cap includes observed active manual tasks;
    /// direct manual admission and actual resource reservations remain separate.
    pub async fn advance<F>(&self, observe: F) -> Result<Option<Dispatch>>
    where
        F: FnOnce(&Connection, Vec<Tracked>) -> Result<Observed> + Send + 'static,
    {
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let now = clock.now_ms();
                let mut plans = open_plans(&tx)?;
                let read: Vec<PlanRecord> = plans.iter().map(|plan| plan.record.clone()).collect();
                let Observed {
                    tasks,
                    follow_ups,
                    session_limit,
                } = observe(&tx, tracked_nodes(&plans))?;
                let held = held_by_questions(&tx)?;
                let running = tasks.values().filter(|state| active(**state)).count();
                let active_count = tasks
                    .iter()
                    .filter(|(id, state)| active(**state) && !held.contains(*id))
                    .count();
                let mut candidates = Vec::new();
                let mut stalls = Vec::new();
                let mut claimed_but_not_created = None;
                let mut admission: Option<Admission> = None;
                for (pi, plan) in plans.iter_mut().enumerate() {
                    let record = &mut plan.record;
                    // Keep the entire run history reconcilable across restarts.
                    for (ri, run) in record.runs.iter_mut().enumerate() {
                        for (ni, node) in run.nodes.iter_mut().enumerate() {
                            if matches!(
                                node.phase,
                                Phase::Dispatching | Phase::Linked | Phase::Uncertain
                            ) {
                                let state = match &node.follows {
                                    None => tasks.get(&node.task_id),
                                    Some(held) => follow_ups
                                        .contains(&node.task_id)
                                        .then(|| tasks.get(held))
                                        .flatten(),
                                };
                                if let Some(state) = state {
                                    node.phase = Phase::Linked;
                                    node.task_state = Some(*state);
                                    node.reason = (node.follows.is_none()
                                        && active(*state)
                                        && held.contains(&node.task_id))
                                    .then(|| HELD_BY_A_QUESTION.into());
                                } else if node.phase == Phase::Dispatching {
                                    claimed_but_not_created.get_or_insert((pi, ri, ni));
                                } else if node.phase != Phase::Uncertain {
                                    node.phase = Phase::Uncertain;
                                    node.task_state = None;
                                    node.reason = Some(
                                        if node.follows.is_some() {
                                            "applied follow-up no longer observed; inspect the task before proposing it again"
                                        } else {
                                            "linked task no longer observed; inspect before any new plan"
                                        }
                                        .into(),
                                    );
                                    stalls.push((record.id.clone(), node.clone()));
                                }
                            }
                        }
                    }
                    if record.deadline_ms.is_some_and(|deadline| now >= deadline) {
                        record.stopped = true;
                    }
                    let run = record.runs.last_mut().unwrap();
                    if run.completed_at_ms.is_none()
                        && run.nodes.iter().all(|n| {
                            n.phase == Phase::Linked && n.task_state == Some(TaskState::Ready)
                        })
                    {
                        run.completed_at_ms = Some(now);
                    }
                    if !record.stopped
                        && run.number < record.total_runs
                        && let Some(completed_at_ms) = run.completed_at_ms
                    {
                        let interval =
                            i64::from(plan.spec.repeat.as_ref().unwrap().interval_seconds) * 1000;
                        let due = completed_at_ms.saturating_add(interval);
                        if record.deadline_ms.is_none_or(|deadline| due < deadline) {
                            let number = run.number + 1;
                            record.runs.push(new_run(&plan.spec, number, due));
                        } else {
                            record.stopped = true;
                        }
                    }
                    let run = record.runs.last_mut().unwrap();
                    let ready: BTreeSet<_> = run
                        .nodes
                        .iter()
                        .filter(|n| {
                            n.phase == Phase::Linked && n.task_state == Some(TaskState::Ready)
                        })
                        .map(|n| n.id.clone())
                        .collect();
                    for (ni, node) in run.nodes.iter_mut().enumerate() {
                        if node.phase != Phase::Pending {
                            continue;
                        }
                        node.waits_for = None;
                        let is_held_ready = node
                            .follows
                            .as_ref()
                            .is_none_or(|held| tasks.get(held) == Some(&TaskState::Ready));
                        if tasks.contains_key(&node.task_id) || follow_ups.contains(&node.task_id)
                        {
                            node.phase = Phase::Stopped;
                            node.reason = Some(
                                "reserved task identifier already exists; refusing dispatch".into(),
                            );
                            stalls.push((record.id.clone(), node.clone()));
                        } else if record.stopped {
                            node.phase = Phase::Stopped;
                            node.reason = Some("plan stopped or deadline reached".into());
                            stalls.push((record.id.clone(), node.clone()));
                        } else if let Some(reason) = node
                            .follows
                            .as_ref()
                            .and_then(|held| why_a_follow_up_cannot_run(tasks.get(held)))
                        {
                            node.phase = Phase::Stopped;
                            node.reason = Some(reason.into());
                            stalls.push((record.id.clone(), node.clone()));
                        } else if now < run.due_at_ms {
                            node.reason = Some("scheduled for later".into());
                        } else if !node.depends_on.iter().all(|id| ready.contains(id)) {
                            node.reason = Some("waiting for recorded Ready dependencies".into());
                        } else if !is_held_ready {
                            node.reason =
                                Some("waiting for the held task to be ready for a follow-up".into());
                            node.waits_for = node.follows.clone();
                        } else if let Some(behind) = queued_behind(node, &tasks) {
                            node.reason = Some(format!(
                                "queued behind quest {behind} as the CEO chose, until that quest leaves its running stages"
                            ));
                            node.waits_for = Some(behind);
                        } else if active_count >= record.max_active {
                            node.reason = Some("portfolio active-task limit reached".into());
                        } else if running >= session_limit {
                            node.reason = Some(format!(
                                "waiting for a running task to finish: this machine runs {session_limit} session{} at once",
                                if session_limit == 1 { "" } else { "s" }
                            ));
                        } else if let Some(wait) = match &node.follows {
                            Some(_) => None,
                            None => {
                                let loaded = match admission {
                                    Some(ref loaded) => loaded,
                                    None => &*admission.insert(Admission::load(&tx)?),
                                };
                                loaded.wait_on_claims_and_recorded_edits(
                                    &node.project_id,
                                    &claims_of(&plan.spec.nodes[ni].task),
                                )
                            }
                        } {
                            node.reason = Some(wait.reason);
                            node.waits_for = Some(wait.task_id);
                        } else {
                            node.reason = Some("eligible for priority dispatch".into());
                            candidates.push((
                                pi,
                                ni,
                                node.priority,
                                record.deadline_ms.unwrap_or(i64::MAX),
                                run.due_at_ms,
                                record.id.clone(),
                                node.id.clone(),
                            ));
                        }
                    }
                }
                candidates.sort_by(|a, b| {
                    b.2.cmp(&a.2)
                        .then(a.3.cmp(&b.3))
                        .then(a.4.cmp(&b.4))
                        .then(a.5.cmp(&b.5))
                        .then(a.6.cmp(&b.6))
                });
                let claim = claimed_but_not_created.or_else(|| {
                    candidates
                        .first()
                        .map(|candidate| (candidate.0, plans[candidate.0].record.runs.len() - 1, candidate.1))
                });
                let dispatch = claim.map(|(pi, ri, ni)| {
                    let plan = &mut plans[pi];
                    let nodes = &plan.record.runs[ri].nodes;
                    let after = nodes[ni]
                        .depends_on
                        .iter()
                        .filter_map(|stage| nodes.iter().find(|other| &other.id == stage))
                        .filter(|other| other.project_id == nodes[ni].project_id)
                        .map(|other| Predecessor {
                            stage: other.id.clone(),
                            task_id: other.task_id.clone(),
                            verified_head: other.verified_head.clone(),
                        })
                        .collect();
                    let node = &mut plan.record.runs[ri].nodes[ni];
                    node.phase = Phase::Dispatching;
                    node.reason = None;
                    let mut task = plan.spec.nodes[ni].task.clone();
                    task["id"] = Value::String(node.task_id.clone());
                    Dispatch {
                        plan_id: plan.spec.id.clone(),
                        task_id: node.task_id.clone(),
                        follows: node.follows.clone(),
                        task,
                        after,
                        base: node.base.clone(),
                    }
                });
                for (plan, read) in plans.iter_mut().zip(&read) {
                    if is_finished(&plan.record) {
                        plan.record.finished_at_ms = Some(now);
                    }
                    if plan.record != *read {
                        save(&tx, plan)?;
                    }
                }
                for (plan_id, node) in &stalls {
                    record_stall(&tx, now, plan_id, node)?;
                }
                tx.commit()?;
                Ok(dispatch)
            })
            .await
    }

    pub async fn start_from(
        &self,
        plan_id: String,
        task_id: String,
        start: StageStart,
    ) -> Result<()> {
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let mut plan =
                    load(&tx, &plan_id)?.ok_or_else(|| invalid("unknown portfolio plan"))?;
                let run = plan
                    .record
                    .runs
                    .iter_mut()
                    .find(|run| run.nodes.iter().any(|node| node.task_id == task_id))
                    .ok_or_else(|| invalid("unknown portfolio task claim"))?;
                let (heads, outcome) = match start {
                    StageStart::Heads { heads, base } => (heads, Ok(base)),
                    StageStart::Refused { heads, reason } => (heads, Err(reason)),
                };
                for node in &mut run.nodes {
                    if let Some(head) = heads.get(&node.task_id) {
                        node.verified_head = Some(head.clone());
                    }
                }
                let node = run
                    .nodes
                    .iter_mut()
                    .find(|node| node.task_id == task_id)
                    .ok_or_else(|| invalid("unknown portfolio task claim"))?;
                if node.phase != Phase::Dispatching {
                    return Err(invalid("the stage is no longer being dispatched"));
                }
                match outcome {
                    Ok(base) => node.base = Some(base),
                    Err(reason) => {
                        node.phase = Phase::Stopped;
                        node.reason = Some(reason.chars().take(1024).collect());
                        record_stall(&tx, clock.now_ms(), &plan_id, node)?;
                    }
                }
                save(&tx, &plan)?;
                tx.commit()?;
                Ok(())
            })
            .await
    }

    /// A failed/ambiguous create is visible, never replayed. A subsequently
    /// observed durable task is authoritative and will be linked on advance.
    pub async fn dispatch_error(
        &self,
        plan_id: String,
        task_id: String,
        error: String,
    ) -> Result<()> {
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let mut plan =
                    load(&tx, &plan_id)?.ok_or_else(|| invalid("unknown portfolio plan"))?;
                let node = plan
                    .record
                    .runs
                    .iter_mut()
                    .flat_map(|run| &mut run.nodes)
                    .find(|node| node.task_id == task_id)
                    .ok_or_else(|| invalid("unknown portfolio task claim"))?;
                if node.phase == Phase::Dispatching {
                    node.phase = Phase::Uncertain;
                    node.reason = Some(error.chars().take(512).collect());
                    record_stall(&tx, clock.now_ms(), &plan_id, node)?;
                    save(&tx, &plan)?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
    }
}
