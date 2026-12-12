use crate::{
    pictures::{PICTURE_RETENTION_MS, PictureRef, PictureStore, SWEPT_PER_PASS},
    projects::{ProjectService, validate_id},
    screens::{Screen, ScreenService},
    state::{Schema, StateStore},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Mutex;

pub(crate) const SCHEMA: Schema = Schema {
    module: "computer",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS computer_actions_v1(project_id TEXT NOT NULL,operation_id TEXT NOT NULL,chat_id TEXT NOT NULL,digest TEXT NOT NULL,action TEXT NOT NULL CHECK(json_valid(action)),state TEXT NOT NULL CHECK(state IN ('pending','complete','uncertain')),picture TEXT CHECK(picture IS NULL OR json_valid(picture)),error TEXT,created_at_ms INTEGER NOT NULL,updated_at_ms INTEGER NOT NULL,PRIMARY KEY(project_id,operation_id));
        CREATE INDEX IF NOT EXISTS computer_actions_recent_v1 ON computer_actions_v1(project_id,created_at_ms);
        CREATE INDEX IF NOT EXISTS computer_actions_by_age_v1 ON computer_actions_v1(created_at_ms);
        CREATE INDEX IF NOT EXISTS computer_actions_pending_v1 ON computer_actions_v1(state) WHERE state='pending';
        CREATE TABLE IF NOT EXISTS agent_tool_pictures_v1(agent_id TEXT NOT NULL,version TEXT NOT NULL,passes INTEGER NOT NULL CHECK(passes IN (0,1)),recorded_at_ms INTEGER NOT NULL,PRIMARY KEY(agent_id,version));",
        "ALTER TABLE computer_actions_v1 ADD COLUMN is_halved INTEGER NOT NULL DEFAULT 0 CHECK(is_halved IN (0,1));",
        "CREATE TABLE IF NOT EXISTS computer_actions_evicted_v1(project_id TEXT NOT NULL,operation_id TEXT NOT NULL,kind TEXT NOT NULL,digest TEXT NOT NULL,picture_sha256 TEXT,created_at_ms INTEGER NOT NULL,PRIMARY KEY(project_id,operation_id));
        CREATE INDEX IF NOT EXISTS computer_actions_evicted_by_age_v1 ON computer_actions_evicted_v1(project_id,created_at_ms);
        CREATE INDEX IF NOT EXISTS computer_actions_evicted_retention_v1 ON computer_actions_evicted_v1(created_at_ms);
        CREATE TABLE IF NOT EXISTS computer_actions_dropped_v1(project_id TEXT PRIMARY KEY,dropped INTEGER NOT NULL CHECK(dropped>0));",
    ],
};

pub const ACTIONS_PER_SECOND: i64 = 5;
pub const ACTIONS_KEPT_PER_PROJECT: i64 = 5_000;
pub const EVICTED_KEPT_PER_PROJECT: i64 = 20_000;
pub const NO_LONGER_KEPT: &str = "detail no longer kept";
pub const HALF_SIZE: &str = "the full-size picture was over 2 MiB, so this one is half size; x and y stay in screen pixels, twice the picture's own";
pub const HALF_SIZE_ZOOMED: &str = "the zoomed picture was over 2 MiB, so this one is half size; a point at x and y in it is on the screen at the zoom's x plus twice x and the zoom's y plus twice y";
pub const ACTION_RETENTION_MS: i64 = PICTURE_RETENTION_MS;
pub const MAX_TYPED_CHARACTERS: usize = 2048;
const MAX_KEYS: usize = 128;
const MAX_SCROLL: i8 = 10;
const RESTARTED: &str = "the engine restarted before the screen answered; the action may have happened and is never sent again";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Middle,
    Right,
}

impl MouseButton {
    pub fn number(self) -> u8 {
        match self {
            Self::Left => 1,
            Self::Middle => 2,
            Self::Right => 3,
        }
    }
}

fn one_click() -> u8 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScreenAction {
    Screenshot,
    Zoom {
        x: u16,
        y: u16,
        width: u16,
        height: u16,
    },
    Click {
        x: u16,
        y: u16,
        #[serde(default)]
        button: MouseButton,
        #[serde(default = "one_click")]
        clicks: u8,
    },
    Move {
        x: u16,
        y: u16,
    },
    Drag {
        from_x: u16,
        from_y: u16,
        to_x: u16,
        to_y: u16,
    },
    Scroll {
        x: u16,
        y: u16,
        #[serde(default)]
        delta_x: i8,
        #[serde(default)]
        delta_y: i8,
    },
    Type {
        text: String,
    },
    Key {
        keys: String,
    },
}

impl ScreenAction {
    pub fn check(&self, screen_width: u16, screen_height: u16) -> Result<()> {
        let on_screen = |x: u16, y: u16| x < screen_width && y < screen_height;
        match self {
            Self::Screenshot => {}
            Self::Zoom {
                x,
                y,
                width,
                height,
            } => ensure!(
                *width > 0
                    && *height > 0
                    && u32::from(*x) + u32::from(*width) <= u32::from(screen_width)
                    && u32::from(*y) + u32::from(*height) <= u32::from(screen_height),
                "the zoomed region must lie on the {screen_width} by {screen_height} screen"
            ),
            Self::Click { x, y, clicks, .. } => {
                ensure!(on_screen(*x, *y), "the click must land on the screen");
                ensure!((1..=3).contains(clicks), "clicks is 1, 2 or 3");
            }
            Self::Move { x, y } => {
                ensure!(on_screen(*x, *y), "the pointer must stay on the screen")
            }
            Self::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
            } => ensure!(
                on_screen(*from_x, *from_y) && on_screen(*to_x, *to_y),
                "a drag starts and ends on the screen"
            ),
            Self::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } => {
                ensure!(on_screen(*x, *y), "the scroll must happen on the screen");
                ensure!(
                    (*delta_x != 0 || *delta_y != 0)
                        && delta_x.unsigned_abs() <= MAX_SCROLL.unsigned_abs()
                        && delta_y.unsigned_abs() <= MAX_SCROLL.unsigned_abs(),
                    "a scroll moves between 1 and {MAX_SCROLL} steps"
                );
            }
            Self::Type { text } => ensure!(
                !text.is_empty()
                    && text.chars().count() <= MAX_TYPED_CHARACTERS
                    && text
                        .chars()
                        .all(|c| !c.is_control() || c == '\n' || c == '\t'),
                "typed text is 1 to {MAX_TYPED_CHARACTERS} characters with no control characters but new lines and tabs"
            ),
            Self::Key { keys } => ensure!(
                keys.len() <= MAX_KEYS && keys.split('+').all(|name| key_symbol(name).is_some()),
                "keys names keys joined by +, such as Return, ctrl+a or shift+Tab"
            ),
        }
        Ok(())
    }
}

pub fn character_symbol(character: char) -> u32 {
    match character {
        '\n' => 0xff0d,
        '\t' => 0xff09,
        ' '..='~' | '\u{a0}'..='\u{ff}' => u32::from(character),
        _ => 0x0100_0000 | u32::from(character),
    }
}

pub fn key_symbol(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let named = match lower.as_str() {
        "return" | "enter" => 0xff0d,
        "tab" => 0xff09,
        "escape" | "esc" => 0xff1b,
        "backspace" => 0xff08,
        "delete" => 0xffff,
        "home" => 0xff50,
        "left" => 0xff51,
        "up" => 0xff52,
        "right" => 0xff53,
        "down" => 0xff54,
        "page_up" | "pageup" => 0xff55,
        "page_down" | "pagedown" => 0xff56,
        "end" => 0xff57,
        "insert" => 0xff63,
        "space" => 0x20,
        "plus" => 0x2b,
        "shift" => 0xffe1,
        "ctrl" | "control" => 0xffe3,
        "alt" => 0xffe9,
        "super" | "meta" => 0xffeb,
        _ => {
            if let Some(number) = lower
                .strip_prefix('f')
                .and_then(|number| number.parse::<u32>().ok())
                .filter(|number| (1..=12).contains(number))
            {
                return Some(0xffbd + number);
            }
            let mut characters = name.chars();
            return match (characters.next(), characters.next()) {
                (Some(character), None) if character.is_ascii_graphic() => {
                    Some(character_symbol(character))
                }
                _ => None,
            };
        }
    };
    Some(named)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionState {
    Pending,
    Complete,
    Uncertain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionRecord {
    pub project_id: String,
    pub operation_id: String,
    pub chat_id: String,
    pub action: ScreenAction,
    pub state: ActionState,
    pub picture: Option<PictureRef>,
    pub is_halved: bool,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvictedAction {
    pub operation_id: String,
    pub kind: String,
    pub digest: String,
    pub picture_sha256: Option<String>,
    pub created_at_ms: i64,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoLongerKept {
    pub actions: Vec<EvictedAction>,
    pub dropped: i64,
}

pub struct ComputerService {
    store: StateStore,
    projects: Arc<ProjectService>,
    screens: Arc<ScreenService>,
    pictures: PictureStore,
    agents: PathBuf,
    operations: Mutex<()>,
}

impl ComputerService {
    pub async fn open(
        store: StateStore,
        projects: Arc<ProjectService>,
        screens: Arc<ScreenService>,
    ) -> Result<Arc<Self>> {
        store
            .call(|db, clock| {
                db.execute(
                    "UPDATE computer_actions_v1 SET state='uncertain',error=?1,updated_at_ms=?2 WHERE state='pending'",
                    params![RESTARTED, clock.now_ms()],
                )?;
                Ok(())
            })
            .await?;
        let state = projects.state_dir().canonicalize()?;
        Ok(Arc::new(Self {
            pictures: PictureStore::new(store.clone(), &state),
            agents: state.join("agents"),
            store,
            projects,
            screens,
            operations: Mutex::new(()),
        }))
    }

    pub fn screens(&self) -> &Arc<ScreenService> {
        &self.screens
    }

    pub async fn act(
        self: &Arc<Self>,
        project_id: &str,
        chat_id: &str,
        mut arguments: Map<String, Value>,
    ) -> Result<Value> {
        let Some(Value::String(operation_id)) = arguments.remove("operation_id") else {
            bail!("operation_id names the action and is kept when it is asked again");
        };
        validate_id(&operation_id)?;
        ensure!(
            arguments.remove("target") == Some(json!({"screen": true})),
            "target is {{\"screen\": true}}, the quest's own screen"
        );
        let action: ScreenAction = serde_json::from_value(Value::Object(arguments))?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&action)?));
        if let Some(record) = self.record(project_id, &operation_id).await? {
            return self.replay(record, &digest).await;
        }
        if let Some(evicted) = self.evicted(project_id, &operation_id).await? {
            return self.replay_evicted(evicted, &digest).await;
        }
        let project = self.projects.get(project_id).await?;
        let screen = self.screens.open(project_id, &project.cwd).await?;
        action.check(screen.width, screen.height)?;
        let Ok(turn) = screen.driving.goblin(chat_id, "goblins_computer").await else {
            return Ok(refused(
                &operation_id,
                "owner_input",
                "the owner has taken control of this screen; you get a message when he releases it, then act with a new operation_id",
            ));
        };
        let acting = Arc::clone(self);
        let (project, chat) = (project_id.to_owned(), chat_id.to_owned());
        self.store
            .tasks
            .spawn(async move {
                let acted = acting
                    .acted(&project, &chat, &operation_id, &digest, &screen, &action)
                    .await;
                drop(turn);
                acted
            })
            .await?
    }

    async fn acted(
        &self,
        project_id: &str,
        chat_id: &str,
        operation_id: &str,
        digest: &str,
        screen: &Screen,
        action: &ScreenAction,
    ) -> Result<Value> {
        let operations = self.operations.lock().await;
        if let Some(record) = self.record(project_id, operation_id).await? {
            return self.replay(record, digest).await;
        }
        if let Some(evicted) = self.evicted(project_id, operation_id).await? {
            return self.replay_evicted(evicted, digest).await;
        }
        if !self
            .begin(project_id, chat_id, operation_id, digest, action)
            .await?
        {
            return Ok(refused(
                operation_id,
                "rate",
                "at most five actions a second; this one was not done, so send it again with a new operation_id",
            ));
        }
        drop(operations);
        let record = self
            .perform(project_id, operation_id, screen, action)
            .await?;
        self.reply(record).await
    }

    async fn perform(
        &self,
        project_id: &str,
        operation_id: &str,
        screen: &Screen,
        action: &ScreenAction,
    ) -> Result<ActionRecord> {
        let outcome = screen.act(action).await;
        let shown_width = match action {
            ScreenAction::Zoom { width, .. } => *width,
            _ => screen.width,
        };
        let (state, picture, error) = match outcome {
            Ok(bytes) => match self.pictures.keep(project_id, &bytes).await {
                Ok(picture) => (ActionState::Complete, Some(picture), None),
                Err(error) => (
                    ActionState::Complete,
                    None,
                    Some(format!(
                        "the action was done and its picture was refused: {error:#}"
                    )),
                ),
            },
            Err(error) => (
                ActionState::Uncertain,
                None,
                Some(format!(
                    "{error:#}; the action may have happened and is never sent again, so take a screenshot with a new operation_id to see the screen"
                )),
            ),
        };
        let is_halved = picture
            .as_ref()
            .is_some_and(|picture| picture.width < u32::from(shown_width));
        self.finish(project_id, operation_id, state, picture, is_halved, error)
            .await
    }

    async fn begin(
        &self,
        project_id: &str,
        chat_id: &str,
        operation_id: &str,
        digest: &str,
        action: &ScreenAction,
    ) -> Result<bool> {
        let (project, chat, operation, digest, action) = (
            project_id.to_owned(),
            chat_id.to_owned(),
            operation_id.to_owned(),
            digest.to_owned(),
            serde_json::to_string(action)?,
        );
        Ok(self
            .store
            .call(move |db, clock| {
                let now = clock.now_ms();
                let recent: i64 = db.query_row(
                    "SELECT COUNT(*) FROM computer_actions_v1 WHERE project_id=?1 AND created_at_ms>?2",
                    params![project, now - 1000],
                    |row| row.get(0),
                )?;
                if recent >= ACTIONS_PER_SECOND {
                    return Ok(false);
                }
                db.execute(
                    "INSERT INTO computer_actions_v1(project_id,operation_id,chat_id,digest,action,state,created_at_ms,updated_at_ms) VALUES(?1,?2,?3,?4,?5,'pending',?6,?6)",
                    params![project, operation, chat, digest, action, now],
                )?;
                let leaving = {
                    let mut statement = db.prepare(
                        "SELECT rowid FROM computer_actions_v1 WHERE project_id=?1 AND state='complete' ORDER BY created_at_ms,rowid LIMIT max(0,(SELECT COUNT(*) FROM computer_actions_v1 WHERE project_id=?1)-?2)",
                    )?;
                    statement
                        .query_map(params![project, ACTIONS_KEPT_PER_PROJECT], |row| {
                            row.get::<_, i64>(0)
                        })?
                        .collect::<std::result::Result<Vec<_>, _>>()?
                };
                for row in leaving {
                    db.execute(
                        "INSERT OR REPLACE INTO computer_actions_evicted_v1(project_id,operation_id,kind,digest,picture_sha256,created_at_ms) SELECT project_id,operation_id,COALESCE(json_extract(action,'$.action'),''),digest,json_extract(picture,'$.sha256'),created_at_ms FROM computer_actions_v1 WHERE rowid=?1",
                        [row],
                    )?;
                    db.execute("DELETE FROM computer_actions_v1 WHERE rowid=?1", [row])?;
                }
                let over = db.query_row(
                    "SELECT COUNT(*)-?2 FROM computer_actions_evicted_v1 WHERE project_id=?1",
                    params![project, EVICTED_KEPT_PER_PROJECT],
                    |row| row.get::<_, i64>(0),
                )?;
                if over > 0 {
                    db.execute(
                        "DELETE FROM computer_actions_evicted_v1 WHERE rowid IN (SELECT rowid FROM computer_actions_evicted_v1 WHERE project_id=?1 ORDER BY created_at_ms,rowid LIMIT ?2)",
                        params![project, over],
                    )?;
                    db.execute(
                        "INSERT INTO computer_actions_dropped_v1(project_id,dropped) VALUES(?1,?2) ON CONFLICT(project_id) DO UPDATE SET dropped=dropped+excluded.dropped",
                        params![project, over],
                    )?;
                }
                Ok(true)
            })
            .await?)
    }

    async fn finish(
        &self,
        project_id: &str,
        operation_id: &str,
        state: ActionState,
        picture: Option<PictureRef>,
        is_halved: bool,
        error: Option<String>,
    ) -> Result<ActionRecord> {
        let (project, operation) = (project_id.to_owned(), operation_id.to_owned());
        let state = serde_json::to_value(state)?
            .as_str()
            .context("an action state is a word")?
            .to_owned();
        let picture = picture
            .map(|picture| serde_json::to_string(&picture))
            .transpose()?;
        self.store
            .call(move |db, clock| {
                db.execute(
                    "UPDATE computer_actions_v1 SET state=?3,picture=?4,is_halved=?5,error=?6,updated_at_ms=?7 WHERE project_id=?1 AND operation_id=?2",
                    params![project, operation, state, picture, is_halved, error, clock.now_ms()],
                )?;
                Ok(())
            })
            .await?;
        self.record(project_id, operation_id)
            .await?
            .context("an action record vanished while it was written")
    }

    pub async fn record(
        &self,
        project_id: &str,
        operation_id: &str,
    ) -> Result<Option<ActionRecord>> {
        let (project, operation) = (project_id.to_owned(), operation_id.to_owned());
        self.store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT project_id,operation_id,chat_id,action,state,picture,error,created_at_ms,updated_at_ms,is_halved FROM computer_actions_v1 WHERE project_id=?1 AND operation_id=?2",
                        params![project, operation],
                        stored_action,
                    )
                    .optional()?)
            })
            .await?
            .transpose()
    }

    pub async fn actions(&self, project_id: &str, limit: usize) -> Result<Vec<ActionRecord>> {
        let project = project_id.to_owned();
        let rows = self
            .store
            .call(move |db, _| {
                let mut statement = db.prepare(
                    "SELECT project_id,operation_id,chat_id,action,state,picture,error,created_at_ms,updated_at_ms,is_halved FROM computer_actions_v1 WHERE project_id=?1 ORDER BY created_at_ms DESC LIMIT ?2",
                )?;
                let rows = statement
                    .query_map(params![project, limit as i64], stored_action)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .await?;
        rows.into_iter()
            .map(|record| {
                let mut record = record?;
                if let ScreenAction::Type { text } = &mut record.action {
                    *text = crate::overlap::quoted(text);
                }
                Ok(record)
            })
            .collect()
    }

    pub async fn no_longer_kept(&self, project_id: &str, limit: usize) -> Result<NoLongerKept> {
        let project = project_id.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                let mut statement = db.prepare(
                    "SELECT operation_id,kind,digest,picture_sha256,created_at_ms FROM computer_actions_evicted_v1 WHERE project_id=?1 ORDER BY created_at_ms DESC,rowid DESC LIMIT ?2",
                )?;
                let actions = statement
                    .query_map(params![project, limit as i64], |row| {
                        Ok(EvictedAction {
                            operation_id: row.get(0)?,
                            kind: row.get(1)?,
                            digest: row.get(2)?,
                            picture_sha256: row.get(3)?,
                            created_at_ms: row.get(4)?,
                            detail: NO_LONGER_KEPT.into(),
                        })
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                let dropped = db
                    .query_row(
                        "SELECT dropped FROM computer_actions_dropped_v1 WHERE project_id=?1",
                        [&project],
                        |row| row.get(0),
                    )
                    .optional()?
                    .unwrap_or(0);
                Ok(NoLongerKept { actions, dropped })
            })
            .await?)
    }

    async fn evicted(&self, project_id: &str, operation_id: &str) -> Result<Option<EvictedAction>> {
        let (project, operation) = (project_id.to_owned(), operation_id.to_owned());
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT operation_id,kind,digest,picture_sha256,created_at_ms FROM computer_actions_evicted_v1 WHERE project_id=?1 AND operation_id=?2",
                        params![project, operation],
                        |row| {
                            Ok(EvictedAction {
                                operation_id: row.get(0)?,
                                kind: row.get(1)?,
                                digest: row.get(2)?,
                                picture_sha256: row.get(3)?,
                                created_at_ms: row.get(4)?,
                                detail: NO_LONGER_KEPT.into(),
                            })
                        },
                    )
                    .optional()?)
            })
            .await?)
    }

    async fn replay_evicted(&self, evicted: EvictedAction, digest: &str) -> Result<Value> {
        ensure!(
            evicted.digest == digest,
            "this operation_id is already bound to another action; use a new operation_id"
        );
        Ok(json!({
            "operation_id": evicted.operation_id,
            "state": ActionState::Complete,
            "picture": evicted.picture_sha256.map(|sha256| json!({"sha256": sha256})),
            "detail": NO_LONGER_KEPT,
        }))
    }

    async fn replay(&self, record: ActionRecord, digest: &str) -> Result<Value> {
        let stored = self
            .digest(&record.project_id, &record.operation_id)
            .await?;
        ensure!(
            stored == digest,
            "this operation_id is already bound to another action; use a new operation_id"
        );
        self.reply(record).await
    }

    async fn digest(&self, project_id: &str, operation_id: &str) -> Result<String> {
        let (project, operation) = (project_id.to_owned(), operation_id.to_owned());
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db.query_row(
                    "SELECT digest FROM computer_actions_v1 WHERE project_id=?1 AND operation_id=?2",
                    params![project, operation],
                    |row| row.get::<_, String>(0),
                )?)
            })
            .await?)
    }

    async fn reply(&self, record: ActionRecord) -> Result<Value> {
        let mut value = json!({
            "operation_id": record.operation_id,
            "state": record.state,
            "width": record.picture.as_ref().map(|picture| picture.width),
            "height": record.picture.as_ref().map(|picture| picture.height),
            "picture": record.picture,
            "error": record.error,
        });
        if record.is_halved {
            value["note"] = match record.action {
                ScreenAction::Zoom { .. } => HALF_SIZE_ZOOMED,
                _ => HALF_SIZE,
            }
            .into();
        }
        let shown = record.picture.into_iter().collect::<Vec<_>>();
        self.pictures
            .attach(&record.project_id, value, &shown)
            .await
    }

    pub async fn picture(
        &self,
        project_id: &str,
        sha256: &str,
    ) -> Result<Option<(PictureRef, Vec<u8>)>> {
        self.pictures.read(project_id, sha256).await
    }

    pub async fn made_room(&self, project_id: &str, sha256: &str) -> Result<bool> {
        let (project, sha256) = (project_id.to_owned(), sha256.to_owned());
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM computer_actions_v1 WHERE project_id=?1 AND json_extract(picture,'$.sha256')=?2) OR EXISTS(SELECT 1 FROM computer_actions_evicted_v1 WHERE project_id=?1 AND picture_sha256=?2)",
                    params![project, sha256],
                    |row| row.get(0),
                )?)
            })
            .await?)
    }

    pub async fn takes_tool_pictures(&self, chat_id: &str) -> Result<bool> {
        let chat = chat_id.to_owned();
        let program: Option<String> = self
            .store
            .call(move |db, _| {
                Ok(db.query_row(
                    "SELECT COALESCE((SELECT json_extract(stored,'$.program') FROM harness_turns WHERE chat_id=?1 AND json_extract(stored,'$.program') IS NOT NULL ORDER BY ordinal DESC LIMIT 1),(SELECT json_extract(stored,'$.spec.executable') FROM harness_chats WHERE id=?1))",
                    [chat],
                    |row| row.get(0),
                )?)
            })
            .await?;
        let Some((agent_id, version)) = program
            .as_deref()
            .and_then(|program| installed_agent(&self.agents, Path::new(program)))
        else {
            return Ok(false);
        };
        Ok(self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT passes FROM agent_tool_pictures_v1 WHERE agent_id=?1 AND version=?2",
                        params![agent_id, version],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()?
                    == Some(1))
            })
            .await?)
    }

    pub async fn record_tool_pictures(
        &self,
        agent_id: &str,
        version: &str,
        passes: bool,
    ) -> Result<()> {
        validate_id(agent_id)?;
        validate_id(version)?;
        let (agent, version) = (agent_id.to_owned(), version.to_owned());
        self.store
            .call(move |db, clock| {
                db.execute(
                    "INSERT INTO agent_tool_pictures_v1 VALUES(?1,?2,?3,?4) ON CONFLICT(agent_id,version) DO UPDATE SET passes=excluded.passes,recorded_at_ms=excluded.recorded_at_ms",
                    params![agent, version, i64::from(passes), clock.now_ms()],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub async fn tick(&self) -> Result<()> {
        self.screens.end_finished().await?;
        self.sweep().await?;
        Ok(())
    }

    pub async fn sweep(&self) -> Result<usize> {
        let removed = self
            .store
            .call(|db, clock| {
                let cutoff = clock.now_ms().saturating_sub(ACTION_RETENTION_MS);
                let records = db.execute(
                    "DELETE FROM computer_actions_v1 WHERE rowid IN (SELECT rowid FROM computer_actions_v1 WHERE created_at_ms<?1 AND state<>'pending' ORDER BY created_at_ms LIMIT ?2)",
                    params![cutoff, SWEPT_PER_PASS as i64],
                )?;
                let lines = db.execute(
                    "DELETE FROM computer_actions_evicted_v1 WHERE rowid IN (SELECT rowid FROM computer_actions_evicted_v1 WHERE created_at_ms<?1 ORDER BY created_at_ms LIMIT ?2)",
                    params![cutoff, SWEPT_PER_PASS as i64],
                )?;
                Ok(records + lines)
            })
            .await?;
        Ok(removed + self.pictures.sweep().await?)
    }
}

fn stored_action(row: &rusqlite::Row) -> rusqlite::Result<Result<ActionRecord>> {
    Ok((|| -> Result<ActionRecord> {
        Ok(ActionRecord {
            project_id: row.get(0)?,
            operation_id: row.get(1)?,
            chat_id: row.get(2)?,
            action: serde_json::from_str(&row.get::<_, String>(3)?)?,
            state: serde_json::from_value(Value::String(row.get(4)?))?,
            picture: row
                .get::<_, Option<String>>(5)?
                .map(|picture| serde_json::from_str(&picture))
                .transpose()?,
            is_halved: row.get(9)?,
            error: row.get(6)?,
            created_at_ms: row.get(7)?,
            updated_at_ms: row.get(8)?,
        })
    })())
}

fn installed_agent(agents: &Path, program: &Path) -> Option<(String, String)> {
    let mut parts = program.strip_prefix(agents).ok()?.components();
    let agent = parts.next()?.as_os_str().to_str()?.to_owned();
    let version = parts.next()?.as_os_str().to_str()?.to_owned();
    parts.next()?;
    Some((agent, version))
}

fn refused(operation_id: &str, refusal: &str, said: &str) -> Value {
    json!({"operation_id": operation_id, "state": "refused", "refusal": refusal, "error": said})
}
