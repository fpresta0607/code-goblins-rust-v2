use super::{CleanupState, StoredTask, TaskService, TaskState};
use crate::{
    portfolio_queue::{Dispatch, PortfolioQueue, Predecessor, StageStart},
    projects::{CommandOutput, git_read, run_read},
    workspace::{self, Repo},
};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Duration,
};
use tokio::process::Command;

const STAGE_IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Goblins"),
    ("GIT_AUTHOR_EMAIL", "goblins@localhost"),
    ("GIT_COMMITTER_NAME", "Goblins"),
    ("GIT_COMMITTER_EMAIL", "goblins@localhost"),
];
const MAX_NAMED_CONFLICTS: usize = 8;

async fn stage_git(repo: &Repo, index: Option<&Path>, args: &[&str]) -> Result<CommandOutput> {
    let mut command = Command::from(repo.git_command());
    command.envs(STAGE_IDENTITY);
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    command.args(args);
    run_read(&mut command, 256 * 1024, Duration::from_secs(120)).await
}

fn text(output: Vec<u8>) -> Result<String> {
    Ok(String::from_utf8(output)?.trim().to_owned())
}

impl TaskService {
    pub async fn start_from_predecessors(
        &self,
        queue: &PortfolioQueue,
        dispatch: &mut Dispatch,
    ) -> Result<bool> {
        if dispatch.follows.is_some() || dispatch.after.is_empty() {
            return Ok(true);
        }
        let start = match &dispatch.base {
            Some(base) => StageStart::Heads {
                heads: BTreeMap::new(),
                base: base.clone(),
            },
            None => {
                let start = self.stage_start(&dispatch.after).await?;
                queue
                    .start_from(
                        dispatch.plan_id.clone(),
                        dispatch.task_id.clone(),
                        start.clone(),
                    )
                    .await?;
                start
            }
        };
        match start {
            StageStart::Heads { base, .. } => {
                dispatch.task["base"] = Value::String(base);
                Ok(true)
            }
            StageStart::Refused { .. } => Ok(false),
        }
    }

    pub async fn stage_start(&self, after: &[Predecessor]) -> Result<StageStart> {
        let _guard = self.operations.lock().await;
        let mut heads = BTreeMap::new();
        let mut ordered = Vec::new();
        let mut source = None;
        for predecessor in after {
            let task = self.load(&predecessor.task_id).await?;
            match self.verified_head(&task).await? {
                Ok(head) => {
                    heads.insert(predecessor.task_id.clone(), head.clone());
                    ordered.push((predecessor.stage.as_str(), head));
                }
                Err(reason) => {
                    return Ok(StageStart::Refused {
                        heads,
                        reason: format!(
                            "stage {} has no verified head to start from: {reason}; this stage does not start from the frozen base instead",
                            predecessor.stage
                        ),
                    });
                }
            }
            if source.is_none() {
                source = Some(Repo::checkout(
                    &self.projects.get(&task.record.project_id).await?.cwd,
                ));
            }
        }
        let (Some(source), Some(((first, head), rest))) = (source, ordered.split_first()) else {
            bail!("a dependent stage needs at least one predecessor");
        };
        let mut base = head.clone();
        let mut merged = vec![*first];
        for (stage, head) in rest {
            match merge_heads(&source, &base, head).await? {
                Ok(commit) => base = commit,
                Err(files) => {
                    return Ok(StageStart::Refused {
                        heads,
                        reason: format!(
                            "the verified heads of stages {} and {stage} conflict in {files}, so this stage does not start; it never falls back to the frozen base",
                            merged.join(", ")
                        ),
                    });
                }
            }
            merged.push(*stage);
        }
        Ok(StageStart::Heads { heads, base })
    }

    async fn verified_head(&self, task: &StoredTask) -> Result<Result<String, String>> {
        let record = &task.record;
        if record.state != TaskState::Ready {
            return Ok(Err(format!("it is {:?}, not Ready", record.state)));
        }
        let Some(verified) = record.verified_fingerprint.clone() else {
            return Ok(Err("it has no verified fingerprint".into()));
        };
        let Some(worktree) = record
            .worktree
            .as_ref()
            .filter(|_| record.cleanup != CleanupState::Removed)
        else {
            return Ok(Err("its worktree is no longer retained".into()));
        };
        let repo = self.projects.worktree_repo(worktree).await?;
        let (info, current) = scan(&repo).await?;
        if current != verified {
            return Ok(Err(
                "its worktree no longer holds the content its verification passed on".into(),
            ));
        }
        let Some(head) = info.head else {
            return Ok(Err("its worktree has no commit".into()));
        };
        let snapshot = self.snapshot(&repo, &head, &record.id).await?;
        let (after, current) = scan(&repo).await?;
        if current != verified || after.head.as_deref() != Some(head.as_str()) {
            return Ok(Err(
                "its worktree changed while its verified head was recorded".into(),
            ));
        }
        Ok(Ok(snapshot))
    }

    async fn snapshot(&self, repo: &Repo, head: &str, task_id: &str) -> Result<String> {
        let folder = tempfile::Builder::new()
            .prefix("stage-index-")
            .tempdir_in(&self.sessions.state_dir)
            .context("create a private index for the verified head")?;
        let index = folder.path().join("index");
        let index = Some(index.as_path());
        stage_git(repo, index, &["read-tree", head])
            .await?
            .checked()?;
        stage_git(repo, index, &["add", "--all", "--"])
            .await?
            .checked()?;
        let tree = text(stage_git(repo, index, &["write-tree"]).await?.checked()?)?;
        let committed = text(
            git_read(repo, &["rev-parse", &format!("{head}^{{tree}}")], 4096)
                .await?
                .checked()?,
        )?;
        if tree == committed {
            return Ok(head.into());
        }
        let message = format!("Verified head of Goblins task {task_id}");
        text(
            stage_git(
                repo,
                None,
                &[
                    "commit-tree",
                    "--no-gpg-sign",
                    &tree,
                    "-p",
                    head,
                    "-m",
                    &message,
                ],
            )
            .await?
            .checked()?,
        )
    }
}

async fn scan(repo: &Repo) -> Result<(workspace::WorkspaceInfo, String)> {
    let repo = repo.clone();
    tokio::task::spawn_blocking(move || {
        Ok::<_, anyhow::Error>((
            workspace::inspect(&repo)?,
            workspace::fingerprint(&repo)?.digest,
        ))
    })
    .await?
}

async fn is_ancestor(repo: &Repo, older: &str, newer: &str) -> Result<bool> {
    match git_read(repo, &["merge-base", "--is-ancestor", older, newer], 4096)
        .await?
        .status
    {
        0 => Ok(true),
        1 => Ok(false),
        status => bail!("git could not compare {older} with {newer} (status {status})"),
    }
}

async fn merge_heads(repo: &Repo, ours: &str, theirs: &str) -> Result<Result<String, String>> {
    if is_ancestor(repo, theirs, ours).await? {
        return Ok(Ok(ours.into()));
    }
    if is_ancestor(repo, ours, theirs).await? {
        return Ok(Ok(theirs.into()));
    }
    let merged = git_read(
        repo,
        &[
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            ours,
            theirs,
        ],
        256 * 1024,
    )
    .await?;
    let output = String::from_utf8(merged.stdout)?;
    let mut lines = output.lines();
    let tree = lines.next().unwrap_or_default().trim().to_owned();
    match merged.status {
        0 => {
            let message = "Merge the verified heads of the stages this stage depends on";
            Ok(Ok(text(
                stage_git(
                    repo,
                    None,
                    &[
                        "commit-tree",
                        "--no-gpg-sign",
                        &tree,
                        "-p",
                        ours,
                        "-p",
                        theirs,
                        "-m",
                        message,
                    ],
                )
                .await?
                .checked()?,
            )?))
        }
        1 => {
            let files: BTreeSet<&str> = lines.filter(|line| !line.is_empty()).collect();
            let mut named: Vec<&str> = files.iter().take(MAX_NAMED_CONFLICTS).copied().collect();
            let more = files.len().saturating_sub(MAX_NAMED_CONFLICTS);
            if more > 0 {
                named.push("and others");
            }
            Ok(Err(if named.is_empty() {
                "files git could not name".into()
            } else {
                named.join(", ")
            }))
        }
        status => bail!(
            "git could not merge {ours} with {theirs} (status {status}): {}",
            String::from_utf8_lossy(&merged.stderr)
        ),
    }
}
