use crate::fixture::StageFixture;
use rusqlite::Connection;

#[tokio::test]
async fn creating_a_task_queues_index_upkeep_only_for_an_opted_in_project() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let is_due = |project: &str| {
        Connection::open(&f.database)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM repository_index_upkeep_v1 WHERE project_id=?1 AND due_at_ms IS NOT NULL",
                [project],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
            == 1
    };

    f.tasks
        .create(f.request("before", "Before", "Do the first thing."))
        .await
        .unwrap();
    let was_due_before_opting_in = is_due("source");
    f.projects.refresh_repository_index("source").await.unwrap();
    f.tasks
        .create(f.request("after", "After", "Do the second thing."))
        .await
        .unwrap();

    assert!(!was_due_before_opting_in);
    assert!(is_due("source"));
    assert!(!is_due("other"));
}
