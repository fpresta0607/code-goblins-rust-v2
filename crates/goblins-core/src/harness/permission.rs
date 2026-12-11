//! An ACP permission request lives beside the turn that asked it, with the
//! exact command, the files it changes and the folder it works in. The
//! adapter never receives a path to these records. Only the controller writes
//! owner choices and the chat's policy; only the wrapper answers its original
//! SDK request, and it waits for as long as its turn runs.
use super::{ApprovalMode, HarnessError, Result, wrapper};
use crate::{
    controller::{private_dir, write_json},
    secrets::Scrubber,
    shows::{STACKED_MARKS, is_hidden},
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fmt::Write,
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};

const MAX_REQUESTS: usize = 32;
const MAX_RECORD_BYTES: usize = 256 * 1024;
const MAX_POLICY_BYTES: usize = 4 * 1024;
const MAX_TITLE: usize = 256;
const MAX_COMMAND: usize = 8 * 1024;
const MAX_PATHS: usize = 64;
const MAX_PATH: usize = 1024;
const MAX_CHANGES: usize = 4;
const MAX_CHANGE_TEXT: usize = 2 * 1024;
/// Written by the controller beside each running turn, read by its wrapper.
pub(super) const POLICY_FILE: &str = "permission-policy.json";
/// The tool kinds an owner may allow for the rest of a chat. A kind the
/// protocol does not name is never allowed ahead of time.
pub const ALLOWABLE_IN_CHAT: [&str; 5] = ["execute", "edit", "delete", "move", "fetch"];
const KNOWN_KINDS: [&str; 10] = [
    "read",
    "edit",
    "delete",
    "move",
    "search",
    "execute",
    "think",
    "fetch",
    "switch_mode",
    "other",
];
const READ_KINDS: [&str; 3] = ["read", "search", "think"];
const CHANGE_KINDS: [&str; 3] = ["edit", "delete", "move"];
const PATH_KEYS: [&str; 3] = ["path", "filePath", "file_path"];

static MARK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\p{M}$").expect("the mark pattern compiles"));

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionKind {
    AllowOnce,
    RejectOnce,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionOption {
    pub index: usize,
    pub kind: PermissionKind,
    pub label: String,
}

/// One file a request changes, with the text the agent says it will write.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FileChange {
    pub path: String,
    pub old_text: Option<String>,
    pub new_text: Option<String>,
    pub is_cut: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionRequest {
    pub id: String,
    pub turn_id: String,
    pub title: String,
    pub tool_kind: String,
    /// Exactly what the agent says it will run, characters that are invisible
    /// on screen written as escapes.
    pub command: Option<String>,
    pub folder: String,
    pub paths: Vec<String>,
    /// A part of the request names a file in a way that cannot be read.
    pub paths_unknown: bool,
    pub changes: Vec<FileChange>,
    /// The command or the folder was too long or too odd to show whole, so
    /// the request can only be declined.
    pub is_whole: bool,
    pub has_hidden_characters: bool,
    pub is_outside_sandbox: bool,
    pub options: Vec<PermissionOption>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PermissionDecision {
    /// None means cancel, not allow. The index refers to this request only.
    pub option_index: Option<usize>,
}

/// How long an owner's answer lasts. A chat answer also allows the same kind
/// of request for the rest of the chat.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DecisionScope {
    #[default]
    Once,
    Chat,
}

/// A chat's mode and what its owner allowed for the rest of it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChatPermissions {
    pub mode: ApprovalMode,
    pub allowed_in_chat: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
pub struct PermissionCard {
    pub chat_id: String,
    pub can_allow_in_chat: bool,
    #[serde(flatten)]
    pub request: PermissionRequest,
}

impl PermissionCard {
    pub(super) fn new(chat_id: String, request: PermissionRequest) -> Self {
        Self {
            can_allow_in_chat: request.is_whole
                && ALLOWABLE_IN_CHAT.contains(&request.tool_kind.as_str()),
            chat_id,
            request,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Disposition {
    Allow,
    Ask,
    Decline,
}

/// What an agent's request says, read once from the wire.
#[derive(Debug)]
pub(super) struct Described {
    pub title: String,
    pub tool_kind: String,
    pub command: Option<String>,
    pub folder: String,
    pub paths: Vec<String>,
    pub paths_unknown: bool,
    pub changes: Vec<FileChange>,
    pub is_whole: bool,
    pub has_hidden_characters: bool,
    /// Every file it changes is named and lies inside the chat's folder.
    pub stays_in_folder: bool,
}

/// The answer the chat's policy gives before anyone is asked. Reads never
/// ask; a turn that may not change anything declines the rest.
pub(super) fn disposition(
    policy: &ChatPermissions,
    may_change: bool,
    described: &Described,
) -> Disposition {
    let kind = described.tool_kind.as_str();
    if READ_KINDS.contains(&kind) {
        return Disposition::Allow;
    }
    if !may_change {
        return Disposition::Decline;
    }
    // An agent changing its own mode could stop asking after the owner
    // narrows the chat's, so that always asks, even under Full access.
    if kind == "switch_mode" {
        return Disposition::Ask;
    }
    let is_allowed_ahead = described.is_whole
        && ALLOWABLE_IN_CHAT.contains(&kind)
        && policy.allowed_in_chat.contains(kind);
    match policy.mode {
        ApprovalMode::FullAccess => Disposition::Allow,
        _ if is_allowed_ahead => Disposition::Allow,
        ApprovalMode::AutoAcceptEdits
            if described.is_whole && CHANGE_KINDS.contains(&kind) && described.stays_in_folder =>
        {
            Disposition::Allow
        }
        _ => Disposition::Ask,
    }
}

/// The text as it will run, with every character that is invisible on screen
/// written as an escape. None when it does not fit.
fn shown(text: &str, limit: usize, hidden: &mut bool) -> Option<String> {
    let stacked = STACKED_MARKS.is_match(text);
    let mut out = String::new();
    let mut buffer = [0; 4];
    for character in text.chars() {
        let is_escaped = (is_hidden(character) && !matches!(character, '\n' | '\t'))
            || (stacked && MARK.is_match(character.encode_utf8(&mut buffer)));
        if is_escaped {
            *hidden = true;
            let _ = write!(out, "\\u{{{:04x}}}", u32::from(character));
        } else {
            out.push(character);
        }
        if out.len() > limit {
            return None;
        }
    }
    Some(out)
}

/// An argument list written so a POSIX shell reads back the same words.
fn shell_words(words: &[Value]) -> Option<String> {
    let mut line = Vec::new();
    for word in words {
        let word = word.as_str()?;
        let is_bare = !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c));
        line.push(if is_bare {
            word.to_owned()
        } else {
            format!("'{}'", word.replace('\'', r"'\''"))
        });
    }
    (!line.is_empty()).then(|| line.join(" "))
}

/// A path the policy can resolve the way the agent will, as in T3 Code: a
/// relative path that starts with `~`, has a scheme or uses backslashes may
/// name another file to the agent than it does joined to the folder.
fn checkable(value: &Value, folder: &Path) -> Option<PathBuf> {
    let path = value.as_str()?;
    if path.trim().is_empty() || path.contains('\0') {
        return None;
    }
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        return Some(candidate.to_owned());
    }
    let has_scheme = path.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    if path.starts_with('~') || has_scheme || path.contains('\\') {
        return None;
    }
    Some(folder.join(candidate))
}

/// Inside the folder after links are followed, never through `..` or into
/// its Git folder. A path that does not exist yet is judged by the nearest
/// folder above it that does.
fn is_inside(path: &Path, folder: &Path) -> bool {
    if path
        .components()
        .any(|part| matches!(part, Component::ParentDir))
    {
        return false;
    }
    let Ok(folder) = folder.canonicalize() else {
        return false;
    };
    let mut existing = path;
    let mut missing = Vec::new();
    let resolved = loop {
        match existing.canonicalize() {
            Ok(real) => break real,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if existing.symlink_metadata().is_ok() {
                    return false;
                }
                let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                    return false;
                };
                missing.push(name.to_owned());
                existing = parent;
            }
            Err(_) => return false,
        }
    };
    let resolved = missing
        .iter()
        .rev()
        .fold(resolved, |path, name| path.join(name));
    resolved.starts_with(&folder) && !resolved.starts_with(folder.join(".git"))
}

fn cut_text(value: Option<&str>, is_cut: &mut bool, hidden: &mut bool) -> Option<String> {
    let text = value?;
    let mut end = text.len().min(MAX_CHANGE_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    *is_cut |= end < text.len();
    let mut ignored = false;
    let kept = shown(&text[..end], MAX_CHANGE_TEXT * 10, &mut ignored);
    *hidden |= ignored;
    kept
}

/// Reads the tool call of `session/request_permission` the one way the
/// policy, the card and the owner all see it. Secrets the turn knows are
/// scrubbed first; None means the request names nothing an owner could judge.
pub(super) fn describe(tool: &Value, chat_folder: &Path, scrubber: &Scrubber) -> Option<Described> {
    let scrubbed = |text: &str| scrubber.scrub(text);
    let title: String = crate::owner_cards::card_words(&scrubbed(tool.get("title")?.as_str()?))
        .chars()
        .take(MAX_TITLE)
        .collect();
    if title.trim().is_empty() {
        return None;
    }
    let tool_kind = tool
        .get("kind")
        .and_then(Value::as_str)
        .filter(|kind| KNOWN_KINDS.contains(kind))
        .unwrap_or("other")
        .to_owned();
    let input = tool.get("rawInput").and_then(Value::as_object);
    let mut is_whole = true;
    let mut hidden = false;
    let command = match input
        .and_then(|input| input.get("command"))
        .filter(|value| !value.is_null())
    {
        None => None,
        Some(value) => {
            let line = match value {
                Value::String(line) => Some(line.clone()),
                Value::Array(words) => shell_words(words),
                _ => None,
            };
            let shown = line.and_then(|line| shown(&scrubbed(&line), MAX_COMMAND, &mut hidden));
            is_whole &= shown.is_some();
            shown
        }
    };
    // A command the request does not name cannot be judged from its title.
    is_whole &= tool_kind != "execute" || command.is_some();
    let folder = match input.and_then(|input| input.get("cwd")) {
        None | Some(Value::Null) => Some(chat_folder.to_owned()),
        Some(value) => checkable(value, chat_folder),
    };
    let folder = match folder
        .and_then(|folder| shown(&scrubbed(&folder.to_string_lossy()), MAX_PATH, &mut hidden))
    {
        Some(folder) => folder,
        None => {
            is_whole = false;
            String::new()
        }
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut paths_unknown = false;
    let mut name = |value: Option<&Value>, paths_unknown: &mut bool| match value
        .and_then(|value| checkable(value, chat_folder))
    {
        Some(path) if !paths.contains(&path) => paths.push(path),
        Some(_) => {}
        None => *paths_unknown = true,
    };
    match tool.get("locations") {
        None | Some(Value::Null) => {}
        Some(Value::Array(locations)) => {
            for location in locations {
                name(location.get("path"), &mut paths_unknown);
            }
        }
        Some(_) => paths_unknown = true,
    }
    let mut changes = Vec::new();
    match tool.get("content") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            for item in items {
                match item.get("type").and_then(Value::as_str) {
                    Some("content" | "terminal") => {}
                    Some("diff") => {
                        name(item.get("path"), &mut paths_unknown);
                        let mut is_cut = false;
                        let change = FileChange {
                            path: item
                                .get("path")
                                .and_then(Value::as_str)
                                .and_then(|path| shown(&scrubbed(path), MAX_PATH, &mut hidden))
                                .unwrap_or_default(),
                            old_text: cut_text(
                                item.get("oldText").and_then(Value::as_str),
                                &mut is_cut,
                                &mut hidden,
                            ),
                            new_text: cut_text(
                                item.get("newText").and_then(Value::as_str),
                                &mut is_cut,
                                &mut hidden,
                            ),
                            is_cut,
                        };
                        if changes.len() < MAX_CHANGES {
                            changes.push(change);
                        }
                    }
                    _ => paths_unknown = true,
                }
            }
        }
        Some(_) => paths_unknown = true,
    }
    if let Some(input) = input {
        for key in PATH_KEYS {
            if let Some(value) = input.get(key).filter(|value| !value.is_null()) {
                name(Some(value), &mut paths_unknown);
            }
        }
    }
    if paths.len() > MAX_PATHS {
        paths_unknown = true;
        paths.truncate(MAX_PATHS);
    }
    let stays_in_folder = !paths_unknown
        && !paths.is_empty()
        && paths.iter().all(|path| is_inside(path, chat_folder));
    let mut shown_paths = Vec::new();
    for path in &paths {
        match shown(&scrubbed(&path.to_string_lossy()), MAX_PATH, &mut hidden) {
            Some(path) => shown_paths.push(path),
            None => paths_unknown = true,
        }
    }
    Some(Described {
        title,
        tool_kind,
        command,
        folder,
        paths: shown_paths,
        paths_unknown,
        changes,
        is_whole,
        has_hidden_characters: hidden,
        stays_in_folder: stays_in_folder && !paths_unknown,
    })
}

/// The chat's policy as the controller last wrote it. A missing or unreadable
/// policy asks before everything.
pub(super) fn policy(directory: &Path) -> ChatPermissions {
    wrapper::read_private(&directory.join(POLICY_FILE), MAX_POLICY_BYTES).unwrap_or_default()
}

pub(super) fn write_policy(directory: &Path, policy: &ChatPermissions) -> Result<()> {
    write_json(&directory.join(POLICY_FILE), policy)?;
    Ok(())
}

fn invalid(message: &str) -> HarnessError {
    HarnessError::Invalid(message.into())
}

fn path(directory: &Path, id: &str, suffix: &str) -> Result<PathBuf> {
    let uuid = uuid::Uuid::parse_str(id).map_err(|_| invalid("invalid permission request ID"))?;
    if uuid.to_string() != id {
        return Err(invalid("noncanonical permission request ID"));
    }
    Ok(directory
        .join("permissions")
        .join(format!("{id}.{suffix}.json")))
}

pub(super) fn request(directory: &Path, turn_id: &str, id: &str) -> Result<PermissionRequest> {
    let request: PermissionRequest =
        wrapper::read_private(&path(directory, id, "request")?, MAX_RECORD_BYTES)?;
    if request.id != id || request.turn_id != turn_id || request.options.len() > 16 {
        return Err(invalid(
            "permission request identity or option budget mismatch",
        ));
    }
    Ok(request)
}

pub(super) fn create(directory: &Path, request: &PermissionRequest) -> Result<()> {
    let root = directory.join("permissions");
    private_dir(&root)?;
    let count = std::fs::read_dir(&root)?
        .filter_map(std::result::Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".request.json")
        })
        .take(MAX_REQUESTS)
        .count();
    if count >= MAX_REQUESTS {
        return Err(invalid("ACP permission request budget exhausted"));
    }
    let destination = path(directory, &request.id, "request")?;
    if destination.exists() || request.options.is_empty() || request.options.len() > 16 {
        return Err(invalid("duplicate or invalid ACP permission request"));
    }
    write_json(&destination, request)?;
    Ok(())
}

pub(super) fn decision(directory: &Path, id: &str) -> Result<Option<PermissionDecision>> {
    let file = path(directory, id, "decision")?;
    if !file.exists() {
        return Ok(None);
    }
    Ok(Some(wrapper::read_private(&file, MAX_RECORD_BYTES)?))
}

pub(super) fn close(directory: &Path, id: &str) -> Result<()> {
    write_json(&path(directory, id, "closed")?, &true)?;
    Ok(())
}

fn is_closed(directory: &Path, id: &str) -> Result<bool> {
    Ok(path(directory, id, "closed")?.exists() || directory.join("result.json").exists())
}

pub(super) fn pending(directory: &Path, turn_id: &str) -> Result<Vec<PermissionRequest>> {
    let root = directory.join("permissions");
    if !root.exists() || directory.join("result.json").exists() {
        return Ok(Vec::new());
    }
    let mut requests = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let name = entry?.file_name();
        let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".request.json")) else {
            continue;
        };
        if requests.len() >= MAX_REQUESTS {
            break;
        }
        let request = request(directory, turn_id, id)?;
        if !is_closed(directory, id)? && decision(directory, id)?.is_none() {
            requests.push(request);
        }
    }
    requests.sort_by_key(|request| request.created_at_ms);
    Ok(requests)
}

#[cfg(test)]
pub(super) fn answer(
    directory: &Path,
    turn_id: &str,
    id: &str,
    choice: PermissionDecision,
    active: bool,
) -> Result<PermissionDecision> {
    match check(directory, turn_id, id, &choice, active)? {
        Some(existing) => Ok(existing),
        None => write(directory, id, choice),
    }
}

/// Called under the controller's serialized ChatService operation lock.
/// An identical retry is harmless; a competing choice never replaces it.
pub(super) fn check(
    directory: &Path,
    turn_id: &str,
    id: &str,
    choice: &PermissionDecision,
    active: bool,
) -> Result<Option<PermissionDecision>> {
    let request = request(directory, turn_id, id)?;
    if let Some(existing) = decision(directory, id)? {
        if existing == *choice {
            return Ok(Some(existing));
        }
        return Err(HarnessError::Conflict(
            "a different permission decision was recorded".into(),
        ));
    }
    if !active || is_closed(directory, id)? {
        return Err(HarnessError::Conflict(
            "permission request is no longer active".into(),
        ));
    }
    let chosen = choice.option_index.map(|index| {
        request
            .options
            .iter()
            .find(|option| option.index == index)
            .map(|option| option.kind)
    });
    match chosen {
        Some(None) => Err(invalid(
            "permission choice is not an offered single-use option",
        )),
        Some(Some(PermissionKind::AllowOnce)) if !request.is_whole => Err(invalid(
            "this request could not be shown whole, so it can only be declined",
        )),
        _ => Ok(None),
    }
}

pub(super) fn write(
    directory: &Path,
    id: &str,
    choice: PermissionDecision,
) -> Result<PermissionDecision> {
    write_json(&path(directory, id, "decision")?, &choice)?;
    Ok(choice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(id: &str, is_whole: bool) -> PermissionRequest {
        PermissionRequest {
            id: id.into(),
            turn_id: "turn".into(),
            title: "Run tests".into(),
            tool_kind: "execute".into(),
            command: Some("cargo test".into()),
            folder: "/work".into(),
            paths: Vec::new(),
            paths_unknown: false,
            changes: Vec::new(),
            is_whole,
            has_hidden_characters: false,
            is_outside_sandbox: false,
            options: vec![
                PermissionOption {
                    index: 0,
                    kind: PermissionKind::RejectOnce,
                    label: "Reject".into(),
                },
                PermissionOption {
                    index: 1,
                    kind: PermissionKind::AllowOnce,
                    label: "Allow once".into(),
                },
            ],
            created_at_ms: crate::state::now_ms(),
        }
    }

    fn fixture(is_whole: bool) -> (tempfile::TempDir, PermissionRequest) {
        let root = tempfile::tempdir().unwrap();
        let request = record(&uuid::Uuid::new_v4().to_string(), is_whole);
        create(root.path(), &request).unwrap();
        (root, request)
    }

    fn described(tool: Value, folder: &Path) -> Described {
        describe(&tool, folder, &Scrubber::default()).unwrap()
    }

    fn allow(index: usize) -> PermissionDecision {
        PermissionDecision {
            option_index: Some(index),
        }
    }

    #[test]
    fn choices_are_durable_turn_bound_and_immutable() {
        let (root, request) = fixture(true);
        let choice = allow(1);
        assert_eq!(pending(root.path(), "turn").unwrap().len(), 1);
        assert!(answer(root.path(), "wrong", &request.id, choice.clone(), true).is_err());
        assert!(answer(root.path(), "turn", &request.id, allow(7), true).is_err());
        assert_eq!(
            answer(root.path(), "turn", &request.id, choice.clone(), true).unwrap(),
            choice
        );
        assert_eq!(
            decision(root.path(), &request.id).unwrap(),
            Some(choice.clone())
        );
        assert!(pending(root.path(), "turn").unwrap().is_empty());
        assert_eq!(
            answer(root.path(), "turn", &request.id, choice.clone(), false).unwrap(),
            choice
        );
        assert!(
            answer(
                root.path(),
                "turn",
                &request.id,
                PermissionDecision { option_index: None },
                true,
            )
            .is_err()
        );
    }

    #[test]
    fn a_request_waits_until_its_turn_ends_however_long_that_takes() {
        let (root, mut request) = fixture(true);
        request.created_at_ms -= 24 * 60 * 60 * 1000;
        write_json(
            &path(root.path(), &request.id, "request").unwrap(),
            &request,
        )
        .unwrap();
        let after_a_day = pending(root.path(), "turn").unwrap();

        write_json(&root.path().join("result.json"), &true).unwrap();
        let after_the_turn = pending(root.path(), "turn").unwrap();
        let answered_after = answer(root.path(), "turn", &request.id, allow(1), true);

        assert_eq!(after_a_day.len(), 1);
        assert!(after_the_turn.is_empty());
        assert!(answered_after.is_err());
    }

    #[test]
    fn closed_or_inactive_request_cannot_be_approved() {
        let (root, request) = fixture(true);
        assert!(answer(root.path(), "turn", &request.id, allow(1), false).is_err());
        close(root.path(), &request.id).unwrap();
        assert!(pending(root.path(), "turn").unwrap().is_empty());
        assert!(answer(root.path(), "turn", &request.id, allow(1), true).is_err());
    }

    #[test]
    fn a_request_not_shown_whole_can_only_be_declined() {
        let (root, request) = fixture(false);

        let allowed = answer(root.path(), "turn", &request.id, allow(1), true);
        let declined = answer(root.path(), "turn", &request.id, allow(0), true);

        assert!(allowed.is_err());
        assert_eq!(declined.unwrap(), allow(0));
    }

    #[test]
    fn a_request_keeps_the_exact_command_paths_and_folder() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path();

        let command = described(
            json!({"title": "Run the tests", "kind": "execute",
                   "rawInput": {"command": "cargo test --locked", "cwd": "crates/core"}}),
            folder,
        );
        let words = described(
            json!({"title": "Run", "kind": "execute",
                   "rawInput": {"command": ["bash", "-lc", "echo 'hi there'"]}}),
            folder,
        );
        let edit = described(
            json!({"title": "Write the form", "kind": "edit",
                   "locations": [{"path": "src/form.rs"}],
                   "content": [{"type": "diff", "path": folder.join("src/form.rs"),
                                "oldText": "a", "newText": "b"}]}),
            folder,
        );

        assert_eq!(command.command.as_deref(), Some("cargo test --locked"));
        assert_eq!(command.folder, folder.join("crates/core").to_string_lossy());
        assert!(command.is_whole && command.paths.is_empty());
        assert_eq!(
            words.command.as_deref(),
            Some(r#"bash -lc 'echo '\''hi there'\'''"#)
        );
        assert_eq!(words.folder, folder.to_string_lossy());
        assert_eq!(
            edit.paths,
            [folder.join("src/form.rs").to_string_lossy().into_owned()]
        );
        assert_eq!(edit.changes[0].old_text.as_deref(), Some("a"));
        assert_eq!(edit.changes[0].new_text.as_deref(), Some("b"));
        assert!(edit.stays_in_folder && !edit.paths_unknown);
    }

    #[test]
    fn a_card_never_hides_what_will_run() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path();
        let scrubber =
            Scrubber::new(&[
                crate::secrets::SecretValue::new("private-test-token".into()).unwrap(),
            ]);

        let reversed = described(
            json!({"title": "Run", "kind": "execute",
                   "rawInput": {"command": "echo safe\u{202e}fr- mr\u{2066}"}}),
            folder,
        );
        let long = described(
            json!({"title": "Run", "kind": "execute",
                   "rawInput": {"command": "x".repeat(MAX_COMMAND + 1)}}),
            folder,
        );
        let odd = described(
            json!({"title": "Run", "kind": "execute", "rawInput": {"command": {"argv": 1}}}),
            folder,
        );
        let secret = describe(
            &json!({"title": "Run private-test-token", "kind": "execute",
                    "rawInput": {"command": "curl -H private-test-token"}}),
            folder,
            &scrubber,
        )
        .unwrap();
        let unknown_kind = described(json!({"title": "Run", "kind": "teleport"}), folder);
        let unnamed_command = described(json!({"title": "ls", "kind": "execute"}), folder);

        assert_eq!(
            reversed.command.as_deref(),
            Some(r"echo safe\u{202e}fr- mr\u{2066}")
        );
        assert!(reversed.has_hidden_characters && reversed.is_whole);
        assert!(!long.is_whole && long.command.is_none());
        assert!(!odd.is_whole);
        assert!(!format!("{secret:?}").contains("private-test-token"));
        assert_eq!(unknown_kind.tool_kind, "other");
        assert!(!unnamed_command.is_whole && unnamed_command.command.is_none());
        assert!(describe(&json!({"title": " ", "kind": "execute"}), folder, &scrubber).is_none());
    }

    #[test]
    fn a_change_stays_in_the_folder_only_when_every_path_is_inside() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("work");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::create_dir_all(root.path().join("elsewhere")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path().join("elsewhere"), folder.join("link")).unwrap();
        let stays = |paths: Value| {
            described(
                json!({"title": "Edit", "kind": "edit", "locations": paths}),
                &folder,
            )
            .stays_in_folder
        };

        assert!(stays(
            json!([{"path": "src/new/file.rs"}, {"path": folder.join("a.txt")}])
        ));
        assert!(!stays(json!([])));
        assert!(!stays(json!([{"path": "/etc/hosts"}])));
        assert!(!stays(json!([{"path": "src/../../outside.txt"}])));
        assert!(!stays(json!([{"path": ".git/config"}])));
        assert!(!stays(json!([{"path": "~/notes"}])));
        assert!(!stays(json!([{"path": "file:///etc/hosts"}])));
        assert!(!stays(json!([{"path": 7}])));
        #[cfg(unix)]
        assert!(!stays(json!([{"path": "link/escape.txt"}])));
    }

    #[test]
    fn the_mode_decides_which_requests_ask() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path();
        let inside = described(
            json!({"title": "Edit", "kind": "edit", "locations": [{"path": "a.txt"}]}),
            folder,
        );
        let outside = described(
            json!({"title": "Edit", "kind": "edit", "locations": [{"path": "/etc/hosts"}]}),
            folder,
        );
        let command = described(
            json!({"title": "Run", "kind": "execute", "rawInput": {"command": "ls"}}),
            folder,
        );
        let read = described(json!({"title": "Read", "kind": "read"}), folder);
        let own_mode = described(
            json!({"title": "Stop asking", "kind": "switch_mode"}),
            folder,
        );
        let mode = |mode| ChatPermissions {
            mode,
            allowed_in_chat: BTreeSet::new(),
        };
        let supervised = mode(ApprovalMode::Supervised);
        let auto = mode(ApprovalMode::AutoAcceptEdits);
        let full = mode(ApprovalMode::FullAccess);
        let allowed_commands = ChatPermissions {
            mode: ApprovalMode::Supervised,
            allowed_in_chat: BTreeSet::from(["execute".to_owned()]),
        };

        assert_eq!(disposition(&supervised, true, &inside), Disposition::Ask);
        assert_eq!(disposition(&auto, true, &inside), Disposition::Allow);
        assert_eq!(disposition(&auto, true, &outside), Disposition::Ask);
        assert_eq!(disposition(&supervised, true, &command), Disposition::Ask);
        assert_eq!(disposition(&auto, true, &command), Disposition::Ask);
        assert_eq!(disposition(&full, true, &command), Disposition::Allow);
        assert_eq!(disposition(&full, true, &outside), Disposition::Allow);
        assert_eq!(
            disposition(&allowed_commands, true, &command),
            Disposition::Allow
        );
        assert_eq!(
            disposition(&allowed_commands, true, &inside),
            Disposition::Ask
        );
        assert_eq!(disposition(&supervised, true, &read), Disposition::Allow);
        assert_eq!(disposition(&full, true, &own_mode), Disposition::Ask);
        assert_eq!(disposition(&full, false, &own_mode), Disposition::Decline);
        assert_eq!(disposition(&full, false, &command), Disposition::Decline);
        assert_eq!(disposition(&supervised, false, &read), Disposition::Allow);
    }

    #[test]
    fn a_missing_or_unreadable_policy_asks_before_everything() {
        let root = tempfile::tempdir().unwrap();
        let missing = policy(root.path());
        std::fs::write(root.path().join(POLICY_FILE), "{\"mode\":\"full_access\"").unwrap();
        let unreadable = policy(root.path());
        let chosen = ChatPermissions {
            mode: ApprovalMode::FullAccess,
            allowed_in_chat: BTreeSet::new(),
        };
        write_policy(root.path(), &chosen).unwrap();

        assert_eq!(missing, ChatPermissions::default());
        assert_eq!(unreadable, ChatPermissions::default());
        assert_eq!(policy(root.path()), chosen);
    }
}
