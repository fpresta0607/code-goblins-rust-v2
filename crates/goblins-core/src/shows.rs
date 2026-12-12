use crate::{
    harness::PlanReport,
    projects::{FileChange, ProjectService, raster, validate_id},
    state::{Result as StateResult, Schema, StateStore},
    tasks::{TaskRecord, TaskStepKind, TaskStepRecord, TaskStepState},
};
use anyhow::{Result, anyhow, bail, ensure};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    sync::{Arc, LazyLock},
};

pub(crate) const SCHEMA: Schema = Schema {
    module: "shows",
    migrations: &["CREATE TABLE IF NOT EXISTS shows_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            chat_id TEXT NOT NULL,
            maker TEXT NOT NULL CHECK(maker IN ('goblin','engine','ceo')),
            request_id TEXT NOT NULL,
            request_digest TEXT NOT NULL,
            body TEXT NOT NULL CHECK(json_valid(body)),
            in_chat INTEGER NOT NULL CHECK(in_chat IN (0,1)),
            withheld_in TEXT,
            presented_as INTEGER,
            created_at_ms INTEGER NOT NULL,
            UNIQUE(chat_id,maker,request_id));
        CREATE INDEX IF NOT EXISTS shows_made_by_goblin_v1 ON shows_v1(chat_id,created_at_ms) WHERE maker='goblin';
        CREATE INDEX IF NOT EXISTS shows_in_chat_v1 ON shows_v1(created_at_ms) WHERE in_chat=1;
        CREATE INDEX IF NOT EXISTS shows_in_chat_by_goblin_v1 ON shows_v1(chat_id,created_at_ms) WHERE in_chat=1;
        CREATE INDEX IF NOT EXISTS shows_withheld_v1 ON shows_v1(withheld_in) WHERE withheld_in IS NOT NULL;
        CREATE INDEX IF NOT EXISTS shows_unpresented_v1 ON shows_v1(seq) WHERE in_chat=0 AND presented_as IS NULL;
        CREATE TABLE IF NOT EXISTS show_pictures_v1(
            sha256 TEXT NOT NULL,
            project_id TEXT NOT NULL,
            media_type TEXT NOT NULL CHECK(media_type IN ('image/png','image/jpeg')),
            width INTEGER NOT NULL,
            height INTEGER NOT NULL,
            size INTEGER NOT NULL,
            bytes BLOB NOT NULL,
            created_at_ms INTEGER NOT NULL,
            PRIMARY KEY(sha256,project_id));
        CREATE INDEX IF NOT EXISTS show_pictures_by_age_v1 ON show_pictures_v1(project_id,created_at_ms);
        CREATE TABLE IF NOT EXISTS show_picture_uses_v1(
            sha256 TEXT NOT NULL,
            project_id TEXT NOT NULL,
            show_seq INTEGER NOT NULL REFERENCES shows_v1(seq),
            PRIMARY KEY(sha256,project_id,show_seq));
        CREATE TABLE IF NOT EXISTS shows_quiet_v1(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            quiet INTEGER NOT NULL CHECK(quiet IN (0,1)));
        INSERT OR IGNORE INTO shows_quiet_v1(singleton,quiet) VALUES(1,0);",
        "ALTER TABLE shows_v1 ADD COLUMN body_bytes INTEGER NOT NULL DEFAULT 0;
        UPDATE shows_v1 SET body_bytes=length(CAST(body AS BLOB));
        CREATE INDEX IF NOT EXISTS shows_bytes_by_chat_v1 ON shows_v1(chat_id,body_bytes);",
        "ALTER TABLE show_pictures_v1 ADD COLUMN chat_id TEXT NOT NULL DEFAULT '';
        UPDATE show_pictures_v1 SET chat_id=COALESCE((SELECT s.chat_id FROM show_picture_uses_v1 u
            JOIN shows_v1 s ON s.seq=u.show_seq
            WHERE u.sha256=show_pictures_v1.sha256 AND u.project_id=show_pictures_v1.project_id
            ORDER BY s.seq LIMIT 1),'');
        CREATE INDEX IF NOT EXISTS show_pictures_by_chat_v1 ON show_pictures_v1(project_id,chat_id,created_at_ms);",
    ],
};

pub struct Window {
    pub shows: i64,
    pub within_ms: i64,
}

pub struct ShowPolicy {
    pub placed_kinds: [ShowKind; 5],
    pub per_goblin: [Window; 2],
    pub in_chat: Window,
    pub kept_for_ceo: i64,
    pub made_by_goblin: Window,
    pub show_bytes: usize,
    pub goblin_show_bytes: i64,
    pub picture_bytes: usize,
    pub turn_pictures: usize,
    pub project_picture_bytes: i64,
    pub chat_picture_bytes: i64,
    pub widget_bytes: usize,
    pub page: usize,
    pub listed_for_ceo: usize,
    pub listed_in_wake: usize,
}

pub const POLICY: ShowPolicy = ShowPolicy {
    placed_kinds: [
        ShowKind::Picture,
        ShowKind::Pair,
        ShowKind::Diagram,
        ShowKind::Explain,
        ShowKind::Route,
    ],
    per_goblin: [
        Window {
            shows: 1,
            within_ms: 3 * 60 * 1000,
        },
        Window {
            shows: 2,
            within_ms: 10 * 60 * 1000,
        },
    ],
    in_chat: Window {
        shows: 8,
        within_ms: 10 * 60 * 1000,
    },
    kept_for_ceo: 2,
    made_by_goblin: Window {
        shows: 60,
        within_ms: 60 * 60 * 1000,
    },
    show_bytes: 64 * 1024,
    goblin_show_bytes: 4 * 1024 * 1024,
    picture_bytes: 4 * 1024 * 1024,
    turn_pictures: 8,
    project_picture_bytes: 64 * 1024 * 1024,
    chat_picture_bytes: 16 * 1024 * 1024,
    widget_bytes: 24 * 1024,
    page: 200,
    listed_for_ceo: 24,
    listed_in_wake: 12,
};

pub(crate) const MAX_CAPTION: usize = 180;
const MAX_LINE: usize = 240;
const ENGINE_PICTURE_CAPTION: &str = "A picture this goblin's agent made while it worked";
const PICTURE_NOT_KEPT: &str = "A picture this goblin's agent made could not be kept";
const PLAN_NOT_SHOWN: &str = "This goblin's plan could not be shown";
const NOT_A_PICTURE: &str =
    "the agent sent a picture that is not a PNG or JPEG of a size the screen can show";
pub const MADE_ROOM: &str = "this picture made room for newer ones and is no longer kept";
const NEXT_TO_GO: &str = "WITH holders AS (
        SELECT chat_id,SUM(size)+CASE WHEN chat_id=?2 THEN ?3 ELSE 0 END AS held
        FROM show_pictures_v1 WHERE project_id=?1 GROUP BY chat_id)
    SELECT p.sha256 FROM show_pictures_v1 p JOIN holders h ON h.chat_id=p.chat_id
    WHERE p.project_id=?1 AND (?5 IS NULL OR p.chat_id=?5)
      AND p.sha256 NOT IN (SELECT value FROM json_each(?4))
    ORDER BY p.chat_id<>'',h.held DESC,p.chat_id,CASE
        WHEN EXISTS(SELECT 1 FROM show_picture_uses_v1 u JOIN shows_v1 s ON s.seq=u.show_seq
            WHERE u.sha256=p.sha256 AND u.project_id=p.project_id
              AND s.withheld_in IS NOT NULL AND s.presented_as IS NULL) THEN 2
        WHEN EXISTS(SELECT 1 FROM show_picture_uses_v1 u JOIN shows_v1 s ON s.seq=u.show_seq
            WHERE u.sha256=p.sha256 AND u.project_id=p.project_id AND s.in_chat=1) THEN 1
        ELSE 0 END,
      p.created_at_ms,p.rowid
    LIMIT 1";
const MAX_EXPLAIN_TITLE: usize = 80;
const MAX_EXPLAIN_BODY: usize = 600;
const MAX_STEPS: u32 = 24;
const MAX_CHANGE_LINES: usize = 96;
const MAX_CHANGE_TEXT: usize = 512;
const MAX_CHANGE_PATH: usize = 512;
const QUEST_OF_CHAT: &str =
    "SELECT t.id,json_extract(s.value,'$.kind'),json_extract(t.stored,'$.record.project_id')
    FROM autonomous_tasks_v1 t,json_each(t.stored,'$.record.steps') s
    WHERE json_extract(t.stored,'$.record.worktree_project_id')=?1
      AND json_extract(t.stored,'$.record.state')<>'cancelled'
      AND json_extract(t.stored,'$.record.cleanup')<>'removed'
      AND json_extract(s.value,'$.chat_id')=?2
    ORDER BY s.key DESC LIMIT 1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowKind {
    Picture,
    Pair,
    Diagram,
    Chart,
    Change,
    Route,
    Explain,
    Progress,
}

impl ShowKind {
    fn line(self) -> &'static str {
        match self {
            Self::Picture => "Look at this, Overlord.",
            Self::Pair => "Before and after, fresh from the workshop.",
            Self::Diagram => "Here is how it fits together.",
            Self::Chart => "The numbers moved.",
            Self::Change => "A change worth a look.",
            Self::Route => "A goblin chose a route.",
            Self::Explain => "Here is the why, in plain words.",
            Self::Progress => "An update from the crew.",
        }
    }

    fn shape(self) -> &'static str {
        match self {
            Self::Picture => "a picture show carries one picture and nothing else",
            Self::Pair => "a pair show carries two pictures, before then after, and nothing else",
            Self::Diagram => {
                "a diagram show carries one picture or one diagram widget, and nothing else"
            }
            Self::Chart => "a chart show carries one bar, line or metrics widget, and nothing else",
            Self::Change => "a change show names one changed file in path, and nothing else",
            Self::Route => "a route show is its caption alone",
            Self::Explain => {
                "an explain show carries explain with title and body, and at most one picture or one diagram widget"
            }
            Self::Progress => {
                "a progress show carries progress with steps_done, steps_total, happened and next, and nothing else"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Goblin,
    Picture,
    Progress,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowPicture {
    pub sha256: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Context,
    Add,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeLine {
    pub tone: Tone,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowChange {
    pub path: String,
    pub added: u64,
    pub removed: u64,
    pub lines: Vec<ChangeLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Explain {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    #[serde(default)]
    pub steps_done: Option<u32>,
    #[serde(default)]
    pub steps_total: Option<u32>,
    pub happened: String,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShowBody {
    pub quest_id: Option<String>,
    pub stage: Option<String>,
    pub goblin: String,
    pub origin: Origin,
    pub kind: ShowKind,
    pub line: String,
    pub caption: Option<String>,
    pub pictures: Vec<ShowPicture>,
    pub widget: Option<Value>,
    pub change: Option<ShowChange>,
    pub explain: Option<Explain>,
    pub progress: Option<Progress>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Show {
    pub seq: i64,
    pub chat_id: String,
    #[serde(flatten)]
    pub body: ShowBody,
    pub in_chat: bool,
    pub created_at_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct ShowsPage {
    pub shows: Vec<Show>,
    pub quiet: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ShowReceipt {
    pub show_id: i64,
    pub placed: bool,
}

#[derive(Debug, Serialize)]
pub struct WaitingShow {
    pub show_id: i64,
    pub chat_id: String,
    pub goblin: String,
    pub quest_id: Option<String>,
    pub stage: Option<String>,
    pub origin: Origin,
    pub kind: ShowKind,
    pub subject: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct WaitingShows {
    pub shows: Vec<WaitingShow>,
    pub more: bool,
}

impl ShowBody {
    pub(crate) fn subject(&self) -> String {
        self.explain
            .as_ref()
            .map(|explain| explain.title.clone())
            .or_else(|| self.caption.clone())
            .or_else(|| {
                self.progress
                    .as_ref()
                    .map(|progress| progress.happened.clone())
            })
            .unwrap_or_else(|| self.line.clone())
    }
}

impl From<Show> for WaitingShow {
    fn from(show: Show) -> Self {
        Self {
            subject: show.body.subject(),
            show_id: show.seq,
            chat_id: show.chat_id,
            goblin: show.body.goblin,
            quest_id: show.body.quest_id,
            stage: show.body.stage,
            origin: show.body.origin,
            kind: show.body.kind,
            created_at_ms: show.created_at_ms,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShowRequest {
    pub id: String,
    pub kind: ShowKind,
    pub caption: String,
    #[serde(default)]
    pub pictures: Vec<String>,
    #[serde(default)]
    pub widget: Option<Value>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub explain: Option<Explain>,
    #[serde(default)]
    pub progress: Option<Progress>,
}

pub struct StoredPicture {
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

struct Raster {
    sha256: String,
    media_type: &'static str,
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}

struct NewShow {
    chat_id: String,
    request_id: String,
    request_digest: String,
    quest: Option<(String, &'static str)>,
    origin: Origin,
    kind: ShowKind,
    caption: Option<String>,
    pictures: Vec<Raster>,
    widget: Option<Value>,
    change: Option<ShowChange>,
    explain: Option<Explain>,
    progress: Option<Progress>,
}

impl NewShow {
    fn maker(&self) -> Maker {
        if self.origin == Origin::Goblin {
            Maker::Goblin
        } else {
            Maker::Engine
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Maker {
    Goblin,
    Engine,
    Ceo,
}

impl Maker {
    fn name(self) -> &'static str {
        match self {
            Self::Goblin => "goblin",
            Self::Engine => "engine",
            Self::Ceo => "ceo",
        }
    }
}

struct Goblin {
    name: String,
    quest_id: Option<String>,
    stage: Option<String>,
    project_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placer {
    Kind,
    Ceo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unplaced {
    Kind,
    Quiet,
    Goblin { shows: i64, minutes: i64 },
    Chat { shows: i64, minutes: i64 },
}

impl Unplaced {
    fn reason(self, goblin: &str) -> String {
        match self {
            Self::Kind => "this kind of show stays on the goblin's square".into(),
            Self::Quiet => "the owner has quieted shows, so nothing is placed in his chat".into(),
            Self::Goblin { shows, minutes } => format!(
                "{goblin} already has {} in the owner's chat from the last {minutes} minutes; present it later",
                if shows == 1 {
                    "a show".to_owned()
                } else {
                    format!("{shows} shows")
                }
            ),
            Self::Chat { shows, minutes } => format!(
                "the owner's chat already holds {shows} shows from the last {minutes} minutes; present it later"
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement {
    Placed,
    Withheld,
    Unplaced(Unplaced),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Recent {
    by_goblin: [i64; 2],
    in_chat: i64,
}

fn placement(
    kind: ShowKind,
    placer: Placer,
    is_quiet: bool,
    is_away: bool,
    recent: Recent,
    policy: &ShowPolicy,
) -> Placement {
    let places = match placer {
        Placer::Ceo => policy.in_chat.shows,
        Placer::Kind => policy.in_chat.shows - policy.kept_for_ceo,
    };
    let crowded = policy
        .per_goblin
        .iter()
        .zip(recent.by_goblin)
        .find(|(window, shown)| *shown >= window.shows);
    if placer == Placer::Kind && !policy.placed_kinds.contains(&kind) {
        Placement::Unplaced(Unplaced::Kind)
    } else if is_quiet {
        Placement::Unplaced(Unplaced::Quiet)
    } else if is_away {
        Placement::Withheld
    } else if let Some((window, _)) = crowded {
        Placement::Unplaced(Unplaced::Goblin {
            shows: window.shows,
            minutes: window.within_ms / 60_000,
        })
    } else if recent.in_chat >= places {
        Placement::Unplaced(Unplaced::Chat {
            shows: places,
            minutes: policy.in_chat.within_ms / 60_000,
        })
    } else {
        Placement::Placed
    }
}

fn recent(db: &Connection, chat_id: &str, now: i64) -> StateResult<Recent> {
    let mut by_goblin = [0; 2];
    for (shown, window) in by_goblin.iter_mut().zip(&POLICY.per_goblin) {
        *shown = db.query_row(
            "SELECT COUNT(*) FROM shows_v1 WHERE in_chat=1 AND chat_id=?1 AND created_at_ms>?2",
            params![chat_id, now - window.within_ms],
            |row| row.get(0),
        )?;
    }
    Ok(Recent {
        by_goblin,
        in_chat: db.query_row(
            "SELECT COUNT(*) FROM shows_v1 WHERE in_chat=1 AND created_at_ms>?1",
            [now - POLICY.in_chat.within_ms],
            |row| row.get(0),
        )?,
    })
}

pub struct ShowsService {
    store: StateStore,
    projects: Arc<ProjectService>,
}

impl ShowsService {
    pub fn new(store: StateStore, projects: Arc<ProjectService>) -> Self {
        Self { store, projects }
    }

    pub async fn show(
        &self,
        chat_id: &str,
        project_id: &str,
        request: ShowRequest,
    ) -> Result<ShowReceipt> {
        ensure!(
            validate_id(&request.id).is_ok(),
            "a show id is 1 to 128 letters, digits, dots, dashes or underscores"
        );
        let request_digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let (chat, id, digest) = (
            chat_id.to_owned(),
            request.id.clone(),
            request_digest.clone(),
        );
        if let Some(answer) = self
            .store
            .call(move |db, clock| before_the_work(db, clock.now_ms(), &chat, &id, &digest))
            .await?
        {
            return answer.map_err(|reason| anyhow!(reason));
        }
        one_line(&request.caption, MAX_CAPTION, "a caption")?;
        let widget = request.widget.as_ref().map(widget_kind).transpose()?;
        ensure!(fits(&request, widget), "{}", request.kind.shape());
        if let Some(explain) = &request.explain {
            checked_explain(explain)?;
        }
        if let Some(progress) = &request.progress {
            checked_progress(progress)?;
        }
        let mut pictures = Vec::new();
        for path in &request.pictures {
            let picture = self
                .projects
                .read_picture(project_id, path, POLICY.picture_bytes)
                .await
                .map_err(|error| anyhow!("the picture {path} cannot be shown: {error:#}"))?;
            pictures.push(Raster {
                sha256: picture.sha256,
                media_type: picture.media_type,
                width: picture.width,
                height: picture.height,
                bytes: picture.content,
            });
        }
        let change = match &request.path {
            Some(path) => Some(self.change(project_id, path).await?),
            None => None,
        };
        let new = NewShow {
            chat_id: chat_id.to_owned(),
            request_id: request.id,
            request_digest,
            quest: None,
            origin: Origin::Goblin,
            kind: request.kind,
            caption: Some(request.caption),
            pictures,
            widget: request.widget,
            change,
            explain: request.explain,
            progress: request.progress,
        };
        self.store
            .call(move |db, clock| store_show(db, clock.now_ms(), new))
            .await?
            .map_err(|reason| anyhow!(reason))
    }

    async fn change(&self, project_id: &str, path: &str) -> Result<ShowChange> {
        ensure!(
            units(path) <= MAX_CHANGE_PATH
                && !path.trim().is_empty()
                && !path.contains(['\\', ':'])
                && !path.chars().any(is_hidden)
                && path
                    .split('/')
                    .all(|part| !part.is_empty() && part != "." && part != ".."),
            "a change names a file inside the worktree by a relative path with forward slashes and no control, format or separator characters"
        );
        let found = self
            .projects
            .file_change(project_id, path)
            .await
            .map_err(|error| anyhow!("the change to {path} cannot be shown: {error:#}"))?;
        let (added, removed, lines) = match found {
            FileChange::Diff(text) => diff_lines(&text)?,
            FileChange::Added(text) => {
                let added = text.lines().count() as u64;
                let lines = text
                    .lines()
                    .take(MAX_CHANGE_LINES)
                    .map(|line| change_line(Tone::Add, line))
                    .collect();
                (added, 0, lines)
            }
        };
        ensure!(
            !lines.is_empty(),
            "{path} has no change against the last commit to show"
        );
        Ok(ShowChange {
            path: path.to_owned(),
            added,
            removed,
            lines,
        })
    }

    pub async fn page(&self, after_seq: i64) -> Result<ShowsPage> {
        self.page_for(after_seq, &crate::decided_by::Client::Desktop)
            .await
    }

    pub async fn page_for(
        &self,
        after_seq: i64,
        client: &crate::decided_by::Client,
    ) -> Result<ShowsPage> {
        let is_phone = matches!(client, crate::decided_by::Client::Phone { .. });
        Ok(self
            .store
            .call(move |db, _| {
                let is_away = crate::away::silence_id(db)?.is_some();
                let mut statement = db.prepare(
                    "SELECT seq,chat_id,body,in_chat,created_at_ms FROM shows_v1 WHERE seq>?1 AND (NOT ?3 OR chat_id IN (SELECT id FROM sandboxed_chats_v1)) ORDER BY seq LIMIT ?2",
                )?;
                let shows = statement
                    .query_map(params![after_seq, POLICY.page as i64,is_phone], show_row)?
                    .map(|row| {
                        let mut show = row??;
                        show.in_chat &= !is_away;
                        Ok(show)
                    })
                    .collect::<StateResult<Vec<_>>>()?;
                Ok(ShowsPage {
                    shows,
                    quiet: is_quiet(db)?,
                })
            })
            .await?)
    }

    pub async fn picture(&self, sha256: &str) -> Result<Option<StoredPicture>> {
        self.picture_for(sha256, &crate::decided_by::Client::Desktop)
            .await
    }

    pub async fn picture_for(
        &self,
        sha256: &str,
        client: &crate::decided_by::Client,
    ) -> Result<Option<StoredPicture>> {
        let is_phone = matches!(client, crate::decided_by::Client::Phone { .. });
        let sha256 = sha256.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT media_type,width,height,bytes FROM show_pictures_v1 WHERE sha256=?1
                            AND (NOT ?2 OR chat_id IN (SELECT id FROM sandboxed_chats_v1)) LIMIT 1",
                        params![sha256, is_phone],
                        |row| {
                            Ok(StoredPicture {
                                media_type: row.get(0)?,
                                width: row.get(1)?,
                                height: row.get(2)?,
                                bytes: row.get(3)?,
                            })
                        },
                    )
                    .optional()?)
            })
            .await?)
    }

    pub async fn made_room(&self, sha256: &str) -> Result<bool> {
        let sha256 = sha256.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM show_picture_uses_v1 WHERE sha256=?1)
                        AND NOT EXISTS(SELECT 1 FROM show_pictures_v1 WHERE sha256=?1)",
                    [sha256],
                    |row| row.get(0),
                )?)
            })
            .await?)
    }

    pub async fn set_quiet(&self, quiet: bool) -> Result<bool> {
        Ok(self
            .store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO shows_quiet_v1(singleton,quiet) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET quiet=excluded.quiet",
                    [quiet],
                )?;
                is_quiet(db)
            })
            .await?)
    }

    pub async fn unpresented(&self) -> Result<WaitingShows> {
        Ok(self
            .store
            .call(|db, _| {
                let mut statement = db.prepare(
                    "SELECT seq,chat_id,body,in_chat,created_at_ms FROM shows_v1
                     WHERE in_chat=0 AND presented_as IS NULL ORDER BY seq DESC LIMIT ?1",
                )?;
                let mut shows = statement
                    .query_map([POLICY.listed_for_ceo as i64 + 1], show_row)?
                    .map(|row| Ok(WaitingShow::from(row??)))
                    .collect::<StateResult<Vec<_>>>()?;
                let more = shows.len() > POLICY.listed_for_ceo;
                shows.truncate(POLICY.listed_for_ceo);
                Ok(WaitingShows { shows, more })
            })
            .await?)
    }

    pub async fn present(&self, show_id: i64, line: String) -> Result<ShowReceipt> {
        one_line(&line, MAX_LINE, "the CEO's line")?;
        self.store
            .call(move |db, clock| present_show(db, clock.now_ms(), show_id, line))
            .await?
            .map_err(|reason| anyhow!(reason))
    }
}

fn present_show(
    db: &mut Connection,
    now: i64,
    seq: i64,
    line: String,
) -> StateResult<std::result::Result<ShowReceipt, String>> {
    let tx = db.transaction()?;
    let found: Option<(String, String, bool, Option<i64>)> = tx
        .query_row(
            "SELECT chat_id,body,in_chat,presented_as FROM shows_v1 WHERE seq=?1",
            [seq],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((chat_id, body, in_chat, presented_as)) = found else {
        return Ok(Err(format!("there is no show {seq}")));
    };
    let mut body: ShowBody = serde_json::from_str(&body)?;
    if in_chat {
        return Ok(Err(format!("show {seq} is already in the owner's chat")));
    }
    if let Some(copy) = presented_as {
        return Ok(Err(format!(
            "show {seq} was already presented as show {copy}"
        )));
    }
    for picture in &body.pictures {
        let is_kept: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM show_picture_uses_v1 u JOIN show_pictures_v1 p
                ON p.sha256=u.sha256 AND p.project_id=u.project_id
                WHERE u.show_seq=?1 AND u.sha256=?2)",
            params![seq, picture.sha256],
            |row| row.get(0),
        )?;
        if !is_kept {
            return Ok(Err(format!(
                "a picture of show {seq} made room for newer ones and is no longer kept"
            )));
        }
    }
    let silence = crate::away::silence_id(&tx)?;
    match placement(
        body.kind,
        Placer::Ceo,
        is_quiet(&tx)?,
        silence.is_some(),
        recent(&tx, &chat_id, now)?,
        &POLICY,
    ) {
        Placement::Placed => {}
        Placement::Withheld => {
            return Ok(Err(
                "Away is on or its switch cannot be read, so nothing is placed in the owner's chat"
                    .into(),
            ));
        }
        Placement::Unplaced(unplaced) => return Ok(Err(unplaced.reason(&body.goblin))),
    }
    body.line = line;
    let body = serde_json::to_string(&body)?;
    tx.execute(
        "INSERT INTO shows_v1(chat_id,maker,request_id,request_digest,body,body_bytes,in_chat,created_at_ms) VALUES(?1,?2,?3,?3,?4,?5,1,?6)",
        params![
            chat_id,
            Maker::Ceo.name(),
            format!("presented-{seq}"),
            body,
            body.len() as i64,
            now
        ],
    )?;
    let copy = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO show_picture_uses_v1(sha256,project_id,show_seq)
         SELECT sha256,project_id,?2 FROM show_picture_uses_v1 WHERE show_seq=?1",
        params![seq, copy],
    )?;
    tx.execute(
        "UPDATE shows_v1 SET presented_as=?2 WHERE seq=?1",
        params![seq, copy],
    )?;
    tx.commit()?;
    Ok(Ok(ShowReceipt {
        show_id: copy,
        placed: true,
    }))
}

fn engine_show(
    chat_id: &str,
    request_id: String,
    quest: Option<(String, &'static str)>,
    progress: Progress,
) -> NewShow {
    NewShow {
        chat_id: chat_id.to_owned(),
        request_digest: request_id.clone(),
        request_id,
        quest,
        origin: Origin::Progress,
        kind: ShowKind::Progress,
        caption: None,
        pictures: Vec::new(),
        widget: None,
        change: None,
        explain: None,
        progress: Some(progress),
    }
}

pub(crate) async fn show_picture(
    store: &StateStore,
    chat_id: &str,
    turn_id: &str,
    number: usize,
    bytes: Vec<u8>,
) -> Result<bool> {
    let sha256 = hex::encode(Sha256::digest(&bytes));
    let request_id = format!("picture-{turn_id}-{number}");
    let kept = match raster(&bytes) {
        Ok((media_type, width, height)) => {
            let new = NewShow {
                chat_id: chat_id.to_owned(),
                request_id: request_id.clone(),
                request_digest: sha256.clone(),
                quest: None,
                origin: Origin::Picture,
                kind: ShowKind::Picture,
                caption: Some(ENGINE_PICTURE_CAPTION.into()),
                pictures: vec![Raster {
                    sha256: sha256.clone(),
                    media_type,
                    width,
                    height,
                    bytes,
                }],
                widget: None,
                change: None,
                explain: None,
                progress: None,
            };
            store
                .call(move |db, clock| store_show(db, clock.now_ms(), new))
                .await?
        }
        Err(_) => Err(NOT_A_PICTURE.to_owned()),
    };
    let Err(reason) = kept else {
        return Ok(true);
    };
    let note = not_shown(
        chat_id,
        request_id,
        &sha256,
        Origin::Picture,
        PICTURE_NOT_KEPT,
        &reason,
    );
    Ok(store
        .call(move |db, clock| store_show(db, clock.now_ms(), note))
        .await?
        .is_ok())
}

fn not_shown(
    chat_id: &str,
    request_id: String,
    digest: &str,
    origin: Origin,
    caption: &str,
    reason: &str,
) -> NewShow {
    let mut used = 0;
    let happened = reason
        .chars()
        .take_while(|character| {
            used += character.len_utf16();
            used <= MAX_CAPTION
        })
        .collect();
    NewShow {
        chat_id: chat_id.to_owned(),
        request_id,
        request_digest: format!("not-shown-{digest}"),
        quest: None,
        origin,
        kind: ShowKind::Progress,
        caption: Some(caption.into()),
        pictures: Vec::new(),
        widget: None,
        change: None,
        explain: None,
        progress: Some(Progress {
            steps_done: None,
            steps_total: None,
            happened,
            next: None,
        }),
    }
}

pub(crate) async fn show_plan(store: &StateStore, chat_id: &str, plan: PlanReport) -> Result<bool> {
    let is_counted = (1..=MAX_STEPS as usize).contains(&plan.entries);
    let request_id = format!("plan-{}", plan.turn_id);
    let progress = Progress {
        steps_done: is_counted.then_some(plan.done as u32),
        steps_total: is_counted.then_some(plan.entries as u32),
        happened: format!(
            "Made a plan of {} step{}",
            plan.entries,
            if plan.entries == 1 { "" } else { "s" }
        ),
        next: plan.next,
    };
    let new = match checked_progress(&progress) {
        Ok(()) => engine_show(chat_id, request_id, None, progress),
        Err(reason) => not_shown(
            chat_id,
            request_id,
            &plan.turn_id,
            Origin::Progress,
            PLAN_NOT_SHOWN,
            &reason.to_string(),
        ),
    };
    Ok(store
        .call(move |db, clock| store_show(db, clock.now_ms(), new))
        .await?
        .is_ok())
}

pub(crate) fn show_stage_progress(
    db: &Connection,
    now: i64,
    before: &[TaskStepRecord],
    task: &TaskRecord,
) -> StateResult<()> {
    for (index, step) in task.steps.iter().enumerate() {
        let was = before.get(index).map(|earlier| earlier.state);
        let is_check = step.kind == TaskStepKind::Verify;
        let happened = match (step.state, is_check) {
            _ if was == Some(step.state) => continue,
            (TaskStepState::Completed, true) => "The checks passed".to_owned(),
            (TaskStepState::Failed, true) => "The checks failed".to_owned(),
            (TaskStepState::Completed, false) => {
                format!("The {} stage passed", stage_name(step.kind))
            }
            _ => continue,
        };
        let Some(chat_id) = task.steps[..=index]
            .iter()
            .rev()
            .find_map(|earlier| earlier.chat_id.as_deref())
        else {
            continue;
        };
        let state = if step.state == TaskStepState::Completed {
            "passed"
        } else {
            "failed"
        };
        record(
            db,
            now,
            engine_show(
                chat_id,
                format!("progress-{}-{state}", step.id),
                Some((task.id.clone(), stage_name(step.kind))),
                Progress {
                    steps_done: None,
                    steps_total: None,
                    happened,
                    next: task
                        .steps
                        .get(index + 1)
                        .map(|next| format!("{} comes next", stage_name(next.kind))),
                },
            ),
        )?
        .ok();
    }
    Ok(())
}

pub(crate) fn stage_name(kind: TaskStepKind) -> &'static str {
    match kind {
        TaskStepKind::Plan => "Plan",
        TaskStepKind::Implement => "Build",
        TaskStepKind::Verify => "Test",
        TaskStepKind::Repair => "Repair",
        TaskStepKind::Review => "Review",
        TaskStepKind::ProductTest => "Product test",
        TaskStepKind::SecurityReview => "Security review",
        TaskStepKind::AdversarialTest => "Adversarial test",
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

const INVISIBLE_CHARACTERS: [(char, char); 28] = [
    ('\u{ad}', '\u{ad}'),
    ('\u{34f}', '\u{34f}'),
    ('\u{600}', '\u{605}'),
    ('\u{61c}', '\u{61c}'),
    ('\u{6dd}', '\u{6dd}'),
    ('\u{70f}', '\u{70f}'),
    ('\u{115f}', '\u{1160}'),
    ('\u{17b4}', '\u{17b5}'),
    ('\u{890}', '\u{891}'),
    ('\u{8e2}', '\u{8e2}'),
    ('\u{180b}', '\u{180e}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{202a}', '\u{202e}'),
    ('\u{2060}', '\u{206f}'),
    ('\u{2800}', '\u{2800}'),
    ('\u{3164}', '\u{3164}'),
    ('\u{fe00}', '\u{fe0f}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{ffa0}', '\u{ffa0}'),
    ('\u{fff9}', '\u{fffb}'),
    ('\u{110bd}', '\u{110bd}'),
    ('\u{110cd}', '\u{110cd}'),
    ('\u{13430}', '\u{1343f}'),
    ('\u{1bca0}', '\u{1bca3}'),
    ('\u{1d173}', '\u{1d17a}'),
    ('\u{e0001}', '\u{e0001}'),
    ('\u{e0020}', '\u{e007f}'),
    ('\u{e0100}', '\u{e01ef}'),
];

pub(crate) fn is_hidden(character: char) -> bool {
    character.is_control()
        || matches!(character, '\u{2028}' | '\u{2029}')
        || INVISIBLE_CHARACTERS
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&character))
}

pub(crate) static STACKED_MARKS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\p{M}{3})\p{M}+").expect("the stacked mark pattern compiles"));

pub(crate) fn visible(text: &str) -> String {
    text.chars()
        .filter_map(|character| match character {
            character if !is_hidden(character) => Some(character),
            character if character.is_whitespace() => Some(' '),
            _ => None,
        })
        .collect()
}

fn one_line(text: &str, max: usize, what: &str) -> Result<()> {
    ensure!(
        !text.is_empty() && units(text) <= max && !text.chars().any(is_hidden),
        "{what} is one line of 1 to {max} characters with no control, format or separator characters"
    );
    Ok(())
}

fn checked_explain(explain: &Explain) -> Result<()> {
    one_line(&explain.title, MAX_EXPLAIN_TITLE, "an explanation's title")?;
    ensure!(
        !explain.body.is_empty()
            && units(&explain.body) <= MAX_EXPLAIN_BODY
            && !explain.body.chars().any(|c| c != '\n' && is_hidden(c)),
        "an explanation's body is 1 to {MAX_EXPLAIN_BODY} characters of plain text, with line breaks and no other control, format or separator characters"
    );
    Ok(())
}

fn checked_progress(progress: &Progress) -> Result<()> {
    ensure!(
        match (progress.steps_done, progress.steps_total) {
            (None, None) => true,
            (Some(done), Some(total)) => (1..=MAX_STEPS).contains(&total) && done <= total,
            _ => false,
        },
        "steps_done and steps_total are both given or both left out, with at most {MAX_STEPS} steps and no more done than there are"
    );
    one_line(&progress.happened, MAX_CAPTION, "what happened")?;
    if let Some(next) = &progress.next {
        one_line(next, MAX_CAPTION, "what comes next")?;
    }
    Ok(())
}

fn fits(request: &ShowRequest, widget: Option<&str>) -> bool {
    let has = |pictures: usize, is_widget: bool, is_explain: bool| {
        request.pictures.len() == pictures
            && widget.is_some() == is_widget
            && request.path.is_some() == (request.kind == ShowKind::Change)
            && request.explain.is_some() == is_explain
            && request.progress.is_some() == (request.kind == ShowKind::Progress)
    };
    match request.kind {
        ShowKind::Picture => has(1, false, false),
        ShowKind::Pair => has(2, false, false),
        ShowKind::Diagram => {
            has(1, false, false) || has(0, true, false) && widget == Some("diagram")
        }
        ShowKind::Chart => {
            has(0, true, false) && matches!(widget, Some("bar" | "line" | "metrics"))
        }
        ShowKind::Change | ShowKind::Route | ShowKind::Progress => has(0, false, false),
        ShowKind::Explain => {
            has(0, false, true)
                || has(1, false, true)
                || has(0, true, true) && widget == Some("diagram")
        }
    }
}

fn widget_text(value: &Value, max: usize, what: &str) -> Result<()> {
    let text = value.as_str().unwrap_or_default();
    ensure!(
        !text
            .trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
            .is_empty()
            && units(text) <= max
            && !text.chars().any(is_hidden),
        "the widget's {what} is text of 1 to {max} characters on one line with no control, format or separator characters"
    );
    Ok(())
}

fn widget_fields<'a>(
    value: &'a Value,
    allowed: &[&str],
    what: &str,
) -> Result<&'a Map<String, Value>> {
    let object = value
        .as_object()
        .ok_or_else(|| anyhow!("the widget's {what} is an object"))?;
    if let Some(unknown) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        bail!("the widget's {what} has a field the schema does not know: {unknown}");
    }
    Ok(object)
}

fn widget_list<'a>(value: &'a Value, min: usize, max: usize, what: &str) -> Result<&'a [Value]> {
    let items = value.as_array().map(Vec::as_slice).unwrap_or_default();
    ensure!(
        value.is_array() && (min..=max).contains(&items.len()),
        "the widget holds {min} to {max} {what}"
    );
    Ok(items)
}

fn widget_number(value: &Value, min: f64, max: f64, what: &str) -> Result<()> {
    ensure!(
        value
            .as_f64()
            .is_some_and(|number| number.is_finite() && (min..=max).contains(&number)),
        "the widget's {what} is a number from {min} to {max}"
    );
    Ok(())
}

fn widget_kind(value: &Value) -> Result<&str> {
    ensure!(
        serde_json::to_vec(value)?.len() <= POLICY.widget_bytes,
        "a widget is at most {} bytes",
        POLICY.widget_bytes
    );
    let kind = value["kind"].as_str().unwrap_or_default();
    let fields: &[&str] = match kind {
        "metrics" => &["version", "kind", "title", "items"],
        "bar" | "line" => &["version", "kind", "title", "items", "unit"],
        "diagram" => &["version", "kind", "title", "nodes", "edges"],
        _ => bail!("a show's widget is a diagram, or a bar, line or metrics chart"),
    };
    let widget = widget_fields(value, fields, "body")?;
    ensure!(
        widget.get("version").and_then(Value::as_f64) == Some(1.0),
        "a widget has version 1"
    );
    widget_text(&widget["title"], 96, "title")?;
    match kind {
        "metrics" => {
            for item in widget_list(&widget["items"], 1, 8, "items")? {
                let item = widget_fields(item, &["label", "value", "note"], "item")?;
                widget_text(&item["label"], 64, "label")?;
                widget_text(&item["value"], 64, "value")?;
                if let Some(note) = item.get("note") {
                    widget_text(note, 180, "note")?;
                }
            }
        }
        "bar" | "line" => {
            widget_text(&widget["unit"], 32, "unit")?;
            for item in widget_list(&widget["items"], 1, 32, "items")? {
                let item = widget_fields(item, &["label", "value"], "item")?;
                widget_text(&item["label"], 48, "label")?;
                widget_number(&item["value"], -1e12, 1e12, "value")?;
            }
        }
        _ => {
            let nodes = widget_list(&widget["nodes"], 1, 24, "nodes")?;
            let mut ids = BTreeSet::new();
            for node in nodes {
                let node = widget_fields(node, &["id", "label", "x", "y"], "node")?;
                ids.insert(widget_id(&node["id"])?);
                widget_text(&node["label"], 48, "label")?;
                widget_number(&node["x"], 0.0, 100.0, "x")?;
                widget_number(&node["y"], 0.0, 100.0, "y")?;
            }
            ensure!(
                ids.len() == nodes.len(),
                "the widget's node ids are distinct"
            );
            for edge in widget_list(&widget["edges"], 0, 48, "edges")? {
                let edge = widget_fields(edge, &["from", "to"], "edge")?;
                let (from, to) = (widget_id(&edge["from"])?, widget_id(&edge["to"])?);
                ensure!(
                    ids.contains(from) && ids.contains(to) && from != to,
                    "an edge joins two different nodes of the diagram"
                );
            }
        }
    }
    Ok(kind)
}

fn widget_id(value: &Value) -> Result<&str> {
    widget_text(value, 32, "node id")?;
    let id = value.as_str().unwrap_or_default();
    ensure!(
        id.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'),
        "a node id is letters, digits, dashes and underscores"
    );
    Ok(id)
}

fn change_line(tone: Tone, text: &str) -> ChangeLine {
    let mut shown = String::new();
    let mut used = 0;
    for character in text.chars() {
        let piece = if character != '\t' && is_hidden(character) {
            format!("\\u{{{:X}}}", u32::from(character))
        } else {
            character.to_string()
        };
        used += units(&piece);
        if used > MAX_CHANGE_TEXT {
            break;
        }
        shown.push_str(&piece);
    }
    ChangeLine { tone, text: shown }
}

fn diff_lines(diff: &str) -> Result<(u64, u64, Vec<ChangeLine>)> {
    let (mut added, mut removed, mut lines, mut in_hunk) = (0, 0, Vec::new(), false);
    for line in diff.lines() {
        ensure!(
            !line.starts_with("Binary files "),
            "a binary file has no lines to show"
        );
        if line.starts_with("@@") {
            in_hunk = true;
            continue;
        }
        let tone = match line.as_bytes().first() {
            Some(b'+') if in_hunk => {
                added += 1;
                Tone::Add
            }
            Some(b'-') if in_hunk => {
                removed += 1;
                Tone::Remove
            }
            Some(b' ') if in_hunk => Tone::Context,
            _ => continue,
        };
        if lines.len() < MAX_CHANGE_LINES {
            lines.push(change_line(tone, &line[1..]));
        }
    }
    Ok((added, removed, lines))
}

fn existing(
    db: &Connection,
    chat_id: &str,
    maker: Maker,
    request_id: &str,
    digest: &str,
) -> StateResult<Option<std::result::Result<ShowReceipt, String>>> {
    let found: Option<(i64, String, bool)> = db
        .query_row(
            "SELECT seq,request_digest,in_chat FROM shows_v1 WHERE chat_id=?1 AND maker=?2 AND request_id=?3",
            params![chat_id, maker.name(), request_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(found.map(|(seq, saved, in_chat)| {
        if saved == digest {
            Ok(ShowReceipt {
                show_id: seq,
                placed: in_chat,
            })
        } else {
            Err(format!(
                "the id {request_id} already names another show from this goblin; give a new show a new id"
            ))
        }
    }))
}

fn goblin_over_cap(
    db: &Connection,
    chat_id: &str,
    goblin: &str,
    now: i64,
) -> StateResult<Option<String>> {
    let made: i64 = db.query_row(
        "SELECT COUNT(*) FROM shows_v1 WHERE maker='goblin' AND chat_id=?1 AND created_at_ms>?2",
        params![chat_id, now - POLICY.made_by_goblin.within_ms],
        |row| row.get(0),
    )?;
    Ok((made >= POLICY.made_by_goblin.shows).then(|| {
        format!(
            "{goblin} has made {} shows in the last {} minutes, the most one goblin makes; keep shows for what someone overseeing the work would want to see",
            POLICY.made_by_goblin.shows,
            POLICY.made_by_goblin.within_ms / 60_000
        )
    }))
}

fn before_the_work(
    db: &Connection,
    now: i64,
    chat_id: &str,
    request_id: &str,
    digest: &str,
) -> StateResult<Option<std::result::Result<ShowReceipt, String>>> {
    if let Some(repeated) = existing(db, chat_id, Maker::Goblin, request_id, digest)? {
        return Ok(Some(repeated));
    }
    let Some(goblin) = goblin_of(db, chat_id)? else {
        return Ok(None);
    };
    if let Some(reason) = goblin_over_cap(db, chat_id, &goblin.name, now)? {
        return Ok(Some(Err(reason)));
    }
    let used = goblin_bytes(db, chat_id)?;
    Ok((used >= POLICY.goblin_show_bytes).then(|| Err(bytes_full(&goblin.name, used))))
}

fn goblin_bytes(db: &Connection, chat_id: &str) -> StateResult<i64> {
    Ok(db.query_row(
        "SELECT COALESCE(SUM(body_bytes),0) FROM shows_v1 WHERE chat_id=?1",
        [chat_id],
        |row| row.get(0),
    )?)
}

fn bytes_full(goblin: &str, used: i64) -> String {
    format!(
        "{goblin}'s shows already take {used} bytes of the {} one goblin's shows may take, so no more of its shows are kept",
        POLICY.goblin_show_bytes
    )
}

fn goblin_of(db: &Connection, chat_id: &str) -> StateResult<Option<Goblin>> {
    let chat: Option<(Option<String>, Option<String>)> = db
        .query_row(
            "SELECT json_extract(stored,'$.name'),json_extract(stored,'$.spec.cwd') FROM harness_chats WHERE id=?1",
            [chat_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((Some(name), cwd)) = chat else {
        return Ok(None);
    };
    let place: Option<String> = db
        .query_row("SELECT id FROM projects_v1 WHERE cwd=?1", [&cwd], |row| {
            row.get(0)
        })
        .optional()?;
    let quest: Option<(String, String, String)> = db
        .query_row(QUEST_OF_CHAT, params![place, chat_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?;
    let project_id = match &quest {
        Some((_, _, project_id)) => Some(project_id.clone()),
        None => db
            .query_row(
                "SELECT project_id FROM managed_worktrees_v1 WHERE json_extract(data,'$.path')=?1 LIMIT 1",
                [&cwd],
                |row| row.get(0),
            )
            .optional()?
            .or(place),
    };
    Ok(Some(Goblin {
        name,
        stage: quest
            .as_ref()
            .map(|(_, kind, _)| serde_json::from_value(Value::String(kind.clone())))
            .transpose()?
            .map(|kind| stage_name(kind).to_owned()),
        quest_id: quest.map(|(id, _, _)| id),
        project_id,
    }))
}

fn keep_picture(
    db: &Connection,
    project_id: &str,
    chat_id: &str,
    goblin: &str,
    picture: &Raster,
    together: &str,
    now: i64,
) -> StateResult<std::result::Result<(), String>> {
    let is_kept: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM show_pictures_v1 WHERE sha256=?1 AND project_id=?2)",
        params![picture.sha256, project_id],
        |row| row.get(0),
    )?;
    if is_kept {
        return Ok(Ok(()));
    }
    let size = picture.bytes.len() as i64;
    if !make_room(db, project_id, chat_id, size, together, Room::Share)? {
        return Ok(Err(format!(
            "{goblin}'s pictures fill its share of {} bytes of this project's show pictures, and none can make room for this one",
            POLICY.chat_picture_bytes
        )));
    }
    if !make_room(db, project_id, chat_id, size, together, Room::Pool)? {
        return Ok(Err(format!(
            "this project's show pictures fill their {} bytes, and none can make room for this one",
            POLICY.project_picture_bytes
        )));
    }
    db.execute(
        "INSERT INTO show_pictures_v1(sha256,project_id,chat_id,media_type,width,height,size,bytes,created_at_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            picture.sha256,
            project_id,
            chat_id,
            picture.media_type,
            picture.width,
            picture.height,
            size,
            picture.bytes,
            now
        ],
    )?;
    Ok(Ok(()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Room {
    Share,
    Pool,
}

fn make_room(
    db: &Connection,
    project_id: &str,
    chat_id: &str,
    size: i64,
    together: &str,
    room: Room,
) -> StateResult<bool> {
    let (limit, only) = match room {
        Room::Share => (POLICY.chat_picture_bytes, Some(chat_id)),
        Room::Pool => (POLICY.project_picture_bytes, None),
    };
    loop {
        let held: i64 = db.query_row(
            "SELECT COALESCE(SUM(size),0) FROM show_pictures_v1 WHERE project_id=?1 AND (?2 IS NULL OR chat_id=?2)",
            params![project_id, only],
            |row| row.get(0),
        )?;
        if held + size <= limit {
            return Ok(true);
        }
        let next: Option<String> = db
            .query_row(
                NEXT_TO_GO,
                params![project_id, chat_id, size, together, only],
                |row| row.get(0),
            )
            .optional()?;
        let Some(sha256) = next else {
            return Ok(false);
        };
        db.execute(
            "DELETE FROM show_pictures_v1 WHERE sha256=?1 AND project_id=?2",
            params![sha256, project_id],
        )?;
    }
}

fn store_show(
    db: &mut Connection,
    now: i64,
    new: NewShow,
) -> StateResult<std::result::Result<ShowReceipt, String>> {
    let tx = db.transaction()?;
    let recorded = record(&tx, now, new)?;
    if recorded.is_ok() {
        tx.commit()?;
    }
    Ok(recorded)
}

fn record(
    tx: &Connection,
    now: i64,
    new: NewShow,
) -> StateResult<std::result::Result<ShowReceipt, String>> {
    let maker = new.maker();
    if let Some(repeated) = existing(
        tx,
        &new.chat_id,
        maker,
        &new.request_id,
        &new.request_digest,
    )? {
        return Ok(repeated);
    }
    let Some(mut goblin) = goblin_of(tx, &new.chat_id)? else {
        return Ok(Err(
            "only a goblin makes shows, and this chat has no goblin name".into(),
        ));
    };
    if maker == Maker::Goblin
        && let Some(reason) = goblin_over_cap(tx, &new.chat_id, &goblin.name, now)?
    {
        return Ok(Err(reason));
    }
    let project_id = match (&goblin.project_id, new.pictures.is_empty()) {
        (Some(project_id), _) => project_id.clone(),
        (None, true) => String::new(),
        (None, false) => {
            return Ok(Err(
                "this goblin's project is not registered, so its pictures have no place to be kept"
                    .into(),
            ));
        }
    };
    if let Some((quest_id, stage)) = new.quest {
        goblin.quest_id = Some(quest_id);
        goblin.stage = Some(stage.to_owned());
    }
    let body = serde_json::to_string(&ShowBody {
        quest_id: goblin.quest_id,
        stage: goblin.stage,
        goblin: goblin.name.clone(),
        origin: new.origin,
        kind: new.kind,
        line: new.kind.line().to_owned(),
        caption: new.caption,
        pictures: new
            .pictures
            .iter()
            .map(|picture| ShowPicture {
                sha256: picture.sha256.clone(),
                width: picture.width,
                height: picture.height,
            })
            .collect(),
        widget: new.widget,
        change: new.change,
        explain: new.explain,
        progress: new.progress,
    })?;
    if maker == Maker::Goblin {
        if body.len() > POLICY.show_bytes {
            return Ok(Err(format!(
                "this show takes {} bytes stored, more than the {} bytes one show may take; show a smaller piece of the work",
                body.len(),
                POLICY.show_bytes
            )));
        }
        let used = goblin_bytes(tx, &new.chat_id)?;
        if used + body.len() as i64 > POLICY.goblin_show_bytes {
            return Ok(Err(format!(
                "{}'s shows already take {used} bytes of the {} one goblin's shows may take, and this show of {} bytes does not fit",
                goblin.name,
                POLICY.goblin_show_bytes,
                body.len()
            )));
        }
    }
    let together = serde_json::to_string(
        &new.pictures
            .iter()
            .map(|picture| picture.sha256.as_str())
            .collect::<Vec<_>>(),
    )?;
    for picture in &new.pictures {
        if let Err(reason) = keep_picture(
            tx,
            &project_id,
            &new.chat_id,
            &goblin.name,
            picture,
            &together,
            now,
        )? {
            return Ok(Err(reason));
        }
    }
    let silence = crate::away::silence_id(tx)?;
    let placed = placement(
        new.kind,
        Placer::Kind,
        is_quiet(tx)?,
        silence.is_some(),
        recent(tx, &new.chat_id, now)?,
        &POLICY,
    );
    let in_chat = placed == Placement::Placed;
    let withheld_in = silence.filter(|_| placed == Placement::Withheld);
    tx.execute(
        "INSERT INTO shows_v1(chat_id,maker,request_id,request_digest,body,body_bytes,in_chat,withheld_in,created_at_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            new.chat_id,
            maker.name(),
            new.request_id,
            new.request_digest,
            body,
            body.len() as i64,
            in_chat,
            withheld_in,
            now
        ],
    )?;
    let seq = tx.last_insert_rowid();
    for picture in &new.pictures {
        tx.execute(
            "INSERT OR IGNORE INTO show_picture_uses_v1(sha256,project_id,show_seq) VALUES(?1,?2,?3)",
            params![picture.sha256, project_id, seq],
        )?;
    }
    Ok(Ok(ShowReceipt {
        show_id: seq,
        placed: in_chat,
    }))
}

fn show_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StateResult<Show>> {
    let (seq, chat_id, body, in_chat, created_at_ms): (i64, String, String, bool, i64) = (
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    );
    Ok(serde_json::from_str(&body)
        .map(|body| Show {
            seq,
            chat_id,
            body,
            in_chat,
            created_at_ms,
        })
        .map_err(Into::into))
}

fn is_quiet(db: &Connection) -> StateResult<bool> {
    Ok(db.query_row(
        "SELECT quiet FROM shows_quiet_v1 WHERE singleton=1",
        [],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [(ShowKind, bool); 8] = [
        (ShowKind::Picture, true),
        (ShowKind::Pair, true),
        (ShowKind::Diagram, true),
        (ShowKind::Chart, false),
        (ShowKind::Change, false),
        (ShowKind::Route, true),
        (ShowKind::Explain, true),
        (ShowKind::Progress, false),
    ];

    #[test]
    fn placement_follows_kind_quiet_away_both_goblin_windows_and_the_places_kept_for_the_ceo() {
        let mut placed = 0;
        for (kind, is_important) in KINDS {
            for placer in [Placer::Kind, Placer::Ceo] {
                for is_quiet in [false, true] {
                    for is_away in [false, true] {
                        for in_three_minutes in [0, 1, 2] {
                            for in_ten_minutes in [0, 1, 2, 3] {
                                for in_chat in [0, 5, 6, 7, 8, 9] {
                                    let places = if placer == Placer::Ceo { 8 } else { 6 };
                                    let expected = match () {
                                        _ if placer == Placer::Kind && !is_important => {
                                            Placement::Unplaced(Unplaced::Kind)
                                        }
                                        _ if is_quiet => Placement::Unplaced(Unplaced::Quiet),
                                        _ if is_away => Placement::Withheld,
                                        _ if in_three_minutes >= 1 => {
                                            Placement::Unplaced(Unplaced::Goblin {
                                                shows: 1,
                                                minutes: 3,
                                            })
                                        }
                                        _ if in_ten_minutes >= 2 => {
                                            Placement::Unplaced(Unplaced::Goblin {
                                                shows: 2,
                                                minutes: 10,
                                            })
                                        }
                                        _ if in_chat >= places => {
                                            Placement::Unplaced(Unplaced::Chat {
                                                shows: places,
                                                minutes: 10,
                                            })
                                        }
                                        _ => Placement::Placed,
                                    };

                                    let found = placement(
                                        kind,
                                        placer,
                                        is_quiet,
                                        is_away,
                                        Recent {
                                            by_goblin: [in_three_minutes, in_ten_minutes],
                                            in_chat,
                                        },
                                        &POLICY,
                                    );

                                    let case = format!(
                                        "{kind:?} {placer:?} quiet={is_quiet} away={is_away} goblin={in_three_minutes}/{in_ten_minutes} chat={in_chat}"
                                    );
                                    assert_eq!(found, expected, "{case}");
                                    if found == Placement::Placed {
                                        placed += 1;
                                        assert!(in_chat < 8, "the chat passes eight: {case}");
                                        assert!(
                                            in_ten_minutes < 2,
                                            "a goblin passes two in ten minutes: {case}"
                                        );
                                        assert!(
                                            placer == Placer::Ceo || in_chat < 6,
                                            "a goblin takes a place kept for the CEO: {case}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(placed, 5 * 2 * 2 + 8 * 2 * 4);
    }

    #[test]
    fn controls_formats_and_line_and_paragraph_separators_are_hidden_and_other_text_is_not() {
        let mut hidden: Vec<char> = Vec::new();
        for range in [
            '\u{0}'..='\u{1f}',
            '\u{7f}'..='\u{9f}',
            '\u{200b}'..='\u{200f}',
            '\u{202a}'..='\u{202e}',
            '\u{2060}'..='\u{2064}',
            '\u{2066}'..='\u{206f}',
            '\u{2028}'..='\u{2029}',
            '\u{fff9}'..='\u{fffb}',
            '\u{e0020}'..='\u{e007f}',
        ] {
            hidden.extend(range);
        }
        hidden.extend([
            '\u{ad}',
            '\u{600}',
            '\u{61c}',
            '\u{6dd}',
            '\u{70f}',
            '\u{890}',
            '\u{8e2}',
            '\u{180e}',
            '\u{feff}',
            '\u{2065}',
            '\u{110bd}',
            '\u{110cd}',
            '\u{13430}',
            '\u{1343f}',
            '\u{1bca0}',
            '\u{1d173}',
            '\u{e0001}',
        ]);

        for character in hidden {
            assert!(is_hidden(character), "{:X}", character as u32);
        }
        for character in [
            'a',
            ' ',
            '\u{a0}',
            '\u{e9}',
            '\u{300}',
            '\u{4e2d}',
            '\u{1f600}',
            '\u{2070}',
            '\u{fffc}',
            '\u{2027}',
            '\u{202f}',
        ] {
            assert!(!is_hidden(character), "{:X}", character as u32);
        }
    }

    #[test]
    fn visible_text_turns_hidden_spacing_into_a_space_and_drops_every_other_hidden_character() {
        for (text, shown) in [
            ("plain words", "plain words"),
            ("tab\tnew\nline\rfeed", "tab new line feed"),
            (
                "line\u{2028}para\u{2029}next\u{85}end",
                "line para next end",
            ),
            ("bell\u{7} escape\u{1b}[31m red", "bell escape[31m red"),
            ("right\u{202e}left\u{200b}joined\u{feff}", "rightleftjoined"),
            ("tag\u{e0041}s", "tags"),
            ("", ""),
        ] {
            let visible_text = visible(text);

            assert_eq!(visible_text, shown, "{text:?}");
            assert!(!visible_text.chars().any(is_hidden), "{text:?}");
        }
    }

    #[test]
    fn invisible_fillers_and_variation_selectors_are_hidden_at_both_ends_of_each_range() {
        for (first, last) in [
            ('\u{fe00}', '\u{fe0f}'),
            ('\u{e0100}', '\u{e01ef}'),
            ('\u{34f}', '\u{34f}'),
            ('\u{180b}', '\u{180d}'),
            ('\u{115f}', '\u{1160}'),
            ('\u{3164}', '\u{3164}'),
            ('\u{ffa0}', '\u{ffa0}'),
            ('\u{2800}', '\u{2800}'),
            ('\u{17b4}', '\u{17b5}'),
        ] {
            for character in [first, last] {
                assert!(is_hidden(character), "{:X}", character as u32);
            }
        }
        for neighbour in [
            '\u{fdff}',
            '\u{fe10}',
            '\u{e00ff}',
            '\u{e01f0}',
            '\u{34e}',
            '\u{350}',
            '\u{180a}',
            '\u{115e}',
            '\u{1161}',
            '\u{3163}',
            '\u{3165}',
            '\u{ff9f}',
            '\u{ffa1}',
            '\u{27ff}',
            '\u{2801}',
            '\u{17b3}',
            '\u{17b6}',
        ] {
            assert!(!is_hidden(neighbour), "{:X}", neighbour as u32);
        }
    }

    #[test]
    fn a_hidden_character_in_a_changed_line_is_shown_as_its_escape() {
        for (line, shown) in [
            ("let a = 1;\tlet b = 2;", "let a = 1;\tlet b = 2;"),
            (
                "if is_admin \u{202e}{ return }\u{2066}",
                "if is_admin \\u{202E}{ return }\\u{2066}",
            ),
            ("one\u{2028}two\rthree", "one\\u{2028}two\\u{D}three"),
            ("\u{feff}fn main() {}", "\\u{FEFF}fn main() {}"),
            ("zero\u{200b}width", "zero\\u{200B}width"),
        ] {
            assert_eq!(change_line(Tone::Add, line).text, shown, "{line:?}");
        }
        let long = format!("{}\u{202e}", "x".repeat(MAX_CHANGE_TEXT - 2));
        assert_eq!(
            change_line(Tone::Context, &long).text,
            "x".repeat(MAX_CHANGE_TEXT - 2)
        );
        let fits = format!("{}\u{202e}", "x".repeat(MAX_CHANGE_TEXT - 8));
        assert_eq!(
            change_line(Tone::Remove, &fits).text,
            format!("{}\\u{{202E}}", "x".repeat(MAX_CHANGE_TEXT - 8))
        );
    }

    #[test]
    fn a_show_stored_before_sizes_were_kept_is_counted_at_its_stored_size() {
        let body = "{\"caption\":\"Steady \u{4e2d}\"}";
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA.migrations[0]).unwrap();
        db.execute(
            "INSERT INTO shows_v1(chat_id,maker,request_id,request_digest,body,in_chat,created_at_ms) VALUES('pip','goblin','one','one',?1,0,1)",
            [body],
        )
        .unwrap();

        db.execute_batch(SCHEMA.migrations[1]).unwrap();

        let counted: i64 = db
            .query_row("SELECT body_bytes FROM shows_v1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(counted, body.len() as i64);
    }

    #[test]
    fn a_picture_kept_before_shares_existed_belongs_to_the_chat_that_first_showed_it() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA.migrations[0]).unwrap();
        db.execute_batch(SCHEMA.migrations[1]).unwrap();
        db.execute_batch(
            "INSERT INTO shows_v1(chat_id,maker,request_id,request_digest,body,in_chat,created_at_ms)
                VALUES('pip','goblin','one','one','{}',0,1),('moss','goblin','two','two','{}',0,2);
             INSERT INTO show_pictures_v1(sha256,project_id,media_type,width,height,size,bytes,created_at_ms)
                VALUES('aa','p','image/png',1,1,1,x'00',1),('bb','p','image/png',1,1,1,x'00',2);
             INSERT INTO show_picture_uses_v1(sha256,project_id,show_seq)
                VALUES('aa','p',2),('aa','p',1),('bb','p',2);",
        )
        .unwrap();

        db.execute_batch(SCHEMA.migrations[2]).unwrap();

        let owners = db
            .prepare("SELECT sha256,chat_id FROM show_pictures_v1 ORDER BY sha256")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            owners,
            [
                ("aa".to_owned(), "pip".to_owned()),
                ("bb".to_owned(), "moss".to_owned())
            ]
        );
    }

    #[tokio::test]
    async fn a_plan_whose_next_step_fails_the_text_check_becomes_a_note_that_says_why() {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        store
            .call(|db, _| {
                db.execute(
                    "INSERT INTO harness_chats(id,stored) VALUES('pip',json_object('name','Pip','spec',json_object('cwd','/work/pip')))",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        for (turn_id, next) in [
            ("one", "Draw the sign-in page"),
            ("two", "Draw the \u{202e}egap"),
        ] {
            let plan = PlanReport {
                turn_id: turn_id.into(),
                entries: 3,
                done: 1,
                next: Some(next.into()),
            };
            assert!(show_plan(&store, "pip", plan).await.unwrap());
        }

        let bodies: Vec<ShowBody> = store
            .call(|db, _| {
                let mut statement = db.prepare("SELECT body FROM shows_v1 ORDER BY seq")?;
                let bodies = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .map(|body| Ok(serde_json::from_str(&body?)?))
                    .collect::<StateResult<Vec<_>>>()?;
                Ok(bodies)
            })
            .await
            .unwrap();
        let shown: Vec<(Origin, Option<&str>, &str, Option<&str>)> = bodies
            .iter()
            .map(|body| {
                let progress = body.progress.as_ref().unwrap();
                (
                    body.origin,
                    body.caption.as_deref(),
                    progress.happened.as_str(),
                    progress.next.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    Origin::Progress,
                    None,
                    "Made a plan of 3 steps",
                    Some("Draw the sign-in page")
                ),
                (
                    Origin::Progress,
                    Some("This goblin's plan could not be shown"),
                    "what comes next is one line of 1 to 180 characters with no control, format or separator characters",
                    None
                ),
            ]
        );
    }

    #[test]
    fn a_refused_presentation_says_why_in_plain_words() {
        for (unplaced, reason) in [
            (Unplaced::Quiet, "the owner has quieted shows"),
            (
                Unplaced::Goblin {
                    shows: 1,
                    minutes: 3,
                },
                "Moss already has a show in the owner's chat from the last 3 minutes",
            ),
            (
                Unplaced::Goblin {
                    shows: 2,
                    minutes: 10,
                },
                "Moss already has 2 shows in the owner's chat from the last 10 minutes",
            ),
            (
                Unplaced::Chat {
                    shows: 8,
                    minutes: 10,
                },
                "the owner's chat already holds 8 shows from the last 10 minutes",
            ),
        ] {
            assert!(unplaced.reason("Moss").starts_with(reason), "{unplaced:?}");
        }
    }
}
