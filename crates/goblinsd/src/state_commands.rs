use anyhow::{Result, bail};
use goblins_core::{backup, uninstall};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const IN_FLIGHT: &str = "A launch, an input or a landing that was in flight when the backup was taken shows as uncertain and is not repeated.";
const A_CLONE: &str = "This copy is a new installation: it has its own identity and cache namespaces and none of the original's tokens, and it has no phone address until one is set for this machine, so it can run beside the original.";
const PAIR_AGAIN: &str = "Paired phones and enrolled workers were revoked, because the backup cannot know which were revoked after it was taken. Pair or enroll each again.";
const NEEDS_A_BACKUP: &str =
    "an uninstall takes a backup before it removes anything; name a new path for it with --backup";
const NOT_CONFIRMED: &str = "Nothing was removed. Run this again with --backup <new path> --confirm to remove what is listed.";

pub fn backup(state_dir: &Path, to: &Path) -> Result<Value> {
    let written = backup::write(state_dir, to)?;
    Ok(json!({
        "backup": written.directory,
        "format_version": written.manifest.format_version,
        "created_at_ms": written.manifest.created_at_ms,
        "files": written.manifest.files,
        "left_out": written.left_out,
        "keys": backup::KEYS,
    }))
}

pub fn restore(state_dir: &Path, from: &Path, is_clone: bool) -> Result<Value> {
    let restored = if is_clone {
        backup::clone(from, state_dir)?
    } else {
        backup::restore(from, state_dir)?
    };
    Ok(json!({
        "restored": restored.state_dir,
        "clone": is_clone.then_some(A_CLONE),
        "backup_created_at_ms": restored.manifest.created_at_ms,
        "previous_state": restored.previous,
        "keys": backup::KEYS,
        "in_flight": IN_FLIGHT,
        "access": PAIR_AGAIN,
    }))
}

pub async fn uninstall(
    state_dir: PathBuf,
    install_dir: Option<PathBuf>,
    remove_data: bool,
    backup: Option<PathBuf>,
    confirm: bool,
) -> Result<Value> {
    let request = uninstall::Request {
        state_dir,
        install_dir: install_dir.or_else(installed_beside_this_program),
        remove_data,
    };
    if !confirm {
        let plan = uninstall::plan(&request).await?;
        return Ok(json!({
            "confirmed": false,
            "removes": plan.removes,
            "keeps": plan.keeps,
            "notes": plan.notes,
            "next": NOT_CONFIRMED,
        }));
    }
    let Some(backup) = backup else {
        bail!(NEEDS_A_BACKUP);
    };
    let done = uninstall::run(&request, &backup).await?;
    Ok(json!({
        "confirmed": true,
        "backup": done.backup,
        "removed": done.removed,
        "kept": done.kept,
        "notes": done.notes,
    }))
}

fn installed_beside_this_program() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    uninstall::install_root_for(&program)
}
