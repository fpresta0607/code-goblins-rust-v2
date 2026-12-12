#![cfg(unix)]

mod support;

include!("support/overlap.rs");

#[tokio::test]
async fn nearby_independent_sections_and_a_clean_rename_merge_leave_both_quests_free() {
    for rename in [false, true] {
        let f = Fixture::new().await;
        f.start_ceo().await;
        f.create_task("first", &[]).await;
        f.create_task("second", &[]).await;
        f.implement(
            "first",
            |tree| {
                let form = tree.join("src/form.rs");
                if rename {
                    fs::rename(form, tree.join("src/renamed.rs")).unwrap();
                } else {
                    change_lines(&form, 10, 12, "first");
                }
            },
            &["src/form.rs", "src/hint.rs"],
        )
        .await;
        f.implement(
            "second",
            |tree| change_lines(&tree.join("src/form.rs"), 15, 16, "second"),
            &[],
        )
        .await;
        f.tick().await;

        for quest in ["first", "second"] {
            let (_, edits) = f
                .call("GET", &format!("/v2/tasks/{quest}/edits"), None)
                .await;
            assert_eq!(edits["overlaps"], json!([]), "{edits}");
            assert!(
                f.application
                    .tasks
                    .get(quest)
                    .await
                    .unwrap()
                    .waiting_reason
                    .is_none()
            );
        }
        assert!(
            f.wakes()
                .await
                .iter()
                .all(|wake| !wake.contains("goblins_overlap_decide"))
        );
    }
}

#[tokio::test]
async fn a_file_directory_conflict_without_a_common_path_wakes_once_and_keeps_the_choice() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    for quest in ["first", "second"] {
        f.create_task(quest, &[]).await;
        f.settle_stage(quest, TaskStepKind::Plan, &[]).await;
        f.stage(quest, TaskStepKind::Implement).await;
    }
    let first = f.worktree("first").await.join("src/item");
    let second = f.worktree("second").await.join("src/item");
    fs::write(&first, "local file").unwrap();
    fs::create_dir(&second).unwrap();
    fs::write(second.join("child"), "local child").unwrap();
    f.settle_stage("first", TaskStepKind::Implement, &[]).await;
    f.stage("first", TaskStepKind::Verify).await;
    f.settle_stage("second", TaskStepKind::Implement, &["src/item/child"])
        .await;
    f.tick_stopping_before_the_wake().await;
    let f = f.restart().await;
    f.tick().await;
    let wakes = f.wakes().await;
    let overlaps: Vec<_> = wakes
        .iter()
        .filter(|wake| wake.contains("goblins_overlap_decide"))
        .collect();
    assert_eq!(overlaps.len(), 1, "{wakes:?}");
    assert!(overlaps[0].contains("Quest first") && overlaps[0].contains("Quest second"));
    let (_, edits) = f.call("GET", "/v2/tasks/first/edits", None).await;
    let id = &edits["overlaps"][0]["id"];
    assert_eq!(edits["overlaps"][0]["path"], "src/item");
    let choice = json!({"overlap_id":id,"continues":"second","reason":"Keep the directory."});
    let (status, decision) = f
        .tool("ceo", "goblins_overlap_decide", choice.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{decision}");
    let f = f.restart().await;
    f.tick().await;
    let (_, repeated) = f.tool("ceo", "goblins_overlap_decide", choice).await;
    assert_eq!(decision, repeated);
    assert_eq!(decision["decision"]["continues"], "second");
    assert_eq!(f.wakes().await, wakes);
    assert_eq!(fs::read_to_string(first).unwrap(), "local file");
    assert_eq!(
        fs::read_to_string(second.join("child")).unwrap(),
        "local child"
    );
}
