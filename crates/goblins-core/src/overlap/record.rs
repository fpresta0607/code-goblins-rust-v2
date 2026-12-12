use super::{
    pass::{OverlapRecord, overlaps_of},
    regions::{LineRange, Touched, is_recordable_path, parse_hunks},
    reported::MAX_REPORTED_PATHS,
};
use crate::{
    projects::{CommandOutput, run_read},
    state::{Result as StateResult, StateStore},
    tasks::TaskService,
    workspace::Repo,
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const MAX_FILES_PER_TASK: usize = 512;
const MAX_NAMES_BYTES: usize = 512 * 1024;
const MAX_DIFF_BYTES: usize = 4 * 1024 * 1024;
const MAX_REPORTED_LISTED: usize = 256;
const MAX_REPORTED_PER_CHAT: i64 = 1024;
const OBSERVATION_DEADLINE: Duration = Duration::from_secs(30);
const MAX_INCOMPLETE_REASON_BYTES: usize = 512;

pub(crate) struct Observation {
    files: BTreeMap<String, Touched>,
    unrecordable_names: usize,
    files_past_the_cap: usize,
}

impl Observation {
    fn left_for_landing(&self) -> Option<String> {
        let mut reasons = Vec::new();
        if self.unrecordable_names > 0 {
            reasons.push(format!(
                "{} changed file name{} could not be recorded because it holds a quote, a backslash, a control or invisible character, or bytes that are not UTF-8",
                self.unrecordable_names,
                if self.unrecordable_names == 1 { "" } else { "s" }
            ));
        }
        if self.files_past_the_cap > 0 {
            reasons.push(format!(
                "{} changed file{} past the first {MAX_FILES_PER_TASK} {} not recorded",
                self.files_past_the_cap,
                if self.files_past_the_cap == 1 {
                    ""
                } else {
                    "s"
                },
                if self.files_past_the_cap == 1 {
                    "was"
                } else {
                    "were"
                }
            ));
        }
        (!reasons.is_empty()).then(|| {
            one_line_reason(&format!(
                "{}; those changes are checked when the quest lands, not here",
                reasons.join("; ")
            ))
        })
    }
}

fn one_line_reason(text: &str) -> String {
    let shown = crate::shows::visible(text);
    let mut end = shown.len().min(MAX_INCOMPLETE_REASON_BYTES);
    while !shown.is_char_boundary(end) {
        end -= 1;
    }
    shown[..end].to_owned()
}

fn unreadable_boundary_reason(cause: &str) -> String {
    one_line_reason(&format!(
        "the changes at this boundary could not be read ({cause}); the files listed are from the last boundary that could be read"
    ))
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
    pub incomplete_reason: Option<String>,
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
                let mut kept: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM chat_edits_v1 WHERE chat_id=?1",
                    [&chat_id],
                    |row| row.get(0),
                )?;
                for path in &paths {
                    if kept >= MAX_REPORTED_PER_CHAT {
                        break;
                    }
                    kept += tx.execute(
                        "INSERT OR IGNORE INTO chat_edits_v1(chat_id,path,reported_at_ms) VALUES(?1,?2,?3)",
                        params![chat_id, path, clock.now_ms()],
                    )? as i64;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
}

async fn git_before(
    repo: &Repo,
    args: &[&str],
    limit: usize,
    deadline: Instant,
) -> Result<CommandOutput, String> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(format!(
            "git did not finish within {} seconds",
            OBSERVATION_DEADLINE.as_secs()
        ));
    }
    let mut command = tokio::process::Command::from(repo.git_command());
    command.args(args);
    match run_read(&mut command, limit, left).await {
        Ok(output) if output.status == 0 => Ok(output),
        Ok(output) => Err(format!("git exited with status {}", output.status)),
        Err(error) => Err(format!("{error:#}")),
    }
}

async fn names(
    repo: &Repo,
    args: &[&str],
    deadline: Instant,
) -> Result<Vec<Option<String>>, String> {
    let output = git_before(repo, args, MAX_NAMES_BYTES, deadline).await?;
    Ok(output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8(name.to_vec()).ok())
        .collect())
}

pub(crate) async fn observe(repo: &Repo, base: &str) -> Result<Observation, String> {
    let deadline = Instant::now() + OBSERVATION_DEADLINE;
    let tracked = names(
        repo,
        &[
            "diff",
            "--name-only",
            "-z",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--no-relative",
            "--ignore-submodules=all",
            base,
            "--",
        ],
        deadline,
    )
    .await
    .map_err(|error| format!("the changed files could not be listed: {error}"))?;
    let untracked = names(
        repo,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        deadline,
    )
    .await
    .map_err(|error| format!("the new files could not be listed: {error}"))?;
    let hunks = git_before(
        repo,
        &[
            "-c",
            "core.quotePath=false",
            "-c",
            "core.bigFileThreshold=1m",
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
        deadline,
    )
    .await
    .ok()
    .map(|output| parse_hunks(&output.stdout));
    let mut observation = Observation {
        files: BTreeMap::new(),
        unrecordable_names: 0,
        files_past_the_cap: 0,
    };
    let is_nested_repository =
        |name: &Option<String>| name.as_deref().is_some_and(|name| name.ends_with('/'));
    let listed = tracked.into_iter().map(|name| (name, false)).chain(
        untracked
            .into_iter()
            .filter(|name| !is_nested_repository(name))
            .map(|name| (name, true)),
    );
    for (name, is_new) in listed {
        let Some(name) = name.filter(|name| is_recordable_path(name)) else {
            observation.unrecordable_names += 1;
            continue;
        };
        if observation.files.len() >= MAX_FILES_PER_TASK {
            observation.files_past_the_cap += 1;
            continue;
        }
        let touched = match (&hunks, is_new) {
            (Some(hunks), false) => hunks.get(&name).cloned().unwrap_or(Touched::WholeFile),
            _ => Touched::WholeFile,
        };
        observation.files.insert(name, touched);
    }
    Ok(observation)
}

pub(crate) async fn observe_boundary(
    tasks: &TaskService,
    store: &StateStore,
    repo: &Repo,
    base: &str,
    task_id: &str,
    project_id: &str,
    chat_id: &str,
) -> StateResult<()> {
    let observation = observe(repo, base).await;
    let snapshot = match &observation {
        Ok(edits) if !edits.files.is_empty() => tasks.edit_snapshot(repo, base).await.map(Some),
        _ => Ok(None),
    };
    let (task_id, project_id, chat_id) = (
        task_id.to_owned(),
        project_id.to_owned(),
        chat_id.to_owned(),
    );
    store
        .call(move |db, clock| {
            let tx = db.transaction()?;
            let now = clock.now_ms();
            let observation = match observation {
                Ok(observation) => observation,
                Err(cause) => {
                    let reason = unreadable_boundary_reason(&cause);
                    tx.execute(
                        "INSERT INTO task_observations_v1(task_id,project_id,chat_id,observed_at_ms,files,is_incomplete,incomplete_reason)
                         VALUES(?1,?2,?3,?4,0,1,?5)
                         ON CONFLICT(task_id) DO UPDATE SET chat_id=excluded.chat_id,observed_at_ms=excluded.observed_at_ms,
                            is_incomplete=1,incomplete_reason=excluded.incomplete_reason",
                        params![task_id, project_id, chat_id, now, reason],
                    )?;
                    tx.commit()?;
                    return Ok(());
                }
            };
            let previous: Option<String> = tx.query_row(
                "SELECT snapshot FROM task_observations_v1 WHERE task_id=?1",
                [&task_id],
                |row| row.get(0),
            ).optional()?.flatten();
            let (snapshot, left_for_landing) = match snapshot {
                Ok(snapshot) => (snapshot, observation.left_for_landing()),
                Err(_) => (None, Some("Git could not take a stable snapshot for the test merge. Only recorded lines can be compared.".to_owned())),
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
                if previous != snapshot || observed.get(path) != Some(regions) {
                    tx.execute(
                        "DELETE FROM task_edits_v1 WHERE task_id=?1 AND path=?2",
                        params![task_id, path],
                    )?;
                }
            }
            for (path, regions) in &observed {
                if previous != snapshot || recorded.get(path) != Some(regions) {
                    tx.execute(
                        "INSERT INTO task_edits_v1(task_id,project_id,path,regions) VALUES(?1,?2,?3,?4)",
                        params![task_id, project_id, path, regions],
                    )?;
                }
            }
            tx.execute(
                "INSERT INTO task_observations_v1(task_id,project_id,chat_id,observed_at_ms,files,is_incomplete,incomplete_reason,snapshot)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(task_id) DO UPDATE SET chat_id=excluded.chat_id,observed_at_ms=excluded.observed_at_ms,
                    snapshot=excluded.snapshot,files=excluded.files,is_incomplete=excluded.is_incomplete,incomplete_reason=excluded.incomplete_reason,
                    is_incomplete_woken=is_incomplete_woken AND excluded.is_incomplete",
                params![
                    task_id,
                    project_id,
                    chat_id,
                    now,
                    observed.len() as i64,
                    left_for_landing.is_some(),
                    left_for_landing,
                    snapshot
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
            let observation: Option<(i64, String, bool, Option<String>)> = db
                .query_row(
                    "SELECT observed_at_ms,chat_id,is_incomplete,incomplete_reason FROM task_observations_v1 WHERE task_id=?1",
                    [&task_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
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
                is_incomplete: observation.as_ref().is_some_and(|observation| observation.2),
                incomplete_reason: observation.and_then(|observation| observation.3),
                task_id,
                files,
                reported,
            })
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_from_an_error_is_one_visible_line_clipped_at_a_character() {
        let cause = format!(
            "git exited: fatal: bad object\nnext line \u{202e}desrever\u{200b} {}",
            "é".repeat(400)
        );

        let reason = unreadable_boundary_reason(&cause);

        assert!(reason.starts_with(
            "the changes at this boundary could not be read (git exited: fatal: bad object next line desrever é"
        ));
        assert!(!reason.chars().any(crate::shows::is_hidden), "{reason:?}");
        assert!(
            (MAX_INCOMPLETE_REASON_BYTES - 1..=MAX_INCOMPLETE_REASON_BYTES).contains(&reason.len())
        );
        assert!(reason.ends_with('é'));
    }

    #[test]
    fn a_short_reason_keeps_every_visible_character() {
        let observation = Observation {
            files: BTreeMap::new(),
            unrecordable_names: 2,
            files_past_the_cap: 1,
        };

        let reason = observation.left_for_landing();

        assert_eq!(
            reason.as_deref(),
            Some(
                "2 changed file names could not be recorded because it holds a quote, a backslash, a control or invisible character, or bytes that are not UTF-8; 1 changed file past the first 512 was not recorded; those changes are checked when the quest lands, not here"
            )
        );
    }
}
