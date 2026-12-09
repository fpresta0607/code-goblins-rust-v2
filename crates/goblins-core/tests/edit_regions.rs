#![cfg(unix)]

use goblins_core::overlap::{Touched, parse_hunks, regions_close};
use std::{fs, path::Path, process::Command};

const BASE_LINES: usize = 10;

fn base() -> Vec<String> {
    (1..=BASE_LINES)
        .map(|line| format!("base line {line}"))
        .collect()
}

fn changed(from: usize, count: usize, side: &str) -> Vec<String> {
    let mut lines = base();
    let replacement = if count == 0 {
        vec![format!("{side} inserted")]
    } else {
        (0..count)
            .map(|line| format!("{side} line {line}"))
            .collect()
    };
    lines.splice(from..from + count, replacement);
    lines
}

fn write(path: &Path, lines: &[String]) {
    fs::write(path, format!("{}\n", lines.join("\n"))).unwrap();
}

fn regions_from_git(folder: &Path, side: &Path) -> Touched {
    let output = Command::new("git")
        .args([
            "diff",
            "--no-index",
            "--no-ext-diff",
            "--no-color",
            "--histogram",
            "--unified=0",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ])
        .arg(folder.join("base"))
        .arg(side)
        .output()
        .unwrap();
    let mut files = parse_hunks(&output.stdout).into_values();
    let touched = files.next().expect("git reported the change");
    assert!(files.next().is_none());
    touched
}

fn merge_conflicts(folder: &Path) -> bool {
    let status = Command::new("git")
        .args(["merge-file", "-p", "-q"])
        .arg(folder.join("ours"))
        .arg(folder.join("base"))
        .arg(folder.join("theirs"))
        .output()
        .unwrap()
        .status
        .code()
        .unwrap();
    assert!(status >= 0, "git merge-file failed");
    status > 0
}

#[test]
fn every_change_git_merges_into_a_conflict_is_close_by_the_regions_git_reports() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("base"), &base());
    let ours_changes: Vec<(usize, usize)> = (2..=6)
        .flat_map(|from| (0..=2).map(move |count| (from, count)))
        .collect();
    let theirs_changes: Vec<(usize, usize)> = (0..BASE_LINES)
        .flat_map(|from| (0..=1).map(move |count| (from, count)))
        .filter(|(from, count)| from + count <= BASE_LINES)
        .collect();
    let mut conflicts = 0;
    let mut close_and_clean = 0;
    for (ours_from, ours_count) in &ours_changes {
        write(
            &folder.path().join("ours"),
            &changed(*ours_from, *ours_count, "ours"),
        );
        let ours = regions_from_git(folder.path(), &folder.path().join("ours"));
        for (theirs_from, theirs_count) in &theirs_changes {
            write(
                &folder.path().join("theirs"),
                &changed(*theirs_from, *theirs_count, "theirs"),
            );
            let theirs = regions_from_git(folder.path(), &folder.path().join("theirs"));

            let conflict = merge_conflicts(folder.path());
            let close = regions_close(&ours, &theirs);

            assert!(
                !conflict || close,
                "git conflicts on ours {ours:?} and theirs {theirs:?}, which are not close"
            );
            conflicts += usize::from(conflict);
            close_and_clean += usize::from(close && !conflict);
        }
    }
    assert!(conflicts > 0);
    println!(
        "{conflicts} merges conflicted and every one was close; {close_and_clean} close pairs merged cleanly"
    );
}
