//! Single-use ACP permission decisions live beside the immutable turn receipt.
//! The adapter never receives a path to these records. Only the controller
//! writes owner choices; only the wrapper resolves its original SDK request.
use super::{HarnessError, Result, wrapper};
use crate::{
    controller::{private_dir, write_json},
    state::now_ms,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_REQUESTS: usize = 32;
const MAX_RECORD_BYTES: usize = 64 * 1024;
pub(super) const WAIT_MS: i64 = 300_000;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionRequest {
    pub id: String,
    pub turn_id: String,
    pub title: String,
    pub tool_kind: String,
    pub options: Vec<PermissionOption>,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PermissionDecision {
    /// None means cancel, not allow. The index refers to this request only.
    pub option_index: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct PermissionCard {
    pub chat_id: String,
    #[serde(flatten)]
    pub request: PermissionRequest,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Hold {
    until_ms: Option<i64>,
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

fn request(directory: &Path, turn_id: &str, id: &str) -> Result<PermissionRequest> {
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

fn hold_state(directory: &Path, id: &str) -> Result<Option<Hold>> {
    let file = path(directory, id, "held")?;
    if !file.exists() {
        return Ok(None);
    }
    Ok(Some(wrapper::read_private(&file, MAX_RECORD_BYTES)?))
}

pub(super) fn deadline(directory: &Path, request: &PermissionRequest) -> Result<Option<i64>> {
    Ok(match hold_state(directory, &request.id)? {
        Some(hold) => hold.until_ms,
        None => Some(request.expires_at_ms),
    })
}

pub(super) fn is_open(directory: &Path, request: &PermissionRequest) -> Result<bool> {
    Ok(deadline(directory, request)?.is_none_or(|deadline| now_ms() < deadline))
}

pub(super) fn hold(directory: &Path, id: &str) -> Result<()> {
    if hold_state(directory, id)? != Some(Hold { until_ms: None }) {
        write_json(&path(directory, id, "held")?, &Hold { until_ms: None })?;
    }
    Ok(())
}

pub(super) fn release(directory: &Path, id: &str) -> Result<()> {
    if hold_state(directory, id)? == Some(Hold { until_ms: None }) {
        write_json(
            &path(directory, id, "held")?,
            &Hold {
                until_ms: Some(now_ms() + WAIT_MS),
            },
        )?;
    }
    Ok(())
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
        if is_open(directory, &request)?
            && !path(directory, id, "closed")?.exists()
            && decision(directory, id)?.is_none()
        {
            requests.push(request);
        }
    }
    requests.sort_by(|left, right| {
        (left.created_at_ms, &left.id).cmp(&(right.created_at_ms, &right.id))
    });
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
    if !active
        || !is_open(directory, &request)?
        || path(directory, id, "closed")?.exists()
        || directory.join("result.json").exists()
    {
        return Err(HarnessError::Conflict(
            "permission request is no longer active".into(),
        ));
    }
    if choice
        .option_index
        .is_some_and(|index| !request.options.iter().any(|option| option.index == index))
    {
        return Err(invalid(
            "permission choice is not an offered single-use option",
        ));
    }
    Ok(None)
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

    fn fixture() -> (tempfile::TempDir, PermissionRequest) {
        let root = tempfile::tempdir().unwrap();
        let now = now_ms();
        let request = PermissionRequest {
            id: uuid::Uuid::new_v4().to_string(),
            turn_id: "turn".into(),
            title: "Run tests".into(),
            tool_kind: "execute".into(),
            options: vec![PermissionOption {
                index: 1,
                kind: PermissionKind::AllowOnce,
                label: "Allow once".into(),
            }],
            created_at_ms: now,
            expires_at_ms: now + WAIT_MS,
        };
        create(root.path(), &request).unwrap();
        (root, request)
    }

    #[test]
    fn requests_in_the_same_millisecond_are_ordered_by_id() {
        let (root, mut request) = fixture();
        for number in (1..=8).rev() {
            request.id = uuid::Uuid::from_u128(number).to_string();
            create(root.path(), &request).unwrap();
        }

        let waiting = pending(root.path(), "turn").unwrap();

        assert_eq!(waiting.len(), 9);
        assert!(waiting.is_sorted_by(|left, right| left.id < right.id));
    }

    #[test]
    fn choices_are_durable_turn_bound_and_immutable() {
        let (root, request) = fixture();
        let choice = PermissionDecision {
            option_index: Some(1),
        };
        assert_eq!(pending(root.path(), "turn").unwrap().len(), 1);
        assert!(answer(root.path(), "wrong", &request.id, choice.clone(), true).is_err());
        assert!(
            answer(
                root.path(),
                "turn",
                &request.id,
                PermissionDecision {
                    option_index: Some(0),
                },
                true,
            )
            .is_err()
        );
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
    fn a_held_request_never_expires_and_gets_a_full_wait_once_released() {
        let (root, mut request) = fixture();
        request.expires_at_ms = now_ms() - 1;
        write_json(
            &path(root.path(), &request.id, "request").unwrap(),
            &request,
        )
        .unwrap();
        let expired = pending(root.path(), "turn").unwrap();

        hold(root.path(), &request.id).unwrap();
        let held = pending(root.path(), "turn").unwrap();
        let held_deadline = deadline(root.path(), &request).unwrap();
        release(root.path(), &request.id).unwrap();
        let released_deadline = deadline(root.path(), &request).unwrap().unwrap();
        hold(root.path(), &request.id).unwrap();
        let choice = PermissionDecision {
            option_index: Some(1),
        };
        let answered = answer(root.path(), "turn", &request.id, choice.clone(), true).unwrap();

        assert!(expired.is_empty());
        assert_eq!(held.len(), 1);
        assert_eq!(held_deadline, None);
        assert!(released_deadline > now_ms() + WAIT_MS - 60_000);
        assert_eq!(answered, choice);
    }

    #[test]
    fn closed_or_inactive_request_cannot_be_approved() {
        let (root, request) = fixture();
        let choice = PermissionDecision {
            option_index: Some(1),
        };
        assert!(answer(root.path(), "turn", &request.id, choice.clone(), false).is_err());
        close(root.path(), &request.id).unwrap();
        assert!(pending(root.path(), "turn").unwrap().is_empty());
        assert!(answer(root.path(), "turn", &request.id, choice, true).is_err());
    }
}
