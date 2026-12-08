mod record;
mod report;
mod switch;

pub use record::{
    DecisionRequest, HoldRequest, OwnerCard, OwnersReason, PROPOSAL_OPTIONS, Record, StoredRecord,
    Subject,
};
pub use report::{
    DecisionLine, NeedsOwner, ReturnReport, SPENT_NOT_REPORTED, TaskLine, change_path,
};
pub use switch::{
    Ending, Event, MAX_OWNER_WORDS_CHARS, Moment, OwnerSurface, Refusal, Requester, Stretch,
    Switch, Switcher, Transition, owner_words, recovery, transition,
};

use crate::{
    portfolio_queue::ProposalDecision,
    questions::{Answer, Question},
    state::{Clock, Result as StateResult, StateError, StateStore},
};
use rusqlite::{Connection, OptionalExtension, params, types::Value as SqlValue};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;
use uuid::Uuid;

pub const MAX_CHANGE_BYTES: usize = 2000;

#[derive(Debug, Error)]
pub enum AwayError {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error(transparent)]
    State(#[from] StateError),
}

impl From<rusqlite::Error> for AwayError {
    fn from(error: rusqlite::Error) -> Self {
        Self::State(StateError::Database(error))
    }
}

impl From<serde_json::Error> for AwayError {
    fn from(error: serde_json::Error) -> Self {
        Self::State(StateError::Json(error))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoutedKind {
    Question,
    Proposal,
}

impl RoutedKind {
    fn name(self) -> &'static str {
        match self {
            RoutedKind::Question => "question",
            RoutedKind::Proposal => "proposal",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case", deny_unknown_fields)]
pub enum SwitchLogEntry {
    On {
        stretch: Stretch,
    },
    TurningOff {
        stretch: Stretch,
        ending: Ending,
    },
    Off {
        stretch: Stretch,
        ending: Ending,
    },
    Reset {
        stretch: Option<Stretch>,
        ending: Ending,
        unreadable: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub seq: i64,
    pub decision_seq: i64,
    pub text: String,
    pub changed_at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Raised {
    Question {
        project_id: String,
        question_id: String,
        task_id: Option<String>,
        prompt: String,
        choices: Vec<String>,
        recommended: Option<usize>,
    },
    Proposal {
        proposal_id: String,
        title: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AwayStatus {
    pub switch: Switch,
    pub records: Vec<StoredRecord>,
    pub raised_to_ceo: Vec<Raised>,
    pub last_report: Option<String>,
}

fn raised(db: &Connection, stretch: &Stretch) -> Result<Vec<Raised>, AwayError> {
    let mut raised = Vec::new();
    let mut questions = db.prepare(
        "SELECT r.task_id,q.question FROM away_routed_v1 r
         JOIN owner_questions q ON q.project_id=r.project_id AND q.id=r.item_id
         WHERE r.kind='question' AND r.stretch_id=?1 AND q.answer IS NULL
         ORDER BY q.created_at_ms,q.project_id,q.id",
    )?;
    let rows = questions.query_map([&stretch.id], |row| {
        Ok((row.get::<_, Option<String>>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (task_id, body) = row?;
        let question: Question = serde_json::from_str(&body)?;
        raised.push(Raised::Question {
            project_id: question.project_id,
            question_id: question.id,
            task_id,
            prompt: question.prompt,
            choices: question.choices,
            recommended: question.recommended,
        });
    }
    let mut proposals = db.prepare(
        "SELECT r.item_id,json_extract(p.body,'$.spec.title') FROM away_routed_v1 r
         JOIN portfolio_proposals_v1 p ON p.id=r.item_id
         WHERE r.kind='proposal' AND r.stretch_id=?1
           AND NOT EXISTS(SELECT 1 FROM portfolio_proposal_resolutions_v1 s WHERE s.proposal_id=p.id)
         ORDER BY p.rowid",
    )?;
    raised.extend(
        proposals
            .query_map([&stretch.id], |row| {
                Ok(Raised::Proposal {
                    proposal_id: row.get(0)?,
                    title: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?,
    );
    Ok(raised)
}

pub(crate) fn create_schema(db: &Connection) -> StateResult<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS away_switch_v1(singleton INTEGER PRIMARY KEY CHECK(singleton=1),stored TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS away_switch_log_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,stretch_id TEXT,entry TEXT NOT NULL CHECK(json_valid(entry)),at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS away_routed_v1(kind TEXT NOT NULL CHECK(kind IN ('question','proposal')),project_id TEXT NOT NULL,item_id TEXT NOT NULL,stretch_id TEXT NOT NULL,task_id TEXT,PRIMARY KEY(kind,project_id,item_id));
         CREATE INDEX IF NOT EXISTS away_routed_by_stretch_v1 ON away_routed_v1(stretch_id,kind);
         CREATE TABLE IF NOT EXISTS away_records_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,stretch_id TEXT NOT NULL,request_id TEXT NOT NULL,record TEXT NOT NULL CHECK(json_valid(record)),recorded_at_ms INTEGER NOT NULL,UNIQUE(stretch_id,request_id));
         CREATE TABLE IF NOT EXISTS away_reports_v1(stretch_id TEXT PRIMARY KEY,report TEXT NOT NULL CHECK(json_valid(report)),saved_at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS away_changes_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,record_seq INTEGER NOT NULL UNIQUE REFERENCES away_records_v1(seq),text TEXT NOT NULL,changed_at_ms INTEGER NOT NULL);",
    )?;
    db.execute(
        "INSERT OR IGNORE INTO away_switch_v1(singleton,stored) VALUES(1,?1)",
        [Switch::Off.encode()?],
    )?;
    Ok(())
}

pub(crate) fn read_switch(db: &Connection) -> StateResult<Switch> {
    let stored: Option<SqlValue> = db
        .query_row(
            "SELECT stored FROM away_switch_v1 WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match stored {
        Some(SqlValue::Text(text)) => Switch::decode(&text),
        Some(_) => Switch::Unreadable {
            reason: "its stored record is not text".into(),
        },
        None => Switch::Unreadable {
            reason: "its stored record is missing".into(),
        },
    })
}

pub(crate) fn require_readable(db: &Connection) -> StateResult<()> {
    read_switch(db)?
        .require_readable()
        .map_err(|refusal| StateError::InvalidInput(refusal.to_string()))
}

pub(crate) fn refuse_owner_question_while_away(db: &Connection) -> StateResult<()> {
    if read_switch(db)?.away_stretch().is_some() {
        return Err(StateError::InvalidInput(
            "Away is on, so nothing is asked of the owner: decide it yourself with goblins_away_decide, or record a step only he can take with goblins_away_hold".into(),
        ));
    }
    Ok(())
}

pub(crate) fn route_if_away(
    db: &Connection,
    kind: RoutedKind,
    project_id: &str,
    item_id: &str,
    task_id: Option<&str>,
) -> StateResult<()> {
    if let Some(stretch) = read_switch(db)?.away_stretch() {
        db.execute(
            "INSERT OR IGNORE INTO away_routed_v1(kind,project_id,item_id,stretch_id,task_id) VALUES(?1,?2,?3,?4,?5)",
            params![kind.name(), project_id, item_id, stretch.id, task_id],
        )?;
    }
    Ok(())
}

pub(crate) fn routed_while_away(
    db: &Connection,
    kind: RoutedKind,
) -> StateResult<BTreeSet<(String, String)>> {
    let Some(stretch) = read_switch(db)?.away_stretch().cloned() else {
        return Ok(BTreeSet::new());
    };
    let mut statement = db
        .prepare("SELECT project_id,item_id FROM away_routed_v1 WHERE kind=?1 AND stretch_id=?2")?;
    Ok(statement
        .query_map(params![kind.name(), stretch.id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn routed_task(
    db: &Connection,
    kind: RoutedKind,
    project_id: &str,
    item_id: &str,
    stretch: &Stretch,
) -> Result<Option<String>, AwayError> {
    let routed: Option<Option<String>> = db
        .query_row(
            "SELECT task_id FROM away_routed_v1 WHERE kind=?1 AND project_id=?2 AND item_id=?3 AND stretch_id=?4",
            params![kind.name(), project_id, item_id, stretch.id],
            |row| row.get(0),
        )
        .optional()?;
    routed.ok_or_else(|| {
        AwayError::NotFound(format!(
            "no {} was raised to you while this stretch of Away is on under that id",
            kind.name()
        ))
    })
}

fn write_switch(
    db: &Connection,
    switch: &Switch,
    entry: &SwitchLogEntry,
    now: i64,
) -> Result<(), AwayError> {
    db.execute(
        "UPDATE away_switch_v1 SET stored=?1 WHERE singleton=1",
        [switch.encode()?],
    )?;
    let stretch_id = match entry {
        SwitchLogEntry::On { stretch }
        | SwitchLogEntry::TurningOff { stretch, .. }
        | SwitchLogEntry::Off { stretch, .. } => Some(stretch.id.clone()),
        SwitchLogEntry::Reset { stretch, .. } => stretch.as_ref().map(|stretch| stretch.id.clone()),
    };
    db.execute(
        "INSERT INTO away_switch_log_v1(stretch_id,entry,at_ms) VALUES(?1,?2,?3)",
        params![stretch_id, serde_json::to_string(entry)?, now],
    )?;
    Ok(())
}

fn open_stretch(db: &Connection) -> Result<Option<Stretch>, AwayError> {
    let entry: Option<String> = db
        .query_row(
            "SELECT entry FROM away_switch_log_v1 l WHERE json_extract(entry,'$.to')='on'
               AND NOT EXISTS(SELECT 1 FROM away_reports_v1 r WHERE r.stretch_id=l.stretch_id)
             ORDER BY seq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match entry
        .as_deref()
        .map(serde_json::from_str::<SwitchLogEntry>)
        .transpose()?
    {
        Some(SwitchLogEntry::On { stretch }) => Ok(Some(stretch)),
        Some(_) => Err(AwayError::Invalid(
            "the switch log holds an unexpected entry".into(),
        )),
        None => Ok(None),
    }
}

fn owner_card_question(record: &Record) -> Option<(Question, &OwnerCard)> {
    let Record::LeftForOwner {
        what,
        why,
        evidence,
        options,
        recommended,
        card: Some(card),
        ..
    } = record
    else {
        return None;
    };
    Some((
        Question {
            id: card.question_id.clone(),
            project_id: card.project_id.clone(),
            prompt: format!(
                "{what}\n\nThis waited for you while you were away because {}.\n\nWhat the CEO found: {evidence}",
                why.plain()
            ),
            choices: options.clone(),
            recommended: options.iter().position(|option| option == recommended),
        },
        card,
    ))
}

fn save_report(
    db: &Connection,
    stretch: &Stretch,
    ending: &Ending,
    is_reset: bool,
    now: i64,
) -> Result<(), AwayError> {
    let built = report::build(db, stretch, ending, is_reset, now)?;
    db.execute(
        "INSERT INTO away_reports_v1(stretch_id,report,saved_at_ms) VALUES(?1,?2,?3)",
        params![stretch.id, serde_json::to_string(&built)?, now],
    )?;
    for stored in report::records(db, &stretch.id)? {
        if let Some((question, card)) = owner_card_question(&stored.record) {
            crate::questions::validate(&question)?;
            crate::questions::ask_in(db, &question, now)?;
            crate::ceo_wake::track_question(
                db,
                &card.project_id,
                &card.question_id,
                &card.request_id,
            )?;
        }
    }
    Ok(())
}

fn existing_record(
    db: &Connection,
    stretch: &Stretch,
    request_id: &str,
) -> Result<Option<StoredRecord>, AwayError> {
    Ok(report::records(db, &stretch.id)?
        .into_iter()
        .find(|stored| stored.request_id == request_id))
}

fn insert_record(
    db: &Connection,
    stretch: &Stretch,
    request_id: &str,
    record: Record,
    now: i64,
) -> Result<StoredRecord, AwayError> {
    db.execute(
        "INSERT INTO away_records_v1(stretch_id,request_id,record,recorded_at_ms) VALUES(?1,?2,?3,?4)",
        params![stretch.id, request_id, serde_json::to_string(&record)?, now],
    )?;
    Ok(StoredRecord {
        seq: db.last_insert_rowid(),
        stretch_id: stretch.id.clone(),
        request_id: request_id.to_owned(),
        recorded_at_ms: now,
        record,
    })
}

fn same_or_refused(existing: StoredRecord, record: &Record) -> Result<StoredRecord, AwayError> {
    if &existing.record != record {
        return Err(AwayError::Invalid(
            "this id already records another decision in this stretch of Away".into(),
        ));
    }
    Ok(existing)
}

fn decide_question(
    db: &Connection,
    stretch: &Stretch,
    request: &DecisionRequest,
    project_id: &str,
    question_id: &str,
    now: i64,
) -> Result<Option<String>, AwayError> {
    let task_id = routed_task(db, RoutedKind::Question, project_id, question_id, stretch)?;
    let (body, answered): (String, Option<String>) = db.query_row(
        "SELECT question,answer FROM owner_questions WHERE project_id=?1 AND id=?2",
        params![project_id, question_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if answered.is_some() {
        return Err(AwayError::Invalid(
            "that question is already answered".into(),
        ));
    }
    let question: Question = serde_json::from_str(&body)?;
    let answer = if question.choices.is_empty() {
        Answer::Custom {
            text: request.decided.clone(),
        }
    } else if question.choices == request.options {
        Answer::Choice {
            index: request
                .options
                .iter()
                .position(|option| option == &request.decided)
                .ok_or_else(|| {
                    AwayError::Invalid("the decision is not one of the question's choices".into())
                })?,
        }
    } else {
        return Err(AwayError::Invalid(
            "a decision on a goblin's question weighs exactly that question's choices, in order"
                .into(),
        ));
    };
    crate::questions::answer_in(db, project_id, question_id, &answer, now)?;
    Ok(task_id)
}

fn decide_proposal(
    db: &Connection,
    stretch: &Stretch,
    request: &DecisionRequest,
    proposal_id: &str,
    now: i64,
) -> Result<(), AwayError> {
    routed_task(db, RoutedKind::Proposal, "", proposal_id, stretch)?;
    let decision = if request.decided == PROPOSAL_OPTIONS[0] {
        let proposal = crate::portfolio_queue::load_proposal(db, proposal_id)?
            .ok_or_else(|| AwayError::NotFound("unknown portfolio proposal".into()))?;
        for node in &proposal.spec.nodes {
            let is_registered: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM projects_v1 WHERE id=?1)",
                [node.task["project_id"].as_str()],
                |row| row.get(0),
            )?;
            if !is_registered || node.task.get("id").is_some() {
                return Err(AwayError::Invalid(format!(
                    "node {} names no registered project or sets its own task id, so it cannot be approved",
                    node.id
                )));
            }
        }
        ProposalDecision::Approve
    } else {
        ProposalDecision::Decline { note: None }
    };
    crate::portfolio_queue::resolve_in(db, proposal_id, &decision, now)?;
    Ok(())
}

pub struct Away(StateStore);

impl Away {
    pub async fn open(store: StateStore) -> StateResult<Self> {
        store.call(|db, _| create_schema(db)).await?;
        Ok(Self(store))
    }

    async fn run<T, F>(&self, operation: F) -> Result<T, AwayError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection, &dyn Clock) -> Result<T, AwayError> + Send + 'static,
    {
        self.0
            .call(move |db, clock| Ok(operation(db, clock)))
            .await?
    }

    pub async fn switch(&self) -> Result<Switch, AwayError> {
        self.run(|db, _| Ok(read_switch(db)?)).await
    }

    pub async fn status(&self) -> Result<AwayStatus, AwayError> {
        self.run(|db, _| {
            let switch = read_switch(db)?;
            let records = match &switch {
                Switch::On { stretch } | Switch::TurningOff { stretch, .. } => {
                    report::records(db, &stretch.id)?
                }
                Switch::Off | Switch::Unreadable { .. } => Vec::new(),
            };
            let raised_to_ceo = match switch.away_stretch() {
                Some(stretch) => raised(db, stretch)?,
                None => Vec::new(),
            };
            let last_report = db
                .query_row(
                    "SELECT stretch_id FROM away_reports_v1 ORDER BY saved_at_ms DESC,rowid DESC LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(AwayStatus {
                switch,
                records,
                raised_to_ceo,
                last_report,
            })
        })
        .await
    }

    async fn apply(&self, event: Event) -> Result<Switch, AwayError> {
        let new_stretch_id = format!("away-{}", Uuid::new_v4().simple());
        self.run(move |db, clock| {
            let tx = db.transaction()?;
            let current = read_switch(&tx)?;
            let now = clock.now_ms();
            let moment = Moment {
                now_ms: now,
                new_stretch_id,
            };
            let next = match transition(&current, event, moment)? {
                Transition::Unchanged => return Ok(current),
                Transition::TurnOn { stretch } => {
                    let next = Switch::On {
                        stretch: stretch.clone(),
                    };
                    write_switch(&tx, &next, &SwitchLogEntry::On { stretch }, now)?;
                    next
                }
                Transition::BeginTurningOff { stretch, ending } => {
                    let next = Switch::TurningOff {
                        stretch: stretch.clone(),
                        ending: ending.clone(),
                    };
                    write_switch(
                        &tx,
                        &next,
                        &SwitchLogEntry::TurningOff { stretch, ending },
                        now,
                    )?;
                    next
                }
                Transition::SaveReportThenWriteOff { stretch, ending } => {
                    save_report(&tx, &stretch, &ending, false, now)?;
                    write_switch(
                        &tx,
                        &Switch::Off,
                        &SwitchLogEntry::Off { stretch, ending },
                        now,
                    )?;
                    Switch::Off
                }
                Transition::ResetToOff { ending, unreadable } => {
                    let stretch = open_stretch(&tx)?;
                    if let Some(stretch) = &stretch {
                        save_report(&tx, stretch, &ending, true, now)?;
                    }
                    write_switch(
                        &tx,
                        &Switch::Off,
                        &SwitchLogEntry::Reset {
                            stretch,
                            ending,
                            unreadable,
                        },
                        now,
                    )?;
                    Switch::Off
                }
            };
            tx.commit()?;
            Ok(next)
        })
        .await
    }

    pub async fn turn_on(&self, requester: Requester) -> Result<Switch, AwayError> {
        self.apply(Event::TurnOn(requester)).await
    }

    pub async fn turn_off(&self, requester: Requester) -> Result<Switch, AwayError> {
        match self.apply(Event::TurnOff(requester)).await? {
            Switch::TurningOff { .. } => self.apply(Event::SaveReport).await,
            switch => Ok(switch),
        }
    }

    pub async fn tick(&self) -> Result<(), AwayError> {
        if let Some(event) = recovery(&self.switch().await?) {
            self.apply(event).await?;
        }
        Ok(())
    }

    pub async fn decide(
        &self,
        request: DecisionRequest,
        card: OwnerCard,
    ) -> Result<StoredRecord, AwayError> {
        request.validate()?;
        self.run(move |db, clock| {
            let tx = db.transaction()?;
            let stretch = read_switch(&tx)?.ceo_may_decide()?.clone();
            let now = clock.now_ms();
            if request.deletes_data {
                let record = request.left_for_owner(card);
                let stored = match existing_record(&tx, &stretch, &request.id)? {
                    Some(existing) => same_or_refused(existing, &record)?,
                    None => insert_record(&tx, &stretch, &request.id, record, now)?,
                };
                tx.commit()?;
                return Ok(stored);
            }
            if let Some(existing) = existing_record(&tx, &stretch, &request.id)? {
                let task_id = match &existing.record {
                    Record::Decided { task_id, .. } => task_id.clone(),
                    Record::LeftForOwner { .. } => None,
                };
                return same_or_refused(existing, &request.decided(task_id));
            }
            let task_id = match &request.subject {
                Subject::Choice => None,
                Subject::GoblinQuestion {
                    project_id,
                    question_id,
                } => decide_question(&tx, &stretch, &request, project_id, question_id, now)?,
                Subject::Proposal { proposal_id } => {
                    decide_proposal(&tx, &stretch, &request, proposal_id, now)?;
                    None
                }
            };
            let stored = insert_record(&tx, &stretch, &request.id, request.decided(task_id), now)?;
            tx.commit()?;
            Ok(stored)
        })
        .await
    }

    pub async fn hold(
        &self,
        request: HoldRequest,
        card: OwnerCard,
    ) -> Result<StoredRecord, AwayError> {
        request.validate()?;
        self.run(move |db, clock| {
            let tx = db.transaction()?;
            let stretch = read_switch(&tx)?.ceo_may_decide()?.clone();
            let record = request.record(card);
            let stored = match existing_record(&tx, &stretch, &request.id)? {
                Some(existing) => same_or_refused(existing, &record)?,
                None => insert_record(&tx, &stretch, &request.id, record, clock.now_ms())?,
            };
            tx.commit()?;
            Ok(stored)
        })
        .await
    }

    pub async fn change(&self, decision_seq: i64, text: String) -> Result<Change, AwayError> {
        if text.trim().is_empty() || text.len() > MAX_CHANGE_BYTES || text.contains('\0') {
            return Err(AwayError::Invalid(format!(
                "a change is 1 to {MAX_CHANGE_BYTES} bytes of text"
            )));
        }
        self.run(move |db, clock| {
            let tx = db.transaction()?;
            read_switch(&tx)?.require_readable()?;
            let record: Option<String> = tx
                .query_row(
                    "SELECT record FROM away_records_v1 WHERE seq=?1",
                    [decision_seq],
                    |row| row.get(0),
                )
                .optional()?;
            let record: Record = serde_json::from_str(
                &record.ok_or_else(|| AwayError::NotFound("no Away decision has that number".into()))?,
            )?;
            if !matches!(record, Record::Decided { .. }) {
                return Err(AwayError::Invalid(
                    "only a decision the CEO made is changed here; a step left for you is a card".into(),
                ));
            }
            let existing: Option<Change> = tx
                .query_row(
                    "SELECT seq,record_seq,text,changed_at_ms FROM away_changes_v1 WHERE record_seq=?1",
                    [decision_seq],
                    |row| {
                        Ok(Change {
                            seq: row.get(0)?,
                            decision_seq: row.get(1)?,
                            text: row.get(2)?,
                            changed_at_ms: row.get(3)?,
                        })
                    },
                )
                .optional()?;
            if let Some(existing) = existing {
                if existing.text != text {
                    return Err(AwayError::Invalid(
                        "this decision was already changed with other words".into(),
                    ));
                }
                return Ok(existing);
            }
            let now = clock.now_ms();
            tx.execute(
                "INSERT INTO away_changes_v1(record_seq,text,changed_at_ms) VALUES(?1,?2,?3)",
                params![decision_seq, text, now],
            )?;
            let change = Change {
                seq: tx.last_insert_rowid(),
                decision_seq,
                text,
                changed_at_ms: now,
            };
            tx.commit()?;
            Ok(change)
        })
        .await
    }

    pub async fn report(&self, stretch_id: Option<String>) -> Result<ReturnReport, AwayError> {
        self.run(move |db, _| {
            let stored: Option<String> = match stretch_id {
                Some(id) => db
                    .query_row(
                        "SELECT report FROM away_reports_v1 WHERE stretch_id=?1",
                        [id],
                        |row| row.get(0),
                    )
                    .optional()?,
                None => db
                    .query_row(
                        "SELECT report FROM away_reports_v1 ORDER BY saved_at_ms DESC,rowid DESC LIMIT 1",
                        [],
                        |row| row.get(0),
                    )
                    .optional()?,
            };
            Ok(serde_json::from_str(&stored.ok_or_else(|| {
                AwayError::NotFound("no return report is saved".into())
            })?)?)
        })
        .await
    }

    pub(crate) async fn is_routed(
        &self,
        kind: RoutedKind,
        project_id: String,
        item_id: String,
    ) -> Result<bool, AwayError> {
        self.run(move |db, _| Ok(routed_while_away(db, kind)?.contains(&(project_id, item_id))))
            .await
    }
}
