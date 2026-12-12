use super::{CleanupState, StoredTask, TaskService, TaskState, TaskStepKind, TaskStepState, clip};
use crate::{
    portfolio_queue::{Dispatch, PortfolioQueue, Predecessor, StageStart},
    projects::{CommandOutput, git_read, run_with_input},
    shows::visible,
    workspace::{self, Repo, WorkspaceEntry, WorkspaceListing},
};
use anyhow::{Context, Result, bail, ensure};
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
const MAX_NAMED_PATH_BYTES: usize = 96;
const MAX_REASON_DETAIL_BYTES: usize = 256;
const MAX_GIT_OUTPUT: usize = 32 * 1024 * 1024;
const FOLLOW_UP_WITH_PREDECESSORS: &str = "a follow-up continues the worktree of the task it follows, so it cannot also start from the verified heads of the stages it depends on in its project; this stage does not start";

struct StageGit<'a> {
    index: Option<&'a Path>,
    date: Option<&'a str>,
    input: Option<Vec<u8>>,
}

impl StageGit<'_> {
    fn plain() -> Self {
        Self {
            index: None,
            date: None,
            input: None,
        }
    }
}

async fn stage_git(repo: &Repo, options: StageGit<'_>, args: &[&str]) -> Result<CommandOutput> {
    let mut command = Command::from(repo.git_command());
    command.envs(STAGE_IDENTITY);
    if let Some(index) = options.index {
        command.env("GIT_INDEX_FILE", index);
    }
    if let Some(date) = options.date {
        command
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date);
    }
    command.args(args);
    run_with_input(
        &mut command,
        options.input,
        MAX_GIT_OUTPUT,
        Duration::from_secs(120),
    )
    .await
}

fn text(output: Vec<u8>) -> Result<String> {
    Ok(String::from_utf8(output)?.trim().to_owned())
}

fn shown(text: &str, limit: usize) -> String {
    clip(&visible(text), limit)
}

fn detail(error: &anyhow::Error) -> String {
    shown(&format!("{error:#}"), MAX_REASON_DETAIL_BYTES)
}

fn git_date(ms: i64) -> String {
    format!("{} +0000", ms.max(0) / 1000)
}

fn is_object_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn quoted_path(out: &mut Vec<u8>, path: &[u8]) {
    out.push(b'"');
    for byte in path {
        if *byte == b'"' || *byte == b'\\' || *byte < 0x20 || *byte == 0x7f {
            out.extend_from_slice(format!("\\{byte:03o}").as_bytes());
        } else {
            out.push(*byte);
        }
    }
    out.extend_from_slice(b"\"\n");
}

impl TaskService {
    pub async fn build_models(&self, predecessors: &[String]) -> Result<BTreeSet<String>> {
        let mut models = BTreeSet::new();
        for id in predecessors {
            let task = self.load(id).await?;
            ensure!(
                task.record.state == TaskState::Ready,
                "critique needs a verified predecessor"
            );
            if task.spec.is_read_only_stage() {
                continue;
            }
            let mut has_writer = false;
            for step in task.record.steps.iter().filter(|step| {
                matches!(step.kind, TaskStepKind::Implement | TaskStepKind::Repair)
                    && step.state == TaskStepState::Completed
            }) {
                let chat = self
                    .chats
                    .status(step.chat_id.as_deref().context("missing build chat")?)
                    .await?;
                let model = chat.model.as_deref().filter(|model| crate::delivery_policy::is_known_model(model))
                    .context("unknown build model, so the controller cannot establish an independent critique")?;
                models.insert(model.to_ascii_lowercase());
                has_writer = true;
            }
            ensure!(
                has_writer,
                "no completed writer identifies the build model for critique"
            );
        }
        Ok(models)
    }

    pub async fn start_from_predecessors(
        &self,
        queue: &PortfolioQueue,
        dispatch: &mut Dispatch,
    ) -> Result<bool> {
        if dispatch.after.is_empty() {
            return Ok(true);
        }
        let start = if dispatch.follows.is_some() {
            StageStart::Refused {
                heads: BTreeMap::new(),
                reason: FOLLOW_UP_WITH_PREDECESSORS.into(),
            }
        } else {
            let start = self.stage_start(&dispatch.after).await?;
            match (&dispatch.base, start) {
                (Some(base), StageStart::Heads { heads, .. }) => {
                    match changed_since_recorded(&dispatch.after, &heads) {
                        Some(stage) => StageStart::Refused {
                            heads,
                            reason: format!(
                                "the verified head of stage {stage} changed after this stage's start was recorded, so this stage does not start from either head"
                            ),
                        },
                        None => StageStart::Heads {
                            heads,
                            base: base.clone(),
                        },
                    }
                }
                (_, start) => start,
            }
        };
        queue
            .start_from(
                dispatch.plan_id.clone(),
                dispatch.task_id.clone(),
                start.clone(),
            )
            .await?;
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
        let mut latest_ms = 0;
        for predecessor in after {
            let mut task = self.load(&predecessor.task_id).await?;
            if task.record.state == TaskState::Ready
                && self.reverify_raised_lineage(&mut task).await?
            {
                return Ok(StageStart::Refused {
                    heads,
                    reason: format!(
                        "stage {} needs verification at its higher inherited tier",
                        predecessor.stage
                    ),
                });
            }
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
            latest_ms = latest_ms.max(task.record.created_at_ms);
            if source.is_none() {
                source = Some(Repo::checkout(
                    &self.projects.get(&task.record.project_id).await?.cwd,
                ));
            }
        }
        let (Some(source), Some(((first, head), rest))) = (source, ordered.split_first()) else {
            bail!("a dependent stage needs at least one predecessor");
        };
        let date = git_date(latest_ms);
        let mut base = head.clone();
        let mut merged = vec![*first];
        for (stage, head) in rest {
            match merge_heads(&source, &base, head, &date).await? {
                Ok(commit) => base = commit,
                Err(why) => {
                    return Ok(StageStart::Refused {
                        heads,
                        reason: format!(
                            "the verified heads of stages {} and {stage} {why}, so this stage does not start; it never falls back to the frozen base",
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
        if let Err(reason) = self.stage_idle(task, &worktree.path).await {
            return Ok(Err(reason));
        }
        let listing = match list(&repo).await {
            Ok(listing) => listing,
            Err(error) => {
                return Ok(Err(format!(
                    "its worktree could not be read: {}",
                    detail(&error)
                )));
            }
        };
        if listing.fingerprint.digest != verified {
            return Ok(Err(
                "its worktree no longer holds the content its verification passed on".into(),
            ));
        }
        let tree = match self.snapshot_tree(&repo, &listing).await {
            Ok(tree) => tree,
            Err(error) => {
                return Ok(Err(format!(
                    "its verified files could not be recorded: {}",
                    detail(&error)
                )));
            }
        };
        let unchanged = match list(&repo).await {
            Ok(after) => after.fingerprint.digest == verified && after.entries == listing.entries,
            Err(_) => false,
        };
        if !unchanged {
            return Ok(Err(
                "its worktree changed while its verified head was recorded".into(),
            ));
        }
        if let Err(reason) = self.stage_idle(task, &worktree.path).await {
            return Ok(Err(reason));
        }
        let message = format!("Verified head of Goblins task {}", record.id);
        let date = git_date(record.created_at_ms);
        let commit = text(
            stage_git(
                &repo,
                StageGit {
                    date: Some(&date),
                    ..StageGit::plain()
                },
                &[
                    "commit-tree",
                    "--no-gpg-sign",
                    &tree,
                    "-p",
                    &task.spec.base,
                    "-m",
                    &message,
                ],
            )
            .await?
            .checked()?,
        )?;
        Ok(Ok(commit))
    }

    async fn stage_idle(&self, task: &StoredTask, worktree: &Path) -> Result<(), String> {
        let idle = match self.ensure_idle(worktree).await {
            Ok(()) => self.ensure_child_intents_idle(task).await,
            Err(error) => Err(error),
        };
        idle.map_err(|error| format!("its worktree is not idle: {}", detail(&error)))
    }

    async fn snapshot_tree(&self, repo: &Repo, listing: &WorkspaceListing) -> Result<String> {
        let folder = tempfile::Builder::new()
            .prefix("stage-index-")
            .tempdir_in(&self.sessions.state_dir)
            .context("create a private index for the verified head")?;
        let mut sources = Vec::new();
        let mut records = Vec::new();
        for (number, entry) in listing.entries.iter().enumerate() {
            let (mode, path, source) = match entry {
                WorkspaceEntry::File { path, executable } => (
                    if *executable { "100755" } else { "100644" },
                    path,
                    listing.root.join(workspace::raw_path(path)?),
                ),
                WorkspaceEntry::Symlink { path, target } => {
                    let link = folder.path().join(format!("link-{number}"));
                    std::fs::write(&link, target).context("record a symlink target")?;
                    ("120000", path, link)
                }
            };
            quoted_path(&mut sources, &workspace::path_bytes(&source)?);
            records.push((mode, path));
        }
        let hashed = String::from_utf8(
            stage_git(
                repo,
                StageGit {
                    input: Some(sources),
                    ..StageGit::plain()
                },
                &["hash-object", "-w", "--no-filters", "--stdin-paths"],
            )
            .await?
            .checked()?,
        )?;
        let objects: Vec<&str> = hashed.lines().collect();
        ensure!(
            objects.len() == records.len() && objects.iter().all(|oid| is_object_id(oid)),
            "git recorded {} objects for {} files",
            objects.len(),
            records.len()
        );
        let mut info = Vec::new();
        let mut expected = BTreeSet::new();
        for ((mode, path), oid) in records.into_iter().zip(objects) {
            info.extend_from_slice(format!("{mode} {oid}\t").as_bytes());
            info.extend_from_slice(path);
            info.push(0);
            expected.insert((mode.as_bytes(), oid.as_bytes(), path.as_slice()));
        }
        let index = folder.path().join("index");
        let indexed = || StageGit {
            index: Some(&index),
            ..StageGit::plain()
        };
        stage_git(repo, indexed(), &["read-tree", "--empty"])
            .await?
            .checked()?;
        stage_git(
            repo,
            StageGit {
                input: Some(info),
                ..indexed()
            },
            &["update-index", "-z", "--index-info"],
        )
        .await?
        .checked()?;
        let staged = stage_git(repo, indexed(), &["ls-files", "--stage", "-z"])
            .await?
            .checked()?;
        let mut found = BTreeSet::new();
        for record in staged.split(|byte| *byte == 0).filter(|r| !r.is_empty()) {
            let tab = record
                .iter()
                .position(|byte| *byte == b'\t')
                .context("malformed staged record")?;
            let fields: Vec<&[u8]> = record[..tab].split(|byte| *byte == b' ').collect();
            ensure!(
                fields.len() == 3 && fields[2] == b"0",
                "malformed staged record"
            );
            found.insert((fields[0], fields[1], &record[tab + 1..]));
        }
        ensure!(
            found == expected,
            "the private index does not hold exactly the verified files"
        );
        text(
            stage_git(repo, indexed(), &["write-tree"])
                .await?
                .checked()?,
        )
    }
}

fn changed_since_recorded<'a>(
    after: &'a [Predecessor],
    heads: &BTreeMap<String, String>,
) -> Option<&'a str> {
    after
        .iter()
        .find(|predecessor| heads.get(&predecessor.task_id) != predecessor.verified_head.as_ref())
        .map(|predecessor| predecessor.stage.as_str())
}

async fn list(repo: &Repo) -> Result<WorkspaceListing> {
    let repo = repo.clone();
    tokio::task::spawn_blocking(move || workspace::listing(&repo)).await?
}

async fn merge_heads(
    repo: &Repo,
    ours: &str,
    theirs: &str,
    date: &str,
) -> Result<Result<String, String>> {
    let found = git_read(repo, &["merge-base", "--all", ours, theirs], 64 * 1024).await?;
    let bases = match found.status {
        0 => String::from_utf8(found.stdout)?,
        1 => String::new(),
        status => bail!("git could not find a base for {ours} and {theirs} (status {status})"),
    };
    let bases: Vec<&str> = bases.split_whitespace().collect();
    let [base] = bases.as_slice() else {
        return Ok(Err(
            "share no single base that Goblins chose for them".into()
        ));
    };
    let merged = stage_git(
        repo,
        StageGit::plain(),
        &[
            "merge-tree",
            "--write-tree",
            "-z",
            "--name-only",
            "--no-messages",
            "--merge-base",
            base,
            ours,
            theirs,
        ],
    )
    .await?;
    let mut fields = merged.stdout.split(|byte| *byte == 0);
    let tree = std::str::from_utf8(fields.next().unwrap_or_default())?
        .trim()
        .to_owned();
    match merged.status {
        0 => {
            let message = "Merge the verified heads of the stages this stage depends on";
            Ok(Ok(text(
                stage_git(
                    repo,
                    StageGit {
                        date: Some(date),
                        ..StageGit::plain()
                    },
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
            let files: BTreeSet<&[u8]> = fields.filter(|name| !name.is_empty()).collect();
            let mut named: Vec<String> = files
                .iter()
                .take(MAX_NAMED_CONFLICTS)
                .map(|name| shown(&String::from_utf8_lossy(name), MAX_NAMED_PATH_BYTES))
                .collect();
            if files.len() > MAX_NAMED_CONFLICTS {
                named.push("and others".into());
            }
            Ok(Err(if named.is_empty() {
                "conflict in files git could not name".into()
            } else {
                format!("conflict in {}", named.join(", "))
            }))
        }
        status => bail!(
            "git could not merge {ours} with {theirs} (status {status}): {}",
            String::from_utf8_lossy(&merged.stderr)
        ),
    }
}
