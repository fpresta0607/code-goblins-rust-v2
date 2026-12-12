use crate::{
    browser::{Cdp, Event, Lease, Permit},
    sites::{Site, SiteService, StarterKind, loopback_address},
};
use anyhow::{Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicI64, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{broadcast, watch},
    task::JoinHandle,
};

pub const PAGE_WIDTH: u32 = 1280;
pub const PAGE_HEIGHT: u32 = 800;
pub const MAX_OWNER_TABS: usize = 4;
pub const MAX_FRAME_BYTES: usize = 512 * 1024;
pub const OWNER_QUIET_MS: i64 = 30_000;
pub const KEPT_AFTER_LAST_VIEWER: Duration = Duration::from_secs(60);
pub const ONLY_LOCAL_SITES: &str = "Only this project's running local sites open here";
pub const TABS_FULL: &str = "Close a tab first; four are open";
const RELOAD_CHECK_EVERY: Duration = Duration::from_secs(2);
const FRAME_QUALITY: u8 = 70;
const HEARD_NOTICES: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TabView {
    pub id: String,
    pub owner: &'static str,
    pub chat_id: Option<String>,
    pub title: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Notice {
    Ready {
        width: u32,
        height: u32,
    },
    Tabs {
        tabs: Vec<TabView>,
        shown: Option<String>,
    },
    Page {
        tab: String,
        address: String,
        can_back: bool,
        can_forward: bool,
        local: Option<bool>,
        started_by_chat_id: Option<String>,
    },
    Refused {
        address: String,
        reason: String,
    },
    Closed {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoTo {
    Back,
    Forward,
    Reload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerAction {
    Down,
    Up,
    Move,
    Wheel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    None,
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pointer {
    pub action: PointerAction,
    pub x: u32,
    pub y: u32,
    pub button: PointerButton,
    pub clicks: u8,
    pub delta_x: i32,
    pub delta_y: i32,
    pub modifiers: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyAction {
    Down,
    Up,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub action: KeyAction,
    pub key: String,
    pub code: String,
    pub text: String,
    pub modifiers: u8,
}

struct Tab {
    id: String,
    target: String,
    session: String,
    address: String,
    title: String,
    can_back: bool,
    can_forward: bool,
    site: Option<Site>,
    own_sockets: BTreeMap<String, String>,
    seen: Option<Seen>,
    permits: BTreeMap<String, (Vec<u64>, Permit)>,
}

type Seen = ((i64, i64), String);

impl Tab {
    fn allow(&mut self, lease: &Lease, site: &Site) -> Result<()> {
        if let Some((listeners, _)) = self.permits.get(&site.address) {
            anyhow::ensure!(*listeners == site.listeners, "the local site changed");
        } else {
            self.permits.insert(
                site.address.clone(),
                (
                    site.listeners.clone(),
                    lease.allow_site(&site.address, &site.listeners)?,
                ),
            );
        }
        Ok(())
    }

    fn view(&self) -> TabView {
        TabView {
            id: self.id.clone(),
            owner: "you",
            chat_id: None,
            title: self.title.clone(),
            address: self.address.clone(),
        }
    }

    fn page(&self) -> Notice {
        Notice::Page {
            tab: self.id.clone(),
            address: self.address.clone(),
            can_back: self.can_back,
            can_forward: self.can_forward,
            local: loopback_address(&self.address)
                .ok()
                .map(|_| self.site.is_some()),
            started_by_chat_id: self
                .site
                .as_ref()
                .filter(|site| site.started_by.kind == StarterKind::Goblin)
                .map(|site| site.started_by.id.clone()),
        }
    }
}

#[derive(Default)]
struct Tabs {
    open: Vec<Tab>,
    shown: Option<String>,
}

impl Tabs {
    fn notice(&self) -> Notice {
        Notice::Tabs {
            tabs: self.open.iter().map(Tab::view).collect(),
            shown: self.shown.clone(),
        }
    }

    fn shown(&self) -> Option<&Tab> {
        self.open
            .iter()
            .find(|tab| Some(&tab.id) == self.shown.as_ref())
    }

    fn by_session(&mut self, session: &str) -> Option<&mut Tab> {
        self.open.iter_mut().find(|tab| tab.session == session)
    }
}

pub struct ProjectView {
    project_id: String,
    sites: Arc<SiteService>,
    cdp: Arc<Cdp>,
    lease: Mutex<Option<Lease>>,
    context: String,
    tabs: tokio::sync::Mutex<Tabs>,
    notices: broadcast::Sender<Notice>,
    frames: watch::Sender<Option<Arc<Vec<u8>>>>,
    last_input_ms: AtomicI64,
    next_tab: AtomicU64,
    following: tokio::sync::Mutex<()>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl Drop for ProjectView {
    fn drop(&mut self) {
        for task in self
            .tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
        {
            task.abort();
        }
        if self.sites.store.shutdown.is_cancelled() {
            return;
        }
        let cdp = self.cdp.clone();
        let context = self.context.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            self.sites.store.tasks.spawn_on(
                async move {
                    let _ = cdp
                        .call(
                            "Target.disposeBrowserContext",
                            json!({"browserContextId": context}),
                            None,
                        )
                        .await;
                },
                &runtime,
            );
        }
    }
}

impl ProjectView {
    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    pub async fn opening(&self) -> Vec<Notice> {
        let tabs = self.tabs.lock().await;
        let mut notices = vec![
            Notice::Ready {
                width: PAGE_WIDTH,
                height: PAGE_HEIGHT,
            },
            tabs.notice(),
        ];
        notices.extend(tabs.open.iter().map(Tab::page));
        notices
    }

    pub fn notices(&self) -> broadcast::Receiver<Notice> {
        self.notices.subscribe()
    }

    pub fn frames(&self) -> watch::Receiver<Option<Arc<Vec<u8>>>> {
        self.frames.subscribe()
    }

    fn said_by_owner(&self) {
        self.last_input_ms
            .store(self.sites.now_ms(), Ordering::Relaxed);
    }

    async fn local_site(&self, address: &str) -> Result<Site, String> {
        loopback_address(address).map_err(|_| ONLY_LOCAL_SITES.to_owned())?;
        match self.sites.site_at(&self.project_id, address).await {
            Ok(Some(site)) => Ok(site),
            Ok(None) => Err(ONLY_LOCAL_SITES.into()),
            Err(error) => Err(format!("{error:#}")),
        }
    }

    fn allow(&self, tab: &mut Tab, site: &Site) -> Result<()> {
        let lease = self.lease.lock().unwrap_or_else(PoisonError::into_inner);
        tab.allow(lease.as_ref().context("the browser stopped")?, site)
    }

    fn stop(&self, reason: &str) {
        if self
            .lease
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some()
        {
            self.frames.send_replace(None);
            let _ = self.notices.send(Notice::Closed {
                reason: reason.into(),
            });
        }
    }

    pub async fn new_tab(&self, address: Option<&str>) -> Result<(), String> {
        let site = match address {
            Some(address) => Some(self.local_site(address).await?),
            None => None,
        };
        let id = format!("t{}", self.next_tab.fetch_add(1, Ordering::Relaxed));
        let session = {
            let mut tabs = self.tabs.lock().await;
            if tabs.open.len() >= MAX_OWNER_TABS {
                return Err(TABS_FULL.into());
            }
            let (target, session) = self
                .open_target()
                .await
                .map_err(|error| format!("{error:#}"))?;
            tabs.open.push(Tab {
                id: id.clone(),
                target,
                session: session.clone(),
                address: String::new(),
                title: String::new(),
                can_back: false,
                can_forward: false,
                site: None,
                own_sockets: BTreeMap::new(),
                seen: None,
                permits: BTreeMap::new(),
            });
            session
        };
        self.show(&id).await.map_err(|error| format!("{error:#}"))?;
        if let (Some(site), Some(address)) = (site, address) {
            self.navigate(&session, address, site).await?;
        }
        Ok(())
    }

    async fn open_target(&self) -> Result<(String, String)> {
        let target = self
            .cdp
            .call(
                "Target.createTarget",
                json!({"url": "about:blank", "browserContextId": self.context}),
                None,
            )
            .await?["targetId"]
            .as_str()
            .context("the browser gave no page")?
            .to_owned();
        let session = self
            .cdp
            .call(
                "Target.attachToTarget",
                json!({"targetId": target, "flatten": true}),
                None,
            )
            .await?["sessionId"]
            .as_str()
            .context("the browser gave no page session")?
            .to_owned();
        let page = Some(session.as_str());
        self.cdp.call("Page.enable", json!({}), page).await?;
        self.cdp
            .call("Network.enable", json!({"maxPostDataSize": 0}), page)
            .await?;
        self.cdp
            .call(
                "Fetch.enable",
                json!({"patterns": [{"urlPattern": "*", "requestStage": "Request"}]}),
                page,
            )
            .await?;
        self.cdp
            .call(
                "Emulation.setDeviceMetricsOverride",
                json!({"width": PAGE_WIDTH, "height": PAGE_HEIGHT, "deviceScaleFactor": 1, "mobile": false}),
                page,
            )
            .await?;
        Ok((target, session))
    }

    async fn navigate(&self, session: &str, address: &str, site: Site) -> Result<(), String> {
        if let Some(tab) = self.tabs.lock().await.by_session(session) {
            self.allow(tab, &site).map_err(|error| error.to_string())?;
            tab.site = Some(site);
            tab.seen = None;
        }
        self.cdp
            .call("Page.navigate", json!({"url": address}), Some(session))
            .await
            .map(|_| ())
            .map_err(|error| format!("{error:#}"))
    }

    pub async fn open(&self, address: &str) -> Result<(), String> {
        let site = self.local_site(address).await?;
        let Some(session) = self
            .tabs
            .lock()
            .await
            .shown()
            .map(|tab| tab.session.clone())
        else {
            return self.new_tab(Some(address)).await;
        };
        self.said_by_owner();
        self.navigate(&session, address, site).await
    }

    pub async fn go(&self, to: GoTo) -> Result<()> {
        let Some(session) = self
            .tabs
            .lock()
            .await
            .shown()
            .map(|tab| tab.session.clone())
        else {
            return Ok(());
        };
        self.said_by_owner();
        let page = Some(session.as_str());
        if to == GoTo::Reload {
            self.cdp.call("Page.reload", json!({}), page).await?;
            return Ok(());
        }
        let history = self
            .cdp
            .call("Page.getNavigationHistory", json!({}), page)
            .await?;
        let current = history["currentIndex"].as_i64().unwrap_or_default();
        let wanted = if to == GoTo::Back {
            current - 1
        } else {
            current + 1
        };
        let entry = usize::try_from(wanted)
            .ok()
            .and_then(|index| history["entries"].get(index))
            .and_then(|entry| entry["id"].as_i64());
        if let Some(entry) = entry {
            self.cdp
                .call(
                    "Page.navigateToHistoryEntry",
                    json!({"entryId": entry}),
                    page,
                )
                .await?;
        }
        Ok(())
    }

    pub async fn show(&self, id: &str) -> Result<()> {
        let (before, after) = {
            let mut tabs = self.tabs.lock().await;
            let Some(after) = tabs
                .open
                .iter()
                .find(|tab| tab.id == id)
                .map(|tab| tab.session.clone())
            else {
                return Ok(());
            };
            let before = tabs.shown().map(|tab| tab.session.clone());
            tabs.shown = Some(id.to_owned());
            let _ = self.notices.send(tabs.notice());
            (before, after)
        };
        if let Some(before) = before.filter(|before| *before != after) {
            let _ = self
                .cdp
                .call("Page.stopScreencast", json!({}), Some(&before))
                .await;
        }
        self.frames.send_replace(None);
        self.cdp
            .call(
                "Page.startScreencast",
                json!({"format": "jpeg", "quality": FRAME_QUALITY, "maxWidth": PAGE_WIDTH, "maxHeight": PAGE_HEIGHT}),
                Some(&after),
            )
            .await?;
        Ok(())
    }

    pub async fn close(&self, id: &str) -> Result<()> {
        let (target, next) = {
            let mut tabs = self.tabs.lock().await;
            let Some(index) = tabs.open.iter().position(|tab| tab.id == id) else {
                return Ok(());
            };
            let closed = tabs.open.remove(index);
            let next = if tabs.shown.as_deref() == Some(id) {
                tabs.shown = None;
                tabs.open.last().map(|tab| tab.id.clone())
            } else {
                None
            };
            let _ = self.notices.send(tabs.notice());
            if tabs.open.is_empty() {
                self.stop("The last browser tab closed");
                return Ok(());
            }
            (closed.target, next)
        };
        let _ = self
            .cdp
            .call("Target.closeTarget", json!({"targetId": target}), None)
            .await;
        if let Some(next) = next {
            self.show(&next).await?;
        } else if self.tabs.lock().await.shown.is_none() {
            self.frames.send_replace(None);
        }
        Ok(())
    }

    pub async fn pointer(&self, pointer: Pointer) -> Result<()> {
        let Some(session) = self
            .tabs
            .lock()
            .await
            .shown()
            .map(|tab| tab.session.clone())
        else {
            return Ok(());
        };
        if pointer.action != PointerAction::Move {
            self.said_by_owner();
        }
        let kind = match pointer.action {
            PointerAction::Down => "mousePressed",
            PointerAction::Up => "mouseReleased",
            PointerAction::Move => "mouseMoved",
            PointerAction::Wheel => "mouseWheel",
        };
        let button = match pointer.button {
            PointerButton::None => "none",
            PointerButton::Left => "left",
            PointerButton::Middle => "middle",
            PointerButton::Right => "right",
        };
        self.cdp
            .call(
                "Input.dispatchMouseEvent",
                json!({
                    "type": kind,
                    "x": pointer.x.min(PAGE_WIDTH - 1),
                    "y": pointer.y.min(PAGE_HEIGHT - 1),
                    "button": button,
                    "clickCount": pointer.clicks.min(3),
                    "deltaX": pointer.delta_x,
                    "deltaY": pointer.delta_y,
                    "modifiers": pointer.modifiers & 15,
                }),
                Some(&session),
            )
            .await?;
        Ok(())
    }

    pub async fn key(&self, key: Key) -> Result<()> {
        let Some(session) = self
            .tabs
            .lock()
            .await
            .shown()
            .map(|tab| tab.session.clone())
        else {
            return Ok(());
        };
        self.said_by_owner();
        let kind = match (key.action, key.text.is_empty()) {
            (KeyAction::Up, _) => "keyUp",
            (KeyAction::Down, true) => "rawKeyDown",
            (KeyAction::Down, false) => "keyDown",
        };
        let mut event = json!({
            "type": kind,
            "key": key.key,
            "code": key.code,
            "modifiers": key.modifiers & 15,
        });
        if key.action == KeyAction::Down && !key.text.is_empty() {
            event["text"] = key.text.into();
        }
        if let Some(code) = virtual_key(&event["key"]) {
            event["windowsVirtualKeyCode"] = code.into();
        }
        self.cdp
            .call("Input.dispatchKeyEvent", event, Some(&session))
            .await?;
        Ok(())
    }

    async fn heard(&self, event: Event) -> Result<()> {
        let Some(session) = event.session_id.as_deref() else {
            return Ok(());
        };
        match event.method.as_str() {
            "Page.screencastFrame" => {
                let is_shown = self
                    .tabs
                    .lock()
                    .await
                    .shown()
                    .is_some_and(|tab| tab.session == session);
                let frame = event.params["data"]
                    .as_str()
                    .and_then(|data| base64::engine::general_purpose::STANDARD.decode(data).ok())
                    .filter(|frame| frame.len() <= MAX_FRAME_BYTES);
                if is_shown && let Some(frame) = frame {
                    self.frames.send_replace(Some(Arc::new(frame)));
                }
                self.cdp
                    .call(
                        "Page.screencastFrameAck",
                        json!({"sessionId": event.params["sessionId"]}),
                        Some(session),
                    )
                    .await?;
            }
            "Page.frameNavigated" if event.params["frame"]["parentId"].is_null() => {
                let address = event.params["frame"]["url"].as_str().unwrap_or_default();
                self.arrived(session, address).await?;
            }
            "Page.navigatedWithinDocument" => {
                let address = event.params["url"].as_str().unwrap_or_default();
                self.arrived(session, address).await?;
            }
            "Network.webSocketCreated" => {
                let mut tabs = self.tabs.lock().await;
                if let Some(tab) = tabs.by_session(session) {
                    let address = event.params["url"].as_str().unwrap_or_default();
                    if same_host_and_port(address, &tab.address) {
                        tab.own_sockets.insert(
                            event.params["requestId"]
                                .as_str()
                                .unwrap_or_default()
                                .into(),
                            address.into(),
                        );
                    }
                }
            }
            "Network.webSocketClosed" => {
                if let Some(tab) = self.tabs.lock().await.by_session(session) {
                    tab.own_sockets
                        .remove(event.params["requestId"].as_str().unwrap_or_default());
                }
            }
            "Fetch.requestPaused" => {
                let address = event.params["request"]["url"].as_str().unwrap_or_default();
                let mut answer = json!({"requestId": event.params["requestId"]});
                let is_allowed = if is_inert(address) {
                    true
                } else if let Ok(site) = self.local_site(address).await {
                    self.tabs
                        .lock()
                        .await
                        .by_session(session)
                        .is_some_and(|tab| self.allow(tab, &site).is_ok())
                } else {
                    false
                };
                if is_allowed {
                    self.cdp
                        .call("Fetch.continueRequest", answer, Some(session))
                        .await?;
                } else {
                    answer["errorReason"] = "BlockedByClient".into();
                    self.cdp
                        .call("Fetch.failRequest", answer, Some(session))
                        .await?;
                    let _ = self.notices.send(Notice::Refused {
                        address: address.chars().take(4096).collect(),
                        reason: ONLY_LOCAL_SITES.into(),
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn reread(&self) -> Result<()> {
        let sessions: Vec<String> = self
            .tabs
            .lock()
            .await
            .open
            .iter()
            .map(|tab| tab.session.clone())
            .collect();
        for session in sessions {
            let history = self
                .cdp
                .call("Page.getNavigationHistory", json!({}), Some(&session))
                .await?;
            let current = usize::try_from(history["currentIndex"].as_i64().unwrap_or_default())
                .unwrap_or_default();
            let address = history["entries"][current]["url"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            self.arrived(&session, &address).await?;
        }
        Ok(())
    }

    async fn retitled(&self, target: &str, title: &str) {
        let mut tabs = self.tabs.lock().await;
        let Some(tab) = tabs.open.iter_mut().find(|tab| tab.target == target) else {
            return;
        };
        let title: String = title
            .chars()
            .filter(|character| !character.is_control())
            .take(256)
            .collect();
        if tab.title != title {
            tab.title = title;
            let _ = self.notices.send(tabs.notice());
        }
    }

    async fn arrived(&self, session: &str, address: &str) -> Result<()> {
        let history = self
            .cdp
            .call("Page.getNavigationHistory", json!({}), Some(session))
            .await?;
        let current = history["currentIndex"].as_i64().unwrap_or_default();
        let entries = history["entries"].as_array().map_or(0, Vec::len) as i64;
        let site = self
            .sites
            .site_at(&self.project_id, address)
            .await
            .unwrap_or_default();
        let mut tabs = self.tabs.lock().await;
        let Some(tab) = tabs.by_session(session) else {
            return Ok(());
        };
        if !same_host_and_port(&tab.address, address) {
            tab.own_sockets.clear();
            tab.seen = None;
        }
        tab.address = address.chars().take(4096).collect();
        tab.can_back = current > 0;
        tab.can_forward = current + 1 < entries;
        tab.site = site;
        let page = tab.page();
        let _ = self.notices.send(tabs.notice());
        let _ = self.notices.send(page);
        Ok(())
    }

    async fn release_stopped_sites(&self) {
        let held: Vec<_> = self
            .tabs
            .lock()
            .await
            .open
            .iter()
            .flat_map(|tab| {
                tab.permits.iter().map(|(address, (listeners, _))| {
                    (tab.session.clone(), address.clone(), listeners.clone())
                })
            })
            .collect();
        if held.is_empty() {
            return;
        }
        for (session, address, listeners) in held {
            if !matches!(
                self.sites.site_at(&self.project_id, &address).await,
                Ok(Some(site)) if site.listeners == listeners
            ) && let Some(tab) = self.tabs.lock().await.by_session(&session)
            {
                tab.permits.remove(&address);
            }
        }
        let mut tabs = self.tabs.lock().await;
        if tabs.open.iter().all(|tab| tab.permits.is_empty()) {
            tabs.open.clear();
            tabs.shown = None;
            let _ = self.notices.send(tabs.notice());
            self.stop("The local site stopped");
        }
    }

    pub async fn follow_edits(&self) -> Result<()> {
        let _following = self.following.lock().await;
        self.release_stopped_sites().await;
        let watched: Vec<(String, Site, Option<Seen>, bool)> = self
            .tabs
            .lock()
            .await
            .open
            .iter()
            .filter_map(|tab| {
                tab.site.clone().map(|site| {
                    (
                        tab.session.clone(),
                        site,
                        tab.seen.clone(),
                        !tab.own_sockets.is_empty(),
                    )
                })
            })
            .collect();
        for (session, site, seen, keeps_socket) in watched {
            let mark = self.sites.edits_mark(&site).await?;
            if seen.as_ref().is_some_and(|(seen, _)| *seen == mark) {
                continue;
            }
            let is_quiet =
                self.sites.now_ms() - self.last_input_ms.load(Ordering::Relaxed) >= OWNER_QUIET_MS;
            if seen.is_some() && !is_quiet {
                continue;
            }
            let digest = self.sites.folder_digest(&site).await?;
            let changed = seen.as_ref().is_some_and(|(_, before)| *before != digest);
            if let Some(tab) = self.tabs.lock().await.by_session(&session) {
                tab.seen = Some((mark, digest));
            }
            if changed && !keeps_socket {
                self.cdp
                    .call("Page.reload", json!({}), Some(&session))
                    .await?;
            }
        }
        Ok(())
    }
}

fn is_inert(address: &str) -> bool {
    ["data:", "blob:", "about:"].iter().any(|scheme| {
        address.len() >= scheme.len() && address[..scheme.len()].eq_ignore_ascii_case(scheme)
    })
}

fn same_host_and_port(left: &str, right: &str) -> bool {
    match (url::Url::parse(left), url::Url::parse(right)) {
        (Ok(left), Ok(right)) => {
            left.host() == right.host()
                && left.port_or_known_default() == right.port_or_known_default()
        }
        _ => false,
    }
}

fn virtual_key(key: &Value) -> Option<u32> {
    Some(match key.as_str()? {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" => 13,
        "Escape" => 27,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Delete" => 46,
        _ => return None,
    })
}

struct Kept {
    view: Arc<ProjectView>,
    viewers: usize,
    generation: u64,
}

#[derive(Default)]
struct Views {
    kept: tokio::sync::Mutex<BTreeMap<String, Kept>>,
    returned: tokio::sync::Notify,
}

pub struct Viewing {
    view: Arc<ProjectView>,
    views: Arc<Views>,
}

impl std::ops::Deref for Viewing {
    type Target = ProjectView;
    fn deref(&self) -> &ProjectView {
        &self.view
    }
}

impl Drop for Viewing {
    fn drop(&mut self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let views = self.views.clone();
        let view = self.view.clone();
        self.view.sites.store.tasks.spawn_on(async move {
            let project_id = view.project_id.clone();
            let generation = {
                let mut kept = views.kept.lock().await;
                let Some(kept) = kept
                    .get_mut(&project_id)
                    .filter(|kept| Arc::ptr_eq(&kept.view, &view))
                else {
                    return;
                };
                kept.viewers -= 1;
                kept.generation += 1;
                if kept.viewers > 0 {
                    return;
                }
                kept.generation
            };
            tokio::select! {
                () = view.sites.store.shutdown.cancelled() => {}
                _ = tokio::time::timeout(KEPT_AFTER_LAST_VIEWER, views.returned.notified()) => {}
            }
            let mut kept = views.kept.lock().await;
            if kept
                .get(&project_id)
                .is_some_and(|kept| kept.viewers == 0 && kept.generation == generation)
            {
                kept.remove(&project_id);
            }
        }, &runtime);
    }
}

pub struct SiteTabs {
    sites: Arc<SiteService>,
    views: Arc<Views>,
}

impl SiteTabs {
    pub fn new(sites: Arc<SiteService>) -> Self {
        Self {
            sites,
            views: Arc::default(),
        }
    }

    pub async fn view(&self, project_id: &str) -> Result<Viewing> {
        let mut views = self.views.kept.lock().await;
        anyhow::ensure!(
            !self.sites.store.shutdown.is_cancelled(),
            "the engine is stopping"
        );
        if let Some(kept) = views.get_mut(project_id)
            && !kept.view.cdp.is_closed()
            && kept
                .view
                .lease
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some()
        {
            kept.viewers += 1;
            kept.generation += 1;
            self.views.returned.notify_waiters();
            return Ok(Viewing {
                view: kept.view.clone(),
                views: self.views.clone(),
            });
        }
        let (cdp, lease) = self.sites.chromium().lease(project_id).await?;
        let context = cdp
            .call(
                "Target.createBrowserContext",
                lease.context_parameters(),
                None,
            )
            .await?["browserContextId"]
            .as_str()
            .context("the browser gave no context")?
            .to_owned();
        let (notices, _) = broadcast::channel(HEARD_NOTICES);
        let (frames, _) = watch::channel(None);
        let view = Arc::new(ProjectView {
            project_id: project_id.to_owned(),
            sites: self.sites.clone(),
            cdp: cdp.clone(),
            lease: Mutex::new(Some(lease)),
            context,
            tabs: tokio::sync::Mutex::new(Tabs::default()),
            notices,
            frames,
            last_input_ms: AtomicI64::new(0),
            next_tab: AtomicU64::new(1),
            following: tokio::sync::Mutex::new(()),
            tasks: Mutex::new(Vec::new()),
        });
        let mut heard = cdp.events();
        let listening = Arc::downgrade(&view);
        let shutdown = self.sites.store.shutdown.clone();
        let listen = self.sites.store.tasks.spawn(async move {
            loop {
                let event = tokio::select! {
                    biased;
                    () = shutdown.cancelled() => None,
                    _ = cdp.closed() => None,
                    event = heard.recv() => Some(event),
                };
                let Some(event) = event else {
                    if let Some(view) = listening.upgrade() {
                        view.stop("the browser stopped");
                    }
                    break;
                };
                let event = match event {
                    Ok(event) => event,
                    Err(broadcast::error::RecvError::Lagged(missed)) => {
                        eprintln!("browser tabs missed {missed} browser events");
                        if let Some(view) = listening.upgrade()
                            && let Err(error) = view.reread().await
                        {
                            eprintln!("browser tabs: {error:#}");
                        }
                        continue;
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                let Some(view) = listening.upgrade() else {
                    break;
                };
                if event.method == "Target.targetInfoChanged" {
                    let info = &event.params["targetInfo"];
                    view.retitled(
                        info["targetId"].as_str().unwrap_or_default(),
                        info["title"].as_str().unwrap_or_default(),
                    )
                    .await;
                } else if let Err(error) = view.heard(event).await {
                    eprintln!("browser tabs: {error:#}");
                }
            }
        });
        let following = Arc::downgrade(&view);
        let shutdown = self.sites.store.shutdown.clone();
        let follow = self.sites.store.tasks.spawn(async move {
            let mut said = String::new();
            let mut checks = tokio::time::interval(RELOAD_CHECK_EVERY);
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    _ = checks.tick() => {}
                }
                let Some(view) = following.upgrade() else {
                    break;
                };
                let failure = match tokio::select! {
                    () = shutdown.cancelled() => break,
                    result = view.follow_edits() => result,
                } {
                    Ok(()) => String::new(),
                    Err(error) => format!("{error:#}"),
                };
                if !failure.is_empty() && failure != said {
                    eprintln!("browser reload check for {}: {failure}", view.project_id);
                }
                said = failure;
            }
        });
        view.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend([listen, follow]);
        views.insert(
            project_id.to_owned(),
            Kept {
                view: view.clone(),
                viewers: 1,
                generation: 0,
            },
        );
        Ok(Viewing {
            view,
            views: self.views.clone(),
        })
    }
}
