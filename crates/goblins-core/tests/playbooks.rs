use goblins_core::{
    playbooks::{MAX_OBJECTIVE_BYTES, instantiate, load_builtin},
    portfolio_queue::PortfolioQueue,
    state::StateStore,
};

#[tokio::test]
async fn every_built_in_playbook_passes_proposal_and_submission_validation() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    let objective = "x".repeat(MAX_OBJECTIVE_BYTES);
    for playbook in load_builtin().unwrap() {
        let plan_id = format!("{}-plan", playbook.id);
        let spec = instantiate(&playbook, &plan_id, "site", &objective).unwrap();

        let proposal = queue
            .propose(
                format!("{}-proposal", playbook.id),
                "chat".into(),
                spec.clone(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(proposal.spec, spec);

        let plan = queue.submit(spec).await.unwrap();
        assert_eq!(
            plan.runs[0].nodes.len(),
            playbook.stages.len(),
            "{}",
            playbook.id
        );
    }
}
