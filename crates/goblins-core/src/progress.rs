use crate::{
    agents::plain,
    harness::{TurnState, UsageCost},
    projects::validate_id,
    shows::visible,
    state::{Result as StateResult, StateStore},
};
use rusqlite::{Connection, Row};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub const STALLED_AFTER_MS: i64 = 10 * 60 * 1000;
pub const SLOW_AFTER_MS: i64 = 30 * 60 * 1000;
pub const WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
pub const MAX_LISTED: usize = 50;
const MAX_OPEN_READ: usize = 200;
const MAX_RECENT_READ: usize = 500;

const TURNS: &str = "SELECT t.rowid,t.chat_id,json_extract(t.stored,'$.record.id'),
    json_extract(t.stored,'$.record.state'),json_extract(t.stored,'$.record.created_at_ms'),
    json_extract(t.stored,'$.record.updated_at_ms'),json_extract(t.stored,'$.record.provider_session_id'),
    json_extract(t.stored,'$.usage.cost.amount'),json_extract(t.stored,'$.usage.cost.currency'),
    json_extract(t.stored,'$.usage.reported_at_ms'),json_extract(t.stored,'$.pulse.tool_calls'),
    json_extract(t.stored,'$.pulse.tool_failures'),json_extract(t.stored,'$.activity.label'),
    s.task_id,s.project_id";
const OPEN: &str = "FROM harness_turns t INDEXED BY harness_open_turns_v1
    LEFT JOIN task_sessions_v1 s ON s.chat_id=t.chat_id
    WHERE json_extract(t.stored,'$.record.state') NOT IN ('completed','failed','cancelled') LIMIT ?1";
const RECENT: &str = "FROM harness_turns t LEFT JOIN task_sessions_v1 s ON s.chat_id=t.chat_id
    ORDER BY t.rowid DESC LIMIT ?1";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TurnLine {
    pub chat_id: String,
    pub turn_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quest_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub state: String,
    pub started_at_ms: i64,
    pub last_report_at_ms: i64,
    pub ran_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_step: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ToolErrors {
    pub turns: u64,
    pub calls: u64,
    pub failed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Spend {
    pub sessions: u64,
    #[serde(flatten)]
    pub cost: UsageCost,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Progress {
    pub read_at_ms: i64,
    pub window_ms: i64,
    pub stalled_after_ms: i64,
    pub slow_after_ms: i64,
    pub turns: u64,
    pub running: u64,
    pub is_cut: bool,
    pub stalled: Vec<TurnLine>,
    pub stalled_not_listed: u64,
    pub slow: Vec<TurnLine>,
    pub slow_not_listed: u64,
    pub tools: ToolErrors,
    pub cost: Vec<Spend>,
    pub sessions_without_cost: u64,
}

pub async fn read(store: &StateStore, project_id: Option<String>) -> anyhow::Result<Progress> {
    if let Some(project_id) = &project_id {
        validate_id(project_id)?;
    }
    Ok(store
        .call(move |db, clock| read_at(db, clock.now_ms(), project_id.as_deref()))
        .await?)
}

struct Turn {
    row: i64,
    chat_id: String,
    turn_id: String,
    state: Option<TurnState>,
    state_name: String,
    created_at_ms: i64,
    updated_at_ms: i64,
    session: String,
    cost: Option<(i64, UsageCost)>,
    tools: Option<(u64, u64)>,
    step: Option<String>,
    quest_id: Option<String>,
    project_id: Option<String>,
}

impl Turn {
    fn read(row: &Row<'_>) -> rusqlite::Result<Option<Self>> {
        let (Some(turn_id), Some(state_name), Some(created_at_ms), Some(updated_at_ms)) = (
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<i64>>(4)?,
            row.get::<_, Option<i64>>(5)?,
        ) else {
            return Ok(None);
        };
        let cost = match (
            row.get::<_, Option<f64>>(7)?,
            row.get::<_, Option<String>>(8)?,
            row.get::<_, Option<i64>>(9)?,
        ) {
            (Some(amount), Some(currency), Some(reported_at_ms)) => Some((
                reported_at_ms,
                UsageCost {
                    amount,
                    currency: plain(&visible(&currency)),
                },
            )),
            _ => None,
        };
        let tools = match (
            row.get::<_, Option<i64>>(10)?,
            row.get::<_, Option<i64>>(11)?,
        ) {
            (Some(calls), Some(failed)) => Some((
                u64::try_from(calls).unwrap_or(0),
                u64::try_from(failed).unwrap_or(0),
            )),
            _ => None,
        };
        Ok(Some(Self {
            row: row.get(0)?,
            chat_id: row.get(1)?,
            turn_id,
            state: serde_json::from_value(Value::String(state_name.clone())).ok(),
            state_name,
            created_at_ms,
            updated_at_ms,
            session: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
            cost,
            tools,
            step: row
                .get::<_, Option<String>>(12)?
                .map(|step| plain(&visible(&step)))
                .filter(|step| !step.is_empty()),
            quest_id: row.get(13)?,
            project_id: row.get(14)?,
        }))
    }

    fn ran_ms(&self, now: i64) -> Option<i64> {
        let end = match self.state? {
            TurnState::Running => now,
            state if state.is_terminal() => self.updated_at_ms,
            _ => return None,
        };
        Some((end - self.created_at_ms).max(0))
    }

    fn quiet_ms(&self, now: i64) -> Option<i64> {
        (self.state == Some(TurnState::Running)).then(|| (now - self.updated_at_ms).max(0))
    }

    fn line(&self, now: i64) -> TurnLine {
        TurnLine {
            chat_id: self.chat_id.clone(),
            turn_id: self.turn_id.clone(),
            quest_id: self.quest_id.clone(),
            project_id: self.project_id.clone(),
            state: self.state_name.clone(),
            started_at_ms: self.created_at_ms,
            last_report_at_ms: self.updated_at_ms,
            ran_ms: self.ran_ms(now).unwrap_or(0),
            quiet_ms: self.quiet_ms(now),
            last_step: self.step.clone(),
        }
    }
}

struct Latest<'a> {
    at: (i64, i64),
    cost: &'a UsageCost,
}

fn turns(db: &Connection, from: &str, limit: usize) -> StateResult<Vec<Turn>> {
    let mut statement = db.prepare(&format!("{TURNS} {from}"))?;
    let rows = statement
        .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], Turn::read)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().flatten().collect())
}

fn listed(mut lines: Vec<(i64, i64, TurnLine)>) -> (Vec<TurnLine>, u64) {
    lines.sort_by_key(|(measure, row, _)| (std::cmp::Reverse(*measure), *row));
    let not_listed = lines.len().saturating_sub(MAX_LISTED) as u64;
    let lines = lines
        .into_iter()
        .take(MAX_LISTED)
        .map(|(_, _, line)| line)
        .collect();
    (lines, not_listed)
}

pub(crate) fn read_at(
    db: &Connection,
    now: i64,
    project_id: Option<&str>,
) -> StateResult<Progress> {
    let since = now - WINDOW_MS;
    let open = turns(db, OPEN, MAX_OPEN_READ + 1)?;
    let recent = turns(db, RECENT, MAX_RECENT_READ)?;
    let is_cut = open.len() > MAX_OPEN_READ
        || (recent.len() == MAX_RECENT_READ
            && recent
                .last()
                .is_some_and(|turn| turn.created_at_ms >= since));
    let mut kept = BTreeMap::new();
    for turn in open.into_iter().take(MAX_OPEN_READ) {
        kept.insert(turn.row, turn);
    }
    for turn in recent {
        if turn.created_at_ms >= since {
            kept.entry(turn.row).or_insert(turn);
        }
    }
    kept.retain(|_, turn| project_id.is_none_or(|id| turn.project_id.as_deref() == Some(id)));

    let mut progress = Progress {
        read_at_ms: now,
        window_ms: WINDOW_MS,
        stalled_after_ms: STALLED_AFTER_MS,
        slow_after_ms: SLOW_AFTER_MS,
        turns: kept.len() as u64,
        is_cut,
        ..Default::default()
    };
    let mut stalled = Vec::new();
    let mut slow = Vec::new();
    let mut sessions: BTreeMap<(&str, &str), Option<Latest<'_>>> = BTreeMap::new();
    for turn in kept.values() {
        progress.running += u64::from(turn.state == Some(TurnState::Running));
        if let Some(quiet_ms) = turn
            .quiet_ms(now)
            .filter(|quiet| *quiet >= STALLED_AFTER_MS)
        {
            stalled.push((quiet_ms, turn.row, turn.line(now)));
        }
        if let Some(ran_ms) = turn.ran_ms(now).filter(|ran| *ran >= SLOW_AFTER_MS) {
            slow.push((ran_ms, turn.row, turn.line(now)));
        }
        if let Some((calls, failed)) = turn.tools {
            progress.tools.turns += 1;
            progress.tools.calls += calls;
            progress.tools.failed += failed;
        }
        let latest = sessions.entry((&turn.chat_id, &turn.session)).or_default();
        if let Some((reported_at_ms, cost)) = &turn.cost {
            let found = Latest {
                at: (*reported_at_ms, turn.row),
                cost,
            };
            if latest.as_ref().is_none_or(|known| known.at < found.at) {
                *latest = Some(found);
            }
        }
    }
    (progress.stalled, progress.stalled_not_listed) = listed(stalled);
    (progress.slow, progress.slow_not_listed) = listed(slow);
    if progress.tools.calls > 0 {
        progress.tools.rate = Some(progress.tools.failed as f64 / progress.tools.calls as f64);
    }
    let mut spent: BTreeMap<&str, (u64, f64)> = BTreeMap::new();
    for latest in sessions.values() {
        match latest {
            Some(latest) => {
                let (count, amount) = spent.entry(&latest.cost.currency).or_default();
                *count += 1;
                *amount += latest.cost.amount;
            }
            None => progress.sessions_without_cost += 1,
        }
    }
    progress.cost = spent
        .into_iter()
        .map(|(currency, (sessions, amount))| Spend {
            sessions,
            cost: UsageCost {
                amount,
                currency: currency.to_owned(),
            },
        })
        .collect();
    Ok(progress)
}
