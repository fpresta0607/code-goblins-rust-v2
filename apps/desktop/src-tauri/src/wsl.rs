//! Decisions for running the engine inside WSL2. Nothing here starts a
//! process: `engine_windows` runs the commands and hands their output in, so
//! every decision can be tested with recorded output.
use crate::{
    connection,
    setup::{self, Ended, Names, Subsystem, Wait},
    status::{Checked, Problem, Quiet, Step, Work},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    iter,
    net::SocketAddr,
};
use tauri::Url;

/// Runs inside the distribution, see the file for the lines it answers with.
const HOST_SCRIPT: &str = include_str!("wsl-host.sh");
const SETUP_SCRIPT: &str = include_str!("wsl-setup.sh");
const MARKER: &str = "goblins-host=1";

pub const DISTRIBUTION: &str = "Ubuntu-24.04";
pub const DISTRIBUTION_TITLE: &str = "Ubuntu 24.04 LTS";
const WINDOWS_COMPONENTS: [&str; 2] = ["Windows Subsystem for Linux", "Virtual Machine Platform"];
const RESERVED_LINUX_NAMES: [&str; 52] = [
    "_apt",
    "adm",
    "admin",
    "audio",
    "backup",
    "bin",
    "cdrom",
    "crontab",
    "daemon",
    "dialout",
    "dip",
    "disk",
    "fax",
    "floppy",
    "games",
    "gnats",
    "input",
    "irc",
    "kmem",
    "kvm",
    "list",
    "lp",
    "lxd",
    "mail",
    "man",
    "messagebus",
    "netdev",
    "news",
    "nobody",
    "nogroup",
    "operator",
    "plugdev",
    "polkitd",
    "proxy",
    "render",
    "root",
    "sasl",
    "sgx",
    "shadow",
    "src",
    "staff",
    "sudo",
    "sync",
    "sys",
    "syslog",
    "systemd-journal",
    "tape",
    "tty",
    "users",
    "utmp",
    "uucp",
    "video",
];
const MODERN_WSL: [u32; 3] = [2, 4, 4];
const FIRST_WINDOWS_ELEVEN_BUILD: u32 = 22_000;
const LINUX_USER_FALLBACK: &str = "goblin";
const LINUX_USER_LENGTH: usize = 32;

pub const HERDR_VERSION: &str = "0.1.23";
pub const HERDR_ARCHIVE: &str = "herdr-core-linux-x86_64.tar.gz";
/// Published checksum of the pinned Linux x86_64 archive, the same value the
/// native desktop workflow checks.
pub const HERDR_SHA256: &str = "c2779a183d8dae5183e08a3492b7fcb24e95d5da26386428365a884a9c02066d";

pub const STEP_WSL: Step = Step {
    anchor: "step-wsl",
    line: "Checking Linux support in Windows",
};
pub const STEP_DISTRIBUTION: Step = Step {
    anchor: "step-distribution",
    line: "Starting Ubuntu",
};
pub const STEP_ACCOUNT: Step = Step {
    anchor: "step-account",
    line: "Checking your Linux user",
};
pub const STEP_TOOLS: Step = Step {
    anchor: "step-tools",
    line: "Checking the programs Code Goblins needs",
};
pub const STEP_INSTALL: Step = Step {
    anchor: "step-install",
    line: "Installing the engine in Ubuntu",
};
pub const STEP_HERDR: Step = Step {
    anchor: "step-herdr",
    line: "Placing Herdr Core, which keeps terminals open, beside the engine",
};
pub const STEP_LOOPBACK: Step = Step {
    anchor: "step-loopback",
    line: "Connecting Windows to the engine",
};

#[derive(Debug, PartialEq, Eq)]
pub struct Tool {
    pub command: &'static str,
    pub name: &'static str,
    pub package: &'static str,
}

/// What the engine needs inside the distribution, and the name shown for it.
/// OpenSSL is what the signed-manifest install verifies with.
pub static TOOLS: [Tool; 8] = [
    Tool {
        command: "git",
        name: "Git",
        package: "git",
    },
    Tool {
        command: "python3",
        name: "Python 3",
        package: "python3",
    },
    Tool {
        command: "bwrap",
        name: "Bubblewrap",
        package: "bubblewrap",
    },
    Tool {
        command: "node",
        name: "Node.js",
        package: "nodejs",
    },
    Tool {
        command: "npx",
        name: "npx",
        package: "npm",
    },
    Tool {
        command: "openssl",
        name: "OpenSSL",
        package: "openssl",
    },
    Tool {
        command: "Xvfb",
        name: "Xvfb",
        package: "xvfb",
    },
    Tool {
        command: "pasta",
        name: "pasta",
        package: "passt",
    },
];

/// Folders under the Linux home, in the layout `scripts/install-development.py` uses.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub root: &'static str,
    pub state: &'static str,
}

impl Layout {
    pub const INSTALLED: Self = Self {
        root: ".local/share/code-goblins-v2",
        state: ".local/state/goblins-v2",
    };
}

/// How a `wsl.exe` call ended.
#[derive(Debug)]
pub enum Outcome {
    Exited {
        code: i32,
        stdout: Vec<u8>,
    },
    /// `wsl.exe` could not be started at all.
    Unavailable,
    TimedOut,
}

/// `wsl.exe` writes its own messages as UTF-16LE, and as UTF-8 only when the
/// owner has set `WSL_UTF8`. Text in UTF-16LE always carries NUL bytes, so
/// their presence decides which one this is.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let marked = bytes.strip_prefix(&[0xFF, 0xFE]);
    if marked.is_none() && !bytes.contains(&0) {
        return String::from_utf8(bytes.to_vec()).ok();
    }
    let bytes = marked.unwrap_or(bytes);
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16(&units).ok()
}

#[derive(Debug, PartialEq, Eq)]
pub struct Distribution {
    pub name: String,
    pub is_default: bool,
    /// Only the English state word is recognized. A localized list reads as
    /// not running, which costs one harmless start.
    pub is_running: bool,
    pub version: u8,
}

/// Rows of `wsl.exe --list --verbose`. The header and any message lines are
/// skipped because they do not end in a WSL version, whatever the language.
pub fn distributions(list: &str) -> Vec<Distribution> {
    list.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (is_default, row) = match line.strip_prefix('*') {
                Some(row) => (true, row),
                None => (false, line),
            };
            let mut fields: Vec<&str> = row.split_whitespace().collect();
            let version = match fields.pop()? {
                "1" => 1,
                "2" => 2,
                _ => return None,
            };
            let (name, state) = fields.split_first()?;
            if state.is_empty() {
                return None;
            }
            Some(Distribution {
                name: name.to_string(),
                is_default,
                is_running: state == ["Running"],
                version,
            })
        })
        .collect()
}

/// The default WSL version from `wsl.exe --status`, read from the value alone
/// because the label is translated.
pub fn default_version(status: &str) -> Option<u8> {
    status.lines().find_map(|line| {
        let value = line
            .trim()
            .rsplit(|c: char| c == ':' || c == '\u{FF1A}' || c.is_whitespace())
            .next()?;
        match value {
            "1" => Some(1),
            "2" => Some(2),
            _ => None,
        }
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Wsl {
    /// `wsl.exe` is absent or reports that WSL is not installed.
    Missing,
    /// WSL answered late or in a way that cannot be read.
    Unreadable,
    /// Ubuntu exists only as a WSL 1 distribution, or WSL 1 is the default
    /// and no Ubuntu exists yet.
    VersionOne,
    NoDistribution,
    Stopped(String),
    Ready(String),
}

/// Classify the machine from `wsl.exe --status` and `wsl.exe --list --verbose`.
/// The engine runs in the owner's Ubuntu: the default distribution when that
/// is a WSL 2 Ubuntu, otherwise the first WSL 2 Ubuntu listed.
pub fn detect(status: &Outcome, list: &Outcome) -> Wsl {
    let (status, list) = match (status, list) {
        (
            Outcome::Exited {
                code: 0,
                stdout: status,
            },
            Outcome::Exited { stdout: list, .. },
        ) => (status, list),
        (Outcome::TimedOut, _) | (Outcome::Exited { code: 0, .. }, Outcome::TimedOut) => {
            return Wsl::Unreadable;
        }
        _ => return Wsl::Missing,
    };
    let (Some(status), Some(list)) = (decode(status), decode(list)) else {
        return Wsl::Unreadable;
    };
    let ubuntu: Vec<Distribution> = distributions(&list)
        .into_iter()
        .filter(|distribution| distribution.name.to_ascii_lowercase().starts_with("ubuntu"))
        .collect();
    if ubuntu.is_empty() && default_version(&status) != Some(1) {
        return Wsl::NoDistribution;
    }
    let usable = || {
        ubuntu
            .iter()
            .filter(|distribution| distribution.version == 2)
    };
    match usable()
        .find(|distribution| distribution.is_default)
        .or(usable().next())
    {
        Some(chosen) if chosen.is_running => Wsl::Ready(chosen.name.clone()),
        Some(chosen) => Wsl::Stopped(chosen.name.clone()),
        None => Wsl::VersionOne,
    }
}

fn dotted_version(value: &str) -> Option<Vec<u32>> {
    value
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u32>>>()
        .filter(|parts| parts.len() >= 3)
}

pub fn wsl_version(output: &str) -> Option<Vec<u32>> {
    let first = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    first
        .rsplit(|c: char| c == ':' || c == '\u{FF1A}' || c.is_whitespace())
        .next()
        .and_then(dotted_version)
}

pub fn is_modern(version: &Outcome) -> bool {
    match version {
        Outcome::Exited { code: 0, stdout } => decode(stdout)
            .and_then(|text| wsl_version(&text))
            .is_some_and(|parts| parts.as_slice() >= MODERN_WSL.as_slice()),
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Present,
    Absent,
    Unknown,
}

pub fn required_services(windows_build: u32) -> &'static [&'static str] {
    if windows_build >= FIRST_WINDOWS_ELEVEN_BUILD {
        &["vmcompute", "hns"]
    } else {
        &["vmcompute", "hns", "lxssmanager"]
    }
}

pub fn combined(presences: impl IntoIterator<Item = Presence>) -> Presence {
    presences
        .into_iter()
        .fold(Presence::Present, |all, one| match (all, one) {
            (Presence::Absent, _) | (_, Presence::Absent) => Presence::Absent,
            (Presence::Unknown, _) | (_, Presence::Unknown) => Presence::Unknown,
            _ => Presence::Present,
        })
}

pub fn without_distribution(components: Presence, version: &Outcome) -> Subsystem {
    match components {
        Presence::Absent => Subsystem::Missing,
        Presence::Unknown => Subsystem::Unreadable,
        Presence::Present if is_modern(version) => Subsystem::NoDistribution,
        Presence::Present => Subsystem::Outdated,
    }
}

fn is_user_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first == b'_')
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        && name.len() <= LINUX_USER_LENGTH
}

#[derive(Debug, PartialEq, Eq)]
pub struct Account {
    pub user: Option<String>,
    pub taken: BTreeSet<String>,
    pub missing: Vec<&'static Tool>,
}

pub fn account(answers: &Answers) -> Option<Account> {
    let uid: u32 = answers.get("uid")?.parse().ok()?;
    let user = answers.get("user")?;
    let interactive = answers.get("interactive")?;
    let candidate = if uid == 0 { interactive } else { user };
    let taken = answers
        .get("taken")?
        .split(',')
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    Some(Account {
        user: is_user_name(candidate).then(|| candidate.clone()),
        taken,
        missing: missing_tools(answers)?,
    })
}

pub fn linux_user_name(windows_user: &str, taken: &BTreeSet<String>) -> String {
    let derived: String = windows_user
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == ' ' { '_' } else { c })
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-')
        .skip_while(|c| !(c.is_ascii_lowercase() || *c == '_'))
        .take(LINUX_USER_LENGTH)
        .collect();
    let is_free = |name: &String| {
        is_user_name(name)
            && !taken.contains(name)
            && !RESERVED_LINUX_NAMES.contains(&name.as_str())
    };
    iter::once(derived)
        .chain(iter::once(LINUX_USER_FALLBACK.to_string()))
        .chain((2u32..).map(|number| format!("{LINUX_USER_FALLBACK}{number}")))
        .find(is_free)
        .unwrap_or_else(|| LINUX_USER_FALLBACK.to_string())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Proposal {
    pub distribution: String,
    pub user: String,
    pub packages: Vec<&'static Tool>,
    pub is_new_distribution: bool,
}

impl Proposal {
    pub fn names(&self) -> Names {
        let in_distribution = |item: &str| format!("{}/{item}", self.distribution);
        BTreeMap::from([
            (
                setup::Step::WindowsComponents,
                WINDOWS_COMPONENTS
                    .iter()
                    .map(|name| name.to_string())
                    .collect(),
            ),
            (
                setup::Step::WindowsUpdate,
                BTreeSet::from([WINDOWS_COMPONENTS[0].to_string()]),
            ),
            (
                setup::Step::Distribution,
                BTreeSet::from([DISTRIBUTION.to_string()]),
            ),
            (
                setup::Step::LinuxUser,
                BTreeSet::from([in_distribution(&self.user)]),
            ),
            (
                setup::Step::Packages,
                self.packages
                    .iter()
                    .map(|tool| in_distribution(tool.package))
                    .collect(),
            ),
        ])
    }

    pub fn lines(&self, plan: &Names) -> Vec<String> {
        let packages: Vec<&str> = self.packages.iter().map(|tool| tool.package).collect();
        plan.keys()
            .map(|step| match step {
                setup::Step::WindowsComponents => format!(
                    "Turn on Linux support in Windows: {}. Windows asks for your permission and may need one restart.",
                    spoken(&WINDOWS_COMPONENTS)
                ),
                setup::Step::WindowsUpdate => format!(
                    "Update Linux support in Windows: {}. Windows asks for your permission.",
                    WINDOWS_COMPONENTS[0]
                ),
                setup::Step::Restart => "Restart Windows.".to_string(),
                setup::Step::Distribution => format!(
                    "Install {DISTRIBUTION_TITLE}, the Linux system Code Goblins works in, as {DISTRIBUTION}."
                ),
                setup::Step::LinuxUser => format!(
                    "Create the Linux user {} in {}, with no password.",
                    self.user, self.distribution
                ),
                setup::Step::Packages if self.is_new_distribution => format!(
                    "Add to {} whichever of these programs it lacks: {}.",
                    self.distribution,
                    spoken(&packages)
                ),
                setup::Step::Packages => format!(
                    "Add these programs to {}: {}.",
                    self.distribution,
                    spoken(&packages)
                ),
            })
            .collect()
    }
}

fn spoken(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [only] => only.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn escaped(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&#39;".to_string(),
            other => other.to_string(),
        })
        .collect()
}

pub const PLAN_SLOT: &str = "<ol class=\"plan\"></ol>";

pub fn page_with_plan(page: &str, lines: &[String]) -> String {
    let items: String = lines
        .iter()
        .map(|line| format!("<li>{}</li>", escaped(line)))
        .collect();
    page.replacen(PLAN_SLOT, &format!("<ol class=\"plan\">{items}</ol>"), 1)
}

pub fn elevated_exit(outcome: &Outcome) -> i32 {
    match outcome {
        Outcome::Exited { code: 0, .. } => setup::ELEVATED_DONE_EXIT,
        Outcome::Exited { .. } | Outcome::Unavailable => setup::ELEVATED_FAILED_EXIT,
        Outcome::TimedOut => setup::ELEVATED_UNKNOWN_EXIT,
    }
}

pub fn ended(outcome: Outcome) -> Ended {
    match outcome {
        Outcome::Exited { code: 0, .. } => Ended::Done,
        Outcome::Exited { stdout, .. } => {
            Ended::Failed(complaint(&stdout).unwrap_or_else(|| "it reported an error".to_string()))
        }
        Outcome::Unavailable => Ended::Failed("wsl.exe could not be started".to_string()),
        Outcome::TimedOut => Ended::Unknown,
    }
}

/// Quote a value for `/bin/sh`.
pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The text sent to `/bin/sh -s` inside the distribution. Values travel as
/// quoted assignments ahead of the script, never on the `wsl.exe` command
/// line, whose quoting rules differ from a shell's.
pub fn script(layout: Layout, action: &str, variables: &[(&str, &str)]) -> String {
    let fixed = [
        ("ACTION", action),
        ("ROOT_REL", layout.root),
        ("STATE_REL", layout.state),
        ("HERDR_VERSION", HERDR_VERSION),
    ];
    let mut text = String::new();
    for (name, value) in fixed.iter().chain(variables) {
        text.push_str(&format!("{name}={}\n", quote(value)));
    }
    text + HOST_SCRIPT
}

pub fn setup_script(action: &str, variables: &[(&str, &str)]) -> String {
    let mut text = String::new();
    for (name, value) in [("ACTION", action)].iter().chain(variables) {
        text.push_str(&format!("{name}={}\n", quote(value)));
    }
    text + SETUP_SCRIPT
}

pub fn packages(missing: &[&Tool]) -> String {
    missing
        .iter()
        .map(|tool| tool.package)
        .collect::<Vec<_>>()
        .join(" ")
}

pub type Answers = BTreeMap<String, String>;

/// The `key=value` lines of the host script. Output without the marker line,
/// or with a line that is not an answer, did not come from the script.
pub fn answers(stdout: &[u8]) -> Option<Answers> {
    let mut lines = std::str::from_utf8(stdout).ok()?.lines();
    if lines.next()? != MARKER {
        return None;
    }
    lines
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (key, value) = line.split_once('=')?;
            Some((key.to_string(), value.to_string()))
        })
        .collect()
}

/// What a failed host action said: the script's own error line, or failing
/// that the first line `wsl.exe` printed itself.
pub fn complaint(stdout: &[u8]) -> Option<String> {
    if let Some(answers) = answers(stdout) {
        return answers.get("error").cloned();
    }
    let text = decode(stdout)?;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(line.to_string())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Probe {
    /// The tools the engine needs that Ubuntu lacks.
    pub missing: Vec<&'static Tool>,
    /// Commit of the engine version selected for launch.
    pub selected: Option<String>,
    pub pending: Option<String>,
    pub returned: Option<String>,
    pub has_herdr: bool,
}

fn missing_tools(answers: &Answers) -> Option<Vec<&'static Tool>> {
    let mut missing = Vec::new();
    for tool in &TOOLS {
        match answers.get(&format!("tool.{}", tool.command))?.as_str() {
            "present" => {}
            "missing" => missing.push(tool),
            _ => return None,
        }
    }
    Some(missing)
}

pub fn probe(answers: &Answers) -> Option<Probe> {
    let missing = missing_tools(answers)?;
    let selected = match answers.get("selection")?.as_str() {
        "none" => None,
        record => serde_json::from_str::<serde_json::Value>(record)
            .ok()
            .and_then(|value| value["selected"].as_str().map(str::to_string))
            .filter(|commit| is_commit(commit)),
    };
    let has_herdr = match answers.get("herdr")?.as_str() {
        "present" => true,
        "missing" => false,
        _ => return None,
    };
    let marker = |name: &str| match answers.get(name) {
        None => Some(None),
        Some(value) if is_commit(value) => Some(Some(value.clone())),
        Some(_) => None,
    };
    Some(Probe {
        missing,
        selected,
        pending: marker("pending")?,
        returned: marker("returned")?,
        has_herdr,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum EngineState {
    Stopped,
    /// A record exists that is not a private file of this user.
    Unverifiable,
    /// The engine process is alive and its own client got no answer.
    Unanswered,
    Running {
        address: SocketAddr,
        /// Started from the install folder this shell manages.
        is_ours: bool,
        active_jobs: u64,
        queued_jobs: u64,
    },
}

pub fn engine_state(answers: &Answers) -> Option<EngineState> {
    match answers.get("engine")?.as_str() {
        "stopped" => Some(EngineState::Stopped),
        "unverifiable" => Some(EngineState::Unverifiable),
        "unanswered" => Some(EngineState::Unanswered),
        "running" => {
            let address: SocketAddr = answers.get("address")?.parse().ok()?;
            if !address.ip().is_loopback() || address.port() == 0 {
                return None;
            }
            let is_ours = match answers.get("owner")?.as_str() {
                "desktop" => true,
                "other" => false,
                _ => return None,
            };
            Some(EngineState::Running {
                address,
                is_ours,
                active_jobs: answers.get("active_jobs")?.parse().ok()?,
                queued_jobs: answers.get("queued_jobs")?.parse().ok()?,
            })
        }
        _ => None,
    }
}

pub fn launched(home: Url, answers: &Answers) -> Option<Url> {
    connection::launched(home, answers.get("code")?)
}

pub fn proved_home(
    home: Url,
    answers: &Answers,
    mut from_port: impl FnMut(&str) -> Option<String>,
) -> Result<Url, Problem> {
    let opened = launched(home, answers).ok_or_else(Problem::launch_refused)?;
    let code = &answers["code"];
    let mut is_signed = || is_engine(answers, from_port(code).as_deref());
    if !is_signed() || !is_signed() {
        return Err(port_taken());
    }
    Ok(opened)
}

pub fn is_engine(answers: &Answers, from_port: Option<&str>) -> bool {
    let (Some(expected), Some(from_port)) = (answers.get("proof"), from_port) else {
        return false;
    };
    expected.len() == 64
        && expected
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && from_port.len() == expected.len()
        && expected
            .bytes()
            .zip(from_port.bytes())
            .fold(0, |differ, (one, other)| differ | (one ^ other))
            == 0
}

fn counted_work(answers: &Answers) -> Option<Work> {
    let count = |name: &str| answers.get(name)?.parse::<u64>().ok();
    Some(Work {
        turns: count("turns")?,
        queued_messages: count("queued_messages")?,
        active_jobs: count("active_jobs")?,
        queued_jobs: count("queued_jobs")?,
    })
}

pub fn quiet(answers: &Answers) -> Quiet {
    match answers.get("quiet").map(String::as_str) {
        Some("stopped") => Quiet::Stopped,
        Some("not-running") => Quiet::NotRunning,
        Some("busy") => counted_work(answers).map_or(Quiet::Unconfirmed, Quiet::Busy),
        _ => Quiet::Unconfirmed,
    }
}

pub fn work(answers: &Answers) -> Checked {
    match answers.get("work").map(String::as_str) {
        Some("not-running") => Checked::NotRunning,
        Some("running") => counted_work(answers).map_or(Checked::Unconfirmed, Checked::Running),
        _ => Checked::Unconfirmed,
    }
}

fn is_commit(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_archive_name(name: &str) -> bool {
    name.strip_prefix("code-goblins-v2-dev-")
        .and_then(|rest| rest.strip_suffix(".tar.gz"))
        .is_some_and(|middle| {
            !middle.is_empty()
                && middle
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        })
}

/// The engine archive that ships inside the Windows installer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shipped {
    pub commit: String,
    pub archive: String,
}

/// Read the signed manifest for the two values the install needs. The
/// installer inside the distribution verifies the signature itself.
pub fn shipped(manifest: &[u8]) -> Option<Shipped> {
    let value: serde_json::Value = serde_json::from_slice(manifest).ok()?;
    let commit = value["source_commit"]
        .as_str()
        .filter(|commit| is_commit(commit))?;
    let archive = value["archive"]
        .as_str()
        .filter(|name| is_archive_name(name))?;
    Some(Shipped {
        commit: commit.to_string(),
        archive: archive.to_string(),
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// Launch the version already selected.
    Keep,
    Install(Shipped),
    /// No engine ships with this shell and none is installed.
    Nothing,
}

/// `rolled_back` is a shipped version that failed to start earlier in this
/// run of the shell; it is not selected a second time.
pub fn plan(shipped: Option<Shipped>, selected: Option<&str>, rolled_back: Option<&str>) -> Plan {
    match (shipped, selected) {
        (None, None) => Plan::Nothing,
        (None, Some(_)) => Plan::Keep,
        (Some(shipped), Some(selected))
            if selected == shipped.commit || rolled_back == Some(shipped.commit.as_str()) =>
        {
            Plan::Keep
        }
        (Some(shipped), _) => Plan::Install(shipped),
    }
}

/// `wslpath` does not accept the verbatim form Windows APIs may return.
pub fn plain_path(path: &str) -> &str {
    match path.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest,
        _ => path,
    }
}

fn named(missing: &[&Tool]) -> String {
    spoken(&missing.iter().map(|tool| tool.name).collect::<Vec<_>>())
}

pub fn running(step: setup::Step) -> Step {
    let (anchor, line) = match step {
        setup::Step::WindowsComponents => (
            "setup-components-running",
            "Turning on Linux support in Windows",
        ),
        setup::Step::WindowsUpdate => ("setup-update-running", "Updating Linux support in Windows"),
        setup::Step::Restart => ("setup-restart-running", "Restarting Windows"),
        setup::Step::Distribution => ("setup-distribution-running", "Installing Ubuntu 24.04 LTS"),
        setup::Step::LinuxUser => ("setup-user-running", "Creating your Linux user"),
        setup::Step::Packages => ("setup-packages-running", "Adding the programs Ubuntu lacks"),
    };
    Step { anchor, line }
}

fn did_not(step: setup::Step) -> (&'static str, &'static str) {
    match step {
        setup::Step::WindowsComponents => (
            "setup-components-failed",
            "Linux support in Windows could not be turned on",
        ),
        setup::Step::WindowsUpdate => (
            "setup-update-failed",
            "Linux support in Windows could not be updated",
        ),
        setup::Step::Restart => ("setup-restart-failed", "Windows did not restart"),
        setup::Step::Distribution => ("setup-distribution-failed", "Ubuntu could not be installed"),
        setup::Step::LinuxUser => ("setup-user-failed", "Your Linux user could not be created"),
        setup::Step::Packages => (
            "setup-packages-failed",
            "The programs Ubuntu lacks could not be added",
        ),
    }
}

fn may_have(step: setup::Step) -> (&'static str, &'static str) {
    match step {
        setup::Step::WindowsComponents => (
            "setup-components-unknown",
            "Windows may not have finished turning on Linux support",
        ),
        setup::Step::WindowsUpdate => (
            "setup-update-unknown",
            "Windows may not have finished updating Linux support",
        ),
        setup::Step::Restart => ("setup-restart", "Restart Windows to finish"),
        setup::Step::Distribution => (
            "setup-distribution-unknown",
            "Ubuntu may not have finished installing",
        ),
        setup::Step::LinuxUser => (
            "setup-user-unknown",
            "Your Linux user may not have been created",
        ),
        setup::Step::Packages => (
            "setup-packages-unknown",
            "The programs Ubuntu lacks may not have been added",
        ),
    }
}

fn still(step: setup::Step, missing: &[&Tool]) -> String {
    match step {
        setup::Step::WindowsComponents => {
            "Linux support in Windows still does not start after the restart".to_string()
        }
        setup::Step::WindowsUpdate => "Linux support in Windows is still out of date".to_string(),
        setup::Step::Restart => "Windows did not restart".to_string(),
        setup::Step::Distribution => "Ubuntu is still not installed".to_string(),
        setup::Step::LinuxUser => "Ubuntu still has no Linux user".to_string(),
        setup::Step::Packages => format!("Ubuntu still lacks {}", named(missing)),
    }
}

pub fn waiting(wait: &Wait, missing: &[&Tool], detail: Option<&str>) -> Problem {
    match wait {
        Wait::Plan(_) => Problem::new(
            "setup-plan",
            "Code Goblins needs your approval before it changes this computer",
        ),
        Wait::Busy(_) => Problem::new("setup-busy", "Windows is still turning on Linux support"),
        Wait::Declined(_) => Problem::new(
            "setup-declined",
            "Windows did not get permission to turn on Linux support",
        ),
        Wait::Failed { step, detail } => {
            let (anchor, reason) = did_not(*step);
            failed(
                anchor,
                reason,
                Some(detail.as_str()).filter(|d| !d.is_empty()),
            )
        }
        Wait::Stalled(step) => Problem::new(did_not(*step).0, still(*step, missing)),
        Wait::Unknown(step) => {
            let (anchor, reason) = may_have(*step);
            Problem::new(anchor, reason)
        }
        Wait::Restart { reopens: true } => Problem::new(
            "setup-restart",
            "Restart Windows to finish turning on Linux support",
        ),
        Wait::Restart { reopens: false } => Problem::new(
            "setup-restart-manual",
            "Restart Windows to finish, then open Code Goblins again",
        ),
        Wait::Blocked(setup::Blocked::Unreadable) => Problem::new(
            "wsl-unreadable",
            "Linux support in Windows gave no readable answer",
        ),
        Wait::Blocked(setup::Blocked::VersionOne) => Problem::new(
            "wsl-version-one",
            "Ubuntu runs on the older WSL 1 and Code Goblins needs WSL 2",
        ),
        Wait::Blocked(setup::Blocked::Unreachable) => ubuntu_unavailable(detail),
    }
}

/// A problem whose reason ends with one bounded line of detail when the
/// failed step gave one. The detail is the installer's own refusal or what
/// `wsl.exe` printed, never agent output and never the instance token.
fn failed(anchor: &'static str, reason: &str, detail: Option<&str>) -> Problem {
    match detail {
        Some(detail) => {
            let detail: String = detail.chars().take(160).collect();
            Problem::new(anchor, format!("{reason}: {detail}"))
        }
        None => Problem::new(anchor, reason),
    }
}

pub fn ubuntu_unavailable(detail: Option<&str>) -> Problem {
    failed("ubuntu-unavailable", "Ubuntu did not answer", detail)
}

pub fn engine_unanswered() -> Problem {
    Problem::new(
        "engine-unanswered",
        "The engine is running in Ubuntu but does not answer",
    )
}

pub fn manifest_unreadable() -> Problem {
    Problem::new(
        "install-failed",
        "The engine manifest in this installation cannot be read",
    )
}

pub fn install_failed(detail: Option<&str>) -> Problem {
    failed(
        "install-failed",
        "The engine could not be installed in Ubuntu",
        detail,
    )
}

pub fn herdr_failed(detail: Option<&str>) -> Problem {
    failed("herdr-failed", "Herdr Core could not be placed", detail)
}

pub fn update_rolled_back() -> Problem {
    Problem::new(
        "update-rolled-back",
        "The new engine version did not start and the previous one is selected again",
    )
}

pub fn rollback_failed(detail: Option<&str>) -> Problem {
    failed(
        "install-failed",
        "The new engine version did not start and the previous one could not be selected",
        detail,
    )
}

pub fn port_taken() -> Problem {
    Problem::new(
        "port-taken",
        "Another program answers on the engine's port in Windows",
    )
}

pub fn loopback_blocked() -> Problem {
    Problem::new(
        "loopback-blocked",
        "The engine runs in Ubuntu but Windows cannot reach it",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Recorded on Windows 11 with WSL 2.6.3: Ubuntu running, Docker Desktop stopped.
    const STATUS: &[u8] = include_bytes!("../tests/fixtures/wsl-status.utf16");
    const LIST: &[u8] = include_bytes!("../tests/fixtures/wsl-list-verbose.utf16");
    const VERSION: &[u8] = include_bytes!("../tests/fixtures/wsl-version.utf16");
    // Recorded from the host script against Ubuntu 24.04.
    const PROBE: &[u8] = include_bytes!("../tests/fixtures/host-probe.txt");
    const STATUS_STOPPED: &[u8] = include_bytes!("../tests/fixtures/host-status-stopped.txt");
    const STATUS_RUNNING: &[u8] = include_bytes!("../tests/fixtures/host-status-running.txt");
    const OPEN: &[u8] = include_bytes!("../tests/fixtures/host-open.txt");

    // The texts below are Microsoft's published wording, not recordings: this
    // machine has WSL 2 and Ubuntu, so those states cannot be produced on it.
    const NOT_INSTALLED: &str = "The Windows Subsystem for Linux is not installed. You can install by running 'wsl.exe --install'.\r\nFor more information please visit https://aka.ms/wslinstall\r\n";
    const NO_DISTRIBUTIONS: &str = "Windows Subsystem for Linux has no installed distributions.\r\nYou can resolve this by installing a distribution with the instructions below:\r\n\r\nUse 'wsl.exe --list --online' to list available distributions\r\nand 'wsl.exe --install <Distro>' to install.\r\n";
    const NO_SUCH_DISTRIBUTION: &str = "There is no distribution with the supplied name.\r\nError code: Wsl/Service/WSL_E_DISTRO_NOT_FOUND\r\n";
    const GERMAN_STATUS: &str = "Standarddistribution: Ubuntu-24.04\r\nStandardversion: 2\r\n";
    const GERMAN_LIST: &str = "  NAME            STATUS             VERSION\r\n* Ubuntu-24.04    Wird ausgeführt    2\r\n  Debian          Beendet            2\r\n";
    const COMMIT: &str = "0b4f6a1c0b4f6a1c0b4f6a1c0b4f6a1c0b4f6a1c";
    const OTHER: &str = "ed09af04ed09af04ed09af04ed09af04ed09af04";

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn exited(code: i32, text: &str) -> Outcome {
        Outcome::Exited {
            code,
            stdout: utf16(text),
        }
    }

    fn recorded(stdout: &[u8]) -> Outcome {
        Outcome::Exited {
            code: 0,
            stdout: stdout.to_vec(),
        }
    }

    fn list(rows: &str) -> Outcome {
        exited(
            0,
            &format!("  NAME              STATE           VERSION\r\n{rows}"),
        )
    }

    fn told(lines: &str) -> Answers {
        answers(format!("{MARKER}\n{lines}").as_bytes()).expect("well-formed answers")
    }

    fn shipped_commit(commit: &str) -> Shipped {
        Shipped {
            commit: commit.into(),
            archive: "code-goblins-v2-dev-linux-x86_64-0b4f6a1c0b4f.tar.gz".into(),
        }
    }

    #[test]
    fn decode_reads_recorded_utf16_and_utf8() {
        assert_eq!(
            decode(STATUS).as_deref(),
            Some("Default Distribution: Ubuntu\r\nDefault Version: 2\r\n")
        );
        let mut marked = vec![0xFF, 0xFE];
        marked.extend(utf16("Ubuntu"));
        assert_eq!(decode(&marked).as_deref(), Some("Ubuntu"));
        assert_eq!(
            decode(GERMAN_STATUS.as_bytes()).as_deref(),
            Some(GERMAN_STATUS)
        );
        assert_eq!(decode(b"").as_deref(), Some(""));
    }

    #[test]
    fn decode_refuses_garbled_output() {
        // Cut in the middle of a code unit.
        assert_eq!(decode(&STATUS[..STATUS.len() - 1]), None);
        // A high surrogate with no partner.
        assert_eq!(decode(&[0x00, 0xD8, 0x41, 0x00]), None);
        // Neither UTF-16 nor UTF-8.
        assert_eq!(decode(&[0xC3, 0x28]), None);
    }

    #[test]
    fn distributions_come_from_the_recorded_list() {
        assert_eq!(
            distributions(&decode(LIST).unwrap()),
            [
                Distribution {
                    name: "Ubuntu".into(),
                    is_default: true,
                    is_running: true,
                    version: 2
                },
                Distribution {
                    name: "docker-desktop".into(),
                    is_default: false,
                    is_running: false,
                    version: 2
                },
            ]
        );
    }

    #[test]
    fn distributions_survive_translation_and_stray_lines() {
        assert_eq!(
            distributions(GERMAN_LIST),
            [
                Distribution {
                    name: "Ubuntu-24.04".into(),
                    is_default: true,
                    is_running: false,
                    version: 2
                },
                Distribution {
                    name: "Debian".into(),
                    is_default: false,
                    is_running: false,
                    version: 2
                },
            ]
        );
        assert_eq!(distributions(NO_DISTRIBUTIONS), []);
        assert_eq!(
            distributions("* Ubuntu Running\r\nUbuntu Running 3\r\nUbuntu 2\r\n\r\n*\r\n"),
            []
        );
    }

    #[test]
    fn default_version_ignores_the_translated_label() {
        assert_eq!(default_version(&decode(STATUS).unwrap()), Some(2));
        assert_eq!(default_version(GERMAN_STATUS), Some(2));
        assert_eq!(default_version("Default Version: 1\r\n"), Some(1));
        assert_eq!(
            default_version("\u{9ED8}\u{8BA4}\u{7248}\u{672C}\u{FF1A}2\r\n"),
            Some(2)
        );
        assert_eq!(default_version("Kernel version: 5.10.16\r\n"), None);
        assert_eq!(default_version(""), None);
    }

    #[test]
    fn detect_reports_every_state() {
        let status = || recorded(STATUS);
        for (case, status, list, expected) in [
            (
                "recorded machine",
                status(),
                recorded(LIST),
                Wsl::Ready("Ubuntu".into()),
            ),
            (
                "stopped",
                status(),
                list("* Ubuntu            Stopped         2\r\n"),
                Wsl::Stopped("Ubuntu".into()),
            ),
            (
                "wsl.exe absent",
                Outcome::Unavailable,
                Outcome::Unavailable,
                Wsl::Missing,
            ),
            (
                "not installed",
                exited(1, NOT_INSTALLED),
                exited(1, NOT_INSTALLED),
                Wsl::Missing,
            ),
            // The exit code of a list with no rows is not relied on.
            (
                "no distribution",
                exited(0, "Default Version: 2\r\n"),
                exited(-1, NO_DISTRIBUTIONS),
                Wsl::NoDistribution,
            ),
            (
                "no ubuntu",
                status(),
                list("* docker-desktop    Running         2\r\n"),
                Wsl::NoDistribution,
            ),
            (
                "ubuntu on wsl 1",
                status(),
                list("* Ubuntu            Running         1\r\n"),
                Wsl::VersionOne,
            ),
            (
                "wsl 1 default, nothing installed",
                exited(0, "Default Version: 1\r\n"),
                exited(-1, NO_DISTRIBUTIONS),
                Wsl::VersionOne,
            ),
            (
                "translated",
                exited(0, GERMAN_STATUS),
                exited(0, GERMAN_LIST),
                Wsl::Stopped("Ubuntu-24.04".into()),
            ),
            (
                "default ubuntu wins",
                status(),
                list(
                    "  Ubuntu-22.04      Running         2\r\n* Ubuntu            Stopped         2\r\n",
                ),
                Wsl::Stopped("Ubuntu".into()),
            ),
            (
                "wsl 2 ubuntu beats a wsl 1 default",
                status(),
                list(
                    "* Ubuntu            Running         1\r\n  Ubuntu-24.04      Running         2\r\n",
                ),
                Wsl::Ready("Ubuntu-24.04".into()),
            ),
            (
                "garbled list",
                status(),
                recorded(&LIST[..LIST.len() - 1]),
                Wsl::Unreadable,
            ),
            (
                "garbled status",
                recorded(&[0x00, 0xD8, 0x41, 0x00]),
                recorded(LIST),
                Wsl::Unreadable,
            ),
            (
                "status timed out",
                Outcome::TimedOut,
                recorded(LIST),
                Wsl::Unreadable,
            ),
            (
                "list timed out",
                status(),
                Outcome::TimedOut,
                Wsl::Unreadable,
            ),
        ] {
            assert_eq!(detect(&status, &list), expected, "{case}");
        }
    }

    #[test]
    fn the_wsl_version_comes_from_the_recorded_answer_and_gates_modern_distributions() {
        assert_eq!(
            wsl_version(&decode(VERSION).unwrap()),
            Some(vec![2, 6, 3, 0])
        );
        assert!(is_modern(&recorded(VERSION)));
        for (case, version, expected) in [
            (
                "first modern release",
                exited(0, "WSL version: 2.4.4.0\r\n"),
                true,
            ),
            (
                "older store release",
                exited(0, "WSL version: 2.3.26.0\r\n"),
                false,
            ),
            (
                "translated label",
                exited(0, "WSL-Version: 2.5.10.0\r\n"),
                true,
            ),
            (
                "full-width colon",
                exited(0, "WSL \u{7248}\u{672C}\u{FF1A}2.6.1.0\r\n"),
                true,
            ),
            (
                "inbox wsl.exe without --version",
                exited(-1, "Invalid command line option: --version\r\n"),
                false,
            ),
            ("unreadable", exited(0, "WSL version: preview\r\n"), false),
        ] {
            assert_eq!(is_modern(&version), expected, "{case}");
        }
        assert!(!is_modern(&Outcome::TimedOut));
        assert!(!is_modern(&Outcome::Unavailable));
    }

    #[test]
    fn windows_ten_also_needs_the_wsl_component_service() {
        assert_eq!(required_services(26_300), ["vmcompute", "hns"]);
        assert_eq!(required_services(22_000), ["vmcompute", "hns"]);
        assert_eq!(
            required_services(19_045),
            ["vmcompute", "hns", "lxssmanager"]
        );
        assert_eq!(
            combined([Presence::Present, Presence::Present]),
            Presence::Present
        );
        assert_eq!(
            combined([Presence::Present, Presence::Unknown]),
            Presence::Unknown
        );
        assert_eq!(
            combined([Presence::Unknown, Presence::Absent]),
            Presence::Absent
        );
        assert_eq!(combined([]), Presence::Present);
    }

    #[test]
    fn a_machine_without_a_distribution_lacks_components_an_update_or_only_ubuntu() {
        let modern = || recorded(VERSION);
        for (components, version, expected) in [
            (Presence::Absent, modern(), Subsystem::Missing),
            (Presence::Unknown, modern(), Subsystem::Unreadable),
            (Presence::Present, modern(), Subsystem::NoDistribution),
            (
                Presence::Present,
                exited(0, "WSL version: 2.0.9.0\r\n"),
                Subsystem::Outdated,
            ),
            (Presence::Present, Outcome::TimedOut, Subsystem::Outdated),
        ] {
            assert_eq!(without_distribution(components, &version), expected);
        }
    }

    const ALL_PRESENT: &str = "tool.git=present\ntool.python3=present\ntool.bwrap=present\ntool.node=present\ntool.npx=present\ntool.openssl=present\ntool.Xvfb=present\ntool.pasta=present\n";

    #[test]
    fn the_account_names_the_default_user_or_the_first_interactive_one_under_root() {
        for (lines, expected) in [
            ("uid=1000\nuser=ada\ninteractive=ada\n", Some(Some("ada"))),
            (
                "uid=1001\nuser=grace\ninteractive=ada\n",
                Some(Some("grace")),
            ),
            ("uid=0\nuser=root\ninteractive=ada\n", Some(Some("ada"))),
            ("uid=0\nuser=root\ninteractive=\n", Some(None)),
            ("uid=1000\nuser=\ninteractive=\n", Some(None)),
            ("uid=1000\nuser=Bad Name\ninteractive=\n", Some(None)),
            ("uid=x\nuser=ada\ninteractive=ada\n", None),
        ] {
            let found = account(&told(&format!("{lines}taken=root,sudo\n{ALL_PRESENT}")));
            assert_eq!(
                found.map(|account| account.user),
                expected.map(|user| user.map(str::to_string)),
                "{lines}"
            );
        }
        let found = account(&told(&format!(
            "uid=0\nuser=root\ninteractive=\ntaken=root,,games\n{}",
            ALL_PRESENT.replace("tool.npx=present", "tool.npx=missing")
        )))
        .expect("complete account answer");
        assert_eq!(
            found.taken,
            BTreeSet::from(["games".to_string(), "root".to_string()])
        );
        assert_eq!(found.missing, [&TOOLS[4]]);
        assert_eq!(
            account(&told(&format!(
                "uid=1000\nuser=ada\ninteractive=ada\n{ALL_PRESENT}"
            ))),
            None
        );
        assert_eq!(
            account(&told("uid=1000\nuser=ada\ninteractive=ada\ntaken=\n")),
            None
        );
    }

    #[test]
    fn the_linux_user_name_follows_the_windows_one_within_linux_rules() {
        let none = BTreeSet::new();
        for (windows, linux) in [
            ("Avery", "avery"),
            ("Ada Lovelace", "ada_lovelace"),
            ("José", "jos"),
            ("1st.user", "stuser"),
            ("_svc", "_svc"),
            ("\u{5F20}\u{4F1F}", "goblin"),
            ("", "goblin"),
            (&"a".repeat(40)[..], &"a".repeat(32)[..]),
        ] {
            assert_eq!(linux_user_name(windows, &none), linux, "{windows}");
        }
    }

    #[test]
    fn a_windows_name_taken_by_a_system_user_or_group_falls_back_to_goblin() {
        let none = BTreeSet::new();
        for windows in [
            "root", "Admin", "bin", "games", "mail", "sync", "sudo", "adm",
        ] {
            assert_eq!(linux_user_name(windows, &none), "goblin", "{windows}");
        }
        let taken = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        assert_eq!(linux_user_name("Avery", &taken(&["avery"])), "goblin");
        assert_eq!(linux_user_name("root", &taken(&["goblin"])), "goblin2");
        assert_eq!(
            linux_user_name("Goblin", &taken(&["goblin", "goblin2"])),
            "goblin3"
        );
        assert_eq!(linux_user_name("ada", &taken(&["ada_lovelace"])), "ada");
    }

    #[test]
    fn the_plan_names_what_each_step_changes_in_plain_words() {
        let fresh = Proposal {
            distribution: DISTRIBUTION.into(),
            user: "ada".into(),
            packages: TOOLS.iter().collect(),
            is_new_distribution: true,
        };
        let plan: Names = fresh
            .names()
            .into_iter()
            .filter(|(step, _)| setup::Subsystem::Missing.planned().contains(step))
            .collect();
        assert_eq!(
            fresh.lines(&plan),
            [
                "Turn on Linux support in Windows: Windows Subsystem for Linux and Virtual Machine Platform. Windows asks for your permission and may need one restart.",
                "Install Ubuntu 24.04 LTS, the Linux system Code Goblins works in, as Ubuntu-24.04.",
                "Create the Linux user ada in Ubuntu-24.04, with no password.",
                "Add to Ubuntu-24.04 whichever of these programs it lacks: git, python3, bubblewrap, nodejs, npm, openssl, xvfb and passt.",
            ]
        );
        let his = Proposal {
            distribution: "Ubuntu".into(),
            user: "avery".into(),
            packages: vec![&TOOLS[2], &TOOLS[3]],
            is_new_distribution: false,
        };
        assert_eq!(
            his.names()[&setup::Step::Packages],
            BTreeSet::from(["Ubuntu/bubblewrap".to_string(), "Ubuntu/nodejs".to_string()])
        );
        let only_packages: Names = his
            .names()
            .into_iter()
            .filter(|(step, _)| *step == setup::Step::Packages)
            .collect();
        assert_eq!(
            his.lines(&only_packages),
            ["Add these programs to Ubuntu: bubblewrap and nodejs."]
        );
    }

    #[test]
    fn the_plan_is_written_into_the_page_as_escaped_text() {
        let page = format!("<main>{PLAN_SLOT}</main>");
        assert_eq!(
            page_with_plan(&page, &["Add <b>git</b> & \"npm\" to Bob's".to_string()]),
            "<main><ol class=\"plan\"><li>Add &lt;b&gt;git&lt;/b&gt; &amp; &quot;npm&quot; to Bob&#39;s</li></ol></main>"
        );
        use crate::status::page::WINDOWS;
        assert_eq!(WINDOWS.matches(PLAN_SLOT).count(), 1);
    }

    #[test]
    fn a_step_ends_as_done_failed_with_what_was_said_or_unknown() {
        assert_eq!(ended(exited(0, "")), Ended::Done);
        assert_eq!(
            ended(Outcome::Exited {
                code: 1,
                stdout: b"goblins-host=1\nerror=E: Unable to locate package bubblewrap\n".to_vec()
            }),
            Ended::Failed("E: Unable to locate package bubblewrap".into())
        );
        assert_eq!(
            ended(exited(-1, NO_SUCH_DISTRIBUTION)),
            Ended::Failed("There is no distribution with the supplied name.".into())
        );
        assert!(matches!(ended(exited(-1, "")), Ended::Failed(_)));
        assert!(matches!(ended(Outcome::Unavailable), Ended::Failed(_)));
        assert_eq!(ended(Outcome::TimedOut), Ended::Unknown);
        assert_eq!(elevated_exit(&exited(0, "")), setup::ELEVATED_DONE_EXIT);
        assert_eq!(elevated_exit(&exited(-1, "")), setup::ELEVATED_FAILED_EXIT);
        assert_eq!(
            elevated_exit(&Outcome::Unavailable),
            setup::ELEVATED_FAILED_EXIT
        );
        assert_eq!(
            elevated_exit(&Outcome::TimedOut),
            setup::ELEVATED_UNKNOWN_EXIT
        );
    }

    #[test]
    fn the_setup_script_gets_quoted_values_and_installs_only_packages_named_here() {
        let listed = packages(&[&TOOLS[2], &TOOLS[4]]);
        let text = setup_script("packages", &[("PACKAGES", listed.as_str())]);
        assert_eq!(
            text.strip_prefix("ACTION='packages'\nPACKAGES='bubblewrap npm'\n"),
            Some(SETUP_SCRIPT)
        );
        assert!(!SETUP_SCRIPT.contains('\r'));
        assert!(SETUP_SCRIPT.ends_with("\nmain\n"));
        assert!(TOOLS.iter().all(|tool| {
            tool.package
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        }));
    }

    #[test]
    fn script_sends_values_as_quoted_assignments() {
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(
            quote(r"C:\Program Files\Code Goblins"),
            r"'C:\Program Files\Code Goblins'"
        );
        assert_eq!(quote("it's $HOME; `id`"), r"'it'\''s $HOME; `id`'");
        let text = script(
            Layout::INSTALLED,
            "install",
            &[("RESOURCES", r"C:\Users\O'Brien\app")],
        );
        let preamble = "ACTION='install'\nROOT_REL='.local/share/code-goblins-v2'\nSTATE_REL='.local/state/goblins-v2'\nHERDR_VERSION='0.1.23'\nRESOURCES='C:\\Users\\O'\\''Brien\\app'\n";
        assert_eq!(text.strip_prefix(preamble), Some(HOST_SCRIPT));
    }

    #[test]
    fn host_script_has_unix_line_endings_and_ends_by_running() {
        assert!(!HOST_SCRIPT.contains('\r'));
        assert!(HOST_SCRIPT.ends_with("\nmain\n"));
    }

    #[test]
    fn answers_need_the_marker_and_nothing_else() {
        let parsed =
            answers(b"goblins-host=1\nengine=stopped\nselection={\"a\":\"b=c\"}\n\n").unwrap();
        assert_eq!(parsed["engine"], "stopped");
        assert_eq!(parsed["selection"], "{\"a\":\"b=c\"}");
        assert_eq!(answers(b"engine=stopped\n"), None);
        assert_eq!(
            answers(b"goblins-host=1\nTraceback (most recent call last):\n"),
            None
        );
        assert_eq!(answers(b""), None);
        // wsl.exe's own UTF-16 error text is not an answer.
        assert_eq!(answers(&utf16(NO_SUCH_DISTRIBUTION)), None);
    }

    #[test]
    fn complaint_is_the_script_error_or_what_wsl_printed() {
        assert_eq!(
            complaint(
                b"goblins-host=1\nerror=installation refused: archive integrity check failed\n"
            )
            .as_deref(),
            Some("installation refused: archive integrity check failed")
        );
        assert_eq!(
            complaint(&utf16(NO_SUCH_DISTRIBUTION)).as_deref(),
            Some("There is no distribution with the supplied name.")
        );
        assert_eq!(complaint(b"goblins-host=1\nselected=abc\n"), None);
        assert_eq!(complaint(b""), None);
        assert_eq!(complaint(&[0x00, 0xD8, 0x41, 0x00]), None);
    }

    #[test]
    fn probe_reads_the_recorded_answer() {
        assert_eq!(
            probe(&answers(PROBE).unwrap()),
            Some(Probe {
                missing: vec![],
                selected: None,
                pending: None,
                returned: None,
                has_herdr: false
            })
        );
    }

    #[test]
    fn the_host_remembers_an_interrupted_switch_or_a_return_across_shell_restarts() {
        let fields = |extra: &str| {
            probe(&answers(&[PROBE, b"\n", extra.as_bytes(), b"\n"].concat()).unwrap())
        };
        assert_eq!(
            fields(&format!("pending={COMMIT}"))
                .unwrap()
                .pending
                .as_deref(),
            Some(COMMIT)
        );
        assert_eq!(
            fields(&format!("returned={COMMIT}"))
                .unwrap()
                .returned
                .as_deref(),
            Some(COMMIT)
        );
        assert!(fields("pending=other").is_none());
    }

    #[test]
    fn probe_names_missing_tools_and_the_selected_version() {
        let found = probe(&told(&format!(
            "tool.git=present\ntool.python3=present\ntool.bwrap=missing\ntool.node=missing\ntool.npx=missing\ntool.openssl=present\ntool.Xvfb=present\ntool.pasta=present\nselection={{\"previous\":null,\"schema\":1,\"selected\":\"{COMMIT}\"}}\nherdr=present\n"
        )));
        assert_eq!(
            found,
            Some(Probe {
                missing: vec![&TOOLS[2], &TOOLS[3], &TOOLS[4]],
                selected: Some(COMMIT.into()),
                pending: None,
                returned: None,
                has_herdr: true
            })
        );
        assert_eq!(
            waiting(
                &Wait::Stalled(setup::Step::Packages),
                &[&TOOLS[2], &TOOLS[3]],
                None
            ),
            Problem::new(
                "setup-packages-failed",
                "Ubuntu still lacks Bubblewrap and Node.js"
            )
        );
        assert_eq!(packages(&[&TOOLS[2], &TOOLS[3]]), "bubblewrap nodejs");
    }

    #[test]
    fn probe_refuses_an_incomplete_answer() {
        // No line for openssl: an unknown tool is never taken as present.
        assert_eq!(
            probe(&told(
                "tool.git=present\ntool.python3=present\ntool.bwrap=present\ntool.node=present\ntool.npx=present\nselection=none\nherdr=missing\n"
            )),
            None
        );
        assert_eq!(
            probe(&told(
                "tool.git=maybe\ntool.python3=present\ntool.bwrap=present\ntool.node=present\ntool.npx=present\ntool.openssl=present\nselection=none\nherdr=missing\n"
            )),
            None
        );
    }

    #[test]
    fn engine_state_reads_the_recorded_answers() {
        assert_eq!(
            engine_state(&answers(STATUS_STOPPED).unwrap()),
            Some(EngineState::Stopped)
        );
        let Some(EngineState::Running {
            address,
            is_ours,
            active_jobs,
            queued_jobs,
        }) = engine_state(&answers(STATUS_RUNNING).unwrap())
        else {
            panic!("recorded running engine was not recognized");
        };
        assert!(address.ip().is_loopback() && address.port() != 0);
        assert!(is_ours);
        assert_eq!((active_jobs, queued_jobs), (0, 0));
    }

    #[test]
    fn engine_state_covers_every_answer() {
        for (lines, expected) in [
            ("engine=stopped\n", Some(EngineState::Stopped)),
            ("engine=unverifiable\n", Some(EngineState::Unverifiable)),
            (
                "owner=desktop\naddress=127.0.0.1:41873\nengine=unanswered\n",
                Some(EngineState::Unanswered),
            ),
            (
                "owner=other\naddress=127.0.0.1:41873\nengine=running\nactive_jobs=2\nqueued_jobs=1\n",
                Some(EngineState::Running {
                    address: "127.0.0.1:41873".parse().unwrap(),
                    is_ours: false,
                    active_jobs: 2,
                    queued_jobs: 1,
                }),
            ),
            // Never navigate anywhere but loopback, whatever the record says.
            (
                "owner=desktop\naddress=192.0.2.1:41873\nengine=running\nactive_jobs=0\nqueued_jobs=0\n",
                None,
            ),
            (
                "owner=desktop\naddress=127.0.0.1:0\nengine=running\nactive_jobs=0\nqueued_jobs=0\n",
                None,
            ),
            (
                "owner=desktop\naddress=127.0.0.1:41873\nengine=running\nactive_jobs=0\n",
                None,
            ),
            (
                "owner=someone\naddress=127.0.0.1:41873\nengine=running\nactive_jobs=0\nqueued_jobs=0\n",
                None,
            ),
            ("engine=asleep\n", None),
            ("", None),
        ] {
            assert_eq!(engine_state(&told(lines)), expected, "{lines}");
        }
    }

    #[test]
    fn the_host_script_answers_open_with_a_launch_code_and_never_the_token() {
        let home = Url::parse("http://127.0.0.1:42837/").unwrap();
        let recorded = std::str::from_utf8(OPEN).unwrap();
        let token_shaped = |piece: &str| piece.split('-').map(str::len).eq([8, 4, 4, 4, 12]);

        let answered = answers(OPEN).expect("recorded answers");

        assert_eq!(answered.keys().collect::<Vec<_>>(), ["code", "proof"]);
        assert!(launched(home, &answered).is_some());
        assert!(
            !recorded
                .split(|c: char| !(c.is_ascii_hexdigit() || c == '-'))
                .any(token_shaped)
        );
    }

    #[test]
    fn the_shell_opens_home_only_when_the_port_signs_the_nonce_as_the_engine_did() {
        let answered = answers(OPEN).expect("recorded answers");
        let proof = answered["proof"].clone();
        for (case, from_port, expected) in [
            ("the same proof", Some(proof.clone()), true),
            ("another proof", Some(proof.replace('0', "f")), false),
            ("upper case", Some(proof.to_uppercase()), false),
            ("cut short", Some(proof[1..].to_owned()), false),
            ("one more", Some(format!("{proof}0")), false),
            ("no answer", None, false),
        ] {
            assert_eq!(
                is_engine(&answered, from_port.as_deref()),
                expected,
                "{case}"
            );
        }
        for proof in [
            String::new(),
            proof.to_uppercase(),
            proof[1..].to_owned(),
            proof.replace('a', "g"),
        ] {
            let lines = format!("proof={proof}\n");
            assert!(!is_engine(&told(&lines), Some(&proof)), "{lines}");
        }
        assert!(!is_engine(&told("code=0\n"), Some(&answered["proof"])));
    }

    #[test]
    fn home_opens_only_once_the_port_has_signed_the_minted_code_twice() {
        let home = Url::parse("http://127.0.0.1:42837/").unwrap();
        let answered = answers(OPEN).expect("recorded answers");
        let proof = answered["proof"].clone();
        let other = "f".repeat(64);
        let opened = launched(home.clone(), &answered).unwrap();
        for (case, replies, expected, asked) in [
            (
                "signed both times",
                [Some(proof.clone()), Some(proof.clone())],
                Ok(opened),
                2,
            ),
            (
                "another program answers first",
                [Some(other.clone()), Some(proof.clone())],
                Err(port_taken()),
                1,
            ),
            (
                "another program takes the port before navigating",
                [Some(proof.clone()), Some(other.clone())],
                Err(port_taken()),
                2,
            ),
            (
                "no answer",
                [None, Some(proof.clone())],
                Err(port_taken()),
                1,
            ),
        ] {
            let mut offered = Vec::new();

            let result = proved_home(home.clone(), &answered, |code| {
                offered.push(code.to_owned());
                replies[offered.len() - 1].clone()
            });

            assert_eq!(result, expected, "{case}");
            assert_eq!(offered, vec![answered["code"].clone(); asked], "{case}");
        }
        let mut offered = 0;
        let refused = proved_home(home, &told(&format!("code=0\nproof={proof}\n")), |_| {
            offered += 1;
            Some(proof.clone())
        });
        assert_eq!(refused, Err(Problem::launch_refused()));
        assert_eq!(offered, 0, "a malformed code is never offered to the port");
    }

    #[test]
    fn a_malformed_code_line_is_refused() {
        let home = Url::parse("http://127.0.0.1:42837/").unwrap();
        let code = "0123456789abcdef".repeat(4);
        let token_shaped = [
            &code[..8],
            &code[8..12],
            &code[12..16],
            &code[16..20],
            &code[20..32],
        ]
        .join("-");
        for lines in [
            String::new(),
            "code=\n".to_string(),
            format!("code={}\n", &code[1..]),
            format!("code={code}0\n"),
            format!("code={}\n", code.to_uppercase()),
            format!("code={}\n", code.replace('a', "g")),
            format!("code={code} \n"),
            format!("code= {code}\n"),
            format!("code={token_shaped}\n"),
            format!("selected={code}\n"),
        ] {
            assert_eq!(launched(home.clone(), &told(&lines)), None, "{lines}");
        }
        assert!(launched(home, &told(&format!("code={code}\n"))).is_some());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_failed_state_restore_keeps_the_backup_until_the_previous_engine_can_return() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("install");
        let pending = root.join("pending-engine");
        let binary = root.join("versions").join(COMMIT).join("bin/goblinsd");
        let candidate = "b".repeat(40);
        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        std::fs::create_dir_all(pending.join("state")).unwrap();
        std::fs::write(pending.join("candidate"), &candidate).unwrap();
        std::fs::write(pending.join("previous"), COMMIT).unwrap();
        let script = format!(
            r#"{}
installer() {{ [ "$*" = "select --commit {COMMIT}" ]; }}
ROOT_REL=install
STATE_REL=state
ACTION=rollback
COMMIT={candidate}
main"#,
            HOST_SCRIPT.trim_end().strip_suffix("main").unwrap()
        );
        let restore = || {
            std::process::Command::new("/bin/sh")
                .env("HOME", folder.path())
                .args(["-c", &script])
                .output()
                .unwrap()
        };

        std::os::unix::fs::symlink("/bin/false", &binary).unwrap();
        assert!(!restore().status.success());
        assert!(pending.join("state").is_dir());
        assert!(!root.join("returned-engine").exists());
        std::fs::remove_file(&binary).unwrap();
        std::os::unix::fs::symlink("/bin/true", &binary).unwrap();
        assert!(restore().status.success());
        assert!(!pending.exists());
        assert_eq!(
            std::fs::read_to_string(root.join("returned-engine")).unwrap(),
            candidate
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_update_checks_the_running_installation_before_stop_or_report() {
        for (action, owner, version, expected) in [
            ("update-engine", "desktop", "2.0.0-2", "update=manual"),
            ("update-engine", "desktop", "2.0.0-3", "update=waiting"),
            ("update-engine", "desktop", "2.0.0-4", "update=current"),
            ("update-engine", "desktop", "2.0.0-5", "error="),
            ("update-engine", "other", "2.0.0-3", "error="),
            ("update-report", "desktop", "2.0.0-4", "update=reported"),
            ("update-report", "desktop", "2.0.0-3", "error="),
            ("update-report", "other", "2.0.0-4", "error="),
        ] {
            let text = format!(
                r#"{}
locate() {{ engine=found; owner={owner}; binary=client; }}
timeout() {{
    case "$3" in
      --version) echo "goblinsd {version}" ;;
      --state-dir)
        case "$5" in
          stop) [ "$6" = --when-quiet ] && [ "{version}" = "2.0.0-3" ] ;;
          internal-update-report) [ "$(cat)" = "$REPORT" ] ;;
          *) return 1 ;;
        esac ;;
      *) return 1 ;;
    esac
}}
EXPECTED=2.0.0-4
PREVIOUS=2.0.0-3
if [ "{version}" = 2.0.0-2 ]; then PREVIOUS=2.0.0-2; fi
REPORT='{{"outcome":"switched"}}'
ACTION={action}
main"#,
                HOST_SCRIPT.trim_end().strip_suffix("main").unwrap()
            );
            let output = std::process::Command::new("/bin/sh")
                .args(["-c", &text])
                .output()
                .unwrap();
            let reply = String::from_utf8(output.stdout).unwrap();
            assert!(reply.contains(expected), "{reply}");
            assert_eq!(output.status.success(), expected != "error=");
            assert!(!reply.contains("outcome"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn quit_checks_ownership_and_asks_the_engine_about_waiting_messages() {
        for (owner, expected) in [("desktop", "quiet=busy"), ("other", "quiet=not-owned")] {
            let script = format!(
                r#"{}
locate() {{ engine=found; owner={owner}; pid=99999999; binary=client; }}
timeout() {{
    [ "$5 $6" = "stop --if-quiet" ] || exit 1
    echo '{{"turns":0,"queued_messages":1,"active_jobs":0,"queued_jobs":0}}'
    return 75
}}
ACTION=stop
main"#,
                HOST_SCRIPT.trim_end().strip_suffix("main").unwrap()
            );
            let output = std::process::Command::new("/bin/sh")
                .args(["-c", &script])
                .output()
                .unwrap();
            let reply = String::from_utf8(output.stdout).unwrap();
            assert!(reply.contains(expected), "{reply}");
            assert_eq!(reply.contains("queued_messages=1"), owner == "desktop");
        }
    }

    #[test]
    fn a_quiet_stop_is_read_only_from_the_host_scripts_own_answers() {
        let read =
            |stdout: &str| quiet(&answers(format!("{MARKER}\n{stdout}").as_bytes()).unwrap());
        let cases = [
            ("quiet=stopped\n", Quiet::Stopped),
            ("quiet=not-running\n", Quiet::NotRunning),
            (
                "quiet=busy\nturns=2\nqueued_messages=3\nactive_jobs=1\nqueued_jobs=0\n",
                Quiet::Busy(Work {
                    turns: 2,
                    queued_messages: 3,
                    active_jobs: 1,
                    queued_jobs: 0,
                }),
            ),
            ("quiet=busy\nturns=2\n", Quiet::Unconfirmed),
            ("quiet=unconfirmed\n", Quiet::Unconfirmed),
            ("stopped=yes\n", Quiet::Unconfirmed),
        ];

        for (stdout, expected) in cases {
            assert_eq!(read(stdout), expected, "{stdout}");
        }
        assert!(HOST_SCRIPT.contains("    quiet-stop) quiet_stop ;;\n"));
    }

    #[test]
    fn the_work_is_read_only_from_the_host_scripts_own_answers() {
        let read = |stdout: &str| work(&answers(format!("{MARKER}\n{stdout}").as_bytes()).unwrap());
        let cases = [
            ("work=not-running\n", Checked::NotRunning),
            (
                "work=running\nturns=0\nqueued_messages=1\nactive_jobs=0\nqueued_jobs=2\n",
                Checked::Running(Work {
                    turns: 0,
                    queued_messages: 1,
                    active_jobs: 0,
                    queued_jobs: 2,
                }),
            ),
            ("work=running\nturns=0\n", Checked::Unconfirmed),
            ("work=unconfirmed\n", Checked::Unconfirmed),
            ("quiet=stopped\n", Checked::Unconfirmed),
        ];

        for (stdout, expected) in cases {
            assert_eq!(read(stdout), expected, "{stdout}");
        }
        assert!(HOST_SCRIPT.contains("    work) work ;;\n"));
    }

    #[test]
    fn shipped_reads_only_a_well_formed_manifest() {
        let manifest = |commit: &str, archive: &str| {
            format!(
                "{{\"archive\":\"{archive}\",\"bytes\":1,\"channel\":\"development\",\"platform\":\"linux-x86_64\",\"schema\":1,\"sha256\":\"{}\",\"source_commit\":\"{commit}\"}}\n",
                "0".repeat(64)
            )
        };
        let archive = "code-goblins-v2-dev-linux-x86_64-0b4f6a1c0b4f.tar.gz";
        assert_eq!(
            shipped(manifest(COMMIT, archive).as_bytes()),
            Some(shipped_commit(COMMIT))
        );
        for (commit, archive) in [
            ("0b4f6a1", archive),
            (&COMMIT.to_uppercase()[..], archive),
            (COMMIT, "../code-goblins-v2-dev-x.tar.gz"),
            (COMMIT, "code-goblins-v2-dev-x y.tar.gz"),
            (COMMIT, "engine.tar.gz"),
        ] {
            assert_eq!(
                shipped(manifest(commit, archive).as_bytes()),
                None,
                "{commit} {archive}"
            );
        }
        assert_eq!(shipped(b"not json"), None);
    }

    #[test]
    fn plan_installs_only_a_version_that_is_not_selected() {
        for (shipped, selected, rolled_back, expected) in [
            (Some(COMMIT), Some(COMMIT), None, Plan::Keep),
            (
                Some(COMMIT),
                Some(OTHER),
                None,
                Plan::Install(shipped_commit(COMMIT)),
            ),
            (
                Some(COMMIT),
                None,
                None,
                Plan::Install(shipped_commit(COMMIT)),
            ),
            // The update failed to start and was rolled back: keep the previous version.
            (Some(COMMIT), Some(OTHER), Some(COMMIT), Plan::Keep),
            // A first install that failed is tried again; there is nothing to keep.
            (
                Some(COMMIT),
                None,
                Some(COMMIT),
                Plan::Install(shipped_commit(COMMIT)),
            ),
            (None, Some(OTHER), None, Plan::Keep),
            (None, None, None, Plan::Nothing),
        ] {
            assert_eq!(
                plan(shipped.map(shipped_commit), selected, rolled_back),
                expected
            );
        }
    }

    #[test]
    fn plain_path_drops_only_the_verbatim_drive_prefix() {
        assert_eq!(
            plain_path(r"\\?\C:\Program Files\Code Goblins"),
            r"C:\Program Files\Code Goblins"
        );
        assert_eq!(
            plain_path(r"C:\Program Files\Code Goblins"),
            r"C:\Program Files\Code Goblins"
        );
        assert_eq!(plain_path(r"\\?\UNC\server\share"), r"\\?\UNC\server\share");
    }

    #[test]
    fn a_failed_step_carries_one_bounded_line_of_detail() {
        assert_eq!(
            install_failed(Some("installation refused: archive integrity check failed")),
            Problem::new(
                "install-failed",
                "The engine could not be installed in Ubuntu: installation refused: archive integrity check failed"
            )
        );
        assert_eq!(
            install_failed(None),
            Problem::new(
                "install-failed",
                "The engine could not be installed in Ubuntu"
            )
        );
        let long = "x".repeat(500);
        assert_eq!(
            herdr_failed(Some(&long)).reason.chars().count(),
            "Herdr Core could not be placed: ".len() + 160
        );
    }

    #[test]
    fn the_windows_page_has_a_block_for_every_step_and_problem() {
        use crate::status::page::{self, WINDOWS};
        for step in [
            STEP_WSL,
            STEP_DISTRIBUTION,
            STEP_ACCOUNT,
            STEP_TOOLS,
            Step::FINDING,
            STEP_INSTALL,
            STEP_HERDR,
            Step::STARTING,
            Step::WAITING,
            STEP_LOOPBACK,
        ]
        .into_iter()
        .chain(setup::Step::ALL.map(running))
        {
            page::assert_shows_step(WINDOWS, step);
        }
        for problem in [
            ubuntu_unavailable(None),
            engine_unanswered(),
            manifest_unreadable(),
            install_failed(None),
            herdr_failed(None),
            update_rolled_back(),
            rollback_failed(None),
            loopback_blocked(),
            port_taken(),
            Problem::engine_files_missing(),
            Problem::engine_unverified(),
            Problem::start_failed(),
            Problem::engine_exited(),
            Problem::start_unconfirmed(),
        ] {
            page::assert_offers_the_owner_a_way_on(WINDOWS, &problem);
        }
    }

    #[test]
    fn every_wait_the_setup_can_reach_is_a_block_that_tells_the_owner_what_to_do() {
        use crate::status::page::{self, WINDOWS};
        for wait in setup::tests::reachable_waits() {
            let problem = waiting(&wait, &[&TOOLS[0]], Some("detail"));
            page::assert_offers_the_owner_a_way_on(WINDOWS, &problem);
            page::assert_has_press(WINDOWS, &problem);
        }
    }
}
