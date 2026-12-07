//! Private, per-turn handoff between the durable controller and its running
//! wrapper. Only the wrapper can claim an effect and record the provider reply.
use super::{
    LiveSteering, MAX_DESCRIPTOR, SteerRecord, SteerState, TurnRecord, TurnRequest, TurnState,
    types::Result, validate_id, wrapper::read_private,
};
use crate::controller::{private_dir, write_json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const MAX_OPERATIONS: usize = 32;

pub(super) fn mailbox(turn: &Path) -> PathBuf {
    turn.join("live-steering")
}

fn request_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.request.json"))
}

fn claim_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.claim.json"))
}

fn result_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.result.json"))
}

pub(super) fn set_ready(dir: &Path, ready: bool) -> Result<()> {
    let path = dir.join("ready.json");
    if ready {
        write_json(&path, &true)?;
    } else {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn ids(dir: &Path) -> Result<Vec<String>> {
    let rows = match fs::read_dir(dir) {
        Ok(rows) => rows,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut ids = Vec::new();
    for row in rows {
        let row = row?;
        if let Some(name) = row
            .file_name()
            .to_str()
            .and_then(|s| s.strip_suffix(".request.json"))
        {
            validate_id(name)?;
            ids.push(name.to_owned());
            if ids.len() > MAX_OPERATIONS {
                return Err(super::HarnessError::Invalid(
                    "steering history limit reached".into(),
                ));
            }
        }
    }
    ids.sort_unstable();
    Ok(ids)
}

fn state(dir: &Path, id: &str, active: bool) -> Result<SteerState> {
    let result = result_path(dir, id);
    if result.is_file() {
        return read_private(&result, 1024);
    }
    Ok(if active {
        SteerState::Pending
    } else if claim_path(dir, id).is_file() {
        SteerState::Uncertain
    } else {
        SteerState::NotSent
    })
}

pub(super) fn snapshot(turn_dir: &Path, turn: &TurnRecord) -> Result<LiveSteering> {
    let dir = mailbox(turn_dir);
    let active = turn.state == TurnState::Running;
    let operations = ids(&dir)?
        .into_iter()
        .map(|id| {
            Ok(SteerRecord {
                state: state(&dir, &id, active)?,
                id,
                turn_id: turn.id.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let available = active
        && dir.join("ready.json").is_file()
        && operations.len() < MAX_OPERATIONS
        && !operations
            .iter()
            .any(|op| matches!(op.state, SteerState::Pending | SteerState::Uncertain));
    Ok(LiveSteering {
        turn_id: turn.id.clone(),
        available,
        operations,
    })
}

pub(super) fn submit(
    turn_dir: &Path,
    turn: &TurnRecord,
    request: TurnRequest,
) -> Result<SteerRecord> {
    let dir = mailbox(turn_dir);
    let request_file = request_path(&dir, &request.id);
    let active = turn.state == TurnState::Running;
    if request_file.is_file() {
        let original: TurnRequest = read_private(&request_file, MAX_DESCRIPTOR)?;
        if original.text != request.text || original.id != request.id {
            return Err(super::HarnessError::Conflict(
                "steering identity describes different text".into(),
            ));
        }
        return Ok(SteerRecord {
            state: state(&dir, &request.id, active)?,
            id: request.id,
            turn_id: turn.id.clone(),
        });
    }
    if !snapshot(turn_dir, turn)?.available {
        return Err(super::HarnessError::Conflict(
            "provider is not accepting live steering for this turn".into(),
        ));
    }
    private_dir(&dir)?;
    write_json(&request_file, &request)?;
    Ok(SteerRecord {
        id: request.id,
        turn_id: turn.id.clone(),
        state: SteerState::Pending,
    })
}

pub(super) fn claim_next(dir: &Path) -> Result<Option<TurnRequest>> {
    for id in ids(dir)? {
        if claim_path(dir, &id).is_file() || result_path(dir, &id).is_file() {
            continue;
        }
        let request: TurnRequest = read_private(&request_path(dir, &id), MAX_DESCRIPTOR)?;
        if request.id != id {
            return Err(super::HarnessError::Conflict(
                "steering request identity mismatch".into(),
            ));
        }
        // The invocation is already exclusively claimed. Persist this additional
        // fence before sending any bytes so a lost reply cannot cause replay.
        write_json(&claim_path(dir, &id), &true)?;
        return Ok(Some(request));
    }
    Ok(None)
}

pub(super) fn finish(dir: &Path, id: &str, state: SteerState) -> Result<()> {
    write_json(&result_path(dir, id), &state)?;
    Ok(())
}
