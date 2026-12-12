mod deletion;
mod record;
mod report;
mod switch;

pub use record::{
    DecisionRequest, HoldRequest, MAX_RECORDS_PER_STRETCH, OwnerCard, OwnersReason,
    PROPOSAL_OPTIONS, Record, StoredRecord, Subject,
};
pub use report::{Act, ActLine, DecisionLine, NeedsOwner, ReturnReport, TaskLine, change_path};
pub use switch::{
    Ending, Event, MAX_OWNER_WORDS_CHARS, MODE_WORDS, Moment, Refusal, Stretch, Switch, Switcher,
    Transition, mode_word, owner_words, recovery, transition,
};

use crate::{
    ceo_wake::{CEO_STARTUP_TURN_ID, WAKE_ID_PREFIX},
    portfolio_queue::ProposalDecision,
    questions::{Answer, Question},
    state::{Clock, Result as StateResult, Schema, StateError, StateStore},
};
use rusqlite::{Connection, OptionalExtension, params, types::Value as SqlValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Requester {
    OwnerApi,
    Ceo { owner_words: Option<String> },
    Goblin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RoutedKind {
    Question,
    Proposal,
    Held,
}

impl RoutedKind {
    fn name(self) -> &'static str {
        match self {
            RoutedKind::Question => "question",
            RoutedKind::Proposal => "proposal",
            RoutedKind::Held => "held",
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldPermission {
    pub chat_id: String,
    pub request_id: String,
    pub title: String,
    pub created_at_ms: i64,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProposalRouting {
    DecideWhileAway,
    HeldWhileUnreadable,
    OwnerReview,
}

enum Switching {
    On(Requester),
    Off(Requester),
    SaveReport,
}

struct Silence {
    id: String,
    since_ms: i64,
}

pub(crate) const SCHEMA: Schema = Schema {
    module: "away",
    migrations: &[
        r#"CREATE TABLE IF NOT EXISTS away_switch_v1(singleton INTEGER PRIMARY KEY CHECK(singleton=1),stored TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS away_switch_log_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,stretch_id TEXT,entry TEXT NOT NULL CHECK(json_valid(entry)),at_ms INTEGER NOT NULL,turns_seen INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS away_owner_messages_v1(chat_id TEXT NOT NULL,turn_id TEXT NOT NULL,stretch_id TEXT NOT NULL,used_at_ms INTEGER NOT NULL,PRIMARY KEY(chat_id,turn_id));
         CREATE TABLE IF NOT EXISTS away_routed_v1(kind TEXT NOT NULL CHECK(kind IN ('question','proposal','held')),project_id TEXT NOT NULL,item_id TEXT NOT NULL,silence_id TEXT NOT NULL,task_id TEXT,PRIMARY KEY(kind,project_id,item_id));
         CREATE INDEX IF NOT EXISTS away_routed_by_silence_v1 ON away_routed_v1(silence_id,kind);
         CREATE TABLE IF NOT EXISTS away_records_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,stretch_id TEXT NOT NULL,request_id TEXT NOT NULL,record TEXT NOT NULL CHECK(json_valid(record)),recorded_at_ms INTEGER NOT NULL,UNIQUE(stretch_id,request_id));
         CREATE TABLE IF NOT EXISTS away_reports_v1(stretch_id TEXT PRIMARY KEY,report TEXT NOT NULL CHECK(json_valid(report)),saved_at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS away_changes_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,record_seq INTEGER NOT NULL UNIQUE REFERENCES away_records_v1(seq),text TEXT NOT NULL,changed_at_ms INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS away_acts_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,silence_id TEXT NOT NULL,act TEXT NOT NULL CHECK(json_valid(act)),at_ms INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS away_acts_by_silence_v1 ON away_acts_v1(silence_id);
         CREATE TABLE IF NOT EXISTS away_held_permissions_v1(chat_id TEXT NOT NULL,request_id TEXT NOT NULL,silence_id TEXT NOT NULL,held TEXT NOT NULL CHECK(json_valid(held)),PRIMARY KEY(chat_id,request_id));
         INSERT OR IGNORE INTO away_switch_v1(singleton,stored)
         SELECT 1,'{"state":"off"}' WHERE NOT EXISTS(SELECT 1 FROM away_switch_log_v1);"#,
        "CREATE TABLE away_spend_v1(stretch_id TEXT PRIMARY KEY,spent TEXT NOT NULL);
         CREATE TABLE away_backup_v1(singleton INTEGER PRIMARY KEY CHECK(singleton=1),directory TEXT NOT NULL,manifest TEXT NOT NULL);",
    ],
};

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

fn refused(refusal: Refusal) -> StateError {
    StateError::InvalidInput(refusal.to_string())
}

pub(crate) fn require_readable(db: &Connection) -> StateResult<()> {
    read_switch(db)?.require_readable().map_err(refused)
}

fn open_stretch(db: &Connection) -> StateResult<Option<Stretch>> {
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
        Some(_) => Err(StateError::InvalidInput(
            "the Away switch log holds an unexpected entry".into(),
        )),
        None => Ok(None),
    }
}

fn silence(db: &Connection) -> StateResult<Option<Silence>> {
    Ok(match read_switch(db)? {
        Switch::On { stretch } => Some(Silence {
            id: stretch.id,
            since_ms: stretch.since_ms,
        }),
        Switch::Unreadable { .. } => Some(match open_stretch(db)? {
            Some(stretch) => Silence {
                id: stretch.id,
                since_ms: stretch.since_ms,
            },
            None => {
                let (seq, at_ms): (i64, i64) = db.query_row(
                    "SELECT COALESCE(MAX(seq),0),COALESCE(MAX(at_ms),0) FROM away_switch_log_v1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                Silence {
                    id: format!("unreadable-after-{seq}"),
                    since_ms: at_ms,
                }
            }
        }),
        Switch::Off | Switch::TurningOff { .. } => None,
    })
}

pub(crate) fn silenced_since(db: &Connection) -> StateResult<Option<i64>> {
    Ok(silence(db)?.map(|silence| silence.since_ms))
}

pub(crate) fn silence_id(db: &Connection) -> StateResult<Option<String>> {
    Ok(silence(db)?.map(|silence| silence.id))
}

pub(crate) fn refuse_owner_question_while_silenced(db: &Connection) -> StateResult<()> {
    match read_switch(db)? {
        Switch::On { .. } => Err(StateError::InvalidInput(
            "Away is on, so nothing is asked of the owner: decide it yourself with goblins_away_decide, or record a step only he can take with goblins_away_hold".into(),
        )),
        Switch::Unreadable { reason } => Err(StateError::InvalidInput(format!(
            "Away's switch cannot be read ({reason}), so nothing is asked of the owner and nothing is decided until he resets it"
        ))),
        Switch::Off | Switch::TurningOff { .. } => Ok(()),
    }
}

pub(crate) fn route_while_silenced(
    db: &Connection,
    kind: RoutedKind,
    project_id: &str,
    item_id: &str,
    task_id: Option<&str>,
) -> StateResult<()> {
    if let Some(silence) = silence(db)? {
        db.execute(
            "INSERT OR IGNORE INTO away_routed_v1(kind,project_id,item_id,silence_id,task_id) VALUES(?1,?2,?3,?4,?5)",
            params![kind.name(), project_id, item_id, silence.id, task_id],
        )?;
    }
    Ok(())
}

pub(crate) fn silenced_items(
    db: &Connection,
    kinds: &[RoutedKind],
) -> StateResult<BTreeSet<(String, String)>> {
    let Some(silence) = silence(db)? else {
        return Ok(BTreeSet::new());
    };
    let mut items = BTreeSet::new();
    let mut statement = db
        .prepare("SELECT project_id,item_id FROM away_routed_v1 WHERE kind=?1 AND silence_id=?2")?;
    for kind in kinds {
        for row in statement.query_map(params![kind.name(), silence.id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })? {
            items.insert(row?);
        }
    }
    Ok(items)
}

pub(crate) fn record_act(db: &Connection, act: &Act, now: i64) -> StateResult<()> {
    let stretch_id = match read_switch(db)? {
        Switch::On { stretch } | Switch::TurningOff { stretch, .. } => Some(stretch.id),
        Switch::Unreadable { .. } => silence(db)?.map(|silence| silence.id),
        Switch::Off => None,
    };
    if let Some(stretch_id) = stretch_id {
        db.execute(
            "INSERT INTO away_acts_v1(silence_id,act,at_ms) VALUES(?1,?2,?3)",
            params![stretch_id, serde_json::to_string(act)?, now],
        )?;
    }
    Ok(())
}

fn ceo_chat(db: &Connection) -> StateResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT chat_id FROM portfolio_ceo_v1 WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .optional()?)
}

fn is_owner_turn(turn_id: &str) -> bool {
    !turn_id.starts_with(WAKE_ID_PREFIX) && turn_id != CEO_STARTUP_TURN_ID
}

pub(crate) struct OwnersMessage {
    pub(crate) chat_id: String,
    pub(crate) turn_id: String,
    pub(crate) words: String,
    is_exact_quote: bool,
}

pub(crate) fn owners_newest_message(
    db: &Connection,
    quoted: &str,
    turns_seen: i64,
    is_used: impl Fn(&str, &str) -> rusqlite::Result<bool>,
) -> Result<OwnersMessage, AwayError> {
    let words = owner_words(quoted)?;
    let chat_id = ceo_chat(db)?.ok_or(Refusal::NotTheOwnersSwitch)?;
    let mut statement = db.prepare(
        "SELECT id,json_extract(stored,'$.record.text'),rowid FROM harness_turns WHERE chat_id=?1 ORDER BY rowid DESC",
    )?;
    let mut rows = statement.query([&chat_id])?;
    let newest = loop {
        let Some(row) = rows.next()? else {
            break None;
        };
        let turn_id: String = row.get(0)?;
        if is_owner_turn(&turn_id) {
            break Some((
                turn_id,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
            ));
        }
    };
    let Some((turn_id, Some(text), rowid)) = newest else {
        return Err(Refusal::OwnerWordsNotFound.into());
    };
    if rowid <= turns_seen
        || is_used(&chat_id, &turn_id)?
        || owner_words(&text).as_ref() != Ok(&words)
    {
        return Err(Refusal::OwnerWordsNotFound.into());
    }
    Ok(OwnersMessage {
        is_exact_quote: text == quoted,
        chat_id,
        turn_id,
        words,
    })
}

fn owners_message(
    db: &Connection,
    quoted: &str,
    is_turning_on: bool,
) -> Result<Switcher, AwayError> {
    let turns_seen: i64 = db.query_row(
        "SELECT COALESCE((SELECT turns_seen FROM away_switch_log_v1 ORDER BY seq DESC LIMIT 1),0)",
        [],
        |row| row.get(0),
    )?;
    let message = owners_newest_message(db, quoted, turns_seen, |chat_id, turn_id| {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM away_owner_messages_v1 WHERE chat_id=?1 AND turn_id=?2)",
            params![chat_id, turn_id],
            |row| row.get(0),
        )
    })?;
    if !message.is_exact_quote {
        return Err(Refusal::OwnerWordsNotFound.into());
    }
    let mode_word = match is_turning_on {
        true => Some(
            mode_word(&message.words)
                .ok_or(Refusal::NotAnAskForAway)?
                .to_owned(),
        ),
        false => None,
    };
    Ok(Switcher::CeoAtOwnersMessage {
        chat_id: message.chat_id,
        turn_id: message.turn_id,
        owner_words: message.words,
        mode_word,
    })
}

pub(crate) fn record_owner_turn(
    db: &Connection,
    chat_id: &str,
    turn_id: &str,
    text: &str,
    now: i64,
) -> StateResult<()> {
    let has_ceo: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='portfolio_ceo_v1')",
        [],
        |row| row.get(0),
    )?;
    if is_owner_turn(turn_id) && has_ceo && ceo_chat(db)?.as_deref() == Some(chat_id) {
        record_act(
            db,
            &Act::MessageToCeo {
                chat_id: chat_id.to_owned(),
                turn_id: turn_id.to_owned(),
                text: text.to_owned(),
            },
            now,
        )?;
    }
    Ok(())
}

fn authorize(
    db: &Connection,
    requester: Requester,
    is_turning_on: bool,
) -> Result<Switcher, AwayError> {
    match requester {
        Requester::OwnerApi => Ok(Switcher::OwnerApi),
        Requester::Ceo {
            owner_words: Some(words),
        } => owners_message(db, &words, is_turning_on),
        Requester::Ceo { owner_words: None } => Err(Refusal::MissingOwnerWords.into()),
        Requester::Goblin => Err(Refusal::NotTheOwnersSwitch.into()),
    }
}

fn spend_owners_message(
    db: &Connection,
    switcher: &Switcher,
    stretch: &Stretch,
    now: i64,
) -> Result<(), AwayError> {
    if let Switcher::CeoAtOwnersMessage {
        chat_id, turn_id, ..
    } = switcher
    {
        db.execute(
            "INSERT INTO away_owner_messages_v1(chat_id,turn_id,stretch_id,used_at_ms) VALUES(?1,?2,?3,?4)",
            params![chat_id, turn_id, stretch.id, now],
        )?;
    }
    Ok(())
}

fn raised(db: &Connection, stretch: &Stretch) -> Result<Vec<Raised>, AwayError> {
    let mut raised = Vec::new();
    let mut questions = db.prepare(
        "SELECT r.task_id,q.question FROM away_routed_v1 r
         JOIN owner_questions q ON q.project_id=r.project_id AND q.id=r.item_id
         WHERE r.kind='question' AND r.silence_id=?1 AND q.answer IS NULL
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
         WHERE r.kind='proposal' AND r.silence_id=?1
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

fn routed_task(
    db: &Connection,
    kind: RoutedKind,
    project_id: &str,
    item_id: &str,
    stretch: &Stretch,
) -> Result<Option<String>, AwayError> {
    let routed: Option<Option<String>> = db
        .query_row(
            "SELECT task_id FROM away_routed_v1 WHERE kind=?1 AND project_id=?2 AND item_id=?3 AND silence_id=?4",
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
        "INSERT INTO away_switch_v1(singleton,stored) VALUES(1,?1)
         ON CONFLICT(singleton) DO UPDATE SET stored=excluded.stored",
        [switch.encode()?],
    )?;
    let stretch_id = match entry {
        SwitchLogEntry::On { stretch }
        | SwitchLogEntry::TurningOff { stretch, .. }
        | SwitchLogEntry::Off { stretch, .. } => Some(stretch.id.clone()),
        SwitchLogEntry::Reset { stretch, .. } => stretch.as_ref().map(|stretch| stretch.id.clone()),
    };
    db.execute(
        "INSERT INTO away_switch_log_v1(stretch_id,entry,at_ms,turns_seen)
         VALUES(?1,?2,?3,(SELECT COALESCE(MAX(rowid),0) FROM harness_turns))",
        params![stretch_id, serde_json::to_string(entry)?, now],
    )?;
    Ok(())
}

fn owner_card(
    db: &Connection,
    stretch: &Stretch,
    request_id: &str,
) -> Result<OwnerCard, AwayError> {
    let project_id: String = db
        .query_row(
            "SELECT project_id FROM portfolio_ceo_v1 WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AwayError::NotFound("no CEO is assigned".into()))?;
    Ok(OwnerCard {
        project_id,
        question_id: format!(
            "away-{}",
            hex::encode(Sha256::digest(serde_json::to_vec(&(
                &stretch.id,
                request_id
            ))?))
        ),
    })
}

fn raise_card(
    db: &Connection,
    stretch: &Stretch,
    record: &Record,
    now: i64,
) -> Result<(), AwayError> {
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
        return Ok(());
    };
    let question = Question {
        id: card.question_id.clone(),
        project_id: card.project_id.clone(),
        prompt: format!(
            "{what}\n\nThis waited for you while you were away because {}.\n\nWhat the CEO found: {evidence}",
            why.plain()
        ),
        choices: options.clone(),
        recommended: options.iter().position(|option| option == recommended),
    };
    crate::questions::validate(&question)?;
    crate::questions::ask_in(db, &question, now)?;
    db.execute(
        "INSERT OR IGNORE INTO away_routed_v1(kind,project_id,item_id,silence_id,task_id) VALUES('held',?1,?2,?3,NULL)",
        params![card.project_id, card.question_id, stretch.id],
    )?;
    crate::ceo_wake::track_question(db, &card.project_id, &card.question_id, &card.question_id)?;
    Ok(())
}

fn existing_record(
    db: &Connection,
    stretch: &Stretch,
    request_id: &str,
) -> Result<Option<StoredRecord>, AwayError> {
    let found: Option<(i64, String, i64)> = db
        .query_row(
            "SELECT seq,record,recorded_at_ms FROM away_records_v1 WHERE stretch_id=?1 AND request_id=?2",
            params![stretch.id, request_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    found
        .map(|(seq, record, recorded_at_ms)| {
            Ok(StoredRecord {
                seq,
                stretch_id: stretch.id.clone(),
                request_id: request_id.to_owned(),
                recorded_at_ms,
                record: serde_json::from_str(&record)?,
            })
        })
        .transpose()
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

const LANDED_ONLY_BY_LAND: &str = "a landing is decided only by landing the task with goblins_land, which records the decision with its merge train entry";

pub(crate) fn record_landing(
    db: &Connection,
    request: &DecisionRequest,
    task_id: &str,
    now: i64,
) -> Result<i64, AwayError> {
    request.validate()?;
    let switch = read_switch(db)?;
    let stretch = match &switch {
        Switch::TurningOff { stretch, .. } => stretch.clone(),
        switch => switch.ceo_may_decide()?.clone(),
    };
    Ok(record_once(
        db,
        &stretch,
        &request.id,
        request.decided(Some(task_id.into())),
        now,
    )?
    .seq)
}

fn record_once(
    db: &Connection,
    stretch: &Stretch,
    request_id: &str,
    record: Record,
    now: i64,
) -> Result<StoredRecord, AwayError> {
    match existing_record(db, stretch, request_id)? {
        Some(existing) if existing.record == record => Ok(existing),
        Some(_) => Err(AwayError::Invalid(
            "this id already records another decision in this stretch of Away".into(),
        )),
        None => {
            let kept: i64 = db.query_row(
                "SELECT count(*) FROM away_records_v1 WHERE stretch_id=?1",
                [&stretch.id],
                |row| row.get(0),
            )?;
            if kept >= MAX_RECORDS_PER_STRETCH as i64 {
                return Err(Refusal::StretchFull.into());
            }
            let stored = insert_record(db, stretch, request_id, record, now)?;
            raise_card(db, stretch, &stored.record, now)?;
            Ok(stored)
        }
    }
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
    if question.choices != request.options {
        return Err(AwayError::Invalid(
            "a decision on a goblin's question weighs exactly that question's choices, in order, and none when it has none"
                .into(),
        ));
    }
    let answer = match request
        .options
        .iter()
        .position(|option| option == &request.decided)
    {
        Some(index) => Answer::Choice { index },
        None => Answer::Custom {
            text: request.decided.clone(),
        },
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
    crate::portfolio_queue::resolve_in(db, proposal_id, &decision, None, now)?;
    Ok(())
}

fn save_report(
    db: &Connection,
    stretch: &Stretch,
    ending: &Ending,
    is_reset: bool,
    now: i64,
) -> Result<(), AwayError> {
    let built = report::build(db, stretch, ending, is_reset, now);
    db.execute(
        "INSERT INTO away_reports_v1(stretch_id,report,saved_at_ms) VALUES(?1,?2,?3)
         ON CONFLICT(stretch_id) DO NOTHING",
        params![stretch.id, serde_json::to_string(&built)?, now],
    )?;
    Ok(())
}

pub struct Away(StateStore);

impl Away {
    pub async fn open(store: StateStore) -> StateResult<Self> {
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

    pub async fn owners_step(&self, step: &'static str) -> Result<(), AwayError> {
        Ok(self.switch().await?.owners_step(step)?)
    }

    pub async fn require_readable(&self) -> Result<(), AwayError> {
        Ok(self.switch().await?.require_readable()?)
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

    async fn apply(&self, switching: Switching) -> Result<Switch, AwayError> {
        let new_stretch_id = format!("away-{}", Uuid::new_v4().simple());
        self.run(move |db, clock| {
            let tx = db.transaction()?;
            let current = read_switch(&tx)?;
            let event = match switching {
                Switching::On(requester) => Event::TurnOn(authorize(&tx, requester, true)?),
                Switching::Off(requester) => Event::TurnOff(authorize(&tx, requester, false)?),
                Switching::SaveReport => Event::SaveReport,
            };
            let now = clock.now_ms();
            let moment = Moment {
                now_ms: now,
                new_stretch_id,
            };
            let next = match transition(&current, event, moment)? {
                Transition::Unchanged => return Ok(current),
                Transition::TurnOn { stretch } => {
                    spend_owners_message(&tx, &stretch.turned_on_by, &stretch, now)?;
                    let next = Switch::On {
                        stretch: stretch.clone(),
                    };
                    write_switch(&tx, &next, &SwitchLogEntry::On { stretch }, now)?;
                    next
                }
                Transition::BeginTurningOff { stretch, ending } => {
                    spend_owners_message(&tx, &ending.turned_off_by, &stretch, now)?;
                    let spent = report::spend(&tx, &stretch, &ending)?;
                    tx.execute(
                        "INSERT INTO away_spend_v1 VALUES(?1,?2)",
                        params![stretch.id, spent],
                    )?;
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
                    let (stretch, unreadable) = match open_stretch(&tx) {
                        Ok(stretch) => (stretch, unreadable),
                        Err(error) => (
                            None,
                            format!("{unreadable}; its log could not be read either: {error}"),
                        ),
                    };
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
        self.apply(Switching::On(requester)).await
    }

    pub async fn turn_off(&self, requester: Requester) -> Result<Switch, AwayError> {
        match self.apply(Switching::Off(requester)).await? {
            Switch::TurningOff { .. } => match self.apply(Switching::SaveReport).await {
                Err(AwayError::Refused(Refusal::NothingToReport)) => self.switch().await,
                saved => saved,
            },
            switch => Ok(switch),
        }
    }

    pub async fn tick(&self) -> Result<(), AwayError> {
        if recovery(&self.switch().await?).is_some() {
            self.apply(Switching::SaveReport).await?;
        }
        Ok(())
    }

    pub async fn decide(&self, request: DecisionRequest) -> Result<StoredRecord, AwayError> {
        request.validate()?;
        if matches!(request.subject, Subject::Landing { .. }) {
            return Err(AwayError::Invalid(LANDED_ONLY_BY_LAND.into()));
        }
        let proof = self.restore_for_deletion(&request).await?;
        self.run(move |db, clock| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let stretch = read_switch(&tx)?.ceo_may_decide()?.clone();
            let now = clock.now_ms();
            if let Some(existing) = existing_record(&tx, &stretch, &request.id)? {
                let repeated = match &existing.record {
                    Record::Decided { .. }
                        if request.deletes_data
                            && !matches!(request.subject, Subject::RemoveNote { .. }) =>
                    {
                        return Err(AwayError::Invalid(
                            "this id already records another decision".into(),
                        ));
                    }
                    Record::Decided { task_id, .. } => request.decided(task_id.clone()),
                    Record::LeftForOwner { .. } if request.deletes_data => {
                        request.left_for_owner(owner_card(&tx, &stretch, &request.id)?)
                    }
                    Record::LeftForOwner { .. } => {
                        return Err(AwayError::Invalid(
                            "this id already records an owner hold".into(),
                        ));
                    }
                };
                return record_once(&tx, &stretch, &request.id, repeated, now);
            }
            if request.deletes_data
                && !deletion::remove_restored_note(&tx, &stretch, &request, proof)?
            {
                let card = owner_card(&tx, &stretch, &request.id)?;
                let stored = record_once(
                    &tx,
                    &stretch,
                    &request.id,
                    request.left_for_owner(card),
                    now,
                )?;
                tx.commit()?;
                return Ok(stored);
            }
            let task_id = match &request.subject {
                Subject::Choice | Subject::RemoveNote { .. } => None,
                Subject::GoblinQuestion {
                    project_id,
                    question_id,
                } => decide_question(&tx, &stretch, &request, project_id, question_id, now)?,
                Subject::Proposal { proposal_id } => {
                    decide_proposal(&tx, &stretch, &request, proposal_id, now)?;
                    None
                }
                Subject::Landing { .. } => {
                    return Err(AwayError::Invalid(LANDED_ONLY_BY_LAND.into()));
                }
            };
            let stored = record_once(&tx, &stretch, &request.id, request.decided(task_id), now)?;
            tx.commit()?;
            Ok(stored)
        })
        .await
    }

    pub async fn hold(&self, request: HoldRequest) -> Result<StoredRecord, AwayError> {
        request.validate()?;
        self.run(move |db, clock| {
            let tx = db.transaction()?;
            let stretch = read_switch(&tx)?.ceo_may_decide()?.clone();
            let card = owner_card(&tx, &stretch, &request.id)?;
            let stored = record_once(
                &tx,
                &stretch,
                &request.id,
                request.record(card),
                clock.now_ms(),
            )?;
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
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            read_switch(&tx)?.require_readable()?;
            let record: Option<String> = tx
                .query_row(
                    "SELECT record FROM away_records_v1 WHERE seq=?1",
                    [decision_seq],
                    |row| row.get(0),
                )
                .optional()?;
            let record: Record = serde_json::from_str(&record.ok_or_else(|| {
                AwayError::NotFound("no Away decision has that number".into())
            })?)?;
            if !matches!(record, Record::Decided { .. }) {
                return Err(AwayError::Invalid(
                    "only a decision the CEO made is changed here; a step left for you is a card"
                        .into(),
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
            let mut report: ReturnReport = serde_json::from_str(&stored.ok_or_else(|| {
                AwayError::NotFound("no return report is saved".into())
            })?)?;
            let mut changes = db.prepare("SELECT text FROM away_changes_v1 WHERE record_seq=?1")?;
            for line in report
                .decided_for_owner
                .iter_mut()
                .chain(report.decided_for_goblins.iter_mut())
            {
                line.changed_to = changes
                    .query_row([line.decision.seq], |row| row.get(0))
                    .optional()?;
            }
            Ok(report)
        })
        .await
    }

    pub async fn note_held_permissions(&self, held: Vec<HeldPermission>) -> Result<(), AwayError> {
        self.run(move |db, _| {
            let tx = db.transaction()?;
            if let Some(silence) = silence(&tx)? {
                for permission in held {
                    tx.execute(
                        "INSERT OR IGNORE INTO away_held_permissions_v1(chat_id,request_id,silence_id,held) VALUES(?1,?2,?3,?4)",
                        params![
                            permission.chat_id,
                            permission.request_id,
                            silence.id,
                            serde_json::to_string(&permission)?
                        ],
                    )?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn proposal_routing(
        &self,
        proposal_id: String,
    ) -> Result<ProposalRouting, AwayError> {
        self.run(move |db, _| {
            let is_routed = silenced_items(db, &[RoutedKind::Proposal])?
                .contains(&(String::new(), proposal_id));
            Ok(match read_switch(db)? {
                Switch::On { .. } if is_routed => ProposalRouting::DecideWhileAway,
                Switch::Unreadable { .. } if is_routed => ProposalRouting::HeldWhileUnreadable,
                _ => ProposalRouting::OwnerReview,
            })
        })
        .await
    }
}
