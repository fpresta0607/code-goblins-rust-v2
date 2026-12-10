use goblins_core::{
    away::{Away, Requester},
    decided_by::Client,
    playbooks::{
        Graph, GraphStage, MAX_SAVED_PLAYBOOKS, SavedPlaybooks, graph_of, instantiate, load_builtin,
    },
    portfolio_queue::{
        PlanQuestion, PlanSpec, PortfolioQueue, ProposalDecision, ProposalStatus, QuestionOption,
    },
    state::{StateError, StateStore},
    tasks::TaskStepKind,
};
use tempfile::TempDir;

const PROPOSAL: &str = "proposal";
const CEO: &str = "ceo";

fn bug_fix() -> PlanSpec {
    let playbook = load_builtin()
        .unwrap()
        .into_iter()
        .find(|playbook| playbook.id == "bug-fix")
        .unwrap();
    instantiate(&playbook, "plan", "atlas", "The retry banner never shows").unwrap()
}

struct Fixture {
    dir: TempDir,
    queue: PortfolioQueue,
    playbooks: SavedPlaybooks,
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (queue, playbooks) = Self::open(&dir).await;
        queue
            .propose(PROPOSAL.into(), CEO.into(), bug_fix())
            .await
            .unwrap();
        Self {
            dir,
            queue,
            playbooks,
        }
    }

    async fn open(dir: &TempDir) -> (PortfolioQueue, SavedPlaybooks) {
        let store = StateStore::open(dir.path().join("db")).unwrap();
        (
            PortfolioQueue::open(store.clone()).await.unwrap(),
            SavedPlaybooks::open(store).await.unwrap(),
        )
    }

    async fn graph(&self) -> Graph {
        graph_of(&self.queue.proposal(PROPOSAL.into()).await.unwrap().spec)
    }
}

fn reordered(mut graph: Graph) -> Graph {
    graph.rules = vec!["Keep the change small.".into()];
    graph.stages.retain(|stage| stage.id != "review");
    let test = graph
        .stages
        .iter_mut()
        .find(|stage| stage.id == "test")
        .unwrap();
    test.depends_on = vec!["fix".into()];
    test.title = "Prove the fix".into();
    graph.stages.insert(
        0,
        GraphStage {
            id: "scope".into(),
            title: "Agree the scope".into(),
            role: TaskStepKind::Plan,
            depends_on: Vec::new(),
            project_id: "atlas".into(),
            instruction: "Write down what is in and out.".into(),
        },
    );
    graph
        .stages
        .iter_mut()
        .find(|stage| stage.id == "reproduce")
        .unwrap()
        .depends_on = vec!["scope".into()];
    graph
}

fn is_conflict(error: &StateError) -> bool {
    matches!(error, StateError::Conflict(reason) if reason == "the plan changed since it was shown; read it again")
}

#[tokio::test]
async fn the_owner_edits_a_pending_graph_and_approving_admits_exactly_that_graph() {
    let f = Fixture::new().await;
    let shown = f.queue.proposal(PROPOSAL.into()).await.unwrap();
    assert_eq!(shown.revision, 1);
    let wanted = reordered(graph_of(&shown.spec));

    let edited = f
        .queue
        .edit(PROPOSAL.into(), 1, wanted.clone())
        .await
        .unwrap();

    assert_eq!(edited.revision, 2);
    assert_eq!(edited.status, ProposalStatus::Pending);
    assert_eq!(graph_of(&edited.spec), wanted);
    let stored = f.queue.proposal(PROPOSAL.into()).await.unwrap();
    assert_eq!(stored, edited);
    assert_eq!(f.queue.proposals().await.unwrap()[0].revision, 2);
    let outcome = f
        .queue
        .resolve(
            PROPOSAL.into(),
            ProposalDecision::Approve,
            Some(2),
            Client::Desktop,
        )
        .await
        .unwrap();
    let plan = outcome.plan.unwrap();
    assert_eq!(
        plan.runs[0]
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node.title.as_str()))
            .collect::<Vec<_>>(),
        [
            ("scope", "Agree the scope"),
            ("reproduce", "Reproduce with a failing test"),
            ("fix", "Fix the root cause"),
            ("test", "Prove the fix"),
        ]
    );
    assert_eq!(outcome.proposal.spec, edited.spec);
}

#[tokio::test]
async fn removing_a_stage_takes_the_question_asked_about_it_out_of_the_plan() {
    let dir = tempfile::tempdir().unwrap();
    let (queue, _) = Fixture::open(&dir).await;
    let question = |id: &str, node_id: &str| PlanQuestion {
        id: id.into(),
        question: format!("How far should {node_id} go?"),
        options: ["narrow", "wide"]
            .map(|option| QuestionOption {
                id: option.into(),
                label: option.into(),
            })
            .into(),
        recommended: None,
        node_id: node_id.into(),
    };
    let spec = PlanSpec {
        questions: vec![question("depth", "review"), question("reach", "fix")],
        ..bug_fix()
    };
    queue
        .propose(PROPOSAL.into(), CEO.into(), spec.clone())
        .await
        .unwrap();
    let mut graph = graph_of(&spec);
    graph.stages.retain(|stage| stage.id != "review");
    for stage in &mut graph.stages {
        stage.depends_on.retain(|id| id != "review");
    }

    let edited = queue.edit(PROPOSAL.into(), 1, graph).await.unwrap();

    assert_eq!(edited.revision, 2);
    assert_eq!(edited.spec.questions, [question("reach", "fix")]);
}

#[tokio::test]
async fn an_edit_or_an_answer_against_a_stale_revision_is_refused_and_changes_nothing() {
    let f = Fixture::new().await;
    let first = reordered(f.graph().await);
    let edited = f.queue.edit(PROPOSAL.into(), 1, first).await.unwrap();
    let mut second = f.graph().await;
    second.stages.pop();

    let stale_edit = f
        .queue
        .edit(PROPOSAL.into(), 1, second.clone())
        .await
        .unwrap_err();
    let stale_preview = f
        .queue
        .edited(PROPOSAL.into(), 1, second.clone())
        .await
        .unwrap_err();
    let stale_approval = f
        .queue
        .resolve(
            PROPOSAL.into(),
            ProposalDecision::Approve,
            Some(1),
            Client::Desktop,
        )
        .await
        .unwrap_err();

    for error in [&stale_edit, &stale_preview, &stale_approval] {
        assert!(is_conflict(error), "{error}");
    }
    assert_eq!(f.queue.proposal(PROPOSAL.into()).await.unwrap(), edited);
    assert!(f.queue.list().await.unwrap().is_empty());
    f.queue
        .resolve(
            PROPOSAL.into(),
            ProposalDecision::Approve,
            Some(2),
            Client::Desktop,
        )
        .await
        .unwrap();
    let answered = f.queue.edit(PROPOSAL.into(), 2, second).await.unwrap_err();
    assert!(is_conflict(&answered), "{answered}");
}

#[tokio::test]
async fn an_invalid_graph_is_refused_with_one_reason_and_the_stored_plan_stays() {
    let f = Fixture::new().await;
    let shown = f.queue.proposal(PROPOSAL.into()).await.unwrap();
    let mut ring = graph_of(&shown.spec);
    ring.stages[0].depends_on = vec!["test".into()];

    let error = f.queue.edit(PROPOSAL.into(), 1, ring).await.unwrap_err();

    assert_eq!(
        error.to_string(),
        "invalid state: the stages wait for each other in a ring"
    );
    assert_eq!(f.queue.proposal(PROPOSAL.into()).await.unwrap(), shown);
    let missing = f
        .queue
        .edit("nothing".into(), 1, graph_of(&shown.spec))
        .await
        .unwrap_err();
    assert_eq!(
        missing.to_string(),
        "invalid state: unknown portfolio proposal"
    );
}

#[tokio::test]
async fn a_plan_is_not_edited_while_away_is_on() {
    let f = Fixture::new().await;
    let shown = f.queue.proposal(PROPOSAL.into()).await.unwrap();
    let away = Away::open(StateStore::open(f.dir.path().join("db")).unwrap())
        .await
        .unwrap();
    away.turn_on(Requester::OwnerApi).await.unwrap();

    let error = f
        .queue
        .edit(PROPOSAL.into(), 1, reordered(graph_of(&shown.spec)))
        .await
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "invalid state: a plan cannot be edited while Away is on"
    );
    assert_eq!(f.queue.proposal(PROPOSAL.into()).await.unwrap(), shown);
}

#[tokio::test]
async fn an_edit_that_changes_nothing_keeps_the_revision() {
    let f = Fixture::new().await;
    let shown = f.queue.proposal(PROPOSAL.into()).await.unwrap();

    let same = f
        .queue
        .edit(PROPOSAL.into(), 1, graph_of(&shown.spec))
        .await
        .unwrap();

    assert_eq!(same, shown);
}

#[tokio::test]
async fn the_ceo_repeating_its_proposal_after_an_owner_edit_reads_the_edited_plan() {
    let f = Fixture::new().await;
    let edited = f
        .queue
        .edit(PROPOSAL.into(), 1, reordered(f.graph().await))
        .await
        .unwrap();

    let repeated = f
        .queue
        .propose(PROPOSAL.into(), CEO.into(), bug_fix())
        .await
        .unwrap();

    assert_eq!(repeated, edited);
    let mut other = bug_fix();
    other.title = "Another plan".into();
    let error = f
        .queue
        .propose(PROPOSAL.into(), CEO.into(), other)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("proposal ID already identifies another graph"),
        "{error}"
    );
}

#[tokio::test]
async fn a_saved_playbook_is_durable_listed_beside_the_built_ins_and_fills_in_again() {
    let f = Fixture::new().await;
    f.queue
        .edit(PROPOSAL.into(), 1, reordered(f.graph().await))
        .await
        .unwrap();

    let saved = f
        .playbooks
        .save("  Scoped bug fix ".into(), PROPOSAL.into(), 2)
        .await
        .unwrap();

    assert_eq!(saved.title, "Scoped bug fix");
    assert!(!saved.is_builtin);
    assert!(saved.id.starts_with("saved-"));
    assert_eq!(saved.rules, ["Keep the change small."]);
    assert_eq!(
        saved
            .stages
            .iter()
            .map(|stage| (stage.id.as_str(), stage.role))
            .collect::<Vec<_>>(),
        [
            ("scope", TaskStepKind::Plan),
            ("reproduce", TaskStepKind::Implement),
            ("fix", TaskStepKind::Implement),
            ("test", TaskStepKind::Verify),
        ]
    );
    let again = f
        .playbooks
        .save("scoped BUG fix".into(), PROPOSAL.into(), 2)
        .await
        .unwrap();
    assert_eq!(again.id, saved.id);
    let (_, reopened) = Fixture::open(&f.dir).await;
    let listed = reopened.list().await.unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|playbook| (playbook.title.as_str(), playbook.is_builtin))
            .collect::<Vec<_>>(),
        [
            ("Design work", true),
            ("Bug fix", true),
            ("New feature", true),
            ("Security review", true),
            ("Scoped bug fix", false),
        ]
    );
    let found = reopened.find(saved.id.clone()).await.unwrap().unwrap();
    let plan = instantiate(&found, "next", "studio", "The export is empty").unwrap();
    let scope = &plan.nodes[0];
    assert_eq!(scope.task["project_id"], "studio");
    assert_eq!(
        scope.task["instruction"],
        "Rules that lead this work:\n- Keep the change small.\n\nObjective: The export is empty\n\nWrite down what is in and out.\n\nRole: plan."
    );
    assert!(reopened.find("bug-fix".into()).await.unwrap().is_some());
    assert!(reopened.find("nothing".into()).await.unwrap().is_none());
}

#[tokio::test]
async fn a_saved_playbook_is_renamed_and_removed_and_a_taken_name_is_refused() {
    let f = Fixture::new().await;
    let first = f
        .playbooks
        .save("First".into(), PROPOSAL.into(), 1)
        .await
        .unwrap();
    f.queue
        .edit(PROPOSAL.into(), 1, reordered(f.graph().await))
        .await
        .unwrap();
    let second = f
        .playbooks
        .save("Second".into(), PROPOSAL.into(), 2)
        .await
        .unwrap();

    let renamed = f
        .playbooks
        .rename(first.id.clone(), "Retry fix".into())
        .await
        .unwrap();

    assert_eq!(
        (renamed.id.as_str(), renamed.title.as_str()),
        (first.id.as_str(), "Retry fix")
    );
    let taken = f
        .playbooks
        .rename(second.id.clone(), "retry FIX".into())
        .await
        .unwrap_err();
    assert_eq!(
        taken.to_string(),
        "invalid state: a playbook named \"Retry fix\" already exists; rename or remove it first"
    );
    let overwritten = f
        .playbooks
        .save("Retry fix".into(), PROPOSAL.into(), 2)
        .await
        .unwrap_err();
    assert_eq!(overwritten.to_string(), taken.to_string());
    f.playbooks.remove(first.id.clone()).await.unwrap();
    let titles: Vec<String> = f
        .playbooks
        .list()
        .await
        .unwrap()
        .into_iter()
        .filter(|playbook| !playbook.is_builtin)
        .map(|playbook| playbook.title)
        .collect();
    assert_eq!(titles, ["Second"]);
    let gone = f.playbooks.remove(first.id).await.unwrap_err();
    assert_eq!(gone.to_string(), "invalid state: unknown playbook");
    let unknown = f
        .playbooks
        .rename("saved-nothing".into(), "Name".into())
        .await
        .unwrap_err();
    assert_eq!(unknown.to_string(), "invalid state: unknown playbook");
}

#[tokio::test]
async fn names_are_validated_and_the_built_in_playbooks_cannot_be_changed() {
    let f = Fixture::new().await;
    let name_rule =
        "invalid state: a playbook name is one line of 1 to 128 bytes with no hidden characters";
    let built_in = "invalid state: a built-in playbook cannot be renamed, removed or overwritten";
    for (name, expected) in [
        ("   ", name_rule),
        ("Two\nlines", name_rule),
        ("Hidden\u{202e}name", name_rule),
        (&"n".repeat(129), name_rule),
        ("Bug fix", built_in),
        ("bug FIX", built_in),
        ("bug-fix", built_in),
    ] {
        let error = f
            .playbooks
            .save(name.into(), PROPOSAL.into(), 1)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), expected, "{name:?}");
    }
    let saved = f
        .playbooks
        .save("n".repeat(128), PROPOSAL.into(), 1)
        .await
        .unwrap();
    for name in ["", "Design work", "security-review"] {
        assert!(
            f.playbooks
                .rename(saved.id.clone(), name.into())
                .await
                .is_err(),
            "{name:?}"
        );
    }
    for id in ["design-work", "bug-fix", "new-feature", "security-review"] {
        let renamed = f.playbooks.rename(id.into(), "Mine".into()).await;
        let removed = f.playbooks.remove(id.into()).await;
        assert_eq!(renamed.unwrap_err().to_string(), built_in);
        assert_eq!(removed.unwrap_err().to_string(), built_in);
    }
    let stale = f
        .playbooks
        .save("Stale".into(), PROPOSAL.into(), 7)
        .await
        .unwrap_err();
    assert!(is_conflict(&stale), "{stale}");
    let missing = f
        .playbooks
        .save("Missing".into(), "nothing".into(), 1)
        .await
        .unwrap_err();
    assert_eq!(
        missing.to_string(),
        "invalid state: unknown portfolio proposal"
    );
    assert_eq!(f.playbooks.list().await.unwrap().len(), 5);
}

#[tokio::test]
async fn no_more_than_the_bounded_number_of_playbooks_is_saved() {
    let f = Fixture::new().await;
    for number in 0..MAX_SAVED_PLAYBOOKS {
        f.playbooks
            .save(format!("Playbook {number}"), PROPOSAL.into(), 1)
            .await
            .unwrap();
    }

    let error = f
        .playbooks
        .save("One more".into(), PROPOSAL.into(), 1)
        .await
        .unwrap_err();

    assert_eq!(
        error.to_string(),
        "invalid state: 64 playbooks are saved already; remove one first"
    );
}
