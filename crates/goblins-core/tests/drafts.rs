#![cfg(unix)]

use goblins_core::{
    drafts::SaveDraft,
    projects::{ProjectService, RegisterProject},
    state::StateStore,
};
use tempfile::TempDir;

#[tokio::test]
async fn drafts_are_durable_private_and_revision_safe() {
    let root = TempDir::new().unwrap();
    let db = root.path().join("state.sqlite3");
    let state_dir = root.path().join("state");
    let project_dir = root.path().join("project");
    let other_dir = root.path().join("other");
    std::fs::create_dir(&project_dir).unwrap();
    std::fs::create_dir(&other_dir).unwrap();

    let first = {
        let state = StateStore::open(&db).unwrap();
        let projects = ProjectService::open(state, state_dir.clone())
            .await
            .unwrap();
        for (id, cwd) in [("project", project_dir), ("other", other_dir)] {
            projects
                .register(RegisterProject {
                    id: id.into(),
                    name: id.into(),
                    cwd,
                })
                .await
                .unwrap();
        }
        let request = SaveDraft {
            text: "private unsent phrase".into(),
            expected_revision: None,
        };
        let first = projects
            .save_draft("project", "slot", request.clone())
            .await
            .unwrap();
        assert_eq!(
            projects
                .save_draft("project", "slot", request)
                .await
                .unwrap(),
            first
        );
        assert_eq!(first.revision, 1);
        first
    };

    let state = StateStore::open(&db).unwrap();
    let projects = ProjectService::open(state, state_dir).await.unwrap();
    assert_eq!(projects.draft("project", "slot").await.unwrap(), first);
    assert!(projects.draft("other", "slot").await.is_err());
    assert!(projects.draft_summaries("other").await.unwrap().is_empty());
    assert!(
        projects
            .search_context(Some("project"), "unsent")
            .await
            .unwrap()
            .is_empty()
    );
    let newer = projects
        .save_draft(
            "project",
            "slot",
            SaveDraft {
                text: "newer draft".into(),
                expected_revision: Some(first.revision),
            },
        )
        .await
        .unwrap();
    assert_eq!(newer.revision, 2);
    assert!(
        projects
            .save_draft(
                "project",
                "slot",
                SaveDraft {
                    text: "stale text".into(),
                    expected_revision: Some(1),
                },
            )
            .await
            .is_err()
    );
    assert_eq!(projects.draft("project", "slot").await.unwrap(), newer);
    let cleared = projects
        .save_draft(
            "project",
            "slot",
            SaveDraft {
                text: String::new(),
                expected_revision: Some(2),
            },
        )
        .await
        .unwrap();
    assert_eq!(cleared.revision, 3);
    assert!(cleared.text.is_empty());
    assert!(
        projects
            .save_draft(
                "project",
                "slot",
                SaveDraft {
                    text: "late write".into(),
                    expected_revision: Some(2),
                },
            )
            .await
            .is_err()
    );
}
