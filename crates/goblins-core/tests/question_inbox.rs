use goblins_core::{
    questions::{Answer, Question, QuestionInbox},
    state::StateStore,
};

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
    let answer = |value| inbox.answer(card.project_id.clone(), card.id.clone(), value);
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
