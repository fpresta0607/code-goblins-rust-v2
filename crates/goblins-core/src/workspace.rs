//! Read-only Git workspace inspection and conservative gate freshness receipts.
//!
//! Fingerprints cover tracked paths (including deletions), nonignored untracked
//! files, executable permissions, and symlink targets. They do not stage files.
//! Gates must run while workspace writers are paused. Two matching scans detect
//! ordinary races, but are not a filesystem snapshot against adversarial writers.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs::{self, Metadata, OpenOptions},
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, Output},
};

const MAX_FILES: usize = 100_000;
const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub root: PathBuf,
    pub common_dir: PathBuf,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub detached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceFingerprint {
    pub algorithm: String,
    pub digest: String,
    pub paths: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceEntry {
    File { path: Vec<u8>, executable: bool },
    Symlink { path: Vec<u8>, target: Vec<u8> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceListing {
    pub root: PathBuf,
    pub fingerprint: WorkspaceFingerprint,
    pub entries: Vec<WorkspaceEntry>,
}

/// Call from a blocking worker; Git and disk reads are synchronous.
pub fn inspect(repo: &Repo) -> Result<WorkspaceInfo> {
    ensure!(
        repo.path().is_dir(),
        "workspace is not a directory: {}",
        repo.path().display()
    );
    let root = path_output(git(repo, &["rev-parse", "--show-toplevel"])?)
        .context("resolve Git worktree root")?;
    let root = root.canonicalize().context("canonicalize worktree root")?;
    let root = repo.at(&root);
    let common_dir = path_output(git(
        &root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?)
    .context("resolve shared Git directory")?;
    let branch_output = git(&root, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let branch = if branch_output.status.success() {
        Some(text_output(branch_output)?)
    } else if branch_output.status.code() == Some(1) {
        None // This is the normal detached-HEAD result, not a failure.
    } else {
        bail!(
            "read Git branch: {}",
            String::from_utf8_lossy(&branch_output.stderr)
        );
    };
    let head_output = git(&root, &["rev-parse", "--verify", "--quiet", "HEAD"])?;
    let head = if head_output.status.success() {
        Some(text_output(head_output)?)
    } else if head_output.status.code() == Some(1) && branch.is_some() {
        None // A newly initialized repository with an unborn branch.
    } else {
        bail!(
            "read Git HEAD: {}",
            String::from_utf8_lossy(&head_output.stderr)
        );
    };
    Ok(WorkspaceInfo {
        root: root.work_tree,
        common_dir,
        head,
        detached: branch.is_none(),
        branch,
    })
}

/// Refuse gitlinks and conflicts instead of silently returning an incomplete
/// receipt. Ignored files and external tool inputs belong in GateIdentity.
pub fn fingerprint(repo: &Repo) -> Result<WorkspaceFingerprint> {
    Ok(listing(repo)?.fingerprint)
}

pub fn listing(repo: &Repo) -> Result<WorkspaceListing> {
    let root = repo.at(&inspect(repo)?.root);
    let first = scan(&root)?;
    let second = scan(&root)?;
    ensure!(
        first == second,
        "workspace changed while fingerprinting; pause writers and retry"
    );
    let (fingerprint, entries) = second;
    Ok(WorkspaceListing {
        root: root.work_tree,
        fingerprint,
        entries,
    })
}

fn scan(repo: &Repo) -> Result<(WorkspaceFingerprint, Vec<WorkspaceEntry>)> {
    let paths = candidate_paths(repo)?;
    let root = repo.path();
    let mut entries = Vec::with_capacity(paths.len());
    let mut digest = Sha256::new();
    framed(&mut digest, b"goblins-workspace-v1");
    let mut bytes = 0_u64;
    for name in &paths {
        let relative = raw_path(name)?;
        ensure!(
            relative
                .components()
                .all(|component| matches!(component, Component::Normal(_))),
            "Git returned unsafe relative path"
        );
        let full = root.join(&relative);
        validate_parents(root, &relative)?;
        let metadata = match fs::symlink_metadata(&full) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error).with_context(|| format!("inspect {}", full.display())),
        };
        framed(&mut digest, name);
        if metadata.file_type().is_symlink() {
            framed(&mut digest, b"symlink");
            let target = fs::read_link(&full).context("read workspace symlink")?;
            let target_bytes = path_bytes(&target)?;
            bytes = add_bytes(bytes, target_bytes.len() as u64)?;
            framed(&mut digest, &target_bytes);
            ensure!(
                target == fs::read_link(&full)?
                    && same_metadata(&metadata, &fs::symlink_metadata(&full)?),
                "symlink changed while fingerprinting"
            );
            entries.push(WorkspaceEntry::Symlink {
                path: name.clone(),
                target: target_bytes,
            });
        } else if metadata.is_file() {
            framed(&mut digest, b"file");
            framed(&mut digest, &mode(&metadata).to_le_bytes());
            ensure!(
                metadata.len() <= MAX_FILE_BYTES,
                "{} exceeds 128 MiB fingerprint limit",
                full.display()
            );
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            }
            let mut file = options
                .open(&full)
                .with_context(|| format!("open {}", full.display()))?;
            let opened = file.metadata()?;
            ensure!(
                opened.is_file() && same_metadata(&metadata, &opened),
                "file changed before fingerprint read"
            );
            let mut content = Sha256::new();
            let mut file_bytes = 0_u64;
            let mut buffer = [0_u8; 64 * 1024];
            loop {
                let read = file.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                file_bytes += read as u64;
                ensure!(
                    file_bytes <= MAX_FILE_BYTES,
                    "file grew beyond fingerprint limit"
                );
                content.update(&buffer[..read]);
            }
            bytes = add_bytes(bytes, file_bytes)?;
            ensure!(
                file_bytes == metadata.len()
                    && same_metadata(&metadata, &file.metadata()?)
                    && same_metadata(&metadata, &fs::symlink_metadata(&full)?),
                "file changed while fingerprinting"
            );
            framed(&mut digest, &file_bytes.to_le_bytes());
            framed(&mut digest, &content.finalize());
            entries.push(WorkspaceEntry::File {
                path: name.clone(),
                executable: mode(&metadata) & 0o100 != 0,
            });
        } else if metadata.is_dir() {
            // A tracked regular file may have been replaced by a directory.
            // Nonignored new descendants are independent candidate paths.
            framed(&mut digest, b"directory");
            framed(&mut digest, &mode(&metadata).to_le_bytes());
        } else {
            bail!("unsupported special file in workspace: {}", full.display());
        }
        validate_parents(root, &relative)?;
    }
    ensure!(
        paths == candidate_paths(repo)?,
        "workspace path set changed while fingerprinting"
    );
    Ok((
        WorkspaceFingerprint {
            algorithm: "sha256:goblins-workspace-v1".into(),
            digest: hex::encode(digest.finalize()),
            paths: paths.len(),
            bytes,
        },
        entries,
    ))
}

pub(crate) fn candidate_paths(repo: &Repo) -> Result<BTreeSet<Vec<u8>>> {
    let tracked = checked(git(repo, &["ls-files", "--stage", "-z"])?)
        .context("list tracked workspace paths")?;
    let mut paths = BTreeSet::new();
    for record in tracked
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .context("malformed git ls-files stage record")?;
        let fields: Vec<_> = record[..tab].split(|byte| *byte == b' ').collect();
        ensure!(fields.len() == 3, "malformed Git stage metadata");
        ensure!(
            fields[0] != b"160000",
            "submodules require a recursive snapshot policy before gate receipts can be issued"
        );
        ensure!(
            fields[2] == b"0",
            "unresolved index conflicts cannot receive a gate receipt"
        );
        paths.insert(record[tab + 1..].to_vec());
    }
    let untracked = checked(git(
        repo,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?)
    .context("list untracked workspace paths")?;
    paths.extend(
        untracked
            .split(|byte| *byte == 0)
            .filter(|record| !record.is_empty())
            .map(<[u8]>::to_vec),
    );
    ensure!(
        paths.len() <= MAX_FILES,
        "workspace exceeds 100,000 fingerprint paths"
    );
    Ok(paths)
}

fn validate_parents(root: &Path, relative: &Path) -> Result<()> {
    let mut current = root.to_path_buf();
    if let Some(parent) = relative.parent() {
        for component in parent.components() {
            current.push(component);
            match fs::symlink_metadata(&current) {
                Ok(metadata) => ensure!(
                    metadata.is_dir() && !metadata.file_type().is_symlink(),
                    "workspace parent is not a real directory: {}",
                    current.display()
                ),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(())
}

fn add_bytes(current: u64, additional: u64) -> Result<u64> {
    let total = current
        .checked_add(additional)
        .context("fingerprint byte count overflow")?;
    ensure!(
        total <= MAX_TOTAL_BYTES,
        "workspace exceeds 1 GiB fingerprint byte limit"
    );
    Ok(total)
}

pub(crate) fn framed(digest: &mut Sha256, bytes: &[u8]) {
    digest.update((bytes.len() as u64).to_le_bytes());
    digest.update(bytes);
}

fn same_metadata(left: &Metadata, right: &Metadata) -> bool {
    if left.len() != right.len()
        || left.modified().ok() != right.modified().ok()
        || mode(left) != mode(right)
        || left.file_type() != right.file_type()
    {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        left.dev() == right.dev()
            && left.ino() == right.ino()
            && left.ctime() == right.ctime()
            && left.ctime_nsec() == right.ctime_nsec()
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn mode(metadata: &Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    {
        u32::from(metadata.permissions().readonly())
    }
}

pub(crate) fn raw_path(bytes: &[u8]) -> Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(PathBuf::from(OsString::from_vec(bytes.to_vec())))
    }
    #[cfg(not(unix))]
    {
        Ok(PathBuf::from(std::str::from_utf8(bytes).context(
            "non-UTF8 Git path is unsupported on this platform",
        )?))
    }
}

pub(crate) fn path_bytes(path: &Path) -> Result<Vec<u8>> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(path.as_os_str().as_bytes().to_vec())
    }
    #[cfg(not(unix))]
    {
        Ok(path
            .to_str()
            .context("non-UTF8 symlink target is unsupported")?
            .as_bytes()
            .to_vec())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    work_tree: PathBuf,
    managed: Option<ManagedGit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ManagedGit {
    git_dir: PathBuf,
    source: PathBuf,
}

impl Repo {
    pub fn checkout(path: &Path) -> Self {
        Self {
            work_tree: path.to_path_buf(),
            managed: None,
        }
    }

    pub(crate) fn managed_worktree(work_tree: &Path, git_dir: &Path, source: &Path) -> Self {
        Self {
            work_tree: work_tree.to_path_buf(),
            managed: Some(ManagedGit {
                git_dir: git_dir.to_path_buf(),
                source: source.to_path_buf(),
            }),
        }
    }

    pub fn path(&self) -> &Path {
        &self.work_tree
    }

    pub fn source_checkout(&self) -> &Path {
        self.managed
            .as_ref()
            .map_or(&self.work_tree, |managed| &managed.source)
    }

    pub fn is_managed_worktree(&self) -> bool {
        self.managed.is_some()
    }

    fn at(&self, work_tree: &Path) -> Self {
        Self {
            work_tree: work_tree.to_path_buf(),
            managed: self.managed.clone(),
        }
    }

    pub(crate) fn git_command(&self) -> Command {
        let mut command = Command::new("git");
        command
            .args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "core.pager=cat",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "diff.ignoreSubmodules=all",
                "-c",
                "status.showUntrackedFiles=normal",
            ])
            .arg("-C")
            .arg(&self.work_tree)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1");
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
        ] {
            command.env_remove(name);
        }
        if let Some(managed) = &self.managed {
            command
                .arg("--git-dir")
                .arg(&managed.git_dir)
                .arg("--work-tree")
                .arg(&self.work_tree);
        }
        command
    }
}

fn git(repo: &Repo, args: &[&str]) -> Result<Output> {
    repo.git_command()
        .args(args)
        .output()
        .with_context(|| format!("run git {}", args.join(" ")))
}

fn checked(output: Output) -> Result<Vec<u8>> {
    ensure!(
        output.status.success(),
        "git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

fn path_output(output: Output) -> Result<PathBuf> {
    let bytes = checked(output)?;
    raw_path(bytes.strip_suffix(b"\n").unwrap_or(&bytes))
}

fn text_output(output: Output) -> Result<String> {
    let bytes = checked(output)?;
    Ok(std::str::from_utf8(bytes.strip_suffix(b"\n").unwrap_or(&bytes))?.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateIdentity {
    /// Exact executable and argv, not a display string interpreted by a shell.
    pub command: Vec<String>,
    /// Hash of gate policy, repair settings, and any additional ignored inputs.
    pub config_digest: String,
    /// Hash of declared toolchain versions and relevant environment inputs.
    /// Include digests, not plaintext credentials.
    pub environment_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateReceipt {
    pub version: u32,
    pub workspace: WorkspaceFingerprint,
    pub identity: GateIdentity,
}

impl GateReceipt {
    /// Capture the input receipt BEFORE starting a gate. Call is_fresh after it
    /// exits successfully; a changed input makes that result unusable.
    pub fn capture(repo: &Repo, identity: GateIdentity) -> Result<Self> {
        ensure!(
            !identity.command.is_empty(),
            "gate command must not be empty"
        );
        ensure!(
            !identity.config_digest.is_empty() && !identity.environment_digest.is_empty(),
            "gate config and environment identity are required"
        );
        Ok(Self {
            version: 1,
            workspace: fingerprint(repo)?,
            identity,
        })
    }

    pub fn is_fresh(&self, repo: &Repo, identity: &GateIdentity) -> Result<bool> {
        if self.version != 1 || &self.identity != identity {
            return Ok(false);
        }
        Ok(self.workspace == fingerprint(repo)?)
    }
}
