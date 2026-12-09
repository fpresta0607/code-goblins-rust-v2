use super::{
    pass::{OverlapRecord, overlaps_of},
    regions::{LineRange, Touched, is_recordable_path, parse_hunks},
    reported::MAX_REPORTED_PATHS,
};
use crate::{
    projects::git_read,
    state::{Result as StateResult, StateStore},
    workspace::Repo,
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::collections::BTreeMap;

const MAX_FILES_PER_TASK: usize = 512;
const MAX_NAMES_BYTES: usize = 512 * 1024;
const MAX_DIFF_BYTES: usize = 4 * 1024 * 1024;
const MAX_REPORTED_LISTED: usize = 256;

pub(crate) struct Observation {
    files: BTreeMap<String, Touched>,
    is_incomplete: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FileEdits {
    pub path: String,
    pub whole_file: bool,
    pub lines: Vec<LineRange>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ReportedFile {
    pub path: String,
    pub chat_id: String,
    pub reported_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct QuestEdits {
    pub task_id: String,
    pub observed_at_ms: Option<i64>,
    pub observed_by_chat_id: Option<String>,
    pub is_incomplete: bool,
    pub files: Vec<FileEdits>,
    pub reported: Vec<ReportedFile>,
    pub overlaps: Vec<OverlapRecord>,
}

pub(crate) async fn bind_session(
    store: &StateStore,
    chat_id: &str,
    task_id: &str,
    project_id: &str,
) -> StateResult<()> {
    let (chat_id, task_id, project_id) = (
        chat_id.to_owned(),
        task_id.to_owned(),
        project_id.to_owned(),
    );
    store
        .call(move |db, clock| {
            db.execute(
                "INSERT OR IGNORE INTO task_sessions_v1(chat_id,task_id,project_id,started_at_ms) VALUES(?1,?2,?3,?4)",
                params![chat_id, task_id, project_id, clock.now_ms()],
            )?;
            Ok(())
        })
        .await
}

pub(crate) async fn record_reported(
    store: &StateStore,
    chat_id: &str,
    paths: &[String],
) -> StateResult<()> {
    let chat_id = chat_id.to_owned();
    let paths: Vec<String> = paths
        .iter()
        .filter(|path| is_recordable_path(path))
        .take(MAX_REPORTED_PATHS)
        .cloned()
        .collect();
    store
        .call(move |db, clock| {
            let tx = db.transaction()?;
            let is_bound: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM task_sessions_v1 WHERE chat_id=?1)",
                [&chat_id],
                |row| row.get(0),
            )?;
            if is_bound {
                for path in &paths {
                    tx.execute(
                        "INSERT OR IGNORE INTO chat_edits_v1(chat_id,path,reported_at_ms) VALUES(?1,?2,?3)",
                        params![chat_id, path, clock.now_ms()],
                    )?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
}

async fn names(repo: &Repo, args: &[&str]) -> Option<Vec<Option<String>>> {
    let output = git_read(repo, args, MAX_NAMES_BYTES).await.ok()?;
    (output.status == 0).then(|| {
        output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
            .map(|name| String::from_utf8(name.to_vec()).ok())
            .collect()
    })
}

pub(crate) async fn observe(repo: &Repo, base: &str) -> Option<Observation> {
    let tracked = names(
        repo,
        &[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--no-relative",
            "--ignore-submodules=all",
            base,
            "--",
        ],
    )
    .await?;
    let untracked = names(repo, &["ls-files", "--others", "--exclude-standard", "-z"]).await?;
    let hunks = git_read(
        repo,
        &[
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--no-relative",
            "--histogram",
            "--unified=0",
            "--ignore-submodules=all",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            base,
            "--",
        ],
        MAX_DIFF_BYTES,
    )
    .await
    .ok()
    .filter(|output| output.status == 0)
    .map(|output| parse_hunks(&output.stdout));
    let mut observation = Observation {
        files: BTreeMap::new(),
        is_incomplete: false,
    };
    let listed = tracked
        .into_iter()
        .map(|name| (name, false))
        .chain(untracked.into_iter().map(|name| (name, true)));
    for (name, is_new) in listed {
        let Some(name) = name.filter(|name| is_recordable_path(name)) else {
            observation.is_incomplete = true;
            continue;
        };
        if observation.files.len() >= MAX_FILES_PER_TASK {
            observation.is_incomplete = true;
            break;
        }
        let touched = match (&hunks, is_new) {
            (Some(hunks), false) => hunks.get(&name).cloned().unwrap_or(Touched::WholeFile),
            _ => Touched::WholeFile,
        };
        observation.files.insert(name, touched);
    }
    Some(observation)
}

pub(crate) async fn observe_boundary(
    store: &StateStore,
    repo: &Repo,
    base: &str,
    task_id: &str,
    project_id: &str,
    chat_id: &str,
) -> StateResult<()> {
    let observation = observe(repo, base).await;
    let (task_id, project_id, chat_id) = (
        task_id.to_owned(),
        project_id.to_owned(),
        chat_id.to_owned(),
    );
    store
        .call(move |db, clock| {
            let tx = db.transaction()?;
            let now = clock.now_ms();
            let Some(observation) = observation else {
                tx.execute(
                    "INSERT INTO task_observations_v1(task_id,project_id,chat_id,observed_at_ms,files,is_incomplete)
                     VALUES(?1,?2,?3,?4,0,1)
                     ON CONFLICT(task_id) DO UPDATE SET chat_id=excluded.chat_id,observed_at_ms=excluded.observed_at_ms,is_incomplete=1",
                    params![task_id, project_id, chat_id, now],
                )?;
                tx.commit()?;
                return Ok(());
            };
            let recorded: BTreeMap<String, Option<String>> = tx
                .prepare("SELECT path,regions FROM task_edits_v1 WHERE task_id=?1")?
                .query_map([&task_id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut observed = BTreeMap::new();
            for (path, touched) in &observation.files {
                observed.insert(path.clone(), touched.to_stored()?);
            }
            for (path, regions) in &recorded {
                if observed.get(path) != Some(regions) {
                    tx.execute(
                        "DELETE FROM task_edits_v1 WHERE task_id=?1 AND path=?2",
                        params![task_id, path],
                    )?;
                }
            }
            for (path, regions) in &observed {
                if recorded.get(path) != Some(regions) {
                    tx.execute(
                        "INSERT INTO task_edits_v1(task_id,project_id,path,regions) VALUES(?1,?2,?3,?4)",
                        params![task_id, project_id, path, regions],
                    )?;
                }
            }
            tx.execute(
                "INSERT INTO task_observations_v1(task_id,project_id,chat_id,observed_at_ms,files,is_incomplete)
                 VALUES(?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(task_id) DO UPDATE SET chat_id=excluded.chat_id,observed_at_ms=excluded.observed_at_ms,
                    files=excluded.files,is_incomplete=excluded.is_incomplete",
                params![
                    task_id,
                    project_id,
                    chat_id,
                    now,
                    observed.len() as i64,
                    observation.is_incomplete
                ],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
}

pub async fn quest_edits(store: &StateStore, task_id: &str) -> StateResult<QuestEdits> {
    let task_id = task_id.to_owned();
    store
        .call(move |db, _| {
            let observation: Option<(i64, String, bool)> = db
                .query_row(
                    "SELECT observed_at_ms,chat_id,is_incomplete FROM task_observations_v1 WHERE task_id=?1",
                    [&task_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let files = db
                .prepare("SELECT path,regions FROM task_edits_v1 WHERE task_id=?1 ORDER BY path")?
                .query_map([&task_id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })?
                .map(|row| {
                    let (path, regions) = row?;
                    let touched = Touched::from_stored(regions.as_deref())?;
                    Ok(FileEdits {
                        path,
                        whole_file: touched == Touched::WholeFile,
                        lines: touched.line_ranges(),
                    })
                })
                .collect::<StateResult<Vec<_>>>()?;
            let reported = db
                .prepare(
                    "SELECT e.path,e.chat_id,e.reported_at_ms FROM chat_edits_v1 e
                     JOIN task_sessions_v1 s ON s.chat_id=e.chat_id
                     WHERE s.task_id=?1 ORDER BY e.reported_at_ms DESC,e.path LIMIT ?2",
                )?
                .query_map(params![task_id, MAX_REPORTED_LISTED as i64], |row| {
                    Ok(ReportedFile {
                        path: row.get(0)?,
                        chat_id: row.get(1)?,
                        reported_at_ms: row.get(2)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(QuestEdits {
                overlaps: overlaps_of(db, &task_id)?,
                observed_at_ms: observation.as_ref().map(|observation| observation.0),
                observed_by_chat_id: observation.as_ref().map(|observation| observation.1.clone()),
                is_incomplete: observation.is_some_and(|observation| observation.2),
                task_id,
                files,
                reported,
            })
        })
        .await
}
