use crate::{
    computer::{ScreenAction, character_symbol},
    controller::private_dir,
    driving::Driving,
    harness::Sandbox,
    pictures::MAX_PICTURE_BYTES,
    state::StateStore,
    tasks::TaskState,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::Engine;
use rmcp::{
    Peer, ServiceExt,
    model::{CallToolRequestParams, CallToolResult, ContentBlock},
    service::{QuitReason, RoleClient, RunningServiceCancellationToken},
    transport::TokioChildProcess,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    os::{
        fd::OwnedFd,
        unix::fs::{MetadataExt, PermissionsExt},
    },
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, watch};

pub const SCREEN_WIDTH: u16 = 1280;
pub const SCREEN_HEIGHT: u16 = 800;
pub const SCREEN_SOCKETS: &str = "/tmp/.X11-unix";
pub const GOBLIN_DISPLAY: u16 = 47;
pub const SCREEN_MEDIA_TYPE: &str = "image/png";
const SCREENS_FOLDER: &str = "screens";
const SOCKETS_FOLDER: &str = "x11";
pub const ENDED_FILE: &str = "ended";
pub const STOPPED_ANSWERING: &str = "the display stopped answering";
const ENDED_REASON_BYTES: u64 = 1024;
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
    closing: std::sync::Mutex<Option<RunningServiceCancellationToken>>,
    ended: Arc<watch::Sender<Option<String>>>,
    watching: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Screen {
    async fn call(&self, tool: &'static str, arguments: Value) -> Result<CallToolResult> {
        let arguments = arguments
            .as_object()
            .cloned()
            .context("a screen request is an object")?;
        let Ok(answered) = tokio::time::timeout(
            ANSWER_LIMIT,
            self.peer
                .call_tool(CallToolRequestParams::new(tool).with_arguments(arguments)),
        )
        .await
        else {
            self.fail(STOPPED_ANSWERING).await;
            bail!(
                "{STOPPED_ANSWERING}, so Goblins ended this screen; the next action starts a fresh one"
            );
        };
        let result = answered.map_err(|_| anyhow!("the goblin screen's answer was lost"))?;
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
        !self.peer.is_transport_closed() && self.ended.borrow().is_none()
    }

    pub fn ended(&self) -> watch::Receiver<Option<String>> {
        self.ended.subscribe()
    }

    pub async fn fail(&self, reason: &str) {
        end_with(&self.ended, reason);
        self.close();
        let _ = self.stopped().await;
    }

    async fn stopped(&self) -> std::result::Result<(), tokio::task::JoinError> {
        let mut watching = self.watching.lock().await;
        let Some(task) = watching.as_mut() else {
            return Ok(());
        };
        let stopped = task.await;
        *watching = None;
        stopped
    }

    pub fn process_id(&self) -> Option<u32> {
        self.process_id
    }

    async fn end(&self) -> Result<()> {
        self.close();
        self.stopped().await?;
        empty_sockets(&self.folder.join(SOCKETS_FOLDER))
    }

    fn close(&self) {
        if let Some(closing) = self
            .closing
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take()
        {
            closing.cancel();
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn display_variable(number: u16) -> String {
    format!(":{number}")
}

#[cfg(target_os = "linux")]
pub fn display_abstract_name(number: u16) -> String {
    format!("{SCREEN_SOCKETS}/X{number}")
}

pub struct DisplayName {
    pub number: u16,
    held: std::result::Result<OwnedFd, String>,
}

static HELD_NAMES: std::sync::Mutex<BTreeMap<u16, Arc<DisplayName>>> =
    std::sync::Mutex::new(BTreeMap::new());

impl DisplayName {
    pub fn hold(number: u16) -> Arc<Self> {
        let mut held = HELD_NAMES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        held.entry(number)
            .or_insert_with(|| {
                Arc::new(Self {
                    number,
                    held: hold_name(number),
                })
            })
            .clone()
    }

    pub fn refusal(&self) -> Option<&str> {
        self.held.as_ref().err().map(String::as_str)
    }
}

pub fn display_is_held(number: u16) -> bool {
    HELD_NAMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&number)
        .is_some_and(|name| name.held.is_ok())
}

#[cfg(target_os = "linux")]
fn hold_name(number: u16) -> std::result::Result<OwnedFd, String> {
    bind_without_listening(&display_abstract_name(number)).map_err(|error| {
        format!(
            "the abstract socket name @{} of the goblin display is taken ({error}), so a program other than Goblins could stand in for a quest's screen; no goblin screen starts until that program has stopped and Goblins has restarted",
            display_abstract_name(number)
        )
    })
}

#[cfg(not(target_os = "linux"))]
fn hold_name(_: u16) -> std::result::Result<OwnedFd, String> {
    Err(
        "a goblin screen needs an abstract socket name for its display, which only Linux has"
            .into(),
    )
}

#[cfg(target_os = "linux")]
pub fn bind_without_listening(name: &str) -> std::io::Result<OwnedFd> {
    use std::os::fd::FromRawFd;
    let descriptor =
        unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
    if descriptor < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let socket = unsafe { OwnedFd::from_raw_fd(descriptor) };
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let name = name.as_bytes();
    if name.len() + 1 > address.sun_path.len() {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    }
    for (slot, byte) in address.sun_path[1..].iter_mut().zip(name) {
        *slot = *byte as libc::c_char;
    }
    let length = std::mem::size_of::<libc::sa_family_t>() + 1 + name.len();
    let bound = unsafe {
        libc::bind(
            descriptor,
            std::ptr::from_ref(&address).cast::<libc::sockaddr>(),
            libc::socklen_t::try_from(length).map_err(std::io::Error::other)?,
        )
    };
    if bound != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(socket)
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

fn end_with(ended: &watch::Sender<Option<String>>, reason: &str) {
    ended.send_if_modified(|ended| {
        let is_first = ended.is_none();
        if is_first {
            *ended = Some(reason.to_owned());
        }
        is_first
    });
}

fn ended_reason(sockets: &Path) -> String {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    let mut said = Vec::new();
    let read = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(sockets.join(ENDED_FILE))
        .and_then(|file| file.take(ENDED_REASON_BYTES).read_to_end(&mut said));
    let said = String::from_utf8_lossy(&said);
    match read {
        Ok(_) if !said.trim().is_empty() => said.trim().to_owned(),
        _ => "the screen's connector stopped without saying why".into(),
    }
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

type ScreenSlot = Arc<Mutex<Option<Arc<Screen>>>>;

pub struct ScreenService {
    store: StateStore,
    state_dir: PathBuf,
    sandbox: Arc<Sandbox>,
    connector: Vec<String>,
    display: Arc<DisplayName>,
    screens: Mutex<BTreeMap<String, ScreenSlot>>,
}

impl ScreenService {
    pub fn new(
        store: StateStore,
        state_dir: &Path,
        sandbox: Arc<Sandbox>,
        connector: Vec<String>,
        display: Arc<DisplayName>,
    ) -> Result<Arc<Self>> {
        let screens = state_dir.join(SCREENS_FOLDER);
        private_dir(&screens)?;
        Ok(Arc::new(Self {
            store,
            state_dir: state_dir.to_owned(),
            sandbox,
            connector,
            display,
            screens: Mutex::new(BTreeMap::new()),
        }))
    }

    pub fn display(&self) -> &DisplayName {
        &self.display
    }

    async fn slot(&self, project_id: &str) -> ScreenSlot {
        self.screens
            .lock()
            .await
            .entry(project_id.to_owned())
            .or_default()
            .clone()
    }

    async fn latest(&self, project_id: &str) -> Option<Arc<Screen>> {
        let slot = self.screens.lock().await.get(project_id).cloned()?;
        slot.lock().await.clone()
    }

    pub async fn running(&self, project_id: &str) -> Option<Arc<Screen>> {
        self.latest(project_id)
            .await
            .filter(|screen| screen.is_running())
    }

    pub async fn ended(&self, project_id: &str) -> Option<String> {
        self.latest(project_id)
            .await
            .and_then(|screen| screen.ended.borrow().clone())
    }

    pub async fn open(&self, project_id: &str, cwd: &Path) -> Result<Arc<Screen>> {
        if let Some(refusal) = self.display.refusal() {
            return Err(anyhow!("{refusal}"));
        }
        let slot = self.slot(project_id).await;
        let mut held = slot.lock().await;
        if let Some(screen) = held.as_ref().filter(|screen| screen.is_running()) {
            return Ok(screen.clone());
        }
        if let Some(ended) = held.take() {
            ended.end().await?;
        }
        let state = self.state_dir.canonicalize()?;
        let sockets = screen_sockets(&state, &cwd.canonicalize()?)?
            .context("a goblin screen belongs to a quest's own worktree")?;
        empty_sockets(&sockets)?;
        let folder = sockets
            .parent()
            .context("a screen's sockets sit in its folder")?
            .to_owned();
        let argv = self.sandbox.screen_launch(
            &sockets,
            &self.connector,
            self.display.number,
            SCREEN_WIDTH,
            SCREEN_HEIGHT,
        )?;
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
        let peer = service.peer().clone();
        let closing = service.cancellation_token();
        let ended = Arc::new(watch::Sender::new(None));
        let ending = ended.clone();
        let watched = sockets.clone();
        let watching = tokio::spawn(async move {
            let reason = match service.waiting().await {
                Ok(QuitReason::Cancelled) => "Goblins closed the screen".to_owned(),
                _ => ended_reason(&watched),
            };
            end_with(&ending, &reason);
        });
        let screen = Arc::new(Screen {
            project_id: project_id.into(),
            width: SCREEN_WIDTH,
            height: SCREEN_HEIGHT,
            driving: Driving::default(),
            folder,
            process_id,
            peer,
            closing: std::sync::Mutex::new(Some(closing)),
            ended,
            watching: Mutex::new(Some(watching)),
        });
        *held = Some(screen.clone());
        Ok(screen)
    }

    pub async fn stop(&self, project_id: &str) -> Result<bool> {
        let Some(slot) = self.screens.lock().await.get(project_id).cloned() else {
            return Ok(false);
        };
        let Some(screen) = slot.lock().await.take() else {
            return Ok(false);
        };
        screen.end().await?;
        Ok(true)
    }

    pub async fn stop_all(&self) -> Result<()> {
        let projects = self
            .screens
            .lock()
            .await
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for project in projects {
            self.stop(&project).await?;
        }
        Ok(())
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_taken_display_name_refuses_screens() {
        let number = 4403;
        let _impostor = bind_without_listening(&display_abstract_name(number)).unwrap();
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let quest = state.join("worktrees/main/quest-1");
        std::fs::create_dir_all(&quest).unwrap();
        let store = StateStore::open(root.path().join("state.sqlite3")).unwrap();
        let sandbox = Sandbox::start(Path::new("bwrap"), root.path().join("home")).await;

        let name = DisplayName::hold(number);
        let screens = ScreenService::new(
            store,
            &state,
            sandbox.clone(),
            vec!["/bin/false".into()],
            name.clone(),
        )
        .unwrap();
        let Err(refused) = screens.open("quest-1", &quest).await else {
            panic!("a screen started while its display name was taken");
        };

        let reason = name.refusal().unwrap();
        assert!(reason.contains("@/tmp/.X11-unix/X4403"), "{reason}");
        assert!(refused.to_string().contains("is taken"), "{refused}");
        assert!(!display_is_held(number));
        assert_eq!(sandbox.status(), &crate::harness::SandboxStatus::Ready);
        assert!(screens.running("quest-1").await.is_none());
    }
}
