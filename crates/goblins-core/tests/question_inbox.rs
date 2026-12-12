use goblins_core::{
    questions::{Annotation, Answer, Question, QuestionInbox},
    state::StateStore,
};

#[tokio::test]
async fn an_unattributed_bridge_question_needs_a_desktop_answer() {
    use goblins_core::decided_by::Client;

    let dir = tempfile::tempdir().unwrap();
    let inbox = QuestionInbox::open(StateStore::open(dir.path().join("store.db")).unwrap())
        .await
        .unwrap();
    let id = format!("agent-{}", "a".repeat(64));
    inbox
        .ask(Question {
            id: id.clone(),
            project_id: "one".into(),
            prompt: "Ship it?".into(),
            choices: vec![],
            recommended: None,
        })
        .await
        .unwrap();

    let phone = inbox
        .answer(
            "one".into(),
            id.clone(),
            Answer::Skip,
            Client::Phone {
                device_id: "phone".into(),
            },
        )
        .await;
    let desktop = inbox
        .answer(
            "one".into(),
            id,
            Answer::Custom {
                text: "Wait".into(),
            },
            Client::Desktop,
        )
        .await;

    assert!(phone.is_err());
    assert!(desktop.is_ok());
}

#[tokio::test]
async fn decisions_are_scoped_immutable_and_recoverable() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let inbox = QuestionInbox::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    let card = Question {
        id: "confirm".into(),
        project_id: "one".into(),
        prompt: "Which task first?".into(),
        choices: vec!["Tests".into()],
        recommended: Some(0),
    };
    inbox.ask(card.clone()).await.unwrap();
    inbox.ask(card.clone()).await.unwrap();
    let other = Question {
        project_id: "two".into(),
        ..card.clone()
    };
    inbox.ask(other).await.unwrap();
    assert!(
        inbox
            .ask(Question {
                prompt: "Different prompt".into(),
                ..card.clone()
            })
            .await
            .is_err()
    );
    let answer = |value| {
        inbox.answer(
            card.project_id.clone(),
            card.id.clone(),
            value,
            goblins_core::decided_by::Client::Desktop,
        )
    };
    assert!(answer(Answer::Choice { index: 1 }).await.is_err());
    let (a, b) = tokio::join!(answer(Answer::Choice { index: 0 }), answer(Answer::Skip));
    assert_ne!(a.is_ok(), b.is_ok());
    let winner = if a.is_ok() {
        Answer::Choice { index: 0 }
    } else {
        Answer::Skip
    };
    answer(winner.clone()).await.unwrap();
    drop(inbox);
    let reopened = QuestionInbox::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    let cards = reopened.cards().await.unwrap();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].question.project_id, "two");
    assert_eq!(cards[0].answer, None);
    assert_eq!(cards[1].answer, Some(winner));
}

#[tokio::test]
async fn annotated_decisions_are_atomic_and_recoverable() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("store.db");
    let inbox = QuestionInbox::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    inbox
        .ask(Question {
            id: "design".into(),
            project_id: "one".into(),
            prompt: "Review the graph.".into(),
            choices: vec!["Proceed".into()],
            recommended: Some(0),
        })
        .await
        .unwrap();
    let annotation = Annotation {
        target: "part:1:node:redis".into(),
        label: "Redis".into(),
        note: "Keep this optional.".into(),
    };
    let answer = Answer::Annotated {
        decision: Box::new(Answer::Choice { index: 0 }),
        annotations: vec![annotation.clone()],
    };
    let invalid = Answer::Annotated {
        decision: Box::new(Answer::Choice { index: 1 }),
        annotations: vec![annotation.clone()],
    };
    assert!(
        inbox
            .answer(
                "one".into(),
                "design".into(),
                invalid,
                goblins_core::decided_by::Client::Desktop
            )
            .await
            .is_err()
    );
    let nested = Answer::Annotated {
        decision: Box::new(answer.clone()),
        annotations: vec![annotation],
    };
    assert!(
        inbox
            .answer(
                "one".into(),
                "design".into(),
                nested,
                goblins_core::decided_by::Client::Desktop
            )
            .await
            .is_err()
    );
    assert!(
        inbox
            .decision("one".into(), "design".into())
            .await
            .unwrap()
            .is_none()
    );
    inbox
        .answer(
            "one".into(),
            "design".into(),
            answer.clone(),
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    inbox
        .answer(
            "one".into(),
            "design".into(),
            answer.clone(),
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    assert!(
        inbox
            .answer(
                "one".into(),
                "design".into(),
                Answer::Skip,
                goblins_core::decided_by::Client::Desktop
            )
            .await
            .is_err()
    );
    assert!(
        inbox
            .answer(
                "two".into(),
                "design".into(),
                answer.clone(),
                goblins_core::decided_by::Client::Desktop
            )
            .await
            .is_err()
    );
    drop(inbox);
    let reopened = QuestionInbox::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    assert_eq!(
        reopened
            .decision("one".into(), "design".into())
            .await
            .unwrap(),
        Some(answer)
    );
}
