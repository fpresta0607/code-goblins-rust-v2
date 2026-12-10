//! Where the owner keeps projects: finding that folder, browsing to another,
//! and starting a project in it. Only folder names leave this module, and the
//! only things it ever creates are the default projects folder and a new
//! project's folder with its repository.

use crate::workspace::Repo;
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};

pub const MAX_LISTED: usize = 500;
const MAX_SCANNED: usize = 5_000;
const LISTING_TIME: Duration = Duration::from_secs(3);
const DISCOVERY_TIME: Duration = Duration::from_secs(4);
const MAX_NAME_CHARACTERS: usize = 100;
const NEW_FOLDER_NAME: &str = "Projects";
const USUAL_FOLDERS: [&str; 12] = [
    "dev",
    "projects",
    "code",
    "src",
    "repos",
    "git",
    "github",
    "source/repos",
    "documents/github",
    "documents/projects",
    "workspace",
    "developer",
];

/// A Windows drive as the Linux side mounts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub letter: char,
    pub mount: PathBuf,
}

/// The parts of this computer a project folder can be in. A Windows home and
/// drives exist only inside WSL.
#[derive(Debug, Clone)]
pub struct Machine {
    pub home: PathBuf,
    pub windows_home: Option<PathBuf>,
    pub drives: Vec<Drive>,
}

/// A folder by the path the engine uses and the name its owner knows it by.
#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    pub path: PathBuf,
    pub shown: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Shortcut {
    pub name: String,
    #[serde(flatten)]
    pub folder: Folder,
}

#[derive(Debug, Clone, Serialize)]
pub struct Places {
    pub suggested: Option<Folder>,
    /// The folder `create_default` makes.
    pub new_folder: Folder,
    pub shortcuts: Vec<Shortcut>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub shown: String,
    /// Set for a Git repository: when it last changed.
    pub changed_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Contents {
    pub folder: Folder,
    pub parent: Option<Folder>,
    pub folders: Vec<Entry>,
    pub is_truncated: bool,
}

struct Scan {
    folders: Vec<(String, PathBuf)>,
    is_truncated: bool,
}

/// The folders directly inside one, links and hidden folders left out.
fn scan(folder: &Path, limit: usize, until: Instant) -> std::io::Result<Scan> {
    let mut found = Scan {
        folders: Vec::new(),
        is_truncated: false,
    };
    for (scanned, entry) in fs::read_dir(folder)?.enumerate() {
        if scanned == MAX_SCANNED || found.folders.len() == limit || Instant::now() > until {
            found.is_truncated = true;
            break;
        }
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if is_hidden(&name) || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let path = entry.path();
        if fs::read_dir(&path).is_ok() {
            found.folders.push((name, path));
        }
    }
    Ok(found)
}

fn is_hidden(name: &str) -> bool {
    name.starts_with(['.', '$']) || name == "System Volume Information"
}

fn modified_ms(path: &Path) -> Option<u64> {
    let modified = fs::symlink_metadata(path).ok()?.modified().ok()?;
    u64::try_from(modified.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

/// When a repository last changed: a commit, a checkout or staging moves one of
/// these. Nothing is read.
fn repository_changed_ms(folder: &Path) -> Option<u64> {
    let git = folder.join(".git");
    let git_changed = modified_ms(&git)?;
    ["HEAD", "index", "logs/HEAD"]
        .iter()
        .filter_map(|name| modified_ms(&git.join(name)))
        .chain([git_changed])
        .chain(modified_ms(folder))
        .max()
}

fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

fn windows_form(typed: &str) -> Option<(char, &str)> {
    let mut characters = typed.chars();
    let letter = characters.next().filter(char::is_ascii_alphabetic)?;
    if characters.next()? != ':' {
        return None;
    }
    let rest = characters.as_str();
    (rest.is_empty() || rest.starts_with(['\\', '/']))
        .then_some((letter.to_ascii_uppercase(), rest))
}

/// `/proc/mounts` writes a space, a tab and a backslash as three octal digits.
fn unescaped(field: &str) -> String {
    let mut parts = field.split('\\');
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        match part
            .get(..3)
            .and_then(|code| u8::from_str_radix(code, 8).ok())
        {
            Some(byte) => {
                text.push(char::from(byte));
                text.push_str(&part[3..]);
            }
            None => {
                text.push('\\');
                text.push_str(part);
            }
        }
    }
    text
}

fn mounted_drives(mounts: &str) -> Vec<Drive> {
    let mut drives: Vec<Drive> = Vec::new();
    for line in mounts.lines() {
        let mut fields = line.split(' ');
        let (Some(source), Some(mount)) = (fields.next(), fields.next()) else {
            continue;
        };
        let source = unescaped(source);
        let Some((letter, _)) = windows_form(&source) else {
            continue;
        };
        if drives.iter().all(|drive| drive.letter != letter) {
            drives.push(Drive {
                letter,
                mount: PathBuf::from(unescaped(mount)),
            });
        }
    }
    drives.sort_by_key(|drive| drive.letter);
    drives
}

const SHARED_PROFILES: [&str; 4] = ["All Users", "Default", "Default User", "Public"];

/// The signed-in Windows user's folder: what Windows says, else the user whose
/// programs are on the shared PATH, else the only user there is.
fn windows_home(
    machine: &Machine,
    user_profile: Option<&str>,
    path_variable: &str,
) -> Option<PathBuf> {
    if let Some(profile) = user_profile.and_then(|profile| machine.local(profile).ok())
        && profile.is_dir()
    {
        return Some(profile);
    }
    for drive in &machine.drives {
        let users = drive.mount.join("Users");
        let on_path = std::env::split_paths(path_variable).find_map(|entry| {
            let mut parts = entry.strip_prefix(&users).ok()?.components();
            let name = parts.next()?.as_os_str().to_str()?;
            (parts.next()?.as_os_str() == "AppData" && !SHARED_PROFILES.contains(&name))
                .then(|| users.join(name))
        });
        if let Some(profile) = on_path
            && profile.is_dir()
        {
            return Some(profile);
        }
    }
    let system = machine.drives.iter().find(|drive| drive.letter == 'C')?;
    let mut profiles = scan(
        &system.mount.join("Users"),
        MAX_LISTED,
        Instant::now() + LISTING_TIME,
    )
    .ok()?
    .folders
    .into_iter()
    .filter(|(name, path)| {
        !SHARED_PROFILES.contains(&name.as_str()) && path.join("AppData").is_dir()
    });
    let only = profiles.next()?;
    profiles.next().is_none().then_some(only.1)
}

impl Machine {
    pub fn running() -> Self {
        Self::from_facts(
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default(),
            &fs::read_to_string("/proc/mounts").unwrap_or_default(),
            std::env::var("USERPROFILE").ok().as_deref(),
            &std::env::var("PATH").unwrap_or_default(),
        )
    }

    pub fn from_facts(
        home: PathBuf,
        mounts: &str,
        user_profile: Option<&str>,
        path_variable: &str,
    ) -> Self {
        let mut machine = Self {
            home,
            windows_home: None,
            drives: mounted_drives(mounts),
        };
        machine.windows_home = windows_home(&machine, user_profile, path_variable);
        machine
    }

    /// The engine's path for what the owner typed or pasted: `C:\dev`,
    /// `/mnt/c/dev` or `~/dev`.
    pub fn local(&self, typed: &str) -> Result<PathBuf> {
        let typed = typed.trim().trim_matches('"');
        if let Some((letter, rest)) = windows_form(typed) {
            let drive = self
                .drives
                .iter()
                .find(|drive| drive.letter == letter)
                .with_context(|| format!("there is no {letter}: drive here"))?;
            let mut path = drive.mount.clone();
            path.extend(rest.split(['\\', '/']).filter(|part| !part.is_empty()));
            return Ok(path);
        }
        if typed == "~" {
            return Ok(self.home.clone());
        }
        if let Some(rest) = typed.strip_prefix("~/") {
            return Ok(self.home.join(rest));
        }
        ensure!(typed.starts_with('/'), "that is not a whole folder path");
        Ok(PathBuf::from(typed))
    }

    /// A path to register, which may be written the Windows way.
    pub fn local_if_windows(&self, path: &Path) -> Result<PathBuf> {
        match path.to_str() {
            Some(text) if windows_form(text).is_some() => self.local(text),
            _ => Ok(path.to_owned()),
        }
    }

    /// The path as its owner knows it: a Windows folder is never shown mounted.
    pub fn shown(&self, path: &Path) -> String {
        let below = |root: &Path| {
            path.strip_prefix(root).ok().map(|rest| {
                rest.components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
            })
        };
        if let Some((drive, parts)) = self
            .drives
            .iter()
            .find_map(|drive| Some((drive, below(&drive.mount)?)))
        {
            return format!("{}:\\{}", drive.letter, parts.join("\\"));
        }
        if let Some(parts) = below(&self.home) {
            let home = if self.drives.is_empty() {
                "Home"
            } else {
                "Linux home"
            };
            return std::iter::once(home.to_owned())
                .chain(parts)
                .collect::<Vec<_>>()
                .join("/");
        }
        path.to_string_lossy().into_owned()
    }

    fn folder(&self, path: PathBuf) -> Folder {
        Folder {
            shown: self.shown(&path),
            path,
        }
    }

    fn owner_home(&self) -> &Path {
        self.windows_home.as_deref().unwrap_or(&self.home)
    }

    pub fn places(&self) -> Places {
        let mut shortcuts = vec![Shortcut {
            name: "Home".into(),
            folder: self.folder(self.owner_home().to_owned()),
        }];
        shortcuts.extend(self.drives.iter().map(|drive| Shortcut {
            name: format!("{}:", drive.letter),
            folder: self.folder(drive.mount.clone()),
        }));
        Places {
            suggested: self.suggested().map(|path| self.folder(path)),
            new_folder: self.folder(self.owner_home().join(NEW_FOLDER_NAME)),
            shortcuts,
        }
    }

    /// The usual projects folder holding the most repositories, then the one
    /// used last. Only the usual names are looked at, never a whole drive.
    fn suggested(&self) -> Option<PathBuf> {
        let until = Instant::now() + DISCOVERY_TIME;
        let roots = std::iter::once(&self.home)
            .chain(&self.windows_home)
            .chain(self.drives.iter().map(|drive| &drive.mount));
        let mut best: Option<((usize, u64), PathBuf)> = None;
        for root in roots {
            let Ok(top) = scan(root, MAX_LISTED, until) else {
                continue;
            };
            for usual in USUAL_FOLDERS {
                if Instant::now() > until {
                    return best.map(|(_, path)| path);
                }
                let Some(candidate) = named(&top, usual, until) else {
                    continue;
                };
                let Ok(inside) = scan(&candidate, MAX_LISTED, until) else {
                    continue;
                };
                let changed: Vec<u64> = inside
                    .folders
                    .iter()
                    .filter_map(|(_, path)| repository_changed_ms(path))
                    .collect();
                let last_used = changed
                    .iter()
                    .copied()
                    .chain(modified_ms(&candidate))
                    .max()
                    .unwrap_or_default();
                let score = (changed.len(), last_used);
                if best.as_ref().is_none_or(|(kept, _)| score > *kept) {
                    best = Some((score, candidate));
                }
            }
        }
        best.map(|(_, path)| path)
    }

    pub fn contents(&self, typed: &str) -> Result<Contents> {
        let path = self
            .local(typed)?
            .canonicalize()
            .context("that folder does not exist")?;
        let found = scan(&path, MAX_LISTED, Instant::now() + LISTING_TIME)
            .context("that folder cannot be opened")?;
        let is_top = self.drives.iter().any(|drive| drive.mount == path);
        let mut folders: Vec<Entry> = found
            .folders
            .into_iter()
            .map(|(name, path)| Entry {
                name,
                shown: self.shown(&path),
                changed_at_ms: repository_changed_ms(&path),
                path,
            })
            .collect();
        folders.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.name.clone()));
        Ok(Contents {
            parent: path
                .parent()
                .filter(|_| !is_top)
                .map(|parent| self.folder(parent.to_owned())),
            folder: self.folder(path),
            folders,
            is_truncated: found.is_truncated,
        })
    }

    pub fn create_default(&self) -> Result<Folder> {
        let path = create(self.owner_home(), NEW_FOLDER_NAME)?;
        Ok(self.folder(path))
    }

    /// A new folder inside `parent` with an empty repository in it.
    pub fn start_project(&self, parent: &str, name: &str) -> Result<Folder> {
        let parent = self.local(parent)?;
        let path = create(&parent, name.trim())?;
        let initialized = Repo::checkout(&path)
            .git_command()
            .args(["init", "--quiet", "--initial-branch=main"])
            .output()
            .context("run git")
            .and_then(|output| {
                ensure!(
                    output.status.success(),
                    "git could not start a repository: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
                Ok(())
            });
        if let Err(error) = initialized {
            fs::remove_dir_all(&path).context("remove the unfinished project folder")?;
            return Err(error);
        }
        Ok(self.folder(path))
    }
}

/// The folder a usual name such as `source/repos` has under one root, whatever
/// its capitals.
fn named(top: &Scan, usual: &str, until: Instant) -> Option<PathBuf> {
    let find = |scan: &Scan, wanted: &str| {
        scan.folders
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
            .map(|(_, path)| path.clone())
    };
    match usual.split_once('/') {
        None => find(top, usual),
        Some((first, second)) => {
            let inside = scan(&find(top, first)?, MAX_LISTED, until).ok()?;
            find(&inside, second)
        }
    }
}

/// Makes one new folder. A name with a separator, a link in the way or
/// anything already there is refused.
fn create(parent: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        !name.is_empty()
            && name.chars().count() <= MAX_NAME_CHARACTERS
            && !name.starts_with('.')
            && !name.ends_with(['.', ' '])
            && !name
                .chars()
                .any(|character| character.is_control() || "/\\<>:\"|?*".contains(character)),
        "a folder name cannot be empty, start or end with a dot, or hold / \\ < > : \" | ? *"
    );
    ensure!(is_real_folder(parent), "that folder does not exist");
    let path = parent.join(name);
    match fs::create_dir(&path) {
        Ok(()) => Ok(path),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            bail!("something called {name} is already there")
        }
        Err(error) => Err(error).context("create the folder"),
    }
}
