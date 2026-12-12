use super::{
    FileMode, FileState, MAX_CHECKED_FILE_BYTES, RULES_PATH, Rule, RulesFile, parse, shown,
};
use crate::{checking::covers, projects::git_read, workspace::Repo};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::Path,
};
use tokio::io::AsyncReadExt;

const MAX_LISTED_BYTES: usize = 8 * 1024 * 1024;
const MAX_RULES_READ_BYTES: usize = 256 * 1024;

pub(crate) struct BaseFile {
    pub blob: String,
    pub bytes: Vec<u8>,
}

fn split_names(listed: &[u8]) -> Result<Vec<String>> {
    listed
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| Ok(String::from_utf8(name.to_vec())?))
        .collect()
}

fn tree_entries(listed: &[u8]) -> Result<Vec<(String, String, String, String)>> {
    split_names(listed)?
        .into_iter()
        .map(|entry| {
            let (header, path) = entry
                .split_once('\t')
                .context("Git listed a tree entry without its path")?;
            let mut fields = header.split(' ');
            let (mode, kind, object) = (fields.next(), fields.next(), fields.next());
            Ok((
                mode.context("Git listed a tree entry without its mode")?
                    .to_owned(),
                kind.context("Git listed a tree entry without its type")?
                    .to_owned(),
                object
                    .context("Git listed a tree entry without its object")?
                    .to_owned(),
                path.to_owned(),
            ))
        })
        .collect()
}

pub(crate) async fn read_at(repo: &Repo, commit: &str) -> Result<Option<BaseFile>> {
    let listed = git_read(
        repo,
        &["ls-tree", "-z", "--full-tree", commit, "--", RULES_PATH],
        4096,
    )
    .await?
    .checked()?;
    let Some((mode, kind, blob, _)) = tree_entries(&listed)?.into_iter().next() else {
        return Ok(None);
    };
    ensure!(
        matches!(mode.as_str(), "100644" | "100755") && kind == "blob",
        "{RULES_PATH} at {commit} is not a regular file"
    );
    let bytes = git_read(repo, &["cat-file", "blob", &blob], MAX_RULES_READ_BYTES)
        .await?
        .checked()?;
    Ok(Some(BaseFile { blob, bytes }))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    pub paths: Vec<String>,
    pub lines: u32,
    pub has_uncountable_changes: bool,
    pub nested_repositories: Vec<String>,
    pub base_blobs: BTreeMap<String, String>,
}

fn base_blobs(raw: &[u8]) -> Result<BTreeMap<String, String>> {
    let fields = split_names(raw)?;
    let mut blobs = BTreeMap::new();
    for pair in fields.chunks(2) {
        let [header, path] = pair else {
            bail!("Git listed a raw change without its path");
        };
        let blob = header
            .split(' ')
            .nth(2)
            .context("Git listed a raw change without its base object")?;
        if blob.bytes().any(|digit| digit != b'0') {
            blobs.insert(path.clone(), blob.to_owned());
        }
    }
    Ok(blobs)
}

fn count_lines(bytes: &[u8]) -> u64 {
    let breaks = bytes.iter().filter(|byte| **byte == b'\n').count() as u64;
    breaks + u64::from(bytes.last().is_some_and(|last| *last != b'\n'))
}

async fn worktree_lines(repo: &Repo, path: &str) -> Result<Option<u64>> {
    Ok(
        match read_worktree(repo.path(), path, MAX_CHECKED_FILE_BYTES).await? {
            FileState::Present { content, .. } if !content.contains(&0) => {
                Some(count_lines(&content))
            }
            FileState::Present { .. } | FileState::TooLarge { .. } => None,
            FileState::Deleted => Some(0),
        },
    )
}

async fn base_lines(repo: &Repo, blob: Option<&String>) -> Result<Option<u64>> {
    let Some(blob) = blob else {
        return Ok(Some(0));
    };
    let size = git_read(repo, &["cat-file", "-s", blob], 64)
        .await?
        .checked()?;
    if std::str::from_utf8(&size)?.trim().parse::<u64>()? > MAX_CHECKED_FILE_BYTES {
        return Ok(None);
    }
    let content = git_read(
        repo,
        &["cat-file", "blob", blob],
        MAX_CHECKED_FILE_BYTES as usize,
    )
    .await?
    .checked()?;
    Ok((!content.contains(&0)).then(|| count_lines(&content)))
}

pub(crate) async fn changed_since(repo: &Repo, base: &str) -> Result<Changes> {
    let numstat = git_read(
        repo,
        &[
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            base,
            "--",
        ],
        MAX_LISTED_BYTES,
    )
    .await?
    .checked()?;
    let raw = git_read(
        repo,
        &[
            "diff",
            "--raw",
            "-z",
            "--no-abbrev",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            base,
            "--",
        ],
        MAX_LISTED_BYTES,
    )
    .await?
    .checked()?;
    let mut paths = BTreeSet::new();
    let mut lines = 0_u64;
    let mut unmeasured = Vec::new();
    for record in split_names(&numstat)? {
        let mut fields = record.splitn(3, '\t');
        let (added, deleted) = (fields.next(), fields.next());
        let path = fields
            .next()
            .with_context(|| format!("Git reported an unreadable change: {record:?}"))?;
        match (added, deleted) {
            (Some("-"), _) | (_, Some("-")) => unmeasured.push(path.to_owned()),
            _ => {
                for count in [added, deleted].into_iter().flatten() {
                    lines += count.parse::<u64>()?;
                }
            }
        }
        paths.insert(path.to_owned());
    }
    let untracked = git_read(
        repo,
        &["ls-files", "-z", "--others", "--exclude-standard"],
        MAX_LISTED_BYTES,
    )
    .await?
    .checked()?;
    let mut nested_repositories = Vec::new();
    let mut has_uncountable_changes = false;
    for path in split_names(&untracked)? {
        if path.ends_with('/') {
            nested_repositories.push(path);
            continue;
        }
        match worktree_lines(repo, &path).await? {
            Some(count) => lines += count,
            None => has_uncountable_changes = true,
        }
        paths.insert(path);
    }
    let base_blobs = base_blobs(&raw)?;
    for path in &unmeasured {
        match (
            worktree_lines(repo, path).await?,
            base_lines(repo, base_blobs.get(path)).await?,
        ) {
            (Some(now), Some(before)) => lines += now + before,
            _ => has_uncountable_changes = true,
        }
    }
    if !has_uncountable_changes
        && crate::delivery_policy::tier_policy(crate::checking::CheckingTier::Standard)
            .max_changed_lines
            .is_some_and(|limit| lines <= u64::from(limit))
    {
        for path in &paths {
            if worktree_lines(repo, path).await?.is_none()
                || base_lines(repo, base_blobs.get(path)).await?.is_none()
            {
                has_uncountable_changes = true;
                break;
            }
        }
    }
    Ok(Changes {
        paths: paths.into_iter().collect(),
        lines: u32::try_from(lines).unwrap_or(u32::MAX),
        nested_repositories,
        has_uncountable_changes,
        base_blobs,
    })
}

pub(crate) async fn files_at(repo: &Repo, commit: &str, patterns: &[&str]) -> Result<Vec<String>> {
    if patterns.is_empty() {
        return Ok(Vec::new());
    }
    let prefixes: BTreeSet<&str> = patterns
        .iter()
        .map(|pattern| match pattern.find(['*', '?', '[']) {
            None => pattern,
            Some(wildcard) => pattern[..wildcard]
                .rfind('/')
                .map_or("", |slash| &pattern[..slash]),
        })
        .collect();
    let mut args = vec!["ls-tree", "-r", "-z", "--name-only", "--full-tree", commit];
    if !prefixes.contains("") {
        args.push("--");
        args.extend(prefixes);
    }
    let listed = git_read(repo, &args, MAX_LISTED_BYTES)
        .await
        .context("the claimed paths hold more files than can be listed; claim narrower folders")?
        .checked()?;
    Ok(split_names(&listed)?
        .into_iter()
        .filter(|path| patterns.iter().any(|pattern| covers(pattern, path)))
        .collect())
}

pub(crate) async fn read_worktree(root: &Path, path: &str, limit: u64) -> Result<FileState> {
    let full = root.join(path);
    let parent = full.parent().context("a changed path has no folder")?;
    let root = tokio::fs::canonicalize(root).await?;
    match tokio::fs::canonicalize(parent).await {
        Ok(parent) if parent.starts_with(&root) => {}
        Ok(_) => return Ok(FileState::Deleted),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(FileState::Deleted),
        Err(error) => return Err(error.into()),
    }
    let metadata = match tokio::fs::symlink_metadata(&full).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(FileState::Deleted),
        Err(error) => return Err(error.into()),
    };
    if metadata.is_symlink() {
        let target = tokio::fs::read_link(&full)
            .await?
            .to_string_lossy()
            .into_owned()
            .into_bytes();
        return Ok(if target.len() as u64 > limit {
            FileState::TooLarge {
                bytes: target.len() as u64,
                limit,
            }
        } else {
            FileState::Present {
                mode: FileMode::Link,
                content: target,
            }
        });
    }
    if !metadata.is_file() {
        return Ok(FileState::Deleted);
    }
    let file = tokio::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&full)
        .await?;
    let opened = file.metadata().await?;
    ensure!(
        opened.is_file(),
        "{} changed while it was being checked",
        shown(path)
    );
    if opened.len() > limit {
        return Ok(FileState::TooLarge {
            bytes: opened.len(),
            limit,
        });
    }
    let mut content = Vec::new();
    file.take(limit + 1).read_to_end(&mut content).await?;
    Ok(if content.len() as u64 > limit {
        FileState::TooLarge {
            bytes: content.len() as u64,
            limit,
        }
    } else {
        FileState::Present {
            mode: if opened.permissions().mode() & 0o111 == 0 {
                FileMode::Regular
            } else {
                FileMode::Executable
            },
            content,
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RuleCount {
    pub id: String,
    pub name: String,
    pub count: u64,
    pub previous_count: Option<u64>,
}

fn allowed_occurrences(rule: &Rule) -> u64 {
    match rule {
        Rule::CountDown { counts, .. } => counts.values().sum(),
        Rule::ForbiddenText { .. } | Rule::FixedFiles { .. } => 0,
    }
}

pub async fn rule_counts(repo: &Repo) -> Result<Vec<RuleCount>> {
    let head = git_read(
        repo,
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
        4096,
    )
    .await?;
    if head.status != 0 {
        return Ok(Vec::new());
    }
    let Some(current) = read_at(repo, "HEAD").await? else {
        return Ok(Vec::new());
    };
    let current = parse(&current.bytes)?;
    let history = git_read(
        repo,
        &["log", "-n", "2", "--format=%H", "HEAD", "--", RULES_PATH],
        4096,
    )
    .await?
    .checked()?;
    let previous: Option<RulesFile> = match String::from_utf8(history)?.lines().nth(1) {
        Some(commit) => read_at(repo, commit)
            .await?
            .and_then(|file| parse(&file.bytes).ok()),
        None => None,
    };
    Ok(current
        .rules
        .iter()
        .map(|rule| RuleCount {
            id: rule.id().into(),
            name: rule.name().into(),
            count: allowed_occurrences(rule),
            previous_count: previous
                .as_ref()
                .and_then(|previous| previous.rules.iter().find(|old| old.id() == rule.id()))
                .map(allowed_occurrences),
        })
        .collect())
}
