use super::{AwayError, Ending, OwnerCard, OwnersReason, Record, StoredRecord, Stretch};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

pub const SPENT_NOT_REPORTED: &str = "Goblins has no figure for what this stretch spent: an agent reports only a running total for its whole session (the ACP usage_update cost), and the per-turn cost record from a dated price list is not built yet. Goblins never estimates one.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLine {
    pub task_id: String,
    pub title: String,
    pub project_id: String,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionLine {
    #[serde(flatten)]
    pub decision: StoredRecord,
    pub change: String,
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnReport {
    pub stretch: Stretch,
    pub ending: Ending,
    pub is_reset: bool,
    pub finished: Vec<TaskLine>,
    pub decided_for_owner: Vec<DecisionLine>,
    pub decided_for_goblins: Vec<DecisionLine>,
    pub spent: String,
    pub needs_owner: Vec<NeedsOwner>,
    pub under_way: Vec<TaskLine>,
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

fn task_line(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskLine> {
    Ok(TaskLine {
        task_id: row.get(0)?,
        title: row.get(1)?,
        project_id: row.get(2)?,
        state: row.get(3)?,
    })
}

pub(super) fn build(
    db: &Connection,
    stretch: &Stretch,
    ending: &Ending,
    is_reset: bool,
    now: i64,
) -> Result<ReturnReport, AwayError> {
    let mut finished = Vec::new();
    let mut landings = Vec::new();
    let mut statement = db.prepare(&format!(
        "SELECT t.id,json_extract(t.stored,'$.record.title'),json_extract(t.stored,'$.record.project_id'),
            json_extract(t.stored,'$.record.state'),
            EXISTS(SELECT 1 FROM delivery_operations_v1 d WHERE d.kind='merge'
                AND d.project_id=json_extract(t.stored,'$.record.worktree_project_id')
                AND json_extract(d.data,'$.state')='merged')
         FROM (SELECT DISTINCT task_id FROM autonomous_task_events_v1
               WHERE created_at_ms BETWEEN ?1 AND ?2 AND state IN ('\"ready\"','\"cancelled\"')) e
         JOIN autonomous_tasks_v1 t ON t.id=e.task_id
         WHERE json_extract(t.stored,'$.record.state') IN ('ready','cancelled') AND {NOT_ARCHIVED}
         ORDER BY t.id"
    ))?;
    let rows = statement.query_map(params![stretch.since_ms, ending.ended_at_ms], |row| {
        Ok((task_line(row)?, row.get::<_, bool>(4)?))
    })?;
    for row in rows {
        let (line, is_landed) = row?;
        if line.state == "ready" && !is_landed {
            landings.push(NeedsOwner::Landing {
                task_id: line.task_id.clone(),
                title: line.title.clone(),
                project_id: line.project_id.clone(),
            });
        }
        finished.push(line);
    }
    let under_way = db
        .prepare(&format!(
            "SELECT t.id,json_extract(t.stored,'$.record.title'),json_extract(t.stored,'$.record.project_id'),
                json_extract(t.stored,'$.record.state')
             FROM autonomous_tasks_v1 t
             WHERE json_extract(t.stored,'$.record.state') NOT IN ('ready','cancelled') AND {NOT_ARCHIVED}
             ORDER BY t.id"
        ))?
        .query_map([], task_line)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut decided_for_owner = Vec::new();
    let mut decided_for_goblins = Vec::new();
    let mut needs_owner = Vec::new();
    for stored in records(db, &stretch.id)? {
        match &stored.record {
            Record::Decided { .. } => {
                let line = DecisionLine {
                    change: change_path(stored.seq),
                    decision: stored.clone(),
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
        db.prepare(
            "SELECT q.project_id,q.id,json_extract(q.question,'$.prompt'),q.created_at_ms FROM owner_questions q
             WHERE q.answer IS NULL
               AND NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=q.project_id)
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
        .collect::<rusqlite::Result<Vec<_>>>()?,
    );
    needs_owner.extend(
        db.prepare(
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
        .collect::<rusqlite::Result<Vec<_>>>()?,
    );
    needs_owner.extend(landings);
    Ok(ReturnReport {
        stretch: stretch.clone(),
        ending: ending.clone(),
        is_reset,
        finished,
        decided_for_owner,
        decided_for_goblins,
        spent: SPENT_NOT_REPORTED.into(),
        needs_owner,
        under_way,
        saved_at_ms: now,
    })
}
