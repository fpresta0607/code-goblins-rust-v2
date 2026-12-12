use super::{GateService, OperationNotFound, delivery::private_text};
use crate::{
    projects::{bounded_text, git_read, run_read, validate_id},
    state::now_ms,
    workspace::{self, Repo},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, time::Duration};
use tokio::process::Command;
use uuid::Uuid;

const TRAIN_MERGE_SETTINGS: [&str; 10] = [
    "-c",
    "rerere.enabled=false",
    "-c",
    "rerere.autoUpdate=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "core.attributesFile=/dev/null",
    "-c",
    "merge.renormalize=false",
];
const TRAIN_MERGE_FLAGS: [&str; 10] = [
    "merge",
    "--quiet",
    "--no-ff",
    "--no-edit",
    "--no-stat",
    "--no-log",
    "--no-verify",
    "--no-rerere-autoupdate",
    "--no-overwrite-ignore",
    "--file",
];
const NETWORK_TIMEOUT: Duration = Duration::from_secs(120);
const UNTRACKED_REFUSAL: &str = "untracked working tree files would be overwritten by merge";
const MINIMUM_GIT: (u32, u32) = (2, 40);
const MAX_PATHS_SHOWN: usize = 8;
const MAX_RECORDED_CONFLICTS: usize = 64;
const MAX_NAME_LIST_BYTES: usize = 16 * 1024 * 1024;
const MAX_PATHS_PER_INDEX_QUERY: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateRequest {
    pub operation_id: String,
    pub expected_head: String,
    pub expected_fingerprint: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<Uuid>,
    pub operation_id: String,
    pub project_id: String,
    pub state: String,
    pub tip: String,
    pub head: String,
    pub fingerprint: String,
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub conflicts_not_listed: usize,
    pub error: Option<String>,
    pub fence: u64,
    pub created_at_ms: i64,
}

enum Merged {
    Updated {
        head: String,
        fingerprint: String,
    },
    Stopped {
        paths: Vec<String>,
        not_listed: usize,
        reason: String,
        fingerprint: String,
    },
    Failed {
        reason: String,
    },
}

pub fn train_git_version(version: Option<&str>) -> Result<()> {
    let found = version.unwrap_or_default();
    let mut numbers = found.split('.').map(str::parse::<u32>);
    let is_new_enough = match (numbers.next(), numbers.next()) {
        (Some(Ok(major)), Some(Ok(minor))) => (major, minor) >= MINIMUM_GIT,
        _ => false,
    };
    ensure!(
        is_new_enough,
        "the merge train needs Git 2.40 or newer to read a merge's attributes from the default branch, and this machine runs {}: install Git 2.40 or newer and start Goblins again",
        match version {
            Some(version) => format!("Git {}", crate::shows::visible(version)),
            None => "no Git that answers --version".into(),
        }
    );
    Ok(())
}

fn train_git(repo: &Repo, tip: &str) -> Command {
    let mut command = Command::from(repo.git_command());
    command
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("LC_ALL", "C")
        .args(TRAIN_MERGE_SETTINGS)
        .arg(format!("--attr-source={tip}"));
    command
}

async fn revision(repo: &Repo, name: &str) -> Result<Option<String>> {
    let output = git_read(repo, &["rev-parse", "--quiet", "--verify", name], 4096).await?;
    Ok((output.status == 0).then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
}

async fn is_clean(repo: &Repo) -> Result<bool> {
    Ok(git_read(
        repo,
        &[
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignore-submodules=all",
        ],
        64 * 1024,
    )
    .await?
    .checked()?
    .is_empty())
}

async fn fingerprint(repo: &Repo) -> Result<String> {
    let repo = repo.clone();
    Ok(
        tokio::task::spawn_blocking(move || workspace::fingerprint(&repo))
            .await??
            .digest,
    )
}

async fn default_tip(repo: &Repo) -> Result<String> {
    let mut listing = Command::from(repo.git_command());
    listing.args(["ls-remote", "--symref", "origin", "HEAD"]);
    let listed = run_read(&mut listing, 64 * 1024, NETWORK_TIMEOUT)
        .await?
        .checked()?;
    let listed = String::from_utf8(listed)?;
    let branch = listed
        .lines()
        .find_map(|line| {
            line.strip_prefix("ref: refs/heads/")?
                .strip_suffix("\tHEAD")
        })
        .context("origin names no default branch")?
        .to_owned();
    ensure!(
        !branch.starts_with('-'),
        "origin names an invalid default branch"
    );
    git_read(repo, &["check-ref-format", "--branch", &branch], 4096)
        .await?
        .checked()?;
    let mut fetch = Command::from(repo.git_command());
    fetch.args([
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-recurse-submodules",
        "--no-write-fetch-head",
        "origin",
        &format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"),
    ]);
    run_read(&mut fetch, 64 * 1024, NETWORK_TIMEOUT)
        .await?
        .checked()?;
    revision(repo, &format!("refs/remotes/origin/{branch}^{{commit}}"))
        .await?
        .context("the fetched default branch has no commit")
}

fn listed_names(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
}

fn shown_names<'a>(names: impl Iterator<Item = &'a [u8]>, limit: usize) -> Vec<String> {
    names
        .take(limit)
        .map(|name| crate::shows::visible(&String::from_utf8_lossy(name)))
        .collect()
}

async fn paths_in_the_way(repo: &Repo, tip: &str) -> Result<Vec<Vec<u8>>> {
    let added = git_read(
        repo,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "--diff-filter=A",
            "-z",
            "HEAD",
            tip,
            "--",
        ],
        MAX_NAME_LIST_BYTES,
    )
    .await?
    .checked()?;
    let mut held = Vec::new();
    for name in listed_names(&added) {
        let ends = std::iter::once(name.len()).chain(
            name.iter()
                .enumerate()
                .rev()
                .filter(|(_, byte)| **byte == b'/')
                .map(|(end, _)| end),
        );
        for end in ends {
            let holder = &name[..end];
            if let Ok(metadata) = repo
                .path()
                .join(workspace::raw_path(holder)?)
                .symlink_metadata()
            {
                if end == name.len() || !metadata.is_dir() {
                    held.push((name, holder));
                }
                break;
            }
        }
    }
    let mut tracked: HashSet<Vec<u8>> = HashSet::new();
    for chunk in held.chunks(MAX_PATHS_PER_INDEX_QUERY) {
        let mut listing = Command::from(repo.git_command());
        listing.args(["--literal-pathspecs", "ls-files", "--cached", "-z", "--"]);
        for (_, holder) in chunk {
            listing.arg(workspace::raw_path(holder)?);
        }
        let listed = run_read(&mut listing, MAX_NAME_LIST_BYTES, NETWORK_TIMEOUT)
            .await?
            .checked()?;
        tracked.extend(listed_names(&listed).map(<[u8]>::to_vec));
    }
    Ok(held
        .into_iter()
        .filter(|(_, holder)| !tracked.contains(*holder))
        .map(|(name, _)| name.to_vec())
        .collect())
}

async fn holds(repo: &Repo, tip: &str, head: &str) -> Result<bool> {
    let contained = git_read(repo, &["merge-base", "--is-ancestor", tip, head], 4096).await?;
    ensure!(
        matches!(contained.status, 0 | 1),
        "the default branch's tip could not be compared with the head"
    );
    Ok(contained.status == 0)
}

impl GateService {
    pub(super) async fn base_of_merge(
        &self,
        cwd: &std::path::Path,
        merge_commit: &str,
    ) -> Option<String> {
        let repo = self.projects.repo(cwd).await.ok()?;
        default_tip(&repo).await.ok()?;
        revision(&repo, &format!("{merge_commit}^1")).await.ok()?
    }

    pub async fn moved_tip(&self, project_id: &str, head: &str) -> Result<Option<String>> {
        let project = self.projects.get(project_id).await?;
        let repo = self.projects.repo(&project.cwd).await?;
        let tip = default_tip(&repo).await?;
        Ok((!holds(&repo, &tip, head).await?).then_some(tip))
    }

    pub async fn update(&self, project_id: &str, request: UpdateRequest) -> Result<UpdateRecord> {
        validate_id(&request.operation_id)?;
        bounded_text(&request.message, 64 * 1024, false)?;
        self.store
            .call(|db, _| crate::away::require_readable(db))
            .await?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let _guard = self.shipping.lock().await;
        if let Some((old, data)) = self
            .delivery_record("update", project_id, &request.operation_id)
            .await?
        {
            ensure!(
                old == digest,
                "update operation id belongs to another request"
            );
            return Ok(serde_json::from_value(data)?);
        }
        let project = self.projects.get(project_id).await?;
        let repo = self.projects.repo(&project.cwd).await?;
        ensure!(
            repo.is_managed_worktree(),
            "the merge train updates only a managed task worktree"
        );
        self.ensure_writers_idle(&project.cwd, None).await?;
        self.assert_content(&repo, &request.expected_fingerprint)
            .await?;
        ensure!(
            revision(&repo, "HEAD").await?.as_deref() == Some(request.expected_head.as_str())
                && is_clean(&repo).await?,
            "the worktree is not at the head the merge train holds"
        );
        let tip = default_tip(&repo).await?;
        let is_current = holds(&repo, &tip, &request.expected_head).await?;
        let mut record = UpdateRecord {
            installation_id: Some(self.sessions.installation_id()),
            operation_id: request.operation_id.clone(),
            project_id: project_id.into(),
            state: if is_current { "current" } else { "pending" }.into(),
            tip,
            head: request.expected_head.clone(),
            fingerprint: request.expected_fingerprint.clone(),
            conflicts: Vec::new(),
            conflicts_not_listed: 0,
            error: None,
            fence: 0,
            created_at_ms: now_ms(),
        };
        record.fence = self
            .delivery_intent(
                "update",
                project_id,
                &request.operation_id,
                &digest,
                serde_json::to_value(&record)?,
            )
            .await?;
        if is_current {
            return Ok(record);
        }
        match self.merge_tip(&repo, &record, &request).await {
            Ok(Merged::Updated { head, fingerprint }) => {
                record.state = "updated".into();
                record.head = head;
                record.fingerprint = fingerprint;
            }
            Ok(Merged::Stopped {
                paths,
                not_listed,
                reason,
                fingerprint,
            }) => {
                record.state = "conflict".into();
                record.conflicts = paths;
                record.conflicts_not_listed = not_listed;
                record.error = Some(reason);
                record.fingerprint = fingerprint;
            }
            Ok(Merged::Failed { reason }) => {
                record.state = "failed".into();
                record.error = Some(reason);
            }
            Err(error) => {
                record.state = "uncertain".into();
                record.error = Some(format!(
                    "the merge of the default branch into the task worktree stopped after durable intent; inspect the worktree before another action: {error:#}"
                ));
            }
        }
        self.save_delivery(
            "update",
            project_id,
            &request.operation_id,
            serde_json::to_value(&record)?,
        )
        .await?;
        Ok(record)
    }

    pub async fn update_status(
        &self,
        project_id: &str,
        operation_id: &str,
    ) -> Result<UpdateRecord> {
        let (_, value) = self
            .delivery_record("update", project_id, operation_id)
            .await?
            .ok_or(OperationNotFound)?;
        Ok(serde_json::from_value(value)?)
    }

    async fn merge_tip(
        &self,
        repo: &Repo,
        record: &UpdateRecord,
        request: &UpdateRequest,
    ) -> Result<Merged> {
        self.assert_delivery_fence(record.fence).await?;
        self.assert_content(repo, &request.expected_fingerprint)
            .await?;
        let in_the_way = paths_in_the_way(repo, &record.tip).await?;
        if !in_the_way.is_empty() {
            let shown = shown_names(in_the_way.iter().map(Vec::as_slice), MAX_PATHS_SHOWN);
            return Ok(Merged::Stopped {
                paths: Vec::new(),
                not_listed: 0,
                reason: format!(
                    "files this worktree does not track already hold {} paths the default branch adds, and the merge would overwrite them: {}",
                    in_the_way.len(),
                    shown.join(", ")
                ),
                fingerprint: request.expected_fingerprint.clone(),
            });
        }
        let directory = self.sessions.state_dir.join("shipping");
        crate::controller::private_dir(&directory)?;
        let message = private_text(&directory, &self.commit_message(&request.message))?;
        let mut merge = train_git(repo, &record.tip);
        merge.args(TRAIN_MERGE_FLAGS).arg(&message).arg(&record.tip);
        let merged = run_read(&mut merge, MAX_NAME_LIST_BYTES, NETWORK_TIMEOUT).await;
        let _ = std::fs::remove_file(message);
        let merged = merged?;
        if merged.status == 0 {
            ensure!(
                revision(repo, "HEAD^1").await?.as_deref() == Some(request.expected_head.as_str())
                    && revision(repo, "HEAD^2").await?.as_deref() == Some(record.tip.as_str())
                    && is_clean(repo).await?,
                "the merge did not join the head and the default branch's tip"
            );
            return Ok(Merged::Updated {
                head: revision(repo, "HEAD")
                    .await?
                    .context("the merge left no HEAD")?,
                fingerprint: fingerprint(repo).await?,
            });
        }
        let reason = String::from_utf8_lossy(&merged.stderr)
            .lines()
            .chain(String::from_utf8_lossy(&merged.stdout).lines())
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("the merge stopped")
            .to_owned();
        ensure!(
            revision(repo, "HEAD").await?.as_deref() == Some(request.expected_head.as_str()),
            "the stopped merge moved HEAD"
        );
        let merge_head = revision(repo, "MERGE_HEAD").await?;
        let is_conflict = merged.status == 1 && merge_head.as_deref() == Some(record.tip.as_str());
        if !is_conflict {
            let is_untracked_refusal = merge_head.is_none()
                && String::from_utf8_lossy(&merged.stderr).contains(UNTRACKED_REFUSAL);
            if !is_untracked_refusal {
                return Ok(Merged::Failed { reason });
            }
            self.assert_content(repo, &request.expected_fingerprint)
                .await?;
            return Ok(Merged::Stopped {
                paths: Vec::new(),
                not_listed: 0,
                reason,
                fingerprint: request.expected_fingerprint.clone(),
            });
        }
        let conflicted = git_read(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--name-only",
                "--diff-filter=U",
                "-z",
            ],
            MAX_NAME_LIST_BYTES,
        )
        .await?
        .checked()?;
        let count = listed_names(&conflicted).count();
        ensure!(count > 0, "the stopped merge names no conflict");
        let mut marked = train_git(repo, &record.tip);
        marked.args(["add", "--update"]);
        run_read(&mut marked, 64 * 1024, NETWORK_TIMEOUT)
            .await?
            .checked()?;
        Ok(Merged::Stopped {
            paths: shown_names(listed_names(&conflicted), MAX_RECORDED_CONFLICTS),
            not_listed: count.saturating_sub(MAX_RECORDED_CONFLICTS),
            reason,
            fingerprint: fingerprint(repo).await?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_train_runs_only_on_git_two_forty_or_newer() {
        let cases = [
            (Some("2.39.5"), false),
            (Some("2.40.0"), true),
            (Some("2.43.0"), true),
            (Some("3.0.1"), true),
            (Some("1.99.0"), false),
            (Some("two"), false),
            (None, false),
        ];
        for (version, is_accepted) in cases {
            let checked = train_git_version(version);

            assert_eq!(checked.is_ok(), is_accepted, "{version:?}");
            if let Err(error) = checked {
                assert!(
                    error.to_string().contains("install Git 2.40 or newer"),
                    "{error:#}"
                );
            }
        }
    }
}
