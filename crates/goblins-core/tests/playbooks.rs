use goblins_core::{
    overlap::{Assignment, AssignmentChoice},
    playbooks::{MAX_OBJECTIVE_BYTES, StageFill, instantiate, load_builtin},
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
        let stages = playbook
            .stages
            .iter()
            .map(|stage| {
                (
                    stage.id.clone(),
                    StageFill {
                        touches: vec![format!("src/{}", stage.id)],
                        assignment: Assignment {
                            choice: AssignmentChoice::New,
                            behind: None,
                            reason: "Separate work.".into(),
                        },
                    },
                )
            })
            .collect();
        let spec = instantiate(&playbook, &plan_id, "site", &objective, stages).unwrap();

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
        for (node, stage) in proposal.spec.nodes.iter().zip(&playbook.stages) {
            let intent: goblins_core::playbooks::StageIntent =
                serde_json::from_value(node.task["stage"].clone()).unwrap();
            assert_eq!(intent.role, stage.role);
            assert_eq!(intent.connectors, stage.connectors);
            assert_eq!(intent.requested_lane, stage.task_class);
        }

        let plan = queue.submit(spec).await.unwrap();
        assert_eq!(
            plan.runs[0].nodes.len(),
            playbook.stages.len(),
            "{}",
            playbook.id
        );
    }
}
