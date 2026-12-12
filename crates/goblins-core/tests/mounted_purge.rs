#![cfg(target_os = "linux")]

use goblins_core::housekeeping::purge;
use std::{path::Path, process::Command};

const ROOT: &str = "GOBLINS_TEST_PURGE_ROOT";

#[test]
fn a_purge_never_reaches_into_a_folder_mounted_below_it() {
    if let Some(root) = std::env::var_os(ROOT) {
        let purged = purge(Path::new(&root), "trash/unit");
        assert!(purged.is_err(), "{purged:?}");
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let mounted = root.path().join("trash/unit/mounted");
    std::fs::create_dir_all(&mounted).unwrap();
    std::fs::write(outside.path().join("only-copy"), "kept").unwrap();

    let run = Command::new("bwrap")
        .args(["--dev-bind", "/", "/", "--bind"])
        .args([outside.path(), &mounted])
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_purge_never_reaches_into_a_folder_mounted_below_it",
        ])
        .env(ROOT, root.path())
        .output()
        .unwrap();

    assert!(outside.path().join("only-copy").exists());
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
}
