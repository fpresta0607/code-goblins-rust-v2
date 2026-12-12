pub mod kernel;

use crate::{
    browser::{Cdp, Chromium},
    projects::{ProjectService, raster},
    session::SessionService,
    state::StateStore,
};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use kernel::{Kernel, Listener, Proc};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

pub const SITE_PICTURE_WIDTH: u32 = 640;
pub const SITE_PICTURE_HEIGHT: u32 = 400;
pub const MAX_SITE_PICTURE_BYTES: usize = 192 * 1024;
pub const KEPT_PICTURES: usize = 48;
pub const LISTED_SITES: usize = 24;
pub const MAX_GOBLINS: usize = 64;
const SCAN_EVERY_MS: i64 = 5_000;
const PICTURE_AGE_MS: i64 = 10 * 60 * 1000;
const PICTURE_RETRY_MS: i64 = 60 * 1000;
const LOAD_LIMIT: Duration = Duration::from_secs(10);
const CAPTURE_LIMIT: Duration = Duration::from_secs(30);
const PICTURE_QUALITIES: [u8; 3] = [80, 60, 40];
const MAX_NAME_CHARS: usize = 256;
const ACTIVE_QUEST_STATES: &str =
    "'preparing','planning','implementing','verifying','repairing','reviewing','cancelling'";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SiteList {
    pub scanned_at_ms: i64,
    pub truncated: bool,
    pub sites: Vec<Site>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Site {
    pub id: String,
    pub project_id: String,
    pub quest_id: Option<String>,
    pub address: String,
    pub name: Option<String>,
    pub name_from: Option<NameFrom>,
    pub started_by: StartedBy,
    pub goblins: Vec<String>,
    pub answers: Option<bool>,
    pub checked_at_ms: i64,
    pub picture: Option<SitePicture>,
    #[serde(skip)]
    pub folder: PathBuf,
    #[serde(skip)]
    pub(crate) listeners: Vec<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameFrom {
    Page,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartedBy {
    pub kind: StarterKind,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StarterKind {
    Goblin,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SitePicture {
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    pub taken_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    pub pid: u32,
    pub folder: PathBuf,
    pub project_id: String,
    pub quest_id: Option<String>,
    pub started_by: StartedBy,
}

#[derive(Debug, Clone, Default)]
struct Check {
    answers: Option<bool>,
    checked_at_ms: Option<i64>,
    name: Option<String>,
    picture: Option<SitePicture>,
    tried_at_ms: Option<i64>,
}

#[derive(Default)]
struct Known {
    scanned_at_ms: Option<i64>,
    sites: Vec<Site>,
    first_seen: BTreeMap<String, i64>,
    checks: BTreeMap<String, Check>,
}

#[derive(Default)]
pub struct SitePictures {
    kept: Mutex<VecDeque<(String, Arc<Vec<u8>>)>>,
}

impl SitePictures {
    pub fn keep(&self, bytes: Vec<u8>) -> Result<String> {
        ensure!(
            bytes.len() <= MAX_SITE_PICTURE_BYTES,
            "a site picture is at most {} KiB",
            MAX_SITE_PICTURE_BYTES / 1024
        );
        ensure!(
            raster(&bytes)? == ("image/jpeg", SITE_PICTURE_WIDTH, SITE_PICTURE_HEIGHT),
            "a site picture is a {SITE_PICTURE_WIDTH} by {SITE_PICTURE_HEIGHT} JPEG"
        );
        let sha256 = hex::encode(Sha256::digest(&bytes));
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if !kept.iter().any(|(digest, _)| *digest == sha256) {
            kept.push_back((sha256.clone(), Arc::new(bytes)));
            while kept.len() > KEPT_PICTURES {
                kept.pop_front();
            }
        }
        Ok(sha256)
    }

    pub fn get(&self, sha256: &str) -> Option<Arc<Vec<u8>>> {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(digest, _)| digest == sha256)
            .map(|(_, bytes)| bytes.clone())
    }

    fn has(&self, sha256: &str) -> bool {
        self.get(sha256).is_some()
    }
}

pub fn loopback_address(address: &str) -> Result<url::Url> {
    let parsed = url::Url::parse(address).context("not an address")?;
    let is_loopback = match parsed.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    };
    ensure!(
        parsed.scheme() == "http"
            && is_loopback
            && parsed.port().is_some()
            && parsed.username().is_empty()
            && parsed.password().is_none(),
        "only a local site on this machine's loopback address opens here"
    );
    Ok(parsed)
}

fn address_of(listeners: &[Listener]) -> std::net::SocketAddr {
    let dialed = listeners
        .iter()
        .filter_map(|listener| kernel::dialed(listener.ip))
        .find(IpAddr::is_ipv4)
        .unwrap_or(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST));
    std::net::SocketAddr::new(dialed, listeners[0].port)
}

fn site_id(root: &Root, port: u16) -> String {
    let digest = Sha256::digest(format!("{}\n{}\n{port}", root.pid, root.folder.display()));
    hex::encode(&digest[..8])
}

fn same_origin(left: &str, right: &str) -> bool {
    match (url::Url::parse(left), url::Url::parse(right)) {
        (Ok(left), Ok(right)) => left.origin() == right.origin(),
        _ => false,
    }
}

fn plain_name(title: &str) -> Option<String> {
    let name: String = title
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

struct Captured {
    answers: bool,
    name: Option<String>,
    picture: Option<Vec<u8>>,
}

pub struct SiteService {
    pub(crate) store: StateStore,
    sessions: Arc<SessionService>,
    projects: Arc<ProjectService>,
    chromium: Chromium,
    kernel: Arc<dyn Kernel>,
    known: tokio::sync::Mutex<Known>,
    pictures: SitePictures,
    capturing: Arc<tokio::sync::Mutex<()>>,
}

impl SiteService {
    pub fn new(
        store: StateStore,
        sessions: Arc<SessionService>,
        projects: Arc<ProjectService>,
        chromium: Chromium,
    ) -> Arc<Self> {
        Self::with_kernel(store, sessions, projects, chromium, Arc::new(Proc))
    }

    pub fn with_kernel(
        store: StateStore,
        sessions: Arc<SessionService>,
        projects: Arc<ProjectService>,
        chromium: Chromium,
        kernel: Arc<dyn Kernel>,
    ) -> Arc<Self> {
        Arc::new(Self {
            chromium: chromium.with_store(&store),
            store,
            sessions,
            projects,
            kernel,
            known: tokio::sync::Mutex::new(Known::default()),
            pictures: SitePictures::default(),
            capturing: Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    pub fn now_ms(&self) -> i64 {
        self.store.now_ms()
    }

    pub fn chromium(&self) -> &Chromium {
        &self.chromium
    }

    pub fn picture(&self, sha256: &str) -> Option<Arc<Vec<u8>>> {
        self.pictures.get(sha256)
    }

    pub async fn list(self: &Arc<Self>, project_id: Option<&str>) -> Result<SiteList> {
        let (list, wanted) = {
            let mut known = self.known.lock().await;
            self.refresh(&mut known).await?;
            let now = self.store.now_ms();
            let mut sites: Vec<Site> = known
                .sites
                .iter()
                .filter(|site| project_id.is_none_or(|wanted| site.project_id == wanted))
                .cloned()
                .collect();
            let truncated = sites.len() > LISTED_SITES;
            sites.truncate(LISTED_SITES);
            let wanted: Vec<Site> = sites
                .iter()
                .filter(|site| {
                    let check = known.checks.get(&site.id);
                    let tried = check.and_then(|check| check.tried_at_ms);
                    let taken = check
                        .and_then(|check| check.picture.as_ref())
                        .map(|picture| picture.taken_at_ms);
                    self.chromium.is_installed()
                        && tried.is_none_or(|tried| now - tried >= PICTURE_RETRY_MS)
                        && taken.is_none_or(|taken| now - taken >= PICTURE_AGE_MS)
                })
                .cloned()
                .collect();
            for site in &wanted {
                known.checks.entry(site.id.clone()).or_default().tried_at_ms = Some(now);
            }
            for site in &mut sites {
                self.annotate(site, &known);
            }
            (
                SiteList {
                    scanned_at_ms: known.scanned_at_ms.unwrap_or(now),
                    truncated,
                    sites,
                },
                wanted,
            )
        };
        self.photograph(wanted);
        Ok(list)
    }

    pub async fn site_at(&self, project_id: &str, address: &str) -> Result<Option<Site>> {
        let mut known = self.known.lock().await;
        self.refresh(&mut known).await?;
        let found = known
            .sites
            .iter()
            .find(|site| site.project_id == project_id && same_origin(&site.address, address))
            .cloned();
        Ok(found.map(|mut site| {
            self.annotate(&mut site, &known);
            site
        }))
    }

    fn annotate(&self, site: &mut Site, known: &Known) {
        let first_seen = known.first_seen.get(&site.id).copied().unwrap_or_default();
        let check = known.checks.get(&site.id).cloned().unwrap_or_default();
        site.answers = check.answers;
        site.checked_at_ms = check.checked_at_ms.unwrap_or(first_seen);
        site.name_from = check.name.as_ref().map(|_| NameFrom::Page);
        site.name = check.name;
        site.picture = check
            .picture
            .filter(|picture| self.pictures.has(&picture.sha256));
    }

    async fn refresh(&self, known: &mut Known) -> Result<()> {
        let now = self.store.now_ms();
        if known
            .scanned_at_ms
            .is_some_and(|scanned| now - scanned < SCAN_EVERY_MS)
        {
            return Ok(());
        }
        let roots = self.roots().await?;
        let pids: Vec<u32> = roots.iter().map(|root| root.pid).collect();
        let reader = self.kernel.clone();
        let engine = std::process::id();
        let scanned = self
            .store
            .tasks
            .spawn_blocking(move || kernel::scan(reader.as_ref(), &pids, engine))
            .await?;
        known.scanned_at_ms = Some(now);
        let owned = scanned.unwrap_or_else(|over| {
            eprintln!("local sites: the scan passed its {over:?} cap, so no site is listed");
            Vec::new()
        });
        let mut found: BTreeMap<(usize, u16), Vec<kernel::Owned>> = BTreeMap::new();
        for owned in owned {
            found
                .entry((owned.root, owned.listener.port))
                .or_default()
                .push(owned);
        }
        let mut sites = Vec::new();
        let mut seen_ports = std::collections::BTreeSet::new();
        for ((index, port), owned) in found {
            if !seen_ports.insert(port) {
                continue;
            }
            let root = &roots[index];
            let listeners: Vec<Listener> = owned.iter().map(|entry| entry.listener).collect();
            let address = address_of(&listeners);
            let inodes = owned
                .iter()
                .filter(|entry| kernel::dialed(entry.listener.ip) == Some(address.ip()))
                .map(|entry| entry.inode)
                .collect();
            let id = site_id(root, port);
            known.first_seen.entry(id.clone()).or_insert(now);
            sites.push(Site {
                goblins: goblins_of(&self.store, root).await?,
                id,
                project_id: root.project_id.clone(),
                quest_id: root.quest_id.clone(),
                address: format!("http://{address}/"),
                listeners: inodes,
                name: None,
                name_from: None,
                started_by: root.started_by.clone(),
                answers: None,
                checked_at_ms: now,
                picture: None,
                folder: root.folder.clone(),
            });
        }
        known
            .first_seen
            .retain(|id, _| sites.iter().any(|site| site.id == *id));
        known
            .checks
            .retain(|id, _| sites.iter().any(|site| site.id == *id));
        sites.sort_by(|left, right| {
            known.first_seen[&right.id]
                .cmp(&known.first_seen[&left.id])
                .then_with(|| left.id.cmp(&right.id))
        });
        known.sites = sites;
        Ok(())
    }

    pub async fn roots(&self) -> Result<Vec<Root>> {
        let mut roots = Vec::new();
        for record in self.sessions.list().await? {
            let pid = record
                .terminal
                .as_ref()
                .and_then(|terminal| terminal.get("pid"))
                .and_then(Value::as_u64)
                .and_then(|pid| u32::try_from(pid).ok());
            let (Some(pid), "running") = (pid, record.launch_state.as_str()) else {
                continue;
            };
            let Some(project_id) = self.projects.owner_of(&record.cwd).await? else {
                continue;
            };
            let folder = record.cwd.to_string_lossy().into_owned();
            let session = record.id.clone();
            let (quest_id, goblin) = self
                .store
                .call(move |db, _| {
                    let quest: Option<String> = db
                        .query_row(
                            "SELECT id FROM autonomous_tasks_v1 WHERE json_extract(stored,'$.record.worktree.path')=?1",
                            [&folder],
                            |row| row.get(0),
                        )
                        .optional()?;
                    let goblin: Option<String> = db
                        .query_row(
                            "SELECT chat_id FROM harness_turns WHERE json_extract(stored,'$.record.session_id')=?1
                             UNION ALL SELECT chat_id FROM harness_takeovers WHERE json_extract(stored,'$.record.session_id')=?1
                             LIMIT 1",
                            [&session],
                            |row| row.get(0),
                        )
                        .optional()?;
                    Ok((quest, goblin))
                })
                .await?;
            roots.push(Root {
                pid,
                folder: record.cwd,
                project_id,
                quest_id,
                started_by: match goblin {
                    Some(chat_id) => StartedBy {
                        kind: StarterKind::Goblin,
                        id: chat_id,
                    },
                    None => StartedBy {
                        kind: StarterKind::Terminal,
                        id: record.id,
                    },
                },
            });
        }
        Ok(roots)
    }

    pub fn pictures(&self) -> &SitePictures {
        &self.pictures
    }

    pub async fn pictures_settled(&self) {
        drop(self.capturing.lock().await);
    }

    fn photograph(self: &Arc<Self>, wanted: Vec<Site>) {
        if wanted.is_empty() {
            return;
        }
        let Ok(turn) = self.capturing.clone().try_lock_owned() else {
            return;
        };
        let service = self.clone();
        self.store.tasks.spawn(async move {
            let _turn = turn;
            for site in wanted {
                let captured = tokio::select! {
                    biased;
                    () = service.store.shutdown.cancelled() => break,
                    captured = service.capture(&site) => captured,
                };
                service.remember(&site.id, captured).await;
            }
        });
    }

    async fn remember(&self, id: &str, captured: Result<Captured>) {
        let now = self.store.now_ms();
        let mut known = self.known.lock().await;
        let Some(check) = known.checks.get_mut(id) else {
            return;
        };
        let captured = match captured {
            Ok(captured) => captured,
            Err(error) => {
                eprintln!("site picture: {error:#}");
                return;
            }
        };
        check.checked_at_ms = Some(now);
        check.answers = Some(captured.answers);
        if captured.name.is_some() {
            check.name = captured.name;
        }
        if let Some(bytes) = captured.picture
            && let Ok(sha256) = self.pictures.keep(bytes)
        {
            check.picture = Some(SitePicture {
                sha256,
                width: SITE_PICTURE_WIDTH,
                height: SITE_PICTURE_HEIGHT,
                taken_at_ms: now,
            });
        }
    }

    async fn capture(&self, site: &Site) -> Result<Captured> {
        let address = &site.address;
        loopback_address(address)?;
        ensure!(
            self.known
                .lock()
                .await
                .sites
                .iter()
                .any(|current| current.id == site.id && current.listeners == site.listeners),
            "only a running site of a project is pictured"
        );
        let (cdp, lease) = self.chromium.lease(&site.project_id).await?;
        let _permit = lease.allow_site(address, &site.listeners)?;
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
        let taken = tokio::time::timeout(CAPTURE_LIMIT, picture_in(&cdp, &context, address)).await;
        let _ = cdp
            .call(
                "Target.disposeBrowserContext",
                json!({"browserContextId": context}),
                None,
            )
            .await;
        drop(lease);
        match taken {
            Ok(taken) => taken,
            Err(_) => bail!("the site did not draw its first screen in time"),
        }
    }

    pub async fn edits_mark(&self, site: &Site) -> Result<(i64, i64)> {
        let folder = site.folder.to_string_lossy().into_owned();
        let project_id = site.project_id.clone();
        Ok(self
            .store
            .call(move |db, _| {
                let turns: Option<i64> = db.query_row(
                    "SELECT MAX(json_extract(t.stored,'$.record.updated_at_ms')) FROM harness_turns t
                     JOIN harness_chats c ON c.id=t.chat_id
                     WHERE json_extract(c.stored,'$.spec.cwd')=?1
                       AND json_extract(t.stored,'$.record.state') IN ('completed','failed','cancelled')",
                    [&folder],
                    |row| row.get(0),
                )?;
                let landed: Option<i64> = db.query_row(
                    "SELECT MAX(seq) FROM merge_train_ends_v1 WHERE project_id=?1 AND state='landed'",
                    [&project_id],
                    |row| row.get(0),
                )?;
                Ok((turns.unwrap_or_default(), landed.unwrap_or_default()))
            })
            .await?)
    }

    pub async fn folder_digest(&self, site: &Site) -> Result<String> {
        let repo = self.projects.repo(&site.folder).await?;
        let status = crate::projects::git_read(
            &repo,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=all",
            ],
            1024 * 1024,
        )
        .await?
        .checked()?;
        let folder = site.folder.clone();
        self.store
            .tasks
            .spawn_blocking(move || {
                let mut digest = Sha256::new();
                for entry in status.split(|byte| *byte == 0) {
                    if entry.starts_with(b"# branch.") && !entry.starts_with(b"# branch.oid ") {
                        continue;
                    }
                    digest.update(entry);
                    digest.update([0]);
                    let Some(path) = std::str::from_utf8(entry).ok().and_then(changed_path) else {
                        continue;
                    };
                    if let Ok(seen) = std::fs::symlink_metadata(folder.join(path)) {
                        digest.update(seen.len().to_le_bytes());
                        if let Ok(modified) = seen.modified()
                            && let Ok(since) = modified.duration_since(std::time::UNIX_EPOCH)
                        {
                            digest.update(since.as_nanos().to_le_bytes());
                        }
                    }
                }
                hex::encode(digest.finalize())
            })
            .await
            .context("the folder digest stopped")
    }
}

pub async fn goblins_of(store: &StateStore, root: &Root) -> Result<Vec<String>> {
    let project_id = root.project_id.clone();
    let quest_id = root.quest_id.clone();
    let folder = root.folder.to_string_lossy().into_owned();
    let mut goblins: Vec<String> = store
        .call(move |db, _| {
            let mut statement = db.prepare(&format!(
                "SELECT chat_id FROM (
                   SELECT s.chat_id AS chat_id,s.started_at_ms AS since FROM task_sessions_v1 s
                   JOIN autonomous_tasks_v1 t ON t.id=s.task_id
                   WHERE s.project_id=?1 AND (?2 IS NULL OR s.task_id=?2)
                     AND json_extract(t.stored,'$.record.state') IN ({ACTIVE_QUEST_STATES})
                   UNION
                   SELECT c.id,json_extract(c.stored,'$.created_at_ms') FROM harness_chats c
                   WHERE json_extract(c.stored,'$.spec.cwd')=?3
                     AND c.id NOT IN (SELECT chat_id FROM task_sessions_v1)
                     AND c.id NOT IN (SELECT chat_id FROM portfolio_ceo_v1)
                     AND c.id NOT IN (SELECT chat_id FROM portfolio_ceo_history_v1))
                 ORDER BY since,chat_id LIMIT {MAX_GOBLINS}"
            ))?;
            let rows = statement
                .query_map(params![project_id, quest_id, folder], |row| row.get(0))?
                .collect::<std::result::Result<Vec<String>, _>>()?;
            Ok(rows)
        })
        .await?;
    if root.started_by.kind == StarterKind::Goblin {
        goblins.retain(|chat_id| *chat_id != root.started_by.id);
        goblins.insert(0, root.started_by.id.clone());
        goblins.truncate(MAX_GOBLINS);
    }
    Ok(goblins)
}

fn changed_path(entry: &str) -> Option<&str> {
    let fields = match entry.as_bytes().first()? {
        b'1' => 9,
        b'2' => 10,
        b'u' => 11,
        b'?' => 2,
        _ => return None,
    };
    entry.splitn(fields, ' ').nth(fields - 1)
}

async fn picture_in(cdp: &Cdp, context: &str, address: &str) -> Result<Captured> {
    let target = cdp
        .call(
            "Target.createTarget",
            json!({"url": "about:blank", "browserContextId": context}),
            None,
        )
        .await?["targetId"]
        .as_str()
        .context("the browser gave no page")?
        .to_owned();
    let session = cdp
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
    let mut heard = cdp.events();
    cdp.call("Page.enable", json!({}), page).await?;
    cdp.call(
        "Emulation.setDeviceMetricsOverride",
        json!({"width": SITE_PICTURE_WIDTH, "height": SITE_PICTURE_HEIGHT, "deviceScaleFactor": 1, "mobile": false}),
        page,
    )
    .await?;
    let navigated = cdp
        .call("Page.navigate", json!({"url": address}), page)
        .await?;
    if navigated.get("errorText").and_then(Value::as_str).is_some() {
        return Ok(Captured {
            answers: false,
            name: None,
            picture: None,
        });
    }
    let _ = tokio::time::timeout(LOAD_LIMIT, async {
        loop {
            match heard.recv().await {
                Ok(event)
                    if event.method == "Page.loadEventFired"
                        && event.session_id.as_deref() == Some(session.as_str()) =>
                {
                    break;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                _ => {}
            }
        }
    })
    .await;
    let title = cdp
        .call(
            "Runtime.evaluate",
            json!({"expression": "document.title", "returnByValue": true}),
            page,
        )
        .await?;
    let name = title["result"]["value"].as_str().and_then(plain_name);
    let mut picture = None;
    for quality in PICTURE_QUALITIES {
        let shot = cdp
            .call(
                "Page.captureScreenshot",
                json!({"format": "jpeg", "quality": quality}),
                page,
            )
            .await?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(
            shot["data"]
                .as_str()
                .context("the browser gave no picture")?,
        )?;
        if bytes.len() <= MAX_SITE_PICTURE_BYTES {
            picture = Some(bytes);
            break;
        }
    }
    Ok(Captured {
        answers: true,
        name,
        picture,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(width: u32, height: u32, padding: usize, mark: u8) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08];
        bytes.extend((height as u16).to_be_bytes());
        bytes.extend((width as u16).to_be_bytes());
        bytes.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        bytes.extend([0xff, 0xfe]);
        bytes.extend(((padding + 3) as u16).to_be_bytes());
        bytes.push(mark);
        bytes.extend(std::iter::repeat_n(0u8, padding));
        bytes.extend([0xff, 0xd9]);
        bytes
    }

    #[test]
    fn the_picture_store_keeps_the_newest_forty_eight() {
        let pictures = SitePictures::default();
        let digests: Vec<String> = (0..=KEPT_PICTURES as u8)
            .map(|mark| {
                pictures
                    .keep(jpeg(SITE_PICTURE_WIDTH, SITE_PICTURE_HEIGHT, 8, mark))
                    .unwrap()
            })
            .collect();

        assert!(pictures.get(&digests[0]).is_none(), "the oldest went");
        assert!(
            digests[1..]
                .iter()
                .all(|digest| pictures.get(digest).is_some())
        );
    }

    #[test]
    fn the_picture_store_refuses_what_is_not_a_site_picture() {
        let pictures = SitePictures::default();
        let cases = [
            (
                "too large",
                jpeg(
                    SITE_PICTURE_WIDTH,
                    SITE_PICTURE_HEIGHT,
                    MAX_SITE_PICTURE_BYTES,
                    1,
                ),
            ),
            ("wrong size", jpeg(800, 600, 8, 2)),
            ("not a JPEG", b"\x89PNG\r\n\x1a\n".to_vec()),
        ];

        for (case, bytes) in cases {
            assert!(pictures.keep(bytes).is_err(), "{case}");
        }
    }

    #[test]
    fn a_picture_is_refused_for_an_address_off_loopback() {
        for address in [
            "http://192.168.1.20:3000/",
            "https://example.com/",
            "http://example.com:80/",
            "file:///etc/passwd",
            "http://user:secret@127.0.0.1:3000/",
            "http://127.0.0.1/",
        ] {
            assert!(loopback_address(address).is_err(), "{address}");
        }
        for address in [
            "http://127.0.0.1:5173/",
            "http://[::1]:5173/",
            "http://localhost:8080/a",
        ] {
            assert!(loopback_address(address).is_ok(), "{address}");
        }
    }

    #[test]
    fn an_address_prefers_the_ipv4_loopback_a_listener_answers_on() {
        let listener = |ip: &str| Listener {
            ip: ip.parse().unwrap(),
            port: 5173,
        };

        assert_eq!(address_of(&[listener("::1")]).to_string(), "[::1]:5173");
        assert_eq!(
            address_of(&[listener("::1"), listener("127.0.0.1")]).to_string(),
            "127.0.0.1:5173"
        );
        assert_eq!(address_of(&[listener("::")]).to_string(), "[::1]:5173");
        assert_eq!(
            address_of(&[listener("0.0.0.0")]).to_string(),
            "127.0.0.1:5173"
        );
    }

    #[test]
    fn a_v6_only_wildcard_is_dialed_on_its_own_loopback_not_the_engine_port() {
        use kernel::tests::{ENGINE, Recorded, tcp};
        let kernel = Recorded::default();
        kernel.file("/proc/net/tcp", &tcp(&[("0100007F:1F90", "0A", 100)]));
        kernel.file(
            "/proc/net/tcp6",
            &tcp(&[("00000000000000000000000000000000:1F90", "0A", 200)]),
        );
        kernel.process(ENGINE, 1, &[100]);
        kernel.process(10, 1, &[200]);

        let owned = kernel::scan(&kernel, &[10], ENGINE).unwrap();
        let listeners: Vec<Listener> = owned.iter().map(|owned| owned.listener).collect();

        assert_eq!(address_of(&listeners).to_string(), "[::1]:8080");
    }

    #[test]
    fn a_changed_path_is_read_from_each_kind_of_status_entry() {
        let cases = [
            (
                "1 .M N... 100644 100644 100644 a b index.html",
                Some("index.html"),
            ),
            (
                "2 R. N... 100644 100644 100644 a b R100 new name.css",
                Some("new name.css"),
            ),
            ("? notes/new file.md", Some("notes/new file.md")),
            ("# branch.oid 0123", None),
        ];

        for (entry, path) in cases {
            assert_eq!(changed_path(entry), path, "{entry}");
        }
    }
}
