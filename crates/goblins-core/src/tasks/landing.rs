use super::{CleanupState, TaskService, TaskState, TaskStepKind, clip};

mod text;
use crate::{
    away::{self, AwayError, DecisionRequest, Subject},
    checking::CheckingTier,
    gates::{CommitRequest, CriticalMergeRefused, MergeRequest, RunGate, ShipRequest},
    projects::{ManagedWorktree, bounded_text, git_read, validate_id},
    shows::visible,
    state::{Result as StateResult, Schema, StateError},
    task_checks::{CheckOutcome, QuestChecks},
    workspace,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: Schema = Schema {
    module: "landing",
    migrations: &["CREATE TABLE IF NOT EXISTS merge_train_v1(
        id TEXT PRIMARY KEY,
        project_id TEXT NOT NULL,
        position INTEGER NOT NULL,
        task_id TEXT NOT NULL,
        state TEXT NOT NULL CHECK(state IN ('queued','committing','verifying','shipping','merging','requested','uncertain','awaiting_owner','landed','cleaned_up','failed','removed')),
        data TEXT NOT NULL CHECK(json_valid(data)),
        UNIQUE(project_id,position));
     CREATE UNIQUE INDEX IF NOT EXISTS merge_train_one_active_v1 ON merge_train_v1(project_id)
        WHERE state IN ('committing','verifying','shipping','merging','requested','uncertain');
     CREATE UNIQUE INDEX IF NOT EXISTS merge_train_one_per_task_v1 ON merge_train_v1(task_id)
        WHERE state NOT IN ('failed','removed');
     CREATE INDEX IF NOT EXISTS merge_train_open_v1 ON merge_train_v1(project_id,position)
        WHERE state NOT IN ('cleaned_up','failed','removed');
     CREATE TABLE IF NOT EXISTS merge_train_ends_v1(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        entry_id TEXT NOT NULL,
        task_id TEXT NOT NULL,
        project_id TEXT NOT NULL,
        state TEXT NOT NULL,
        reason TEXT);
     CREATE TRIGGER IF NOT EXISTS merge_train_ends_no_update BEFORE UPDATE ON merge_train_ends_v1 BEGIN SELECT RAISE(ABORT,'landing ends are append-only'); END;
     CREATE TRIGGER IF NOT EXISTS merge_train_ends_no_delete BEFORE DELETE ON merge_train_ends_v1 BEGIN SELECT RAISE(ABORT,'landing ends are append-only'); END;",
        "UPDATE merge_train_v1 SET state='landed',data=json_set(data,'$.state','landed') WHERE state='cleaned_up';
     DROP INDEX merge_train_open_v1;
     CREATE INDEX merge_train_open_v1 ON merge_train_v1(project_id,position)
        WHERE state NOT IN ('landed','cleaned_up','failed','removed');",
        "CREATE INDEX merge_train_by_task_v1 ON merge_train_v1(task_id,position);",
        "CREATE INDEX merge_train_needs_owner_v1 ON merge_train_v1(project_id,position)
        WHERE state IN ('uncertain','awaiting_owner','failed');",
        "DROP INDEX merge_train_needs_owner_v1;
     CREATE INDEX merge_train_needs_owner_v1 ON merge_train_v1(project_id,position)
        WHERE state IN ('uncertain','awaiting_owner','failed','removed');"],
};

const MAX_LANDING_ID_BYTES: usize = 96;
const MAX_EVIDENCE_BYTES: usize = 4000;
const MAX_BODY_INSTRUCTION_BYTES: usize = 16 * 1024;
const LAND_OPTIONS: [&str; 2] = ["land", "leave it for the owner"];
const MAX_NOTE_BYTES: usize = 1024;
const MAX_ENDED_LISTED: i64 = 20;
const MAX_OPEN_LISTED: i64 = 100;
const MAX_LISTED_TITLE_BYTES: usize = 256;
const MAX_LISTED_TEXT_BYTES: usize = 1024;
const STEP_DEADLINE_MS: i64 = 60 * 60 * 1000;
const VERIFY_DEADLINE_MS: i64 = 12 * 60 * 60 * 1000;
const MERGE_QUEUE_DEADLINE_MS: i64 = 24 * 60 * 60 * 1000;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryState {
    Queued,
    Committing,
    Verifying,
    Shipping,
    Merging,
    Requested,
    Uncertain,
    AwaitingOwner,
    Landed,
    Failed,
    Removed,
}

impl EntryState {
    pub const ACTIVE: [Self; 6] = [
        Self::Committing,
        Self::Verifying,
        Self::Shipping,
        Self::Merging,
        Self::Requested,
        Self::Uncertain,
    ];

    pub fn is_active(self) -> bool {
        Self::ACTIVE.contains(&self)
    }

    fn wakes_the_ceo(self) -> bool {
        matches!(
            self,
            Self::Uncertain | Self::AwaitingOwner | Self::Landed | Self::Failed | Self::Removed
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lander {
    Owner,
    Ceo,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub project_id: String,
    pub position: i64,
    pub task_id: String,
    pub state: EntryState,
    pub lander: Lander,
    pub worktree_project_id: String,
    pub branch: String,
    pub fingerprint: String,
    pub gate: RunGate,
    pub title: String,
    pub body: String,
    pub evidence: Option<String>,
    pub head: Option<String>,
    pub gate_id: Option<String>,
    pub reason: Option<String>,
    pub away_decision: Option<i64>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub deadline_ms: Option<i64>,
    #[serde(default)]
    pub has_possible_merge: bool,
}

impl Entry {
    pub fn operation(&self, step: &str) -> String {
        format!("{}-{step}", self.id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainEntry {
    pub id: String,
    pub position: i64,
    pub task_id: String,
    pub title: String,
    pub state: EntryState,
    pub lander: Lander,
    pub head: Option<String>,
    pub reason: Option<String>,
    pub note: Option<String>,
    pub deadline_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Train {
    pub project_id: String,
    pub entries: Vec<TrainEntry>,
    pub open_not_listed: i64,
}

impl From<Entry> for TrainEntry {
    fn from(entry: Entry) -> Self {
        Self {
            id: entry.id,
            position: entry.position,
            task_id: entry.task_id,
            title: clip(&visible(&entry.title), MAX_LISTED_TITLE_BYTES),
            state: entry.state,
            lander: entry.lander,
            head: entry.head,
            reason: entry
                .reason
                .map(|reason| clip(&visible(&reason), MAX_LISTED_TEXT_BYTES)),
            note: entry
                .note
                .map(|note| clip(&visible(&note), MAX_LISTED_TEXT_BYTES)),
            deadline_ms: entry.deadline_ms,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Start,
    Committed {
        head: String,
    },
    Verified {
        gate_id: String,
        head: String,
        fingerprint: String,
    },
    Shipped,
    Merged,
    MergeRequested,
    Failed {
        reason: String,
    },
    NeedsOwner {
        reason: String,
    },
    Unconfirmed {
        reason: String,
    },
    Retry {
        note: String,
    },
    Removed {
        has_possible_merge: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    Commit,
    Verify,
    Ship,
    Merge,
    MergeStatus,
}

impl Due {
    fn deadline_after_ms(self) -> i64 {
        match self {
            Self::Verify => VERIFY_DEADLINE_MS,
            Self::MergeStatus => MERGE_QUEUE_DEADLINE_MS,
            Self::Commit | Self::Ship | Self::Merge => STEP_DEADLINE_MS,
        }
    }

    fn step(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Verify => "verification",
            Self::Ship => "ship",
            Self::Merge => "merge",
            Self::MergeStatus => "merge queue",
        }
    }
}

pub fn due(state: EntryState) -> Option<Due> {
    match state {
        EntryState::Committing => Some(Due::Commit),
        EntryState::Verifying => Some(Due::Verify),
        EntryState::Shipping => Some(Due::Ship),
        EntryState::Merging => Some(Due::Merge),
        EntryState::Requested => Some(Due::MergeStatus),
        EntryState::Queued
        | EntryState::Uncertain
        | EntryState::AwaitingOwner
        | EntryState::Landed
        | EntryState::Failed
        | EntryState::Removed => None,
    }
}

pub fn next(entry: &Entry, event: &Event) -> Option<Entry> {
    use EntryState::*;
    let mut next = entry.clone();
    next.state = match (entry.state, event) {
        (Queued, Event::Start) if entry.head.is_some() => Verifying,
        (Queued, Event::Start) => Committing,
        (Committing, Event::Committed { head }) => {
            next.head = Some(head.clone());
            Verifying
        }
        (
            Verifying,
            Event::Verified {
                gate_id,
                head,
                fingerprint,
            },
        ) if entry.head.as_ref() == Some(head) && &entry.fingerprint == fingerprint => {
            next.gate_id = Some(gate_id.clone());
            Shipping
        }
        (Shipping, Event::Shipped) => Merging,
        (Merging, Event::MergeRequested) => Requested,
        (Merging | Requested, Event::Merged) => Landed,
        (Merging, Event::NeedsOwner { reason }) => {
            next.reason = Some(reason.clone());
            AwaitingOwner
        }
        (Committing | Verifying | Shipping | Merging | Requested, Event::Failed { reason }) => {
            next.reason = Some(reason.clone());
            Failed
        }
        (
            Committing | Verifying | Shipping | Merging | Requested,
            Event::Unconfirmed { reason },
        ) => {
            next.reason = Some(reason.clone());
            Uncertain
        }
        (Committing | Verifying | Shipping | Merging | Requested, Event::Retry { note })
            if entry.note.as_ref() != Some(note) =>
        {
            next.note = Some(note.clone());
            return Some(next);
        }
        (
            Queued | Verifying | Requested | Uncertain | AwaitingOwner,
            Event::Removed { has_possible_merge },
        ) => {
            next.has_possible_merge = *has_possible_merge;
            next.reason = Some(
                if *has_possible_merge {
                    "the owner removed it while a push or a merge of its pull request may have happened; inspect the pull request before landing the task again"
                } else {
                    "the owner removed it from the merge train"
                }
                .into(),
            );
            Removed
        }
        _ => return None,
    };
    next.note = None;
    Some(next)
}

fn read_entry(db: &Connection, id: &str) -> StateResult<Option<Entry>> {
    db.query_row("SELECT data FROM merge_train_v1 WHERE id=?1", [id], |row| {
        row.get::<_, String>(0)
    })
    .optional()?
    .map(|data| serde_json::from_str(&data).map_err(StateError::from))
    .transpose()
}

fn write_entry(db: &Connection, entry: &Entry) -> StateResult<()> {
    let state = serde_json::to_value(entry.state)?;
    db.execute(
        "INSERT INTO merge_train_v1(id,project_id,position,task_id,state,data) VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(id) DO UPDATE SET state=excluded.state,data=excluded.data",
        params![
            entry.id,
            entry.project_id,
            entry.position,
            entry.task_id,
            state.as_str(),
            serde_json::to_string(entry)?
        ],
    )?;
    Ok(())
}

pub(crate) fn record(
    db: &Connection,
    id: &str,
    event: &Event,
    now: i64,
) -> StateResult<Option<Entry>> {
    let Some(entry) = read_entry(db, id)? else {
        return Err(StateError::InvalidInput(
            "no merge train entry has that id".into(),
        ));
    };
    let Some(mut next) = next(&entry, event) else {
        return Ok(None);
    };
    if next.state != entry.state {
        next.deadline_ms = due(next.state).map(|due| now.saturating_add(due.deadline_after_ms()));
    }
    write_entry(db, &next)?;
    if next.state.wakes_the_ceo() {
        db.execute(
            "INSERT INTO merge_train_ends_v1(entry_id,task_id,project_id,state,reason) VALUES(?1,?2,?3,?4,?5)",
            params![
                next.id,
                next.task_id,
                next.project_id,
                serde_json::to_value(next.state)?.as_str(),
                next.reason
            ],
        )?;
    }
    Ok(Some(next))
}

pub(crate) fn start_next(
    db: &Connection,
    project_id: &str,
    now: i64,
) -> StateResult<Option<Entry>> {
    let active = sql_states(&EntryState::ACTIVE)?;
    let first: Option<String> = db
        .query_row(
            &format!(
                "SELECT id FROM merge_train_v1 WHERE project_id=?1 AND state='queued'
                   AND NOT EXISTS(SELECT 1 FROM merge_train_v1 WHERE project_id=?1 AND state IN ({active}))
                 ORDER BY position LIMIT 1"
            ),
            [project_id],
            |row| row.get(0),
        )
        .optional()?;
    match first {
        Some(id) => record(db, &id, &Event::Start, now),
        None => Ok(None),
    }
}

pub(crate) fn open_entries(db: &Connection) -> StateResult<Vec<Entry>> {
    let mut query = db.prepare(
        "SELECT data FROM merge_train_v1 WHERE state NOT IN ('landed','cleaned_up','failed','removed') ORDER BY project_id,position",
    )?;
    query
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|data| Ok(serde_json::from_str(&data?)?))
        .collect()
}

fn entries(db: &Connection, sql: &str, project_id: &str) -> StateResult<Vec<Entry>> {
    let mut query = db.prepare(sql)?;
    query
        .query_map([project_id], |row| row.get::<_, String>(0))?
        .map(|data| Ok(serde_json::from_str(&data?)?))
        .collect()
}

fn train(db: &Connection, project_id: &str) -> StateResult<Train> {
    let mut listed = entries(
        db,
        &format!(
            "SELECT data FROM merge_train_v1 WHERE project_id=?1 AND state NOT IN ('landed','cleaned_up','failed','removed') ORDER BY position LIMIT {MAX_OPEN_LISTED}"
        ),
        project_id,
    )?;
    let open: i64 = db.query_row(
        "SELECT count(*) FROM merge_train_v1 WHERE project_id=?1 AND state NOT IN ('landed','cleaned_up','failed','removed')",
        [project_id],
        |row| row.get(0),
    )?;
    listed.extend(entries(
        db,
        &format!(
            "SELECT data FROM merge_train_v1 WHERE project_id=?1 AND state IN ('landed','cleaned_up','failed','removed') ORDER BY position DESC LIMIT {MAX_ENDED_LISTED}"
        ),
        project_id,
    )?);
    listed.extend(entries(
        db,
        "SELECT data FROM merge_train_v1 e WHERE project_id=?1 AND state IN ('uncertain','awaiting_owner','failed','removed')
           AND json_extract(data,'$.has_possible_merge')
           AND NOT EXISTS(SELECT 1 FROM merge_train_v1 later WHERE later.task_id=e.task_id AND later.position>e.position)
         ORDER BY position",
        project_id,
    )?);
    listed.sort_by_key(|entry| entry.position);
    listed.dedup_by_key(|entry| entry.position);
    Ok(Train {
        project_id: project_id.into(),
        entries: listed.into_iter().map(TrainEntry::from).collect(),
        open_not_listed: (open - MAX_OPEN_LISTED).max(0),
    })
}

fn last_ended(db: &Connection, task_id: &str) -> StateResult<Option<Entry>> {
    db.query_row(
        "SELECT data FROM merge_train_v1 WHERE task_id=?1 AND state IN ('failed','removed') ORDER BY position DESC LIMIT 1",
        [task_id],
        |row| row.get::<_, String>(0),
    )
    .optional()?
    .map(|data| serde_json::from_str(&data).map_err(StateError::from))
    .transpose()
}

fn sql_states(states: &[EntryState]) -> StateResult<String> {
    Ok(states
        .iter()
        .map(|state| {
            Ok(format!(
                "'{}'",
                serde_json::to_value(state)?.as_str().unwrap_or_default()
            ))
        })
        .collect::<StateResult<Vec<_>>>()?
        .join(","))
}

pub(crate) struct Enqueue {
    pub entry: Entry,
    pub decision: Option<DecisionRequest>,
}

pub(crate) fn enqueue(db: &Connection, request: Enqueue, now: i64) -> Result<Entry> {
    let switch = away::read_switch(db)?;
    switch.require_readable().map_err(AwayError::from)?;
    if let Some(existing) = read_entry(db, &request.entry.id)? {
        ensure!(
            existing.task_id == request.entry.task_id && existing.lander == request.entry.lander,
            "this landing id already lands another task"
        );
        return Ok(existing);
    }
    let mut entry = request.entry;
    let holding: Option<String> = db
        .query_row(
            "SELECT id FROM merge_train_v1 WHERE task_id=?1 AND state NOT IN ('failed','removed')",
            [&entry.task_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(holding) = holding {
        bail!(refuse(
            &entry.task_id,
            format!("its landing {holding} is already on the merge train")
        ));
    }
    match (entry.lander, request.decision, &switch) {
        (Lander::Ceo, Some(decision), away::Switch::On { .. }) => {
            entry.away_decision = Some(away::record_landing(db, &decision, &entry.task_id, now)?);
        }
        (Lander::Ceo, None, away::Switch::On { .. }) => {
            bail!(AwayError::Invalid(
                "while Away is on, the CEO lands only with the evidence its decision rests on"
                    .into(),
            ));
        }
        _ => {}
    }
    entry.position = db.query_row(
        "SELECT COALESCE(MAX(position),0)+1 FROM merge_train_v1 WHERE project_id=?1",
        [&entry.project_id],
        |row| row.get(0),
    )?;
    entry.state = EntryState::Queued;
    write_entry(db, &entry)?;
    Ok(entry)
}

fn in_transaction<T>(
    db: &mut Connection,
    change: impl FnOnce(&Connection) -> StateResult<T>,
) -> StateResult<T> {
    let tx = db.transaction()?;
    let done = change(&tx)?;
    tx.commit()?;
    Ok(done)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandRequest {
    pub id: String,
    #[serde(default)]
    pub evidence: Option<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("task {task_id} cannot land: {reason}")]
pub struct LandingRefused {
    pub task_id: String,
    pub reason: String,
}

fn refuse(task_id: &str, reason: impl Into<String>) -> anyhow::Error {
    LandingRefused {
        task_id: task_id.into(),
        reason: reason.into(),
    }
    .into()
}

fn unpassed_checks(report: &QuestChecks) -> Vec<String> {
    let last_verify = report
        .stages
        .iter()
        .rposition(|stage| stage.kind == TaskStepKind::Verify);
    report
        .stages
        .iter()
        .enumerate()
        .filter(|(index, stage)| {
            stage.kind == TaskStepKind::Plan || last_verify.is_some_and(|last| *index >= last)
        })
        .flat_map(|(_, stage)| &stage.checks)
        .filter(|check| !matches!(check.outcome, CheckOutcome::Passed(_)))
        .map(|check| check.id.clone())
        .collect()
}

impl TaskService {
    pub async fn land(&self, task_id: &str, request: LandRequest, lander: Lander) -> Result<Entry> {
        validate_id(&request.id)?;
        ensure!(
            request.id.len() <= MAX_LANDING_ID_BYTES,
            "a landing id is at most {MAX_LANDING_ID_BYTES} bytes"
        );
        if let Some(evidence) = &request.evidence {
            bounded_text(evidence, MAX_EVIDENCE_BYTES, false)?;
        }
        let _guard = self.operations.lock().await;
        let existing_id = request.id.clone();
        if let Some(existing) = self
            .store
            .call(move |db, _| read_entry(db, &existing_id))
            .await?
        {
            ensure!(
                existing.task_id == task_id && existing.lander == lander,
                "this landing id already lands another task"
            );
            return Ok(existing);
        }
        let task = self.load(task_id).await?;
        let record = &task.record;
        if record.state != TaskState::Ready {
            bail!(refuse(
                task_id,
                format!(
                    "it is {}, and only a ready task lands",
                    serde_json::to_value(record.state)?
                        .as_str()
                        .unwrap_or_default()
                )
            ));
        }
        if !record.worktree.as_ref().is_some_and(|worktree| {
            worktree.state == "ready" && record.cleanup == CleanupState::Retained
        }) {
            bail!(refuse(task_id, "its worktree is no longer retained"));
        }
        if self.gates.has_merged(&record.worktree_project_id).await? {
            bail!(refuse(task_id, "it has already landed"));
        }
        match record.checking.as_ref().map(|checking| checking.tier) {
            Some(CheckingTier::Mechanical | CheckingTier::Standard) => {}
            Some(tier) => bail!(refuse(
                task_id,
                format!(
                    "the {} tier lands through the merge train and the owner's approval, which are not built yet",
                    tier.name()
                )
            )),
            None => bail!(refuse(
                task_id,
                "it has no recorded checking tier, so it counts as critical and waits for the owner"
            )),
        }
        let unpassed = unpassed_checks(&self.checks(task_id).await?);
        if !unpassed.is_empty() {
            bail!(refuse(
                task_id,
                format!(
                    "these required checks have not passed: {}",
                    unpassed.join(", ")
                )
            ));
        }
        let gate_id = record
            .gate_id
            .clone()
            .ok_or_else(|| refuse(task_id, "it has no verification receipt"))?;
        let fingerprint = record
            .verified_fingerprint
            .clone()
            .ok_or_else(|| refuse(task_id, "it has no verified fingerprint"))?;
        let worktree = record
            .worktree
            .as_ref()
            .ok_or_else(|| refuse(task_id, "its worktree is no longer retained"))?;
        let committed = match self
            .gates
            .assert_fresh(&record.worktree_project_id, &gate_id)
            .await
        {
            Ok(_) => None,
            Err(error) => match self.committed_head(task_id, worktree, &fingerprint).await? {
                Some(head) => Some(head),
                None => bail!(refuse(
                    task_id,
                    format!("its verification receipt is stale: {error}")
                )),
            },
        };
        if lander == Lander::Ceo
            && self
                .gates
                .may_have_merged(&record.worktree_project_id)
                .await?
        {
            bail!(refuse(
                task_id,
                "a merge of its pull request may already have happened, so only the owner lands it again, after he inspects the pull request"
            ));
        }
        let ended = task_id.to_owned();
        if lander == Lander::Ceo
            && let Some(prior) = self.store.call(move |db, _| last_ended(db, &ended)).await?
            && self
                .gates
                .may_have_shipped(&prior.worktree_project_id, &prior.operation("ship"))
                .await?
        {
            bail!(refuse(
                task_id,
                "a push of its last landing may already have happened, so only the owner lands it again, after he inspects its branch and pull request"
            ));
        }
        let decision = match (lander, &request.evidence) {
            (Lander::Ceo, Some(evidence)) => Some(DecisionRequest {
                id: request.id.clone(),
                question: format!("Land task {task_id}, {}?", clip(&record.title, 128)),
                options: LAND_OPTIONS.iter().map(|option| (*option).into()).collect(),
                decided: LAND_OPTIONS[0].into(),
                evidence: evidence.clone(),
                deletes_data: false,
                subject: Subject::Landing {
                    task_id: task_id.into(),
                },
            }),
            _ => None,
        };
        let entry = Entry {
            id: request.id,
            project_id: record.project_id.clone(),
            position: 0,
            task_id: task_id.into(),
            state: EntryState::Queued,
            lander,
            worktree_project_id: record.worktree_project_id.clone(),
            branch: format!("goblins/{task_id}"),
            fingerprint,
            gate: task.spec.gate.clone(),
            title: text::title(&record.title, task_id),
            body: text::body(&format!(
                "Goblins task {task_id}, verified and reviewed on worktree fingerprint {}.\n\n{}\n",
                record.verified_fingerprint.as_deref().unwrap_or_default(),
                clip(&task.spec.instruction, MAX_BODY_INSTRUCTION_BYTES)
            )),
            evidence: request.evidence,
            head: committed,
            gate_id: None,
            reason: None,
            away_decision: None,
            note: None,
            deadline_ms: None,
            has_possible_merge: false,
        };
        self.store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let entry = enqueue(&tx, Enqueue { entry, decision }, clock.now_ms());
                if entry.is_ok() {
                    tx.commit()?;
                }
                Ok(entry)
            })
            .await?
    }

    async fn committed_head(
        &self,
        task_id: &str,
        worktree: &ManagedWorktree,
        fingerprint: &str,
    ) -> Result<Option<String>> {
        let task = task_id.to_owned();
        let prior = self.store.call(move |db, _| last_ended(db, &task)).await?;
        let Some(prior) = prior.filter(|prior| prior.fingerprint == fingerprint) else {
            return Ok(None);
        };
        let head = match prior.head.clone() {
            Some(head) => head,
            None => match self
                .gates
                .commit_status(&prior.worktree_project_id, &prior.operation("commit"))
                .await
            {
                Ok(commit) if commit.state == "committed" => match commit.head {
                    Some(head) => head,
                    None => return Ok(None),
                },
                _ => return Ok(None),
            },
        };
        let repo = self.projects.worktree_repo(worktree).await?;
        let inspected = repo.clone();
        let (info, current) = tokio::task::spawn_blocking(move || {
            Ok::<_, anyhow::Error>((
                workspace::inspect(&inspected)?,
                workspace::fingerprint(&inspected)?,
            ))
        })
        .await??;
        let status = git_read(
            &repo,
            &[
                "status",
                "--porcelain",
                "--untracked-files=normal",
                "--ignore-submodules=all",
            ],
            64 * 1024,
        )
        .await?
        .checked()?;
        Ok((info.head.as_deref() == Some(head.as_str())
            && current.digest == fingerprint
            && status.is_empty())
        .then_some(head))
    }

    pub async fn train(&self, project_id: &str) -> Result<Train> {
        self.projects.get(project_id).await?;
        let project_id = project_id.to_owned();
        Ok(self.store.call(move |db, _| train(db, &project_id)).await?)
    }

    pub async fn landing(&self, id: &str) -> Result<Entry> {
        let id = id.to_owned();
        self.store
            .call(move |db, _| read_entry(db, &id))
            .await?
            .context("no merge train entry has that id")
    }

    pub async fn remove_landing(&self, id: &str) -> Result<Entry> {
        let entry = self.landing(id).await?;
        let has_possible_merge =
            matches!(entry.state, EntryState::Requested | EntryState::Uncertain)
                && self
                    .gates
                    .may_have_landed(
                        &entry.worktree_project_id,
                        &entry.operation("ship"),
                        &entry.operation("merge"),
                    )
                    .await?;
        let id = id.to_owned();
        let event = Event::Removed { has_possible_merge };
        let removed = self
            .store
            .call(move |db, clock| in_transaction(db, |tx| record(tx, &id, &event, clock.now_ms())))
            .await?;
        removed.context(
            "only a queued, verifying, merge-queued, uncertain or parked entry can be removed",
        )
    }

    pub async fn tick_landing(&self) -> Result<()> {
        let switch = self.store.call(|db, _| away::read_switch(db)).await?;
        if switch.require_readable().is_err() {
            return Ok(());
        }
        let entries = self.store.call(|db, _| open_entries(db)).await?;
        let mut projects: Vec<String> = entries
            .iter()
            .map(|entry| entry.project_id.clone())
            .collect();
        projects.dedup();
        for project_id in projects {
            self.store
                .call(move |db, clock| {
                    in_transaction(db, |tx| start_next(tx, &project_id, clock.now_ms()))
                })
                .await?;
        }
        let entries = self.store.call(|db, _| open_entries(db)).await?;
        let now = self.store.call(|_, clock| Ok(clock.now_ms())).await?;
        let mut unrecorded = Vec::new();
        for entry in entries {
            let Some(due) = due(entry.state) else {
                continue;
            };
            let event = match entry.deadline_ms {
                Some(deadline) if now >= deadline => Event::Unconfirmed {
                    reason: format!(
                        "its {} step did not finish by its deadline{}",
                        due.step(),
                        entry
                            .note
                            .as_deref()
                            .map(|note| format!("; the last attempt said: {note}"))
                            .unwrap_or_default()
                    ),
                },
                _ => match self.perform(&entry, due).await {
                    Ok(Some(event)) => event,
                    Ok(None) => continue,
                    Err(error) => Event::Retry {
                        note: clip(&visible(&format!("{error:#}")), MAX_NOTE_BYTES),
                    },
                },
            };
            let id = entry.id.clone();
            if let Err(error) = self
                .store
                .call(move |db, clock| {
                    in_transaction(db, |tx| record(tx, &id, &event, clock.now_ms()))
                })
                .await
            {
                unrecorded.push(format!("{}: {error:#}", entry.id));
            }
        }
        ensure!(
            unrecorded.is_empty(),
            "the merge train could not record {}",
            unrecorded.join("; ")
        );
        Ok(())
    }

    async fn perform(&self, entry: &Entry, due: Due) -> Result<Option<Event>> {
        let project = &entry.worktree_project_id;
        let unconfirmed = |reason: Option<String>| Event::Unconfirmed {
            reason: reason.unwrap_or_else(|| "the outcome could not be confirmed".into()),
        };
        Ok(Some(match due {
            Due::Commit => {
                let request = CommitRequest {
                    operation_id: entry.operation("commit"),
                    branch: entry.branch.clone(),
                    message: format!("{}\n\nGoblins task {}.\n", entry.title, entry.task_id),
                    expected_fingerprint: entry.fingerprint.clone(),
                };
                let commit = self.gates.commit(project, request).await?;
                match (commit.state.as_str(), commit.head) {
                    ("committed", Some(head)) => Event::Committed { head },
                    _ => unconfirmed(commit.error),
                }
            }
            Due::Verify => {
                let mut request = entry.gate.clone();
                request.id = entry.operation("verify");
                match self.gates.run(project, request).await {
                    Err(error) => return Err(error),
                    Ok(gate) => match gate.status.as_str() {
                        "dispatching" | "queued" | "running" | "cancelling" => return Ok(None),
                        "passed" => match (gate.head, gate.verified_fingerprint) {
                            (Some(head), Some(fingerprint))
                                if Some(&head) == entry.head.as_ref()
                                    && fingerprint == entry.fingerprint =>
                            {
                                Event::Verified {
                                    gate_id: gate.id,
                                    head,
                                    fingerprint,
                                }
                            }
                            _ => Event::Failed {
                                reason: "the verification after the commit ran on another head or on other content".into(),
                            },
                        },
                        "uncertain" => unconfirmed(gate.error),
                        status => Event::Failed {
                            reason: format!(
                                "the verification after the commit is {status}: {}",
                                gate.error.unwrap_or_default()
                            ),
                        },
                    },
                }
            }
            Due::Ship => {
                let request = ShipRequest {
                    operation_id: entry.operation("ship"),
                    gate_id: entry
                        .gate_id
                        .clone()
                        .context("a shipping entry has no gate")?,
                    title: entry.title.clone(),
                    body: entry.body.clone(),
                    draft: false,
                    branch: Some(entry.branch.clone()),
                };
                let ship = self.gates.ship(project, request).await?;
                match ship.state.as_str() {
                    "created" => Event::Shipped,
                    "failed" => Event::Failed {
                        reason: ship.error.unwrap_or_default(),
                    },
                    _ => unconfirmed(ship.error),
                }
            }
            Due::Merge => {
                let request = MergeRequest {
                    operation_id: entry.operation("merge"),
                    ship_operation_id: entry.operation("ship"),
                    gate_id: entry
                        .gate_id
                        .clone()
                        .context("a merging entry has no gate")?,
                    expected_head: entry.head.clone().context("a merging entry has no head")?,
                    auto: false,
                    ready: true,
                    subject: Some(entry.title.clone()),
                    body: Some(entry.body.clone()),
                };
                match self.gates.merge(project, request).await {
                    Ok(merge) => merge_event(&merge.state, merge.error),
                    Err(error) => match error.downcast::<CriticalMergeRefused>() {
                        Ok(refused) => Event::NeedsOwner {
                            reason: refused.to_string(),
                        },
                        Err(error) => return Err(error),
                    },
                }
            }
            Due::MergeStatus => {
                let merge = self
                    .gates
                    .merge_status(project, &entry.operation("merge"))
                    .await?;
                match merge.state.as_str() {
                    "requested" => return Ok(None),
                    state => merge_event(state, merge.error),
                }
            }
        }))
    }
}

fn merge_event(state: &str, error: Option<String>) -> Event {
    match state {
        "merged" => Event::Merged,
        "requested" => Event::MergeRequested,
        "head_changed" => Event::Failed {
            reason: error.unwrap_or_else(|| "the pull request head changed".into()),
        },
        _ => Event::Unconfirmed {
            reason: error.unwrap_or_else(|| "the merge outcome could not be confirmed".into()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet, HashMap};

    const TASKS: [(&str, &str); 3] = [("a", "p"), ("b", "p"), ("c", "q")];
    const PROJECTS: [&str; 2] = ["p", "q"];
    const DEPTH: usize = 8;
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const OTHER_HEAD: &str = "2222222222222222222222222222222222222222";

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    enum Answer {
        Done,
        Running,
        OtherHead,
        OtherContent,
        Requested,
        Critical,
        HeadChanged,
        Refused,
        Unconfirmed,
        Error,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Action {
        Land(usize),
        Start(usize),
        Tick(usize, Answer),
        CrashAfter(usize, Answer),
        CrashDuring(usize),
        Expire(usize),
        Remove(usize),
    }

    #[derive(Clone, Default)]
    struct World {
        answers: BTreeMap<String, Answer>,
        invocations: BTreeMap<String, u32>,
        merged_tasks: BTreeSet<String>,
    }

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct Row {
        id: String,
        task_id: String,
        project_id: String,
        position: i64,
        state: EntryState,
        head: Option<String>,
        gate_id: Option<String>,
    }

    type Seen = HashMap<(Vec<Row>, Vec<(String, String)>, Vec<(String, Answer)>), usize>;

    fn connection() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        for migration in crate::away::SCHEMA
            .migrations
            .iter()
            .chain(SCHEMA.migrations)
        {
            db.execute_batch(migration).unwrap();
        }
        db
    }

    fn rows(db: &Connection) -> Vec<Row> {
        let mut query = db
            .prepare("SELECT data FROM merge_train_v1 ORDER BY project_id,position")
            .unwrap();
        query
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|data| {
                let entry: Entry = serde_json::from_str(&data.unwrap()).unwrap();
                Row {
                    id: entry.id,
                    task_id: entry.task_id,
                    project_id: entry.project_id,
                    position: entry.position,
                    state: entry.state,
                    head: entry.head,
                    gate_id: entry.gate_id,
                }
            })
            .collect()
    }

    fn ends(db: &Connection) -> Vec<(String, String)> {
        let mut query = db
            .prepare("SELECT entry_id,state FROM merge_train_ends_v1 ORDER BY seq")
            .unwrap();
        query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn is_live(row: &Row) -> bool {
        !matches!(row.state, EntryState::Failed | EntryState::Removed)
    }

    fn live(rows: &[Row], task: &str) -> Option<Row> {
        rows.iter()
            .find(|row| row.task_id == task && is_live(row))
            .cloned()
    }

    fn step(due: Due) -> &'static str {
        match due {
            Due::Commit => "commit",
            Due::Verify => "verify",
            Due::Ship => "ship",
            Due::Merge | Due::MergeStatus => "merge",
        }
    }

    fn answers(due: Due) -> &'static [Answer] {
        use Answer::*;
        match due {
            Due::Commit => &[Done, Error, Unconfirmed],
            Due::Ship => &[Done, Refused, Error, Unconfirmed],
            Due::Verify => &[
                Done,
                Running,
                OtherHead,
                OtherContent,
                Refused,
                Error,
                Unconfirmed,
            ],
            Due::Merge => &[Done, Requested, Critical, Error, Unconfirmed],
            Due::MergeStatus => &[Done, Requested, HeadChanged, Error, Unconfirmed],
        }
    }

    fn event(due: Due, answer: Answer, entry: &Entry) -> Option<Event> {
        let reason = || format!("{answer:?}");
        Some(match (due, answer) {
            (_, Answer::Running) | (Due::MergeStatus, Answer::Requested) => return None,
            (_, Answer::Error) => Event::Retry { note: reason() },
            (_, Answer::Unconfirmed) => Event::Unconfirmed { reason: reason() },
            (_, Answer::Refused | Answer::HeadChanged) => Event::Failed { reason: reason() },
            (Due::Commit, _) => Event::Committed { head: HEAD.into() },
            (Due::Verify, Answer::OtherHead) => Event::Verified {
                gate_id: entry.operation("verify"),
                head: OTHER_HEAD.into(),
                fingerprint: entry.fingerprint.clone(),
            },
            (Due::Verify, Answer::OtherContent) => Event::Verified {
                gate_id: entry.operation("verify"),
                head: HEAD.into(),
                fingerprint: "other content".into(),
            },
            (Due::Verify, _) => Event::Verified {
                gate_id: entry.operation("verify"),
                head: HEAD.into(),
                fingerprint: entry.fingerprint.clone(),
            },
            (Due::Ship, _) => Event::Shipped,
            (Due::Merge, Answer::Requested) => Event::MergeRequested,
            (Due::Merge, Answer::Critical) => Event::NeedsOwner { reason: reason() },
            (Due::Merge | Due::MergeStatus, _) => Event::Merged,
        })
    }

    fn invoke(world: &mut World, task: &str, operation: &str, due: Due, chosen: Answer) -> Answer {
        let stored = world.answers.get(operation).copied();
        if chosen == Answer::Error {
            return chosen;
        }
        let answer = match (stored, due) {
            (Some(Answer::Requested), Due::MergeStatus) => chosen,
            (Some(stored), _) => stored,
            (None, _) => {
                *world.invocations.entry(operation.into()).or_default() += 1;
                chosen
            }
        };
        world.answers.insert(operation.into(), answer);
        if matches!(due, Due::Merge | Due::MergeStatus)
            && matches!(answer, Answer::Done | Answer::Unconfirmed)
        {
            world.merged_tasks.insert(task.into());
        }
        answer
    }

    fn actions(rows: &[Row]) -> Vec<Action> {
        let mut found = Vec::new();
        for (index, (task, _)) in TASKS.iter().enumerate() {
            found.push(Action::Land(index));
            found.push(Action::Remove(index));
            if let Some(due) = live(rows, task).and_then(|row| due(row.state)) {
                for answer in answers(due) {
                    found.push(Action::Tick(index, *answer));
                    found.push(Action::CrashAfter(index, *answer));
                }
                if matches!(due, Due::Commit | Due::Ship | Due::Merge) {
                    found.push(Action::CrashDuring(index));
                }
                found.push(Action::Expire(index));
            }
        }
        found.extend((0..PROJECTS.len()).map(Action::Start));
        found
    }

    #[test]
    fn a_step_has_an_hour_a_verification_twelve_hours_and_a_merge_queue_a_day() {
        let hour = 60 * 60 * 1000;
        let cases = [
            (EntryState::Committing, Some(hour)),
            (EntryState::Verifying, Some(12 * hour)),
            (EntryState::Shipping, Some(hour)),
            (EntryState::Merging, Some(hour)),
            (EntryState::Requested, Some(24 * hour)),
            (EntryState::Queued, None),
            (EntryState::Uncertain, None),
            (EntryState::AwaitingOwner, None),
            (EntryState::Landed, None),
            (EntryState::Failed, None),
            (EntryState::Removed, None),
        ];
        for (state, after_ms) in cases {
            assert_eq!(
                due(state).map(Due::deadline_after_ms),
                after_ms,
                "{state:?}"
            );
        }
        let db = connection();
        let entry = landing("a", "p", 0);
        enqueue(
            &db,
            Enqueue {
                entry: entry.clone(),
                decision: None,
            },
            0,
        )
        .unwrap();

        start_next(&db, "p", 5_000).unwrap();
        let started = read_entry(&db, &entry.id).unwrap().unwrap();

        assert_eq!(started.state, EntryState::Committing);
        assert_eq!(started.deadline_ms, Some(5_000 + hour));
    }

    fn landing(task: &str, project: &str, attempt: usize) -> Entry {
        Entry {
            id: format!("{task}-{attempt}"),
            project_id: project.into(),
            position: 0,
            task_id: task.into(),
            state: EntryState::Queued,
            lander: Lander::Owner,
            worktree_project_id: format!("worktree-{task}"),
            branch: format!("goblins/{task}"),
            fingerprint: "fingerprint".into(),
            gate: RunGate {
                id: "verify".into(),
                argv: vec!["/bin/true".into()],
                resources: Default::default(),
                priority: 0,
                environment_digest: "model".into(),
            },
            title: task.into(),
            body: task.into(),
            evidence: None,
            head: None,
            gate_id: None,
            reason: None,
            away_decision: None,
            note: None,
            deadline_ms: None,
            has_possible_merge: false,
        }
    }

    fn apply(db: &Connection, world: &mut World, action: Action) -> Option<Option<Due>> {
        let rows = rows(db);
        match action {
            Action::Land(index) => {
                let (task, project) = TASKS[index];
                if live(&rows, task).is_some() || world.merged_tasks.contains(task) {
                    return None;
                }
                let attempt = rows.iter().filter(|row| row.task_id == task).count();
                let mut entry = landing(task, project, attempt);
                let is_committed = world.answers.iter().any(|(operation, answer)| {
                    operation.starts_with(&format!("{task}-"))
                        && operation.ends_with("-commit")
                        && *answer == Answer::Done
                });
                entry.head = last_ended(db, task)
                    .unwrap()
                    .and_then(|prior| prior.head)
                    .or_else(|| is_committed.then(|| HEAD.into()));
                let request = Enqueue {
                    entry,
                    decision: None,
                };
                enqueue(db, request, 0).unwrap();
                Some(None)
            }
            Action::Start(project) => {
                start_next(db, PROJECTS[project], 0).unwrap();
                Some(None)
            }
            Action::Remove(index) => {
                let row = live(&rows, TASKS[index].0)?;
                record(
                    db,
                    &row.id,
                    &Event::Removed {
                        has_possible_merge: false,
                    },
                    0,
                )
                .unwrap();
                Some(None)
            }
            Action::Expire(index) => {
                let row = live(&rows, TASKS[index].0)?;
                read_entry(db, &row.id).unwrap().unwrap().deadline_ms?;
                let event = Event::Unconfirmed {
                    reason: "its step did not finish by its deadline".into(),
                };
                record(db, &row.id, &event, 0).unwrap();
                Some(None)
            }
            Action::Tick(index, chosen) | Action::CrashAfter(index, chosen) => {
                let row = live(&rows, TASKS[index].0)?;
                let due = due(row.state)?;
                let current = read_entry(db, &row.id).unwrap().unwrap();
                let operation = current.operation(step(due));
                let answer = invoke(world, TASKS[index].0, &operation, due, chosen);
                if let (Action::Tick(..), Some(event)) = (action, event(due, answer, &current)) {
                    record(db, &row.id, &event, 0).unwrap();
                }
                Some(Some(due))
            }
            Action::CrashDuring(index) => {
                let row = live(&rows, TASKS[index].0)?;
                let due = due(row.state)?;
                let operation = read_entry(db, &row.id)
                    .unwrap()
                    .unwrap()
                    .operation(step(due));
                invoke(world, TASKS[index].0, &operation, due, Answer::Unconfirmed);
                Some(Some(due))
            }
        }
    }

    fn check(
        before: &[Row],
        after: &[Row],
        ended: &[(String, String)],
        world: &World,
        action: Action,
        at: &dyn Fn() -> String,
    ) {
        for project in PROJECTS {
            let active = after
                .iter()
                .filter(|row| row.project_id == project && row.state.is_active())
                .count();
            assert!(active <= 1, "two active entries in {project}: {}", at());
        }
        for (task, _) in TASKS {
            let live = after
                .iter()
                .filter(|row| row.task_id == task && is_live(row))
                .count();
            assert!(live <= 1, "task {task} has {live} live entries: {}", at());
        }
        for row in after {
            let Some(old) = before.iter().find(|old| old.id == row.id) else {
                assert_eq!(row.state, EntryState::Queued, "{}", at());
                continue;
            };
            match old.state {
                EntryState::Uncertain | EntryState::AwaitingOwner => assert!(
                    row.state == old.state || row.state == EntryState::Removed,
                    "a {:?} entry became {:?} without the owner: {}",
                    old.state,
                    row.state,
                    at()
                ),
                EntryState::Landed | EntryState::Failed | EntryState::Removed => {
                    assert_eq!(row.state, old.state, "an ended entry changed: {}", at())
                }
                EntryState::Committing | EntryState::Shipping | EntryState::Merging => assert_ne!(
                    row.state,
                    EntryState::Removed,
                    "an entry was removed while its step could be acting: {}",
                    at()
                ),
                EntryState::Queued if row.state == EntryState::Committing => assert!(
                    before
                        .iter()
                        .filter(|other| other.project_id == row.project_id
                            && other.state == EntryState::Queued)
                        .all(|other| other.position >= row.position),
                    "an entry started ahead of an earlier one: {}",
                    at()
                ),
                _ => {}
            }
            if matches!(
                row.state,
                EntryState::Shipping
                    | EntryState::Merging
                    | EntryState::Requested
                    | EntryState::AwaitingOwner
                    | EntryState::Landed
            ) {
                assert!(
                    row.head.as_deref() == Some(HEAD) && row.gate_id.is_some(),
                    "{:?} without a verified commit on its own head: {}",
                    row.state,
                    at()
                );
            }
            if let Action::Tick(_, Answer::Error) = action {
                assert_eq!(row.state, old.state, "an error moved an entry: {}", at());
            }
            if row.state == EntryState::Landed && old.state != EntryState::Landed {
                assert_eq!(
                    world.answers.get(&format!("{}-merge", row.id)),
                    Some(&Answer::Done),
                    "landed without a confirmed merge: {}",
                    at()
                );
            }
        }
        let unique: BTreeSet<_> = ended.iter().collect();
        assert_eq!(
            unique.len(),
            ended.len(),
            "an end woke the CEO twice: {}",
            at()
        );
        assert!(
            world.invocations.values().all(|count| *count == 1),
            "an operation ran twice: {}",
            at()
        );
        for (task, _) in TASKS {
            let commits = world
                .answers
                .iter()
                .filter(|(operation, answer)| {
                    operation.starts_with(&format!("{task}-"))
                        && operation.ends_with("-commit")
                        && **answer == Answer::Done
                })
                .count();
            assert!(commits <= 1, "task {task} was committed twice: {}", at());
        }
    }

    fn reached(
        before: &[Row],
        after: &[Row],
        action: Action,
        done: Option<Due>,
    ) -> Vec<&'static str> {
        let count = |state: EntryState| after.iter().filter(|row| row.state == state).count();
        let mut found = Vec::new();
        if after
            .iter()
            .filter(|row| row.project_id == "p" && row.state.is_active())
            .count()
            == 1
            && after
                .iter()
                .any(|row| row.project_id == "p" && row.state == EntryState::Queued)
        {
            found.push("an entry queued behind an active one");
        }
        if count(EntryState::Landed) > 0 {
            found.push("a landed entry");
        }
        if count(EntryState::Uncertain) > 0 && count(EntryState::Queued) > 0 {
            found.push("an uncertain entry holding its train");
        }
        if count(EntryState::AwaitingOwner) > 0 {
            found.push("a parked critical entry");
        }
        if after.iter().any(|row| row.id.ends_with("-1")) {
            found.push("a second entry for a task that did not land");
        }
        if let Action::Tick(_, Answer::Error) = action {
            found.push("a step retried after an error");
        }
        if let Action::Expire(index) = action
            && live(after, TASKS[index].0).is_some_and(|row| row.state == EntryState::Uncertain)
        {
            found.push("an entry past its deadline");
        }
        if matches!(action, Action::Remove(..))
            && before.iter().any(|old| {
                matches!(old.state, EntryState::Verifying | EntryState::Requested)
                    && after
                        .iter()
                        .any(|row| row.id == old.id && row.state == EntryState::Removed)
            })
        {
            found.push("a verifying or merge-queued entry removed by the owner");
        }
        if after.iter().any(|row| {
            row.state == EntryState::Verifying
                && row.id.ends_with("-1")
                && !before
                    .iter()
                    .any(|old| old.id == row.id && old.state != EntryState::Queued)
        }) {
            found.push("a landing resumed from its committed head");
        }
        if matches!(action, Action::Tick(..))
            && done == Some(Due::Merge)
            && before.iter().any(|row| row.state == EntryState::Merging)
            && after.iter().any(|row| row.state == EntryState::Uncertain)
        {
            found.push("a merge that is uncertain");
        }
        found
    }

    fn explore(
        db: &Connection,
        world: &World,
        trace: &str,
        depth: usize,
        seen: &mut Seen,
        covered: &mut BTreeSet<&'static str>,
    ) {
        let before = rows(db);
        for action in actions(&before) {
            db.execute_batch("SAVEPOINT model").unwrap();
            let mut next_world = world.clone();
            if let Some(done) = apply(db, &mut next_world, action) {
                let after = rows(db);
                let ended = ends(db);
                let at = || format!("{trace} -> {action:?}");
                check(&before, &after, &ended, &next_world, action, &at);
                covered.extend(reached(&before, &after, action, done));
                let key = (
                    after,
                    ended,
                    next_world
                        .answers
                        .iter()
                        .map(|(operation, answer)| (operation.clone(), *answer))
                        .collect(),
                );
                let remaining = DEPTH - depth - 1;
                if remaining > 0 && seen.get(&key).is_none_or(|explored| *explored < remaining) {
                    seen.insert(key, remaining);
                    explore(db, &next_world, &at(), depth + 1, seen, covered);
                }
            }
            db.execute_batch("ROLLBACK TO model; RELEASE model")
                .unwrap();
        }
    }

    #[test]
    fn every_bounded_sequence_of_landings_ticks_crashes_and_removals_keeps_the_train_on_the_real_store()
     {
        let db = connection();
        let mut seen = Seen::new();
        let mut covered = BTreeSet::new();

        explore(&db, &World::default(), "start", 0, &mut seen, &mut covered);

        assert!(seen.len() > 2_000, "explored {} states", seen.len());
        assert_eq!(
            covered,
            BTreeSet::from([
                "an entry queued behind an active one",
                "a landed entry",
                "an uncertain entry holding its train",
                "a parked critical entry",
                "a second entry for a task that did not land",
                "a merge that is uncertain",
                "a step retried after an error",
                "a landing resumed from its committed head",
                "an entry past its deadline",
                "a verifying or merge-queued entry removed by the owner",
            ])
        );
    }

    const TRAIN_FIXTURE: &str = include_str!("../../../../apps/web/src/gallery/merge-train.json");

    #[test]
    fn the_web_fixture_of_a_project_train_holds_exactly_what_the_engine_writes() {
        let fixture: serde_json::Value = serde_json::from_str(TRAIN_FIXTURE).unwrap();

        let train: Train = serde_json::from_value(fixture.clone()).unwrap();

        assert_eq!(serde_json::to_value(&train).unwrap(), fixture);
        let states: BTreeSet<EntryState> = train.entries.iter().map(|entry| entry.state).collect();
        for state in [
            EntryState::Queued,
            EntryState::Uncertain,
            EntryState::AwaitingOwner,
            EntryState::Failed,
            EntryState::Landed,
        ] {
            assert!(
                states.contains(&state),
                "the fixture shows no {state:?} entry"
            );
        }
        assert!(
            train
                .entries
                .windows(2)
                .all(|pair| pair[0].position < pair[1].position)
        );
    }

    #[test]
    fn a_project_train_lists_open_entries_and_only_its_latest_ended_ones() {
        let db = connection();
        for attempt in 0..30 {
            let mut entry = landing("a", "p", attempt);
            entry.position = attempt as i64 + 1;
            entry.state = EntryState::Failed;
            write_entry(&db, &entry).unwrap();
        }
        let mut queued = landing("a", "p", 30);
        queued.position = 31;
        write_entry(&db, &queued).unwrap();
        let mut elsewhere = landing("c", "q", 0);
        elsewhere.position = 1;
        write_entry(&db, &elsewhere).unwrap();

        let listed = train(&db, "p").unwrap();

        assert_eq!(listed.entries.len(), MAX_ENDED_LISTED as usize + 1);
        assert_eq!(listed.entries.first().unwrap().position, 11);
        assert_eq!(listed.entries.last().unwrap().state, EntryState::Queued);
        assert_eq!(listed.open_not_listed, 0);
    }

    #[test]
    fn a_project_train_lists_at_most_a_hundred_open_entries_with_clipped_visible_text() {
        let db = connection();
        for attempt in 0..103 {
            let mut entry = landing(&format!("task-{attempt}"), "p", 0);
            entry.position = attempt as i64 + 1;
            entry.title = format!("{}\u{202e}", "t".repeat(300));
            entry.reason = Some(format!("\u{1b}[31m{}", "r".repeat(2000)));
            entry.note = Some(format!("line\nnext{}", "n".repeat(2000)));
            write_entry(&db, &entry).unwrap();
        }

        let listed = train(&db, "p").unwrap();

        assert_eq!(listed.entries.len(), 100);
        assert_eq!(listed.entries.last().unwrap().position, 100);
        assert_eq!(listed.open_not_listed, 3);
        let first = &listed.entries[0];
        assert_eq!(first.title, "t".repeat(256));
        assert_eq!(
            first.reason.as_deref(),
            Some(format!("[31m{}", "r".repeat(1020)).as_str())
        );
        assert_eq!(
            first.note.as_deref(),
            Some(format!("line next{}", "n".repeat(1015)).as_str())
        );
    }

    #[test]
    fn a_verification_on_another_head_or_of_other_content_never_lets_the_entry_ship() {
        let mut entry = landing("a", "p", 0);
        entry.state = EntryState::Verifying;
        entry.head = Some(HEAD.into());
        let cases = [
            (OTHER_HEAD, "fingerprint", false),
            (HEAD, "other content", false),
            (HEAD, "fingerprint", true),
        ];
        for (head, fingerprint, is_shipping) in cases {
            let shipped = next(
                &entry,
                &Event::Verified {
                    gate_id: "gate".into(),
                    head: head.into(),
                    fingerprint: fingerprint.into(),
                },
            );

            assert_eq!(
                shipped.map(|shipped| shipped.state),
                is_shipping.then_some(EntryState::Shipping),
                "{head} {fingerprint}"
            );
        }
    }
}
