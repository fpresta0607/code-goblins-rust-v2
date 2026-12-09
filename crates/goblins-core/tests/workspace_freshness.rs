use goblins_core::workspace::{
    self, GateIdentity, GateReceipt, Repo, WorkspaceFingerprint, WorkspaceInfo,
};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

fn fingerprint(path: &Path) -> anyhow::Result<WorkspaceFingerprint> {
    workspace::fingerprint(&Repo::checkout(path))
}

fn inspect(path: &Path) -> anyhow::Result<WorkspaceInfo> {
    workspace::inspect(&Repo::checkout(path))
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .arg("-c")
        .arg("commit.gpgsign=false")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn repo() -> TempDir {
    let temp = tempfile::tempdir().unwrap();
    git(temp.path(), &["init", "-b", "main"]);
    git(temp.path(), &["config", "user.name", "Goblins Test"]);
    git(
        temp.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    fs::write(temp.path().join("source.txt"), "original\n").unwrap();
    fs::write(temp.path().join(".gitignore"), "ignored/\n").unwrap();
    git(temp.path(), &["add", "."]);
    git(temp.path(), &["commit", "-m", "fixture"]);
    temp
}

fn identity() -> GateIdentity {
    GateIdentity {
        command: vec!["cargo".into(), "test".into(), "--locked".into()],
        config_digest: "policy-v1".into(),
        environment_digest: "rust-1.100.1-linux".into(),
    }
}

#[test]
fn fingerprints_actual_unstaged_untracked_and_deleted_content_without_staging() {
    let temp = repo();
    let root = temp.path();
    let index = fs::read(root.join(".git/index")).unwrap();
    let original = fingerprint(root).unwrap();
    fs::write(root.join("source.txt"), "modified\n").unwrap();
    let modified = fingerprint(root).unwrap();
    assert_ne!(original.digest, modified.digest);
    fs::write(root.join("space and\nnewline.txt"), "new content").unwrap();
    let untracked = fingerprint(root).unwrap();
    assert_ne!(modified.digest, untracked.digest);
    fs::remove_file(root.join("source.txt")).unwrap();
    assert_ne!(untracked.digest, fingerprint(root).unwrap().digest);
    assert_eq!(index, fs::read(root.join(".git/index")).unwrap());
}

#[test]
fn staging_identical_content_does_not_change_the_content_fingerprint() {
    let temp = repo();
    fs::write(temp.path().join("new.txt"), "new").unwrap();
    let before = fingerprint(temp.path()).unwrap();
    git(temp.path(), &["add", "new.txt"]);
    assert_eq!(before, fingerprint(temp.path()).unwrap());
}

#[test]
fn detached_head_and_linked_worktrees_resolve_without_branch_failure() {
    let temp = repo();
    git(temp.path(), &["checkout", "--detach"]);
    let info = inspect(temp.path()).unwrap();
    assert!(info.detached);
    assert!(info.head.is_some());
    assert!(info.branch.is_none());
    assert!(info.common_dir.is_absolute());
    let parent = tempfile::tempdir().unwrap();
    let linked = parent.path().join("linked worktree");
    git(
        temp.path(),
        &[
            "worktree",
            "add",
            "--detach",
            linked.to_str().unwrap(),
            "HEAD",
        ],
    );
    let linked_info = inspect(&linked).unwrap();
    assert!(linked_info.detached);
    assert_eq!(info.common_dir, linked_info.common_dir);
    assert_eq!(
        fingerprint(temp.path()).unwrap(),
        fingerprint(&linked).unwrap()
    );
}

#[test]
fn receipt_invalidates_after_repair_policy_or_toolchain_changes() {
    let temp = repo();
    let id = identity();
    let repo = Repo::checkout(temp.path());
    let receipt = GateReceipt::capture(&repo, id.clone()).unwrap();
    assert!(receipt.is_fresh(&repo, &id).unwrap());
    let mut changed = id.clone();
    changed.environment_digest = "another-compiler".into();
    assert!(!receipt.is_fresh(&repo, &changed).unwrap());
    changed = id.clone();
    changed.command.push("--release".into());
    assert!(!receipt.is_fresh(&repo, &changed).unwrap());
    fs::write(temp.path().join("source.txt"), "repair changed this file\n").unwrap();
    assert!(!receipt.is_fresh(&repo, &id).unwrap());
}

#[test]
fn ignored_files_are_explicitly_outside_the_workspace_content_receipt() {
    let temp = repo();
    let before = fingerprint(temp.path()).unwrap();
    fs::create_dir(temp.path().join("ignored")).unwrap();
    fs::write(temp.path().join("ignored/cache"), "cache").unwrap();
    assert_eq!(before, fingerprint(temp.path()).unwrap());
}

#[test]
fn submodule_entries_fail_closed_until_recursive_policy_exists() {
    let temp = repo();
    let head = git(temp.path(), &["rev-parse", "HEAD"]);
    git(
        temp.path(),
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head},submodule"),
        ],
    );
    let error = fingerprint(temp.path()).unwrap_err();
    assert!(error.to_string().contains("submodules"));
}

#[cfg(unix)]
#[test]
fn symlink_targets_and_permissions_affect_freshness_without_reading_targets() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = repo();
    symlink("missing-target", temp.path().join("link")).unwrap();
    let first = fingerprint(temp.path()).unwrap();
    fs::remove_file(temp.path().join("link")).unwrap();
    symlink("different-target", temp.path().join("link")).unwrap();
    let second = fingerprint(temp.path()).unwrap();
    assert_ne!(first.digest, second.digest);
    fs::set_permissions(
        temp.path().join("source.txt"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert_ne!(second.digest, fingerprint(temp.path()).unwrap().digest);
}

#[cfg(unix)]
#[test]
fn a_tracked_path_under_a_replaced_symlink_parent_is_refused() {
    use std::os::unix::fs::symlink;
    let temp = repo();
    fs::create_dir(temp.path().join("directory")).unwrap();
    fs::write(temp.path().join("directory/input"), "input").unwrap();
    git(temp.path(), &["add", "directory"]);
    fs::remove_dir_all(temp.path().join("directory")).unwrap();
    let external = tempfile::tempdir().unwrap();
    fs::write(external.path().join("input"), "external").unwrap();
    symlink(external.path(), temp.path().join("directory")).unwrap();
    assert!(fingerprint(temp.path()).is_err());
}
