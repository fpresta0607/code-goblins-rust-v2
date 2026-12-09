use super::{
    LIVE, MARGIN_LINES, RUNNING,
    assignment::is_plain_reason,
    hold::{Hold, OverlapView, overlap_hold},
    quoted,
    regions::{LineRange, Touched, regions_close},
    ring::closes_a_waiting_ring,
    state_list,
};
use crate::{
    state::{Result as StateResult, StateError, StateStore},
    tasks::TaskState,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const PASS_BATCH: i64 = 64;
const WAKE_BATCH: i64 = 64;
const MAX_REGIONS_SHOWN: usize = 3;
const MAX_INCOMPLETE_SHOWN: usize = 3;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlapDecisionRequest {
    pub overlap_id: i64,
    pub continues: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecidedBy {
    Ceo,
    Owner,
}

impl DecidedBy {
    fn name(self) -> &'static str {
        match self {
            Self::Ceo => "ceo",
            Self::Owner => "owner",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct QuestRegions {
    pub task_id: String,
    pub whole_file: bool,
    pub lines: Vec<LineRange>,
}

impl QuestRegions {
    pub fn describe(&self, limit: usize) -> String {
        if self.whole_file {
            return "the whole file".into();
        }
        let mut shown: Vec<String> = self
            .lines
            .iter()
            .take(limit)
            .map(|lines| lines.describe())
            .collect();
        if self.lines.len() > limit {
            shown.push(format!("{} more places", self.lines.len() - limit));
        }
        shown.join(", ")
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OverlapDecisionRecord {
    pub continues: String,
    pub decided_by: String,
    pub reason: String,
    pub decided_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OverlapRecord {
    pub id: i64,
    pub project_id: String,
    pub path: String,
    pub quests: [QuestRegions; 2],
    pub margin_lines: u32,
    pub detected_at_ms: i64,
    pub decision: Option<OverlapDecisionRecord>,
}

pub(crate) struct WakeNews {
    pub from: i64,
    pub through: i64,
    pub lines: Vec<String>,
    pub incomplete_reported: Vec<String>,
}

fn requeue_edits_of_quests_back_in_running_stages(
    db: &Connection,
    running: &BTreeMap<String, String>,
) -> StateResult<()> {
    let seen_running: BTreeSet<String> = db
        .prepare("SELECT task_id FROM edit_overlap_running_v1")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for left in seen_running
        .iter()
        .filter(|task_id| !running.contains_key(*task_id))
    {
        db.execute(
            "DELETE FROM edit_overlap_running_v1 WHERE task_id=?1",
            [left],
        )?;
    }
    for task_id in running
        .keys()
        .filter(|task_id| !seen_running.contains(*task_id))
    {
        db.execute(
            "INSERT INTO edit_overlap_running_v1(task_id) VALUES(?1)",
            [&task_id],
        )?;
        let edits: Vec<(String, String, Option<String>)> = db
            .prepare(
                "SELECT project_id,path,regions FROM task_edits_v1 WHERE task_id=?1 ORDER BY seq",
            )?
            .query_map([&task_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        db.execute("DELETE FROM task_edits_v1 WHERE task_id=?1", [&task_id])?;
        for (project_id, path, regions) in edits {
            db.execute(
                "INSERT INTO task_edits_v1(task_id,project_id,path,regions) VALUES(?1,?2,?3,?4)",
                params![task_id, project_id, path, regions],
            )?;
        }
    }
    Ok(())
}

fn is_in(db: &Connection, task_id: &str, states: &[TaskState]) -> StateResult<bool> {
    Ok(db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM autonomous_tasks_v1 WHERE id=?1 AND json_extract(stored,'$.record.state') IN ({}))",
            state_list(states)?
        ),
        [task_id],
        |row| row.get(0),
    )?)
}

fn quests_in(db: &Connection, states: &[TaskState]) -> StateResult<BTreeMap<String, String>> {
    Ok(db
        .prepare(&format!(
            "SELECT id,json_extract(stored,'$.record.project_id') FROM autonomous_tasks_v1
             WHERE json_extract(stored,'$.record.state') IN ({})",
            state_list(states)?
        ))?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn waits_among_live(db: &Connection, deciding: i64) -> StateResult<Vec<(String, String)>> {
    let live = quests_in(db, &LIVE)?;
    let ids = serde_json::to_string(&live.keys().collect::<Vec<_>>())?;
    let decided: Vec<(String, String, String)> = db
        .prepare(
            "SELECT o.first_task_id,o.second_task_id,d.continues_task_id FROM edit_overlaps_v1 o
             JOIN edit_overlap_decisions_v2 d
                ON d.seq=(SELECT MAX(newest.seq) FROM edit_overlap_decisions_v2 newest WHERE newest.overlap_seq=o.seq)
             WHERE o.first_task_id IN (SELECT value FROM json_each(?1)) AND o.seq<>?2",
        )?
        .query_map(params![ids, deciding], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(decided
        .into_iter()
        .filter(|(_, second, _)| live.contains_key(second))
        .map(|(first, second, continues)| {
            if continues == first {
                (second, continues)
            } else {
                (first, continues)
            }
        })
        .collect())
}

fn title(db: &Connection, task_id: &str) -> StateResult<String> {
    Ok(db
        .query_row(
            "SELECT json_extract(stored,'$.record.title') FROM autonomous_tasks_v1 WHERE id=?1",
            [task_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten()
        .unwrap_or_else(|| "a quest that is no longer recorded".into()))
}

pub(crate) async fn pass(store: &StateStore) -> StateResult<()> {
    store
        .call(|db, clock| {
            let tx = db.transaction()?;
            let running = quests_in(&tx, &RUNNING)?;
            requeue_edits_of_quests_back_in_running_stages(&tx, &running)?;
            let cursor: i64 = tx.query_row(
                "SELECT seq FROM edit_overlap_cursors_v1 WHERE name='pass'",
                [],
                |row| row.get(0),
            )?;
            let rows: Vec<(i64, String, String, String, Option<String>)> = tx
                .prepare(
                    "SELECT seq,task_id,project_id,path,regions FROM task_edits_v1 WHERE seq>?1 ORDER BY seq LIMIT ?2",
                )?
                .query_map(params![cursor, PASS_BATCH], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let Some(last) = rows.last().map(|row| row.0) else {
                tx.commit()?;
                return Ok(());
            };
            for (_, task_id, project_id, path, regions) in rows {
                if running.get(&task_id) != Some(&project_id) {
                    continue;
                }
                let touched = Touched::from_stored(regions.as_deref())?;
                let partners = running
                    .iter()
                    .filter(|(partner, partner_project)| {
                        **partner_project == project_id && **partner != task_id
                    })
                    .map(|(partner, _)| partner);
                for partner in partners {
                    let Some(partner_regions) = tx
                        .query_row(
                            "SELECT regions FROM task_edits_v1 WHERE task_id=?1 AND path=?2",
                            params![partner, path],
                            |row| row.get::<_, Option<String>>(0),
                        )
                        .optional()?
                    else {
                        continue;
                    };
                    if !regions_close(&touched, &Touched::from_stored(partner_regions.as_deref())?) {
                        continue;
                    }
                    let (first, second) = if task_id < *partner {
                        ((&task_id, &regions), (partner, &partner_regions))
                    } else {
                        ((partner, &partner_regions), (&task_id, &regions))
                    };
                    tx.execute(
                        "INSERT OR IGNORE INTO edit_overlaps_v1(project_id,first_task_id,second_task_id,path,first_regions,second_regions,detected_at_ms)
                         VALUES(?1,?2,?3,?4,?5,?6,?7)",
                        params![project_id, first.0, second.0, path, first.1, second.1, clock.now_ms()],
                    )?;
                }
            }
            tx.execute(
                "UPDATE edit_overlap_cursors_v1 SET seq=?1 WHERE name='pass'",
                [last],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
}

const OVERLAP_ROWS: &str = "SELECT o.seq,o.project_id,o.path,o.first_task_id,o.first_regions,o.second_task_id,o.second_regions,
        o.detected_at_ms,d.continues_task_id,d.decided_by,d.reason,d.decided_at_ms
    FROM edit_overlaps_v1 o LEFT JOIN edit_overlap_decisions_v2 d
        ON d.seq=(SELECT MAX(newest.seq) FROM edit_overlap_decisions_v2 newest WHERE newest.overlap_seq=o.seq)";

fn read_record(row: &rusqlite::Row<'_>) -> StateResult<OverlapRecord> {
    let quest = |task_id: String, regions: Option<String>| -> StateResult<QuestRegions> {
        let touched = Touched::from_stored(regions.as_deref())?;
        Ok(QuestRegions {
            task_id,
            whole_file: touched == Touched::WholeFile,
            lines: touched.line_ranges(),
        })
    };
    let decision = match row.get::<_, Option<String>>(8)? {
        Some(continues) => Some(OverlapDecisionRecord {
            continues,
            decided_by: row.get(9)?,
            reason: row.get(10)?,
            decided_at_ms: row.get(11)?,
        }),
        None => None,
    };
    Ok(OverlapRecord {
        id: row.get(0)?,
        project_id: row.get(1)?,
        path: row.get(2)?,
        quests: [
            quest(row.get(3)?, row.get(4)?)?,
            quest(row.get(5)?, row.get(6)?)?,
        ],
        margin_lines: MARGIN_LINES,
        detected_at_ms: row.get(7)?,
        decision,
    })
}

pub(crate) fn overlaps_of(db: &Connection, task_id: &str) -> StateResult<Vec<OverlapRecord>> {
    let mut statement = db.prepare(&format!(
        "{OVERLAP_ROWS} WHERE o.first_task_id=?1 UNION ALL {OVERLAP_ROWS} WHERE o.second_task_id=?1 ORDER BY 1"
    ))?;
    let mut rows = statement.query([task_id])?;
    let mut records = Vec::new();
    while let Some(row) = rows.next()? {
        records.push(read_record(row)?);
    }
    Ok(records)
}

fn record(db: &Connection, id: i64) -> StateResult<Option<OverlapRecord>> {
    let mut statement = db.prepare(&format!("{OVERLAP_ROWS} WHERE o.seq=?1"))?;
    let mut rows = statement.query([id])?;
    rows.next()?.map(read_record).transpose()
}

pub(crate) async fn hold(store: &StateStore, task_id: &str) -> StateResult<Option<Hold>> {
    let task_id = task_id.to_owned();
    store
        .call(move |db, _| {
            let mut views = Vec::new();
            for overlap in overlaps_of(db, &task_id)? {
                let other = overlap
                    .quests
                    .iter()
                    .find(|quest| quest.task_id != task_id)
                    .map(|quest| quest.task_id.clone())
                    .ok_or_else(|| {
                        StateError::InvalidInput("an overlap pairs a quest with itself".into())
                    })?;
                views.push(OverlapView {
                    id: overlap.id,
                    is_other_running: is_in(db, &other, &RUNNING)?,
                    other_title: title(db, &other)?,
                    other_task_id: other,
                    path: overlap.path,
                    is_owners_choice: overlap
                        .decision
                        .as_ref()
                        .is_some_and(|decision| decision.decided_by == DecidedBy::Owner.name()),
                    continues: overlap.decision.map(|decision| decision.continues),
                });
            }
            Ok(overlap_hold(&task_id, &views))
        })
        .await
}

pub async fn decide(
    store: &StateStore,
    request: OverlapDecisionRequest,
    decided_by: DecidedBy,
) -> StateResult<OverlapRecord> {
    if !is_plain_reason(&request.reason) {
        return Err(StateError::InvalidInput(
            "the reason for an overlap decision is one line of 1 to 512 bytes".into(),
        ));
    }
    store
        .call(move |db, clock| {
            let tx = db.transaction()?;
            let found = record(&tx, request.overlap_id)?
                .ok_or_else(|| StateError::InvalidInput("unknown overlap".into()))?;
            if found
                .quests
                .iter()
                .all(|quest| quest.task_id != request.continues)
            {
                return Err(StateError::InvalidInput(
                    "the quest that continues must be one of the two the overlap names".into(),
                ));
            }
            let is_repeated: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM edit_overlap_decisions_v2
                    WHERE overlap_seq=?1 AND decided_by=?2 AND continues_task_id=?3 AND reason=?4)",
                params![found.id, decided_by.name(), request.continues, request.reason],
                |row| row.get(0),
            )?;
            if is_repeated {
                return Ok(found);
            }
            if let Some(decision) = &found.decision {
                let is_owner_overruling_the_ceo = decided_by == DecidedBy::Owner
                    && decision.decided_by == DecidedBy::Ceo.name();
                if !is_owner_overruling_the_ceo {
                    return Err(StateError::InvalidInput(
                        if decision.decided_by == DecidedBy::Owner.name() {
                            format!(
                                "overlap {} was decided by the owner, who chose quest {} to continue, and that is final",
                                found.id, decision.continues
                            )
                        } else {
                            format!(
                                "overlap {} was decided by the CEO, who chose quest {} to continue; only the owner can change it",
                                found.id, decision.continues
                            )
                        },
                    ));
                }
            }
            let waiter = found
                .quests
                .iter()
                .map(|quest| quest.task_id.as_str())
                .find(|quest| *quest != request.continues)
                .ok_or_else(|| StateError::InvalidInput("an overlap pairs a quest with itself".into()))?;
            if is_in(&tx, waiter, &LIVE)? && is_in(&tx, &request.continues, &LIVE)? {
                let waits = waits_among_live(&tx, found.id)?;
                if let Some(ring) = closes_a_waiting_ring(&waits, waiter, &request.continues) {
                    return Err(StateError::InvalidInput(format!(
                        "choosing quest {} to continue would leave quests {} each waiting on the next and the last on the first, so none could go on; choose quest {waiter} instead",
                        request.continues,
                        ring.join(", ")
                    )));
                }
            }
            tx.execute(
                "INSERT INTO edit_overlap_decisions_v2(overlap_seq,continues_task_id,decided_by,reason,decided_at_ms) VALUES(?1,?2,?3,?4,?5)",
                params![found.id, request.continues, decided_by.name(), request.reason, clock.now_ms()],
            )?;
            let decided = record(&tx, found.id)?
                .ok_or_else(|| StateError::InvalidInput("unknown overlap".into()))?;
            tx.commit()?;
            Ok(decided)
        })
        .await
}

pub(crate) fn wake_news(db: &Connection) -> StateResult<WakeNews> {
    let (from, through): (i64, i64) = db.query_row(
        "SELECT seq,(SELECT COALESCE(MAX(seq),0) FROM edit_overlaps_v1) FROM edit_overlap_cursors_v1 WHERE name='wake'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if from == through {
        return Ok(WakeNews {
            from,
            through,
            lines: Vec::new(),
            incomplete_reported: Vec::new(),
        });
    }
    let mut statement = db.prepare(&format!(
        "{OVERLAP_ROWS} WHERE o.seq>?1 AND o.seq<=?2
           AND NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=o.project_id)
         ORDER BY o.seq LIMIT ?3"
    ))?;
    let mut rows = statement.query(params![from, through, WAKE_BATCH])?;
    let mut lines = Vec::new();
    let mut first_line_of_project: BTreeMap<String, usize> = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let overlap = read_record(row)?;
        first_line_of_project
            .entry(overlap.project_id.clone())
            .or_insert(lines.len());
        let [first, second] = &overlap.quests;
        let place = |quest: &QuestRegions| -> StateResult<String> {
            Ok(format!(
                "quest {} {} changed {}",
                quest.task_id,
                quoted(&title(db, &quest.task_id)?),
                quest.describe(MAX_REGIONS_SHOWN)
            ))
        };
        lines.push(format!(
            "In project {}, two running goblins changed overlapping lines of {} (overlap {}): {}; {}. Both hold before their next step until you choose which continues.",
            overlap.project_id,
            quoted(&overlap.path),
            overlap.id,
            place(first)?,
            place(second)?
        ));
    }
    let mut incomplete_reported = Vec::new();
    for (project_id, line) in first_line_of_project {
        let incomplete: Vec<(String, Option<String>)> = db
            .prepare(&format!(
                "SELECT o.task_id,o.incomplete_reason FROM task_observations_v1 o
                 JOIN autonomous_tasks_v1 t ON t.id=o.task_id
                 WHERE o.project_id=?1 AND o.is_incomplete=1 AND o.is_incomplete_woken=0
                   AND json_extract(t.stored,'$.record.state') IN ({})
                 ORDER BY o.task_id",
                state_list(&LIVE)?
            ))?
            .query_map([&project_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (task_id, reason) in incomplete.iter().take(MAX_INCOMPLETE_SHOWN) {
            lines[line].push_str(&format!(
                " The record of changed files of quest {task_id} {} is incomplete{}.",
                quoted(&title(db, task_id)?),
                reason
                    .as_deref()
                    .map(|reason| format!(": {reason}"))
                    .unwrap_or_default()
            ));
            incomplete_reported.push(task_id.clone());
        }
        if incomplete.len() > MAX_INCOMPLETE_SHOWN {
            lines[line].push_str(&format!(
                " {} more quests there have incomplete records; goblins_quest shows each.",
                incomplete.len() - MAX_INCOMPLETE_SHOWN
            ));
        }
    }
    let listed = lines.len() as i64;
    let total: i64 = db.query_row(
        "SELECT COUNT(*) FROM edit_overlaps_v1 o WHERE o.seq>?1 AND o.seq<=?2
           AND NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=o.project_id)",
        params![from, through],
        |row| row.get(0),
    )?;
    if total > listed {
        lines.push(format!(
            "And {} more overlaps; goblins_quest lists each quest's overlaps.",
            total - listed
        ));
    }
    Ok(WakeNews {
        from,
        through,
        lines,
        incomplete_reported,
    })
}

pub(crate) fn mark_woken(
    db: &Connection,
    through: i64,
    incomplete_reported: &[String],
) -> StateResult<()> {
    db.execute(
        "UPDATE edit_overlap_cursors_v1 SET seq=?1 WHERE name='wake'",
        [through],
    )?;
    for task_id in incomplete_reported {
        db.execute(
            "UPDATE task_observations_v1 SET is_incomplete_woken=1 WHERE task_id=?1",
            [task_id],
        )?;
    }
    Ok(())
}
