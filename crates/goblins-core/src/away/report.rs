use super::{
    AwayError, Ending, HeldPermission, MAX_RECORDS_PER_STRETCH, OwnerCard, OwnersReason, Record,
    StoredRecord, Stretch,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLine {
    pub task_id: String,
    pub title: String,
    pub project_id: String,
    pub state: String,
    #[serde(default)]
    pub merge: Option<String>,
    #[serde(default)]
    pub goblin: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionLine {
    #[serde(flatten)]
    pub decision: StoredRecord,
    pub change: String,
    #[serde(default)]
    pub changed_to: Option<String>,
}

const MAX_LISTED_ACTS: usize = 500;
const MAX_LISTED_TRAIN_ENTRIES: i64 = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Act {
    AnsweredQuestion {
        project_id: String,
        question_id: String,
    },
    ResolvedProposal {
        proposal_id: String,
        decision: String,
    },
    RevisedProposal {
        proposal_id: String,
        revision: u32,
    },
    Delivery {
        operation: String,
        project_id: String,
        operation_id: String,
    },
    AnsweredPermission {
        chat_id: String,
        turn_id: String,
        request_id: String,
        option_index: Option<usize>,
    },
    DecidedConnectorCall {
        project_id: String,
        server_id: String,
        operation_id: String,
        approved: bool,
    },
    MessageToCeo {
        chat_id: String,
        turn_id: String,
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActLine {
    pub at_ms: i64,
    #[serde(flatten)]
    pub act: Act,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NeedsOwner {
    Question {
        project_id: String,
        question_id: String,
        prompt: String,
        waiting_since_ms: i64,
    },
    Proposal {
        proposal_id: String,
        title: String,
        waiting_since_ms: i64,
    },
    Step {
        seq: i64,
        what: String,
        why: OwnersReason,
        card: Option<OwnerCard>,
    },
    Landing {
        task_id: String,
        title: String,
        project_id: String,
    },
    Permission {
        chat_id: String,
        request_id: String,
        title: String,
        waiting_since_ms: i64,
    },
    ConnectorApproval {
        project_id: String,
        server_id: String,
        operation_id: String,
        tool: String,
        waiting_since_ms: i64,
    },
    MergeTrain {
        entry_id: String,
        task_id: String,
        project_id: String,
        title: String,
        state: crate::tasks::EntryState,
        reason: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnReport {
    pub stretch: Stretch,
    pub ending: Ending,
    pub is_reset: bool,
    pub finished: Vec<TaskLine>,
    pub decided_for_owner: Vec<DecisionLine>,
    pub decided_for_goblins: Vec<DecisionLine>,
    pub done_through_owner_api: Vec<ActLine>,
    pub spent: String,
    pub needs_owner: Vec<NeedsOwner>,
    pub under_way: Vec<TaskLine>,
    pub notes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows_withheld: Option<i64>,
    pub saved_at_ms: i64,
}

pub fn change_path(seq: i64) -> String {
    format!("/v2/away/decisions/{seq}/change")
}

pub(super) fn records(db: &Connection, stretch_id: &str) -> Result<Vec<StoredRecord>, AwayError> {
    let mut statement = db.prepare(
        "SELECT seq,request_id,record,recorded_at_ms FROM away_records_v1 WHERE stretch_id=?1 ORDER BY seq",
    )?;
    let rows = statement.query_map([stretch_id], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;
    let mut records = Vec::new();
    for row in rows {
        let (seq, request_id, record, recorded_at_ms) = row?;
        records.push(StoredRecord {
            seq,
            stretch_id: stretch_id.to_owned(),
            request_id,
            recorded_at_ms,
            record: serde_json::from_str(&record)?,
        });
    }
    Ok(records)
}

const NOT_ARCHIVED: &str = "NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=json_extract(t.stored,'$.record.project_id'))";
const TASK_COLUMNS: &str =
    "t.id,json_extract(t.stored,'$.record.title'),json_extract(t.stored,'$.record.project_id'),
    json_extract(t.stored,'$.record.state'),
    (SELECT json_extract(c.stored,'$.name') FROM json_each(t.stored,'$.record.steps') s
     JOIN harness_chats c ON c.id=json_extract(s.value,'$.chat_id') ORDER BY s.key DESC LIMIT 1)";
const MERGE_STATE: &str = "COALESCE(
    (SELECT 'merged' WHERE EXISTS(SELECT 1 FROM delivery_operations_v1 d WHERE d.kind='merge'
        AND d.project_id=json_extract(t.stored,'$.record.worktree_project_id') AND json_extract(d.data,'$.state')='merged')),
    (SELECT json_extract(d.data,'$.state') FROM delivery_operations_v1 d WHERE d.kind='merge'
        AND d.project_id=json_extract(t.stored,'$.record.worktree_project_id') ORDER BY d.rowid DESC LIMIT 1))";

fn task_line(row: &rusqlite::Row<'_>, merge: Option<String>) -> rusqlite::Result<TaskLine> {
    Ok(TaskLine {
        task_id: row.get(0)?,
        title: row.get(1)?,
        project_id: row.get(2)?,
        state: row.get(3)?,
        goblin: row.get(4)?,
        merge,
    })
}

fn section<T>(
    notes: &mut Vec<String>,
    what: &str,
    read: impl FnOnce() -> Result<T, AwayError>,
) -> Option<T> {
    read()
        .inspect_err(|error| notes.push(format!("{what} could not be read: {error}")))
        .ok()
}

fn finished(
    db: &Connection,
    stretch: &Stretch,
    ending: &Ending,
) -> Result<Vec<TaskLine>, AwayError> {
    let mut statement = db.prepare(&format!(
        "SELECT {TASK_COLUMNS},{MERGE_STATE}
         FROM (SELECT DISTINCT task_id FROM autonomous_task_events_v1
               WHERE created_at_ms BETWEEN ?1 AND ?2 AND state IN ('\"ready\"','\"cancelled\"')) e
         JOIN autonomous_tasks_v1 t ON t.id=e.task_id
         WHERE json_extract(t.stored,'$.record.state') IN ('ready','cancelled') AND {NOT_ARCHIVED}
         ORDER BY t.id"
    ))?;
    Ok(statement
        .query_map(params![stretch.since_ms, ending.ended_at_ms], |row| {
            task_line(row, row.get(5)?)
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn under_way(db: &Connection) -> Result<Vec<TaskLine>, AwayError> {
    Ok(db
        .prepare(&format!(
            "SELECT {TASK_COLUMNS} FROM autonomous_tasks_v1 t
             WHERE json_extract(t.stored,'$.record.state') NOT IN ('ready','cancelled') AND {NOT_ARCHIVED}
             ORDER BY t.id"
        ))?
        .query_map([], |row| task_line(row, None))?
        .collect::<rusqlite::Result<_>>()?)
}

fn hidden_acts(db: &Connection, stretch: &Stretch) -> Result<i64, AwayError> {
    let count: i64 = db.query_row(
        "SELECT count(*) FROM away_acts_v1 WHERE silence_id=?1",
        [&stretch.id],
        |row| row.get(0),
    )?;
    Ok((count - MAX_LISTED_ACTS as i64).max(0))
}

fn acts(db: &Connection, stretch: &Stretch) -> Result<Vec<ActLine>, AwayError> {
    let mut statement =
        db.prepare("SELECT act,at_ms FROM away_acts_v1 WHERE silence_id=?1 ORDER BY seq LIMIT ?2")?;
    let rows = statement.query_map(params![&stretch.id, MAX_LISTED_ACTS as i64], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut acts = Vec::new();
    for row in rows {
        let (act, at_ms) = row?;
        acts.push(ActLine {
            at_ms,
            act: serde_json::from_str(&act)?,
        });
    }
    Ok(acts)
}

fn withheld_shows(db: &Connection, stretch: &Stretch) -> Result<i64, AwayError> {
    Ok(db.query_row(
        "SELECT COUNT(*) FROM shows_v1 WHERE withheld_in=?1",
        [&stretch.id],
        |row| row.get(0),
    )?)
}

fn waiting_questions(db: &Connection) -> Result<Vec<NeedsOwner>, AwayError> {
    Ok(db
        .prepare(
            "SELECT q.project_id,q.id,json_extract(q.question,'$.prompt'),q.created_at_ms FROM owner_questions q
             WHERE q.answer IS NULL
               AND NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=q.project_id)
               AND NOT EXISTS(SELECT 1 FROM away_routed_v1 r
                              WHERE r.kind='held' AND r.project_id=q.project_id AND r.item_id=q.id)
             ORDER BY q.created_at_ms,q.project_id,q.id",
        )?
        .query_map([], |row| {
            Ok(NeedsOwner::Question {
                project_id: row.get(0)?,
                question_id: row.get(1)?,
                prompt: row.get(2)?,
                waiting_since_ms: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn waiting_proposals(db: &Connection) -> Result<Vec<NeedsOwner>, AwayError> {
    Ok(db
        .prepare(
            "SELECT p.id,json_extract(p.body,'$.spec.title'),json_extract(p.body,'$.created_at_ms')
             FROM portfolio_proposals_v1 p
             WHERE NOT EXISTS(SELECT 1 FROM portfolio_proposal_resolutions_v1 r WHERE r.proposal_id=p.id)
             ORDER BY 3,p.id",
        )?
        .query_map([], |row| {
            Ok(NeedsOwner::Proposal {
                proposal_id: row.get(0)?,
                title: row.get(1)?,
                waiting_since_ms: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn held_permissions(db: &Connection, stretch: &Stretch) -> Result<Vec<NeedsOwner>, AwayError> {
    let mut statement = db.prepare(
        "SELECT h.held FROM away_held_permissions_v1 h WHERE h.silence_id=?1
           AND NOT EXISTS(SELECT 1 FROM away_acts_v1 a WHERE a.silence_id=h.silence_id
               AND json_extract(a.act,'$.kind')='answered_permission'
               AND json_extract(a.act,'$.chat_id')=h.chat_id AND json_extract(a.act,'$.request_id')=h.request_id)
         ORDER BY h.rowid",
    )?;
    let rows = statement.query_map([&stretch.id], |row| row.get::<_, String>(0))?;
    let mut held = Vec::new();
    for row in rows {
        let permission: HeldPermission = serde_json::from_str(&row?)?;
        held.push(NeedsOwner::Permission {
            chat_id: permission.chat_id,
            request_id: permission.request_id,
            title: permission.title,
            waiting_since_ms: permission.created_at_ms,
        });
    }
    Ok(held)
}

fn waiting_connector_approvals(db: &Connection) -> Result<Vec<NeedsOwner>, AwayError> {
    Ok(db
        .prepare(
            "SELECT project_id,server_id,operation_id,json_extract(data,'$.record.tool'),json_extract(data,'$.record.created_at_ms')
             FROM mcp_operations_v1 WHERE json_extract(data,'$.record.state')='awaiting_approval'
             ORDER BY project_id,server_id,operation_id",
        )?
        .query_map([], |row| {
            Ok(NeedsOwner::ConnectorApproval {
                project_id: row.get(0)?,
                server_id: row.get(1)?,
                operation_id: row.get(2)?,
                tool: row.get(3)?,
                waiting_since_ms: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn merge_train(db: &Connection) -> Result<(Vec<NeedsOwner>, i64), AwayError> {
    let mut statement = db.prepare(
        "WITH waiting AS (SELECT e.id,e.task_id,e.project_id,json_extract(e.data,'$.title') AS title,e.state,json_extract(e.data,'$.reason') AS reason,e.position
         FROM merge_train_v1 e
         WHERE e.state IN ('uncertain','awaiting_owner','failed','removed')
           AND NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=e.project_id)
           AND (e.state<>'removed' OR json_extract(e.data,'$.has_possible_merge'))
           AND (e.state NOT IN ('failed','removed') OR (
               NOT EXISTS(SELECT 1 FROM merge_train_v1 later WHERE later.task_id=e.task_id AND later.position>e.position)
               AND EXISTS(SELECT 1 FROM autonomous_tasks_v1 t WHERE t.id=e.task_id
                   AND json_extract(t.stored,'$.record.state') IS NOT 'cancelled'
                   AND json_extract(t.stored,'$.record.cleanup') IS NOT 'removed'))))
         SELECT id,task_id,project_id,title,state,reason,(SELECT count(*) FROM waiting) FROM waiting
         ORDER BY state='failed',CASE WHEN state='failed' THEN -position END,project_id,position LIMIT ?1",
    )?;
    let rows = statement.query_map([MAX_LISTED_TRAIN_ENTRIES], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, i64>(6)?,
        ))
    })?;
    let mut waiting = Vec::new();
    let mut count = 0;
    for row in rows {
        let (entry_id, task_id, project_id, title, state, reason, total) = row?;
        count = total;
        waiting.push(NeedsOwner::MergeTrain {
            entry_id,
            task_id,
            project_id,
            title: title.unwrap_or_default(),
            state: serde_json::from_value(serde_json::Value::String(state))?,
            reason,
        });
    }
    let left_out = count - waiting.len() as i64;
    Ok((waiting, left_out))
}

pub(super) fn spend(
    db: &Connection,
    stretch: &Stretch,
    ending: &Ending,
) -> Result<String, AwayError> {
    let mut totals = BTreeMap::<String, i64>::new();
    let mut unknown_turns = 0;
    let mut unknown_calls = 0;
    let mut turns = db.prepare(
        "SELECT json_extract(reading,'$.currency'),sum(json_extract(reading,'$.cost_micros')),count(*)
         FROM turn_ledger_v1 WHERE ended_at_ms BETWEEN ?1 AND ?2 GROUP BY 1 ORDER BY 1"
    )?;
    let mut rows = turns.query(params![stretch.since_ms, ending.ended_at_ms])?;
    while let Some(row) = rows.next()? {
        if let Some(currency) = row.get::<_, Option<String>>(0)? {
            totals.insert(currency, row.get(1)?);
        } else {
            unknown_turns = row.get::<_, i64>(2)?;
        }
    }
    let mut calls = db.prepare(
        "SELECT provider_id,model_id,price_dated_ms,cost_source,sum(cost_micros),count(*)
         FROM decision_calls_v1 WHERE started_at_ms BETWEEN ?1 AND ?2 AND outcome!='not_asked'
         GROUP BY provider_id,model_id,price_dated_ms,cost_source,cost_micros IS NULL",
    )?;
    let mut rows = calls.query(params![stretch.since_ms, ending.ended_at_ms])?;
    while let Some(row) = rows.next()? {
        let provider = row.get::<_, Option<String>>(0)?;
        let model = row.get::<_, Option<String>>(1)?;
        let date = row.get::<_, Option<i64>>(2)?;
        if row.get::<_, Option<String>>(3)?.as_deref() == Some("reported_tokens")
            && let Some(cost) = row.get::<_, Option<i64>>(4)?
            && let Some(provider) = provider
                .as_deref()
                .and_then(|id| crate::decision_model::ModelCatalog::embedded().provider(id))
            && let Some(model) = model.as_deref().and_then(|id| provider.model(id))
            && date == Some(model.dated_ms)
            && let Some(currency) = &provider.currency
        {
            let total = totals.entry(currency.clone()).or_default();
            *total = total
                .checked_add(cost)
                .ok_or_else(|| AwayError::Invalid("cost total exceeds its range".into()))?;
        } else {
            unknown_calls += row.get::<_, i64>(5)?;
        }
    }
    let mut lines = Vec::new();
    if !totals.is_empty() {
        let amounts = totals
            .into_iter()
            .map(|(currency, micros)| {
                let fraction = format!("{:06}", micros % 1_000_000);
                let digits = fraction.trim_end_matches('0').len().max(2);
                format!("{currency} {}.{}", micros / 1_000_000, &fraction[..digits])
            })
            .collect::<Vec<_>>();
        lines.push(format!("{}.", amounts.join(", ")));
    }
    for (count, item) in [
        (unknown_turns, "turn"),
        (unknown_calls, "decision model call"),
    ] {
        if count > 0 {
            let suffix = if count == 1 { "" } else { "s" };
            lines.push(format!("Cost unavailable for {count} {item}{suffix}."));
        }
    }
    if lines.is_empty() {
        return Ok("No completed turns or decision model calls recorded.".into());
    }
    Ok(lines.join(" "))
}

pub(super) fn build(
    db: &Connection,
    stretch: &Stretch,
    ending: &Ending,
    is_reset: bool,
    now: i64,
) -> ReturnReport {
    let mut notes = Vec::new();
    let mut finished_lines = Vec::new();
    let mut needs_owner = Vec::new();
    let mut landings = Vec::new();
    for line in section(&mut notes, "finished work", || {
        finished(db, stretch, ending)
    })
    .unwrap_or_default()
    {
        if line.state == "ready" && line.merge.as_deref() != Some("merged") {
            landings.push(NeedsOwner::Landing {
                task_id: line.task_id.clone(),
                title: line.title.clone(),
                project_id: line.project_id.clone(),
            });
        }
        finished_lines.push(line);
    }
    let mut decided_for_owner = Vec::new();
    let mut decided_for_goblins = Vec::new();
    let records =
        section(&mut notes, "the CEO's records", || records(db, &stretch.id)).unwrap_or_default();
    if records.len() >= MAX_RECORDS_PER_STRETCH {
        notes.push(format!(
            "this stretch reached the {MAX_RECORDS_PER_STRETCH} decisions and steps one stretch keeps, so the CEO's later ones were refused and are not here"
        ));
    }
    for stored in records {
        match &stored.record {
            Record::Decided { .. } => {
                let line = DecisionLine {
                    change: change_path(stored.seq),
                    decision: stored.clone(),
                    changed_to: None,
                };
                if stored.record.is_for_goblins() {
                    decided_for_goblins.push(line);
                } else {
                    decided_for_owner.push(line);
                }
            }
            Record::LeftForOwner {
                what, why, card, ..
            } => needs_owner.push(NeedsOwner::Step {
                seq: stored.seq,
                what: what.clone(),
                why: *why,
                card: card.clone(),
            }),
        }
    }
    needs_owner.extend(
        section(&mut notes, "questions waiting for the owner", || {
            waiting_questions(db)
        })
        .unwrap_or_default(),
    );
    needs_owner.extend(
        section(&mut notes, "proposals waiting for the owner", || {
            waiting_proposals(db)
        })
        .unwrap_or_default(),
    );
    needs_owner.extend(
        section(&mut notes, "connector calls waiting for approval", || {
            waiting_connector_approvals(db)
        })
        .unwrap_or_default(),
    );
    needs_owner.extend(
        section(&mut notes, "permission requests held", || {
            held_permissions(db, stretch)
        })
        .unwrap_or_default(),
    );
    needs_owner.extend(landings);
    let (train, train_left_out) =
        section(&mut notes, "the merge train", || merge_train(db)).unwrap_or_default();
    needs_owner.extend(train);
    if train_left_out > 0 {
        notes.push(format!(
            "{train_left_out} more merge train entries that need the owner are not listed, past the first {MAX_LISTED_TRAIN_ENTRIES}"
        ));
    }
    let hidden = section(&mut notes, "what was done through the owner's API", || {
        hidden_acts(db, stretch)
    })
    .unwrap_or_default();
    let shows_withheld = section(&mut notes, "the shows held back from the chat", || {
        withheld_shows(db, stretch)
    });
    if hidden > 0 {
        notes.push(format!(
            "{hidden} more of what was done through the owner's API in this stretch is not listed, past the first {MAX_LISTED_ACTS}"
        ));
    }
    ReturnReport {
        stretch: stretch.clone(),
        ending: ending.clone(),
        is_reset,
        finished: finished_lines,
        decided_for_owner,
        decided_for_goblins,
        done_through_owner_api: section(
            &mut notes,
            "what was done through the owner's API",
            || acts(db, stretch),
        )
        .unwrap_or_default(),
        spent: section(&mut notes, "spending", || {
            use rusqlite::OptionalExtension;
            match db
                .query_row(
                    "SELECT spent FROM away_spend_v1 WHERE stretch_id=?1",
                    [&stretch.id],
                    |row| row.get(0),
                )
                .optional()?
            {
                Some(saved) => Ok(saved),
                None => spend(db, stretch, ending),
            }
        })
        .unwrap_or_else(|| "Cost unavailable for this stretch.".into()),
        needs_owner,
        under_way: section(&mut notes, "work under way", || under_way(db)).unwrap_or_default(),
        notes,
        shows_withheld,
        saved_at_ms: now,
    }
}
