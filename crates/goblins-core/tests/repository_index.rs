#![cfg(unix)]

use goblins_core::{
    projects::{ProjectService, RegisterProject},
    state::StateStore,
};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

fn git(path: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repo(root: &Path, word: &str) {
    fs::create_dir(root).unwrap();
    git(root, &["init", "-b", "main"]);
    git(root, &["config", "user.name", "Goblins Fixture"]);
    git(root, &["config", "user.email", "test@example.invalid"]);
    fs::write(root.join("source.rs"), format!("pub fn {word}() {{}}\n")).unwrap();
    fs::write(root.join(".gitignore"), "ignored.rs\n").unwrap();
    fs::write(root.join("ignored.rs"), "ignoredneedle").unwrap();
    fs::write(root.join(".env"), "secretneedle").unwrap();
    fs::write(root.join("credential.txt"), "credentialneedle").unwrap();
    fs::write(root.join("binary.txt"), b"binaryneedle\0").unwrap();
    fs::write(root.join("huge.txt"), vec![b'x'; 65_537]).unwrap();
    symlink("source.rs", root.join("link.rs")).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "fixture"]);
    fs::write(root.join("untracked.rs"), "untrackedneedle").unwrap();
}

#[tokio::test]
async fn committed_snapshot_is_opt_in_scoped_stale_aware_and_removable() {
    let temp = tempfile::tempdir().unwrap();
    let a = temp.path().join("alpha");
    let b = temp.path().join("beta");
    repo(&a, "alphaneedle");
    repo(&b, "betaneedle");
    let state = StateStore::open(temp.path().join("state.sqlite3")).unwrap();
    let projects = ProjectService::open(state.clone(), temp.path().join("state"))
        .await
        .unwrap();
    for (id, path) in [("alpha", &a), ("beta", &b)] {
        projects
            .register(RegisterProject {
                id: id.into(),
                name: id.into(),
                cwd: path.clone(),
            })
            .await
            .unwrap();
    }
    let absent = projects
        .search_repository_index("alpha", "alphaneedle")
        .await
        .unwrap();
    assert!(absent.snapshot.is_none());
    assert!(absent.hits.is_empty());
    let snapshot = projects.refresh_repository_index("alpha").await.unwrap();
    assert_eq!(snapshot.indexed_files, 1);
    assert!(snapshot.skipped_files >= 5);
    projects.refresh_repository_index("beta").await.unwrap();
    let result = projects
        .search_repository_index("alpha", "alphaneedle")
        .await
        .unwrap();
    assert!(!result.stale);
    assert_eq!(result.hits.len(), 1);
    assert_eq!(result.hits[0].path, "source.rs");
    for excluded in [
        "betaneedle",
        "ignoredneedle",
        "secretneedle",
        "credentialneedle",
        "binaryneedle",
        "untrackedneedle",
    ] {
        assert!(
            projects
                .search_repository_index("alpha", excluded)
                .await
                .unwrap()
                .hits
                .is_empty(),
            "unexpected match for {excluded}"
        );
    }
    assert!(
        projects
            .search_repository_index("missing", "alphaneedle")
            .await
            .is_err()
    );
    // Uncommitted edits are intentionally outside a committed snapshot.
    fs::write(a.join("source.rs"), "pub fn replacementneedle() {}\n").unwrap();
    assert_eq!(
        projects
            .search_repository_index("alpha", "alphaneedle")
            .await
            .unwrap()
            .hits
            .len(),
        1
    );
    git(&a, &["add", "source.rs"]);
    git(&a, &["commit", "-m", "replace"]);
    let stale = projects
        .search_repository_index("alpha", "alphaneedle")
        .await
        .unwrap();
    assert!(stale.stale);
    assert!(stale.hits.is_empty());
    assert_ne!(stale.current_head, snapshot.head);
    projects.refresh_repository_index("alpha").await.unwrap();
    assert_eq!(
        projects
            .search_repository_index("alpha", "replacementneedle")
            .await
            .unwrap()
            .hits
            .len(),
        1
    );
    drop(projects);
    let reopened = ProjectService::open(state, temp.path().join("state"))
        .await
        .unwrap();
    assert_eq!(
        reopened
            .search_repository_index("alpha", "replacementneedle")
            .await
            .unwrap()
            .hits
            .len(),
        1
    );
    reopened.clear_repository_index("alpha").await.unwrap();
    reopened.clear_repository_index("alpha").await.unwrap();
    assert!(
        reopened
            .search_repository_index("alpha", "replacementneedle")
            .await
            .unwrap()
            .snapshot
            .is_none()
    );
    assert_eq!(
        reopened
            .search_repository_index("beta", "betaneedle")
            .await
            .unwrap()
            .hits
            .len(),
        1
    );
}

#[tokio::test]
async fn an_opted_in_project_reindexes_when_head_moves() {
    let temp = tempfile::tempdir().unwrap();
    let (a, b) = (temp.path().join("alpha"), temp.path().join("beta"));
    repo(&a, "alphaneedle");
    repo(&b, "betaneedle");
    let state = StateStore::open(temp.path().join("state.sqlite3")).unwrap();
    let projects = ProjectService::open(state, temp.path().join("state"))
        .await
        .unwrap();
    for (id, path) in [("alpha", &a), ("beta", &b)] {
        projects
            .register(RegisterProject {
                id: id.into(),
                name: id.into(),
                cwd: path.clone(),
            })
            .await
            .unwrap();
    }
    let first = projects.refresh_repository_index("alpha").await.unwrap();
    let commit = |path: &Path, file: &str, word: &str| {
        fs::write(path.join(file), format!("pub fn {word}() {{}}\n")).unwrap();
        git(path, &["add", file]);
        git(path, &["commit", "-m", word]);
    };
    commit(&a, "moved.rs", "movedneedle");
    commit(&b, "moved.rs", "betamovedneedle");

    let moved = projects.run_index_upkeep().await.unwrap();
    let settled = projects.run_index_upkeep().await.unwrap();
    commit(&a, "queued.rs", "queuedneedle");
    let is_beta_queued = projects.queue_index_upkeep("beta").await.unwrap();
    let is_alpha_queued = projects.queue_index_upkeep("alpha").await.unwrap();
    let queued = projects.run_index_upkeep().await.unwrap();

    assert_eq!(moved.as_deref(), Some("alpha"));
    assert_eq!(settled, None);
    assert!(!is_beta_queued);
    assert!(is_alpha_queued);
    assert_eq!(queued.as_deref(), Some("alpha"));
    let found = projects
        .search_repository_index("alpha", "queuedneedle")
        .await
        .unwrap();
    assert!(!found.stale);
    assert_ne!(found.snapshot.unwrap().head, first.head);
    assert_eq!(found.hits.len(), 1);
    assert!(
        projects
            .search_repository_index("alpha", "movedneedle")
            .await
            .unwrap()
            .hits
            .len()
            == 1
    );
    assert!(
        projects
            .search_repository_index("beta", "betamovedneedle")
            .await
            .unwrap()
            .snapshot
            .is_none()
    );
}

#[tokio::test]
#[ignore = "requires GOBLINS_TEST_EMBEDDING=1 and Ollama and Redis 8"]
async fn live_hybrid_search_keeps_semantic_hits_when_keyword_results_are_full() {
    assert_eq!(std::env::var("GOBLINS_TEST_EMBEDDING").as_deref(), Ok("1"));

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("alpha");
    repo(&root, "initial");
    for position in 0..20 {
        fs::write(
            root.join(format!("glossary-{position:02}.md")),
            "A gardening worksheet explains watering, compost and pruning. The archive tags are electric automobile.",
        )
        .unwrap();
    }
    fs::write(
        root.join("vehicles.md"),
        "A battery-powered car uses rechargeable cells to run a motor that drives the vehicle. Drivers can use charging stations instead of buying gasoline.",
    )
    .unwrap();
    git(&root, &["add", "--", "."]);
    git(&root, &["commit", "-m", "add retrieval corpus"]);

    let state = StateStore::open(temp.path().join("state.sqlite3")).unwrap();
    let projects = ProjectService::open(state, temp.path().join("state"))
        .await
        .unwrap();
    projects
        .register(RegisterProject {
            id: "alpha".into(),
            name: "alpha".into(),
            cwd: root,
        })
        .await
        .unwrap();
    let snapshot = projects.refresh_repository_index("alpha").await.unwrap();
    let semantic = projects.refresh_semantic_index("alpha").await.unwrap();
    assert_eq!(semantic.head, snapshot.head);
    assert_eq!(
        semantic.model,
        std::env::var("GOBLINS_EMBED_MODEL").unwrap()
    );
    assert_eq!(
        semantic.model_digest,
        std::env::var("GOBLINS_EMBED_DIGEST").unwrap(),
    );
    assert!(semantic.dimension > 0);

    let query = "electric automobile";
    let lexical = projects
        .search_repository_index("alpha", query)
        .await
        .unwrap();
    assert_eq!(lexical.hits.len(), 20);
    assert!(
        lexical
            .hits
            .iter()
            .all(|hit| hit.path.starts_with("glossary-"))
    );

    let hybrid = projects
        .hybrid_repository_search("alpha", query)
        .await
        .unwrap();
    assert!(!hybrid.stale);
    assert_eq!(hybrid.current_head, snapshot.head);
    assert_eq!(hybrid.hits.len(), 20);
    assert_eq!(
        hybrid.hits.first().unwrap().path,
        lexical.hits.first().unwrap().path
    );
    assert!(hybrid.hits.iter().any(|hit| hit.path == "vehicles.md"));
}

#[tokio::test]
async fn interrupted_upkeep_remains_due_until_its_result_is_recorded() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("alpha");
    repo(&path, "alpha");
    let database = temp.path().join("state.sqlite3");
    let state = StateStore::open(&database).unwrap();
    let projects = ProjectService::open(state.clone(), temp.path().join("state"))
        .await
        .unwrap();
    projects
        .register(RegisterProject {
            id: "alpha".into(),
            name: "alpha".into(),
            cwd: path,
        })
        .await
        .unwrap();
    projects.refresh_repository_index("alpha").await.unwrap();
    projects.queue_index_upkeep("alpha").await.unwrap();
    let db = rusqlite::Connection::open(database).unwrap();
    db.execute_batch("UPDATE repository_index_upkeep_v1 SET checked_at_ms=9223372036854775807, vectors_expired=1;
        CREATE TRIGGER interrupt BEFORE UPDATE OF error ON repository_index_upkeep_v1
        BEGIN SELECT RAISE(ABORT,'interrupted'); END;").unwrap();

    let result = projects.run_index_upkeep().await;
    drop(projects);
    db.execute_batch("DROP TRIGGER interrupt").unwrap();
    let reopened = ProjectService::open(state, temp.path().join("state"))
        .await
        .unwrap();

    assert!(result.is_err());
    assert!(
        db.query_row(
            "SELECT vectors_expired AND due_at_ms IS NOT NULL FROM repository_index_upkeep_v1",
            [],
            |row| row.get::<_, bool>(0)
        )
        .unwrap()
    );
    assert_eq!(
        reopened.run_index_upkeep().await.unwrap().as_deref(),
        Some("alpha")
    );
    assert_eq!(reopened.run_index_upkeep().await.unwrap(), None);
}
