use super::{
    ACTIVE,
    claims::{Claim, claims_overlap, parse_claims},
    quoted, state_list,
};
use crate::state::Result as StateResult;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

struct ActiveQuest {
    task_id: String,
    title: String,
    claims: Vec<Claim>,
    edited: Vec<String>,
    is_incomplete: bool,
}

pub(crate) struct Admission {
    quests: BTreeMap<String, Vec<ActiveQuest>>,
}

pub(crate) struct Wait {
    pub task_id: String,
    pub reason: String,
}

impl Admission {
    pub(crate) fn load(db: &Connection) -> StateResult<Self> {
        let active: Vec<(String, String, String, Option<String>)> = db
            .prepare(&format!(
                "SELECT id,json_extract(stored,'$.record.project_id'),json_extract(stored,'$.record.title'),
                    json_extract(stored,'$.spec.tiering.touches')
                 FROM autonomous_tasks_v1 WHERE json_extract(stored,'$.record.state') IN ({})",
                state_list(&ACTIVE)?
            ))?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let ids = serde_json::to_string(&active.iter().map(|quest| &quest.0).collect::<Vec<_>>())?;
        let mut edited: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for row in db
            .prepare(
                "SELECT task_id,path FROM task_edits_v1 WHERE task_id IN (SELECT value FROM json_each(?1)) ORDER BY task_id,path",
            )?
            .query_map([&ids], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        {
            let (task_id, path) = row?;
            edited.entry(task_id).or_default().push(path);
        }
        let incomplete: BTreeSet<String> = db
            .prepare(
                "SELECT task_id FROM task_observations_v1 WHERE is_incomplete=1 AND task_id IN (SELECT value FROM json_each(?1))",
            )?
            .query_map([&ids], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut quests: BTreeMap<String, Vec<ActiveQuest>> = BTreeMap::new();
        for (task_id, project_id, title, touches) in active {
            let touches: Vec<String> = touches
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?
                .unwrap_or_default();
            quests.entry(project_id).or_default().push(ActiveQuest {
                edited: edited.remove(&task_id).unwrap_or_default(),
                is_incomplete: incomplete.contains(&task_id),
                claims: parse_claims(&touches),
                task_id,
                title,
            });
        }
        for project in quests.values_mut() {
            project.sort_by(|left, right| left.task_id.cmp(&right.task_id));
        }
        Ok(Self { quests })
    }

    pub(crate) fn wait(&self, project_id: &str, claims: &[Claim]) -> Option<Wait> {
        self.quests.get(project_id)?.iter().find_map(|quest| {
            let named = format!("quest {} {}", quest.task_id, quoted(&quest.title));
            let reason = if let Some((ours, theirs)) = claims_overlap(claims, &quest.claims) {
                format!(
                    "waiting for {named}: it claims {}, which overlaps this work's claim {}",
                    theirs.describe(),
                    ours.describe()
                )
            } else if let Some((claim, path)) = claims.iter().find_map(|claim| {
                quest
                    .edited
                    .iter()
                    .find(|path| claim.covers(path))
                    .map(|path| (claim, path))
            }) {
                format!(
                    "waiting for {named}: it has changed {}, inside this work's claim {}",
                    quoted(path),
                    claim.describe()
                )
            } else if quest.is_incomplete {
                format!(
                    "waiting for {named}: its changes could not all be recorded, so they may lie inside this work's claims"
                )
            } else {
                return None;
            };
            Some(Wait {
                task_id: quest.task_id.clone(),
                reason,
            })
        })
    }
}
