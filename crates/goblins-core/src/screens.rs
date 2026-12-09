use crate::{
    computer::{ScreenAction, character_symbol},
    controller::private_dir,
    driving::Driving,
    harness::Sandbox,
    pictures::MAX_PICTURE_BYTES,
    state::StateStore,
    tasks::TaskState,
};
use anyhow::{Context, Result, anyhow, ensure};
use base64::Engine;
use rmcp::{
    Peer, ServiceExt,
    model::{CallToolRequestParams, CallToolResult, ContentBlock},
    service::{RoleClient, RunningService},
    transport::TokioChildProcess,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::sync::Mutex;

pub const SCREEN_WIDTH: u16 = 1280;
pub const SCREEN_HEIGHT: u16 = 800;
pub const SCREEN_SOCKETS: &str = "/tmp/.X11-unix";
pub const SCREEN_DISPLAY: &str = ":0";
pub const SCREEN_MEDIA_TYPE: &str = "image/png";
const SCREENS_FOLDER: &str = "screens";
const SOCKETS_FOLDER: &str = "x11";
const START_LIMIT: Duration = Duration::from_secs(20);
const ANSWER_LIMIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OwnerInput {
    Pointer { x: u16, y: u16 },
    Button { button: u8, is_pressed: bool },
    Key { symbol: u32, is_pressed: bool },
}

impl OwnerInput {
    pub fn check(&self, width: u16, height: u16) -> Result<()> {
        match self {
            Self::Pointer { x, y } => ensure!(
                *x < width && *y < height,
                "the pointer must stay on the screen"
            ),
            Self::Button { button, .. } => {
                ensure!((1..=7).contains(button), "a pointer has buttons 1 to 7")
            }
            Self::Key { symbol, .. } => ensure!(*symbol != 0, "a key needs a symbol"),
        }
        Ok(())
    }
}

pub fn browser_key_symbol(key: &str) -> Option<u32> {
    let named = match key {
        "Enter" => 0xff0d,
        "Tab" => 0xff09,
        "Escape" => 0xff1b,
        "Backspace" => 0xff08,
        "Delete" => 0xffff,
        "Home" => 0xff50,
        "ArrowLeft" => 0xff51,
        "ArrowUp" => 0xff52,
        "ArrowRight" => 0xff53,
        "ArrowDown" => 0xff54,
        "PageUp" => 0xff55,
        "PageDown" => 0xff56,
        "End" => 0xff57,
        "Insert" => 0xff63,
        "Shift" => 0xffe1,
        "Control" => 0xffe3,
        "Alt" => 0xffe9,
        "Meta" => 0xffeb,
        _ => {
            if let Some(number) = key
                .strip_prefix('F')
                .and_then(|number| number.parse::<u32>().ok())
                .filter(|number| (1..=12).contains(number))
            {
                return Some(0xffbd + number);
            }
            let mut characters = key.chars();
            return match (characters.next(), characters.next()) {
                (Some(character), None) if !character.is_control() => {
                    Some(character_symbol(character))
                }
                _ => None,
            };
        }
    };
    Some(named)
}

pub struct Screen {
    pub project_id: String,
    pub width: u16,
    pub height: u16,
    pub driving: Driving,
    folder: PathBuf,
    process_id: Option<u32>,
    peer: Peer<RoleClient>,
    service: Mutex<Option<RunningService<RoleClient, ()>>>,
}

impl Screen {
    async fn call(&self, tool: &'static str, arguments: Value) -> Result<CallToolResult> {
        let arguments = arguments
            .as_object()
            .cloned()
            .context("a screen request is an object")?;
        let result = tokio::time::timeout(
            ANSWER_LIMIT,
            self.peer
                .call_tool(CallToolRequestParams::new(tool).with_arguments(arguments)),
        )
        .await
        .context("the goblin screen gave no answer in time")?
        .map_err(|_| anyhow!("the goblin screen's answer was lost"))?;
        if result.is_error == Some(true) {
            let said = result
                .content
                .iter()
                .find_map(|block| match block {
                    ContentBlock::Text(text) => Some(text.text.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            return Err(anyhow!("the goblin screen refused: {said}"));
        }
        Ok(result)
    }

    async fn picture(&self, tool: &'static str, arguments: Value) -> Result<Vec<u8>> {
        let result = self.call(tool, arguments).await?;
        let data = result
            .content
            .iter()
            .find_map(|block| match block {
                ContentBlock::Image(image) => Some(image.data.as_str()),
                _ => None,
            })
            .context("the goblin screen answered without a picture")?;
        ensure!(
            data.len() <= MAX_PICTURE_BYTES.div_ceil(3) * 4,
            "the goblin screen's picture is larger than its limit"
        );
        Ok(base64::engine::general_purpose::STANDARD.decode(data)?)
    }

    pub async fn act(&self, action: &ScreenAction) -> Result<Vec<u8>> {
        self.picture("act", serde_json::to_value(action)?).await
    }

    pub async fn frame(&self) -> Result<Vec<u8>> {
        self.picture("frame", Value::Object(Default::default()))
            .await
    }

    pub async fn input(&self, input: OwnerInput) -> Result<()> {
        ensure!(
            self.driving.is_owner(),
            "the owner's input reaches the screen only after he takes control"
        );
        input.check(self.width, self.height)?;
        self.call("input", serde_json::to_value(input)?).await?;
        Ok(())
    }

    pub fn is_running(&self) -> bool {
        !self.peer.is_transport_closed()
    }

    pub fn process_id(&self) -> Option<u32> {
        self.process_id
    }

    async fn end(&self) -> Result<()> {
        if let Some(mut service) = self.service.lock().await.take() {
            service.close().await?;
        }
        remove_folder(&self.folder)
    }
}

pub fn screen_folder(state: &Path, cwd: &Path) -> Option<PathBuf> {
    let inside = cwd.strip_prefix(state.join("worktrees")).ok()?;
    let parts = inside.components().collect::<Vec<_>>();
    (parts.len() == 2
        && parts
            .iter()
            .all(|part| matches!(part, Component::Normal(_))))
    .then(|| state.join(SCREENS_FOLDER).join(inside))
}

pub(crate) fn screen_sockets(state: &Path, cwd: &Path) -> Result<Option<PathBuf>> {
    let Some(folder) = screen_folder(state, cwd) else {
        return Ok(None);
    };
    private_dir(&state.join(SCREENS_FOLDER))?;
    private_dir(&folder)?;
    let sockets = folder.join(SOCKETS_FOLDER);
    sockets_folder(&sockets)?;
    Ok(Some(sockets))
}

fn sockets_folder(sockets: &Path) -> Result<()> {
    match std::fs::symlink_metadata(sockets) {
        Ok(found) => {
            ensure!(
                found.is_dir() && found.uid() == unsafe { libc::geteuid() },
                "a screen's socket folder must be a folder of this account"
            );
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(sockets)?;
        }
        Err(error) => return Err(error.into()),
    }
    std::fs::set_permissions(sockets, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn empty_sockets(sockets: &Path) -> Result<()> {
    for entry in std::fs::read_dir(sockets)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

pub struct ScreenService {
    store: StateStore,
    state_dir: PathBuf,
    sandbox: Arc<Sandbox>,
    connector: Vec<String>,
    screens: Mutex<BTreeMap<String, Arc<Screen>>>,
}

impl ScreenService {
    pub fn new(
        store: StateStore,
        state_dir: &Path,
        sandbox: Arc<Sandbox>,
        connector: Vec<String>,
    ) -> Result<Arc<Self>> {
        let screens = state_dir.join(SCREENS_FOLDER);
        remove_folder(&screens)?;
        private_dir(&screens)?;
        Ok(Arc::new(Self {
            store,
            state_dir: state_dir.to_owned(),
            sandbox,
            connector,
            screens: Mutex::new(BTreeMap::new()),
        }))
    }

    pub async fn running(&self, project_id: &str) -> Option<Arc<Screen>> {
        self.screens
            .lock()
            .await
            .get(project_id)
            .filter(|screen| screen.is_running())
            .cloned()
    }

    pub async fn open(&self, project_id: &str, cwd: &Path) -> Result<Arc<Screen>> {
        let mut screens = self.screens.lock().await;
        if let Some(screen) = screens.get(project_id).filter(|screen| screen.is_running()) {
            return Ok(screen.clone());
        }
        if let Some(ended) = screens.remove(project_id) {
            ended.end().await?;
        }
        let state = self.state_dir.canonicalize()?;
        let sockets = screen_sockets(&state, &cwd.canonicalize()?)?
            .context("a goblin screen belongs to a quest's own worktree")?;
        empty_sockets(&sockets)?;
        let argv =
            self.sandbox
                .screen_launch(&sockets, &self.connector, SCREEN_WIDTH, SCREEN_HEIGHT)?;
        let (program, arguments) = argv.split_first().context("the screen has no program")?;
        let mut command = crate::agents::async_agent_process(program);
        command.args(arguments);
        let (transport, _) = TokioChildProcess::builder(command)
            .stderr(Stdio::null())
            .spawn()?;
        let process_id = transport.id();
        let service = tokio::time::timeout(START_LIMIT, ().serve(transport))
            .await
            .context("the goblin screen did not start in time")?
            .map_err(|_| anyhow!("the goblin screen did not start"))?;
        let screen = Arc::new(Screen {
            project_id: project_id.into(),
            width: SCREEN_WIDTH,
            height: SCREEN_HEIGHT,
            driving: Driving::default(),
            folder: sockets
                .parent()
                .context("a screen's sockets sit in its folder")?
                .to_owned(),
            process_id,
            peer: service.peer().clone(),
            service: Mutex::new(Some(service)),
        });
        screens.insert(project_id.into(), screen.clone());
        Ok(screen)
    }

    pub async fn stop(&self, project_id: &str) -> Result<bool> {
        let Some(screen) = self.screens.lock().await.remove(project_id) else {
            return Ok(false);
        };
        screen.end().await?;
        Ok(true)
    }

    pub async fn end_finished(&self) -> Result<usize> {
        let projects = self
            .screens
            .lock()
            .await
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        let mut ended = 0;
        for project_id in projects {
            let project = project_id.clone();
            let states = self
                .store
                .call(move |db, _| {
                    let mut statement = db.prepare(
                        "SELECT json_extract(stored,'$.record.state') FROM autonomous_tasks_v1 WHERE json_extract(stored,'$.record.worktree_project_id')=?1",
                    )?;
                    let states = statement
                        .query_map([project], |row| row.get::<_, Option<String>>(0))?
                        .collect::<std::result::Result<Vec<_>, _>>()?;
                    Ok(states)
                })
                .await?;
            let is_live = states.into_iter().flatten().any(|state| {
                serde_json::from_value::<TaskState>(Value::String(state))
                    .is_ok_and(TaskState::active)
            });
            if !is_live && self.stop(&project_id).await? {
                ended += 1;
            }
        }
        Ok(ended)
    }
}

fn remove_folder(folder: &Path) -> Result<()> {
    match std::fs::remove_dir_all(folder) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}
