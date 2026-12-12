use super::{ARCHIVE, DATABASE, HELD, is_archived_month, is_plain_path};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::MetadataExt,
    path::Path,
};

pub(super) const TREES: [&str; 6] = [
    "attachments",
    "chats",
    "computer",
    "notes",
    "config",
    "gates",
];

#[derive(PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    bytes: u64,
    changed: (i64, i64),
}

#[derive(Default)]
pub(super) struct Inventory {
    pub folders: BTreeSet<String>,
    pub excluded: BTreeSet<String>,
    files: BTreeMap<String, Stamp>,
}

pub(super) fn durable(path: &str, folder: bool) -> bool {
    let (root, rest) = path.split_once('/').unwrap_or((path, ""));
    if rest.is_empty() {
        return if folder {
            TREES.contains(&root) || root == ARCHIVE
        } else {
            HELD.contains(&root)
        };
    }
    let name = rest.rsplit('/').next().unwrap_or(rest);
    if name.starts_with(".write-") || name.ends_with(".lock") || name.ends_with(".sock") {
        return false;
    }
    match root {
        ARCHIVE => !folder && is_archived_month(path),
        "attachments" | "computer" | "notes" => true,
        "config" => !folder && matches!(rest, "settings.json" | "dispatch-policy.json"),
        "gates" => rest.split('/').nth(1).is_none_or(|part| part == "products"),
        "chats" => {
            let parts = rest.split('/').collect::<Vec<_>>();
            if folder {
                return matches!(
                    parts.as_slice(),
                    [_] | [_, _] | [_, _, "permissions" | "live-steering"]
                );
            }
            match parts.as_slice() {
                [_, "pi-state", "session.jsonl"] => true,
                [_, _, "permissions" | "live-steering", file] => {
                    file.ends_with(".json") && *file != "ready.json"
                }
                [_, _, file] => {
                    matches!(
                        *file,
                        "events.jsonl"
                            | "journal.jsonl"
                            | "result.json"
                            | "claimed"
                            | "usage.json"
                            | "failure.json"
                            | "activity.json"
                            | "compaction.json"
                            | "plan.json"
                            | "edits.json"
                    ) || file
                        .strip_prefix("picture-")
                        .is_some_and(|number| number.parse::<usize>().is_ok())
                }
                _ => false,
            }
        }
        _ => false,
    }
}

impl Inventory {
    pub fn scan(root: &Path) -> Result<Self> {
        let mut inventory = Self::default();
        let mut folders = vec![String::new()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(root.join(&folder))? {
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .ok()
                    .context("state file name is not UTF-8")?;
                let path = format!("{folder}{name}");
                let kind = entry.file_type()?;
                if !durable(&path, kind.is_dir()) {
                    ensure!(
                        !durable(&path, !kind.is_dir()),
                        "{path} is not a plain file or folder of the expected kind"
                    );
                    inventory.excluded.insert(path);
                    continue;
                }
                ensure!(is_plain_path(&path), "invalid state path");
                if kind.is_dir() {
                    folders.push(format!("{path}/"));
                    inventory.folders.insert(path);
                } else {
                    let found = std::fs::symlink_metadata(entry.path())?;
                    ensure!(
                        found.is_file() && found.nlink() == 1,
                        "{path} is not a plain file of its own"
                    );
                    if path != DATABASE {
                        inventory.files.insert(
                            path,
                            Stamp {
                                device: found.dev(),
                                inode: found.ino(),
                                bytes: found.len(),
                                changed: (found.ctime(), found.ctime_nsec()),
                            },
                        );
                    }
                }
            }
        }
        Ok(inventory)
    }

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        self.files.keys()
    }

    pub fn unchanged(&self, root: &Path) -> Result<()> {
        let after = Self::scan(root)?;
        ensure!(
            self.files == after.files && self.folders == after.folders,
            "durable files changed during the backup; wait for writes to finish and make a new backup"
        );
        Ok(())
    }
}
