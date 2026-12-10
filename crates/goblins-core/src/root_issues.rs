use crate::{
    overlap::quoted,
    state::{Result as StateResult, Schema, StateStore},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

mod filing;
mod fingerprint;

pub use filing::{FileAgainRefused, RootIssues};
pub use fingerprint::{Failure, Fingerprint, Place, fingerprint};

pub(crate) const SCHEMA: Schema = Schema {
    module: "root_issues",
    migrations: &["CREATE TABLE IF NOT EXISTS quest_failures_v1(
            project_id TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            task_id TEXT NOT NULL,
            seen INTEGER NOT NULL,
            first_seen_at_ms INTEGER NOT NULL,
            last_seen_at_ms INTEGER NOT NULL,
            PRIMARY KEY(project_id,fingerprint,task_id)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS root_issues_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            project_id TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            found TEXT NOT NULL CHECK(json_valid(found)),
            first_task_id TEXT NOT NULL,
            second_task_id TEXT NOT NULL,
            quests INTEGER NOT NULL,
            seen INTEGER NOT NULL,
            detected_at_ms INTEGER NOT NULL,
            last_seen_at_ms INTEGER NOT NULL,
            filing TEXT NOT NULL CHECK(json_valid(filing)),
            UNIQUE(project_id,fingerprint));
        CREATE INDEX IF NOT EXISTS root_issues_waiting_v1 ON root_issues_v1(seq)
            WHERE json_extract(filing,'$.state')='waiting';
        CREATE INDEX IF NOT EXISTS root_issues_pending_v1 ON root_issues_v1(seq)
            WHERE json_extract(filing,'$.state')='pending';
        CREATE TABLE IF NOT EXISTS root_issue_cursors_v1(
            name TEXT PRIMARY KEY CHECK(name='wake'),
            seq INTEGER NOT NULL);
        INSERT OR IGNORE INTO root_issue_cursors_v1(name,seq) VALUES('wake',0);"],
};

pub const MAX_LISTED: i64 = 200;
const WAKE_BATCH: i64 = 12;
const ROWS: &str = "SELECT seq,project_id,found,first_task_id,second_task_id,quests,seen,detected_at_ms,last_seen_at_ms,filing FROM root_issues_v1";
const UNARCHIVED: &str =
    "NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=root_issues_v1.project_id)";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Filing {
    Waiting {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    Pending {
        started_at_ms: i64,
    },
    Filed {
        url: String,
        at_ms: i64,
    },
    Noted {
        url: String,
        at_ms: i64,
    },
    NotFiled {
        reason: String,
        at_ms: i64,
    },
    Uncertain {
        reason: String,
        at_ms: i64,
    },
}

impl Filing {
    pub(crate) fn state(&self) -> &'static str {
        match self {
            Filing::Waiting { .. } => "waiting",
            Filing::Pending { .. } => "pending",
            Filing::Filed { .. } => "filed",
            Filing::Noted { .. } => "noted",
            Filing::NotFiled { .. } => "not_filed",
            Filing::Uncertain { .. } => "uncertain",
        }
    }

    fn told_to_the_ceo(&self) -> String {
        match self {
            Filing::Waiting { reason: None } => "It is not filed on the project's host yet.".into(),
            Filing::Waiting {
                reason: Some(reason),
            } => format!(
                "It is not filed on the project's host yet: {}.",
                quoted(reason)
            ),
            Filing::Pending { .. } => "Filing it on the project's host is under way.".into(),
            Filing::Filed { url, .. } => {
                format!("It is filed on the project's host as {}.", quoted(url))
            }
            Filing::Noted { url, .. } => format!(
                "An open issue on the project's host already carried it, so a note was added to {}.",
                quoted(url)
            ),
            Filing::NotFiled { reason, .. } => format!(
                "It was not filed on the project's host: {}. Nothing is retried; only the owner asks for the filing again.",
                quoted(reason)
            ),
            Filing::Uncertain { reason, .. } => format!(
                "Whether it was filed on the project's host could not be confirmed: {}. Nothing is retried; only the owner asks for the filing again, after he looks at the host.",
                quoted(reason)
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootIssue {
    pub id: i64,
    pub project_id: String,
    pub fingerprint: Fingerprint,
    pub first_quest: String,
    pub second_quest: String,
    pub quests: i64,
    pub seen: i64,
    pub detected_at_ms: i64,
    pub last_seen_at_ms: i64,
    pub filing: Filing,
}

fn read(row: &Row) -> StateResult<RootIssue> {
    Ok(RootIssue {
        id: row.get(0)?,
        project_id: row.get(1)?,
        fingerprint: serde_json::from_str(&row.get::<_, String>(2)?)?,
        first_quest: row.get(3)?,
        second_quest: row.get(4)?,
        quests: row.get(5)?,
        seen: row.get(6)?,
        detected_at_ms: row.get(7)?,
        last_seen_at_ms: row.get(8)?,
        filing: serde_json::from_str(&row.get::<_, String>(9)?)?,
    })
}

fn select(
    db: &Connection,
    filter: &str,
    values: impl rusqlite::Params,
) -> StateResult<Vec<RootIssue>> {
    let mut statement = db.prepare(&format!("{ROWS} {filter}"))?;
    let mut rows = statement.query(values)?;
    let mut issues = Vec::new();
    while let Some(row) = rows.next()? {
        issues.push(read(row)?);
    }
    Ok(issues)
}

pub(crate) fn by_id(db: &Connection, id: i64) -> StateResult<Option<RootIssue>> {
    Ok(select(db, "WHERE seq=?1", [id])?.pop())
}

pub(crate) fn next_waiting(db: &Connection) -> StateResult<Option<RootIssue>> {
    Ok(select(
        db,
        "WHERE json_extract(filing,'$.state')='waiting' ORDER BY seq LIMIT 1",
        [],
    )?
    .pop())
}

pub(crate) fn listed(db: &Connection, project_id: Option<&str>) -> StateResult<Vec<RootIssue>> {
    match project_id {
        Some(project_id) => select(
            db,
            "WHERE project_id=?1 ORDER BY seq DESC LIMIT ?2",
            params![project_id, MAX_LISTED],
        ),
        None => select(
            db,
            &format!("WHERE {UNARCHIVED} ORDER BY seq DESC LIMIT ?1"),
            [MAX_LISTED],
        ),
    }
}

pub(crate) fn set_filing(
    db: &Connection,
    id: i64,
    from: &str,
    filing: &Filing,
) -> StateResult<bool> {
    Ok(db.execute(
        "UPDATE root_issues_v1 SET filing=?1 WHERE seq=?2 AND json_extract(filing,'$.state')=?3",
        params![serde_json::to_string(filing)?, id, from],
    )? == 1)
}

pub(crate) async fn observe(
    store: &StateStore,
    project_id: &str,
    quest_id: &str,
    failure: &Failure<'_>,
) -> StateResult<Option<RootIssue>> {
    let Some(found) = fingerprint(failure) else {
        return Ok(None);
    };
    let (project_id, quest_id) = (project_id.to_owned(), quest_id.to_owned());
    store
        .call(move |db, clock| {
            let tx = db.transaction()?;
            let now = clock.now_ms();
            let seen_in_quest: i64 = tx.query_row(
                "INSERT INTO quest_failures_v1(project_id,fingerprint,task_id,seen,first_seen_at_ms,last_seen_at_ms)
                 VALUES(?1,?2,?3,1,?4,?4)
                 ON CONFLICT(project_id,fingerprint,task_id)
                 DO UPDATE SET seen=seen+1,last_seen_at_ms=excluded.last_seen_at_ms
                 RETURNING seen",
                params![project_id, found.key, quest_id, now],
                |row| row.get(0),
            )?;
            let is_new_quest = seen_in_quest == 1;
            let recurred = tx.execute(
                "UPDATE root_issues_v1 SET seen=seen+1,quests=quests+?1,last_seen_at_ms=?2
                 WHERE project_id=?3 AND fingerprint=?4",
                params![i64::from(is_new_quest), now, project_id, found.key],
            )?;
            if recurred == 0 && is_new_quest {
                let earlier: Option<(String, i64)> = tx
                    .query_row(
                        "SELECT task_id,seen FROM quest_failures_v1
                         WHERE project_id=?1 AND fingerprint=?2 AND task_id<>?3 LIMIT 1",
                        params![project_id, found.key, quest_id],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                if let Some((first_quest, seen_before)) = earlier {
                    tx.execute(
                        "INSERT INTO root_issues_v1(project_id,fingerprint,found,first_task_id,second_task_id,quests,seen,detected_at_ms,last_seen_at_ms,filing)
                         VALUES(?1,?2,?3,?4,?5,2,?6,?7,?7,?8)",
                        params![
                            project_id,
                            found.key,
                            serde_json::to_string(&found)?,
                            first_quest,
                            quest_id,
                            seen_before + 1,
                            now,
                            serde_json::to_string(&Filing::Waiting { reason: None })?
                        ],
                    )?;
                }
            }
            let issue = select(
                &tx,
                "WHERE project_id=?1 AND fingerprint=?2",
                params![project_id, found.key],
            )?
            .pop();
            tx.commit()?;
            Ok(issue)
        })
        .await
}

pub(crate) struct WakeNews {
    pub from: i64,
    pub through: i64,
    pub lines: Vec<String>,
}

fn quest(db: &Connection, task_id: &str) -> StateResult<String> {
    let title = db
        .query_row(
            "SELECT json_extract(stored,'$.record.title') FROM autonomous_tasks_v1 WHERE id=?1",
            [task_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten()
        .unwrap_or_else(|| "a quest that is no longer recorded".into());
    Ok(format!("quest {task_id} {}", quoted(&title)))
}

pub(crate) fn wake_news(db: &Connection) -> StateResult<WakeNews> {
    let (from, through): (i64, i64) = db.query_row(
        "SELECT seq,(SELECT COALESCE(MAX(seq),0) FROM root_issues_v1) FROM root_issue_cursors_v1 WHERE name='wake'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if from == through {
        return Ok(WakeNews {
            from,
            through,
            lines: Vec::new(),
        });
    }
    let issues = select(
        db,
        &format!("WHERE seq>?1 AND seq<=?2 AND {UNARCHIVED} ORDER BY seq LIMIT ?3"),
        params![from, through, WAKE_BATCH],
    )?;
    let mut lines = Vec::new();
    for issue in &issues {
        let place = issue
            .fingerprint
            .path
            .as_deref()
            .map(|path| format!(" in {}", quoted(path)))
            .unwrap_or_default();
        lines.push(format!(
            "In project {}, the same failure appeared in two quests, so it is recorded once as root issue {}: {} and {} both failed the check {} with {}{place}. {}",
            issue.project_id,
            issue.id,
            quest(db, &issue.first_quest)?,
            quest(db, &issue.second_quest)?,
            quoted(&issue.fingerprint.check),
            quoted(&issue.fingerprint.error),
            issue.filing.told_to_the_ceo()
        ));
    }
    let total: i64 = db.query_row(
        &format!("SELECT COUNT(*) FROM root_issues_v1 WHERE seq>?1 AND seq<=?2 AND {UNARCHIVED}"),
        params![from, through],
        |row| row.get(0),
    )?;
    let listed = issues.len() as i64;
    if total > listed {
        lines.push(format!(
            "And {} more root issues; goblins_root_issues lists each.",
            total - listed
        ));
    }
    Ok(WakeNews {
        from,
        through,
        lines,
    })
}

pub(crate) fn mark_woken(db: &Connection, through: i64) -> StateResult<()> {
    db.execute(
        "UPDATE root_issue_cursors_v1 SET seq=?1 WHERE name='wake'",
        [through],
    )?;
    Ok(())
}
