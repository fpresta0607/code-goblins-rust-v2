use super::{FileState, MAX_CHECKED_FILE_BYTES, RULES_PATH, Rule, RulesFile, parse};
use crate::{checking::covers, projects::git_read, workspace::Repo};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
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

pub(crate) async fn blobs_at(
    repo: &Repo,
    commit: &str,
    paths: &[String],
) -> Result<BTreeMap<String, String>> {
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut args = vec!["ls-tree", "-z", "--full-tree", commit, "--"];
    args.extend(paths.iter().map(String::as_str));
    let listed = git_read(repo, &args, MAX_LISTED_BYTES).await?.checked()?;
    Ok(tree_entries(&listed)?
        .into_iter()
        .filter(|(_, kind, _, path)| kind == "blob" && paths.contains(path))
        .map(|(_, _, blob, path)| (path, blob))
        .collect())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    pub paths: Vec<String>,
    pub lines: u32,
    pub nested_repositories: Vec<String>,
}

fn count_lines(bytes: &[u8]) -> u64 {
    let breaks = bytes.iter().filter(|byte| **byte == b'\n').count() as u64;
    breaks + u64::from(bytes.last().is_some_and(|last| *last != b'\n'))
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
            base,
            "--",
        ],
        MAX_LISTED_BYTES,
    )
    .await?
    .checked()?;
    let mut paths = BTreeSet::new();
    let mut lines = 0_u64;
    for record in split_names(&numstat)? {
        let mut fields = record.splitn(3, '\t');
        let (added, deleted) = (fields.next(), fields.next());
        let path = fields
            .next()
            .with_context(|| format!("Git reported an unreadable change: {record:?}"))?;
        for count in [added, deleted].into_iter().flatten() {
            lines += match count {
                "-" => 0,
                count => count.parse::<u64>()?,
            };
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
    for path in split_names(&untracked)? {
        if path.ends_with('/') {
            nested_repositories.push(path);
            continue;
        }
        lines += match read_worktree(repo.path(), &path).await? {
            FileState::Present(bytes) => count_lines(&bytes),
            FileState::TooLarge(bytes) => bytes,
            FileState::Deleted => 0,
        };
        paths.insert(path);
    }
    Ok(Changes {
        paths: paths.into_iter().collect(),
        lines: u32::try_from(lines).unwrap_or(u32::MAX),
        nested_repositories,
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

pub(crate) async fn read_worktree(root: &Path, path: &str) -> Result<FileState> {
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
    if metadata.len() > MAX_CHECKED_FILE_BYTES {
        return Ok(FileState::TooLarge(metadata.len()));
    }
    if metadata.is_symlink() {
        return Ok(FileState::Present(
            tokio::fs::read_link(&full)
                .await?
                .to_string_lossy()
                .into_owned()
                .into_bytes(),
        ));
    }
    if !metadata.is_file() {
        return Ok(FileState::Deleted);
    }
    let mut content = Vec::new();
    tokio::fs::File::open(&full)
        .await?
        .take(MAX_CHECKED_FILE_BYTES + 1)
        .read_to_end(&mut content)
        .await?;
    Ok(if content.len() as u64 > MAX_CHECKED_FILE_BYTES {
        FileState::TooLarge(content.len() as u64)
    } else {
        FileState::Present(content)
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
