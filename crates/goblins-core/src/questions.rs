//! Owner questions are immutable once created. Answers do not grant tool permissions.
use crate::{
    decided_by::{self, Client, Decision},
    harness::{ChatService, TurnRequest},
    state::{Result, Schema, StateError, StateStore},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: Schema = Schema {
    module: "questions",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS owner_questions (
                project_id TEXT NOT NULL, id TEXT NOT NULL, question TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL, answer TEXT, answered_at_ms INTEGER,
                PRIMARY KEY(project_id,id), CHECK ((answer IS NULL) = (answered_at_ms IS NULL))
            );",
        "CREATE INDEX IF NOT EXISTS owner_questions_open_v1
            ON owner_questions(project_id,id) WHERE answer IS NULL;",
        "CREATE INDEX IF NOT EXISTS owner_questions_order_v1
            ON owner_questions((answer IS NOT NULL),created_at_ms DESC,project_id,id);",
        "CREATE TABLE IF NOT EXISTS question_sessions_v1(
            project_id TEXT NOT NULL, question_id TEXT NOT NULL,
            chat_id TEXT NOT NULL, request_id TEXT NOT NULL, attachments TEXT,
            PRIMARY KEY(project_id,question_id));
         CREATE TABLE IF NOT EXISTS question_corrections_v1(
            project_id TEXT NOT NULL, question_id TEXT NOT NULL,
            revision INTEGER NOT NULL, text TEXT NOT NULL, client TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL, PRIMARY KEY(project_id,question_id,revision));",
    ],
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: String,
    pub project_id: String,
    pub prompt: String,
    pub choices: Vec<String>,
    pub recommended: Option<usize>,
}

/// Feedback targets a component in the immutable question, not live DOM or source files.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    pub target: String,
    pub label: String,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    Choice {
        index: usize,
    },
    Custom {
        text: String,
    },
    Skip,
    Annotated {
        decision: Box<Answer>,
        annotations: Vec<Annotation>,
    },
}

#[derive(Debug, Serialize)]
pub struct Correction {
    pub revision: u32,
    pub text: String,
    pub decided_by: Client,
    pub created_at_ms: i64,
}

#[derive(Debug, Serialize)]
pub struct Card {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    pub can_attach: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub corrections: Vec<Correction>,
    #[serde(flatten)]
    pub question: Question,
    pub answer: Option<Answer>,
    pub created_at_ms: i64,
    pub answered_at_ms: Option<i64>,
    pub decided_by: Option<Client>,
}

pub(crate) struct DecisionDetails {
    pub answer: Option<Answer>,
    pub latest_correction: Option<(u32, String)>,
    pub has_attachments: bool,
}

pub struct QuestionInbox(StateStore);

fn invalid(message: &str) -> StateError {
    StateError::InvalidInput(message.into())
}

fn valid_text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.len() <= limit
}

pub(crate) fn validate(question: &Question) -> Result<()> {
    if !valid_text(&question.id, 96)
        || !question
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        || !valid_text(&question.project_id, 96)
        || !valid_text(&question.prompt, 8192)
        || question.choices.len() > 12
        || question.choices.iter().any(|c| !valid_text(c, 1024))
        || question
            .recommended
            .is_some_and(|index| index >= question.choices.len())
    {
        return Err(invalid(
            "invalid question ID, prompt, choices or recommendation",
        ));
    }
    Ok(())
}

pub(crate) fn ask_in(
    db: &Connection,
    question: &Question,
    session: Option<(&str, &str)>,
    now: i64,
) -> Result<bool> {
    let body = serde_json::to_string(question)?;
    let inserted = db.execute("INSERT INTO owner_questions(project_id,id,question,created_at_ms) VALUES(?1,?2,?3,?4) ON CONFLICT(project_id,id) DO NOTHING",
        params![question.project_id, question.id, body, now])?;
    let stored: String = db.query_row(
        "SELECT question FROM owner_questions WHERE project_id=?1 AND id=?2",
        params![question.project_id, question.id],
        |r| r.get(0),
    )?;
    if body != stored {
        return Err(invalid(
            "question ID already identifies a different request",
        ));
    }
    if let Some((chat, request)) = session {
        db.execute("INSERT OR IGNORE INTO question_sessions_v1(project_id,question_id,chat_id,request_id) VALUES(?1,?2,?3,?4)",
            params![question.project_id, question.id, chat, request])?;
    }
    Ok(inserted == 1)
}

pub(crate) fn answer_in(
    db: &Connection,
    project: &str,
    id: &str,
    answer: &Answer,
    now: i64,
) -> Result<bool> {
    record_answer(db, project, id, answer, &[], now)
}

fn record_answer(
    db: &Connection,
    project: &str,
    id: &str,
    answer: &Answer,
    attachments: &[String],
    now: i64,
) -> Result<bool> {
    let (question, prior): (String, Option<String>) = db
        .query_row(
            "SELECT question,answer FROM owner_questions WHERE project_id=?1 AND id=?2",
            params![project, id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| invalid("unknown project question"))?;
    let question: Question = serde_json::from_str(&question)?;
    let decision = match answer {
        Answer::Annotated {
            decision,
            annotations,
        } => {
            if matches!(decision.as_ref(), Answer::Annotated { .. })
                || annotations.is_empty()
                || annotations.len() > 16
                || annotations.iter().any(|annotation| {
                    !valid_text(&annotation.target, 96)
                        || !annotation
                            .target
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b":-_".contains(&b))
                        || !valid_text(&annotation.label, 1024)
                        || !valid_text(&annotation.note, 2048)
                })
            {
                return Err(invalid("invalid decision annotations"));
            }
            decision.as_ref()
        }
        plain => plain,
    };
    match decision {
        Answer::Choice { index } if *index >= question.choices.len() => {
            return Err(invalid("unknown choice"));
        }
        Answer::Custom { text } if !valid_text(text, 8192) => {
            return Err(invalid("custom answer must contain 1 to 8192 bytes"));
        }
        _ => {}
    }
    let encoded = serde_json::to_string(answer)?;
    let files = (!attachments.is_empty())
        .then(|| serde_json::to_string(attachments))
        .transpose()?;
    if let Some(prior) = prior {
        let stored: Option<String> = db.query_row(
            "SELECT attachments FROM question_sessions_v1 WHERE project_id=?1 AND question_id=?2",
            params![project,id], |row| row.get(0)
        ).optional()?.flatten();
        if prior != encoded || files != stored {
            return Err(invalid("another decision was already recorded"));
        }
        return Ok(false);
    }
    if let Some(files) = files {
        db.execute(
            "UPDATE question_sessions_v1 SET attachments=?3 WHERE project_id=?1 AND question_id=?2",
            params![project, id, files],
        )?;
        db.execute(
            "UPDATE ceo_wake_questions_v1 SET is_settled=1 WHERE project_id=?1 AND question_id=?2",
            params![project, id],
        )?;
    }
    db.execute("UPDATE owner_questions SET answer=?3,answered_at_ms=?4 WHERE project_id=?1 AND id=?2 AND answer IS NULL",
        params![project,id,encoded,now])?;
    Ok(true)
}

fn require_phone_access(db: &Connection, project: &str, id: &str, client: &Client) -> Result<()> {
    if matches!(client, Client::Phone { .. }) && !db.query_row(
        "SELECT EXISTS(SELECT 1 FROM question_sessions_v1 s JOIN sandboxed_chats_v1 c ON c.id=s.chat_id
            WHERE s.project_id=?1 AND s.question_id=?2)",
        params![project,id],
        |row| row.get::<_,bool>(0),
    )? {
        return Err(StateError::Forbidden(
            "a phone can only answer a goblin in a sandboxed chat".into(),
        ));
    }
    Ok(())
}

fn decide(
    db: &Connection,
    project: &str,
    id: &str,
    answer: &Answer,
    attachments: &[String],
    client: &Client,
    now: i64,
) -> Result<Option<Client>> {
    crate::away::require_readable(db)?;
    require_phone_access(db, project, id, client)?;
    if record_answer(db, project, id, answer, attachments, now)? {
        decided_by::record(db, Decision::Question, &[project, id], client, now)?;
        crate::away::record_act(
            db,
            &crate::away::Act::AnsweredQuestion {
                project_id: project.to_owned(),
                question_id: id.to_owned(),
            },
            now,
        )?;
    }
    decided_by::read(db, Decision::Question, &[project, id])
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Response {
    Plain(Answer),
    Attached {
        answer: Answer,
        attachments: Vec<String>,
    },
    Correct {
        expected_revision: u32,
        correction: String,
    },
}

impl QuestionInbox {
    pub async fn open(store: StateStore) -> Result<Self> {
        Ok(Self(store))
    }

    pub async fn ask(&self, question: Question) -> Result<()> {
        self.ask_and(question, None, |_, _| Ok(())).await
    }

    pub(crate) async fn ask_and<F>(
        &self,
        question: Question,
        session: Option<(String, String)>,
        also: F,
    ) -> Result<()>
    where
        F: FnOnce(&Connection, bool) -> Result<()> + Send + 'static,
    {
        validate(&question)?;
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let is_new = ask_in(
                    &tx,
                    &question,
                    session
                        .as_ref()
                        .map(|(chat, request)| (chat.as_str(), request.as_str())),
                    clock.now_ms(),
                )?;
                also(&tx, is_new)?;
                tx.commit()?;
                Ok(())
            })
            .await
    }

    pub async fn answer(
        &self,
        project: String,
        id: String,
        answer: Answer,
        client: Client,
    ) -> Result<Option<Client>> {
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let decided = decide(&tx, &project, &id, &answer, &[], &client, clock.now_ms())?;
                tx.commit()?;
                Ok(decided)
            })
            .await
    }

    pub async fn respond(
        &self,
        chats: &ChatService,
        project: String,
        id: String,
        response: Response,
        client: Client,
    ) -> anyhow::Result<Option<Client>> {
        let (text, attachments, previous) = match response {
            Response::Plain(answer) => return Ok(self.answer(project, id, answer, client).await?),
            Response::Attached {
                answer: Answer::Custom { text },
                attachments,
            } if client == Client::Desktop && !attachments.is_empty() => (text, attachments, None),
            Response::Attached { .. } => {
                return Err(invalid("attach files to a written desktop answer").into());
            }
            Response::Correct {
                expected_revision,
                correction,
            } => {
                if expected_revision == 0
                    || expected_revision == u32::MAX
                    || !valid_text(&correction, 8192)
                {
                    return Err(invalid(
                        "a correction needs the answer revision and 1 to 8192 bytes",
                    )
                    .into());
                }
                (correction, Vec::new(), Some(expected_revision))
            }
        };
        let key = (project.clone(), id.clone());
        let author = client.clone();
        let (chat,request): (String,String) = self.0.call(move |db,_| {
            require_phone_access(db,&key.0,&key.1,&author)?;
            db.query_row(
                "SELECT chat_id,request_id FROM question_sessions_v1 WHERE project_id=?1 AND question_id=?2",
                params![key.0,key.1],
                |row| Ok((row.get(0)?,row.get(1)?))
            ).optional()?.ok_or_else(||invalid("this question has no asking conversation"))
        }).await?;
        let revision = previous.unwrap_or(0) + 1;
        let action = if previous.is_none() {
            "Answer"
        } else {
            "Correction"
        };
        let message = TurnRequest {
            id: format!("answer-{id}-{revision}"),
            text: format!("{action} to your question {request}: {text}"),
        };
        let files = attachments.clone();
        let now = self.0.now_ms();
        let (_, author) = chats
            .enqueue_message(&chat, message, attachments, move |db| {
                let Some(expected) = previous else {
                    return decide(
                        db,
                        &project,
                        &id,
                        &Answer::Custom { text },
                        &files,
                        &client,
                        now,
                    );
                };
                crate::away::require_readable(db)?;
                require_phone_access(db, &project, &id, &client)?;
                let latest: Option<u32> = db
                    .query_row(
                        "SELECT COALESCE((SELECT MAX(revision) FROM question_corrections_v1
                 WHERE project_id=?1 AND question_id=?2),1)
                 FROM owner_questions WHERE project_id=?1 AND id=?2 AND answer IS NOT NULL",
                        params![project, id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if latest == Some(expected) {
                    db.execute(
                        "INSERT INTO question_corrections_v1 VALUES(?1,?2,?3,?4,?5,?6)",
                        params![
                            project,
                            id,
                            revision,
                            text,
                            serde_json::to_string(&client)?,
                            now
                        ],
                    )?;
                    return Ok(Some(client));
                }
                let author: String = db
                    .query_row(
                        "SELECT client FROM question_corrections_v1
                 WHERE project_id=?1 AND question_id=?2 AND revision=?3 AND text=?4",
                        params![project, id, revision, text],
                        |row| row.get(0),
                    )
                    .optional()?
                    .ok_or_else(|| StateError::Conflict("the answer changed".into()))?;
                Ok(Some(serde_json::from_str(&author)?))
            })
            .await?;
        Ok(author)
    }

    pub async fn decision(&self, project: String, id: String) -> Result<Option<Answer>> {
        Ok(self.decision_details(project, id).await?.answer)
    }

    pub(crate) async fn decision_details(
        &self,
        project: String,
        id: String,
    ) -> Result<DecisionDetails> {
        self.0
            .call(move |db, _| {
                let (answer, has_attachments, revision, text) = db
                    .query_row(
                        "SELECT q.answer, s.attachments IS NOT NULL, c.revision, c.text
                         FROM owner_questions q
                         LEFT JOIN question_sessions_v1 s ON s.project_id=q.project_id AND s.question_id=q.id
                         LEFT JOIN question_corrections_v1 c ON c.project_id=q.project_id AND c.question_id=q.id
                         WHERE q.project_id=?1 AND q.id=?2 ORDER BY c.revision DESC LIMIT 1",
                        params![project, id],
                        |row| {
                            Ok((
                                row.get::<_, Option<String>>(0)?,
                                row.get(1)?,
                                row.get::<_, Option<u32>>(2)?,
                                row.get::<_, Option<String>>(3)?,
                            ))
                        },
                    )
                    .optional()?
                    .ok_or_else(|| invalid("unknown project question"))?;
                Ok(DecisionDetails {
                    answer: answer.as_deref().map(serde_json::from_str).transpose()?,
                    latest_correction: revision.zip(text),
                    has_attachments,
                })
            })
            .await
    }

    pub async fn cards(&self) -> Result<Vec<Card>> {
        self.cards_for(&Client::Desktop).await
    }

    pub async fn cards_for(&self, client: &Client) -> Result<Vec<Card>> {
        let is_phone = matches!(client, Client::Phone { .. });
        self.0.call(move |db, _| {
            let routed_to_ceo = crate::away::silenced_items(
                db,
                &[crate::away::RoutedKind::Question, crate::away::RoutedKind::Held],
            )?;
            let mut stmt = db.prepare("SELECT q.question,q.answer,q.created_at_ms,q.answered_at_ms,s.chat_id
                FROM owner_questions q LEFT JOIN question_sessions_v1 s ON s.project_id=q.project_id AND s.question_id=q.id
                WHERE NOT ?1 OR s.chat_id IN (SELECT id FROM sandboxed_chats_v1)
                ORDER BY (q.answer IS NOT NULL),q.created_at_ms DESC,q.project_id,q.id")?;
            let mut changes = db.prepare("SELECT revision,text,client,created_at_ms FROM question_corrections_v1 WHERE project_id=?1 AND question_id=?2 ORDER BY revision")?;
            let mut rows = stmt.query([is_phone])?;
            let mut cards = Vec::new();
            while let Some(row) = rows.next()? {
                let body: String = row.get(0)?;
                let answer: Option<String> = row.get(1)?;
                let question: Question = serde_json::from_str(&body)?;
                if routed_to_ceo.contains(&(question.project_id.clone(), question.id.clone())) {
                    continue;
                }
                let decided_by = decided_by::read(
                    db,
                    Decision::Question,
                    &[&question.project_id, &question.id],
                )?;
                let mut history = changes.query(params![question.project_id,question.id])?;
                let mut corrections = Vec::new();
                while let Some(change) = history.next()? {
                    corrections.push(Correction {revision:change.get(0)?,text:change.get(1)?,decided_by:serde_json::from_str(&change.get::<_, String>(2)?)?,created_at_ms:change.get(3)?});
                }
                let chat_id: Option<String> = row.get(4)?;
                cards.push(Card { question, can_attach: chat_id.is_some(), chat_id, corrections,
                    answer: answer.as_deref().map(serde_json::from_str).transpose()?,
                    created_at_ms: row.get(2)?, answered_at_ms: row.get(3)?, decided_by });
            }
            Ok(cards)
        }).await
    }
}
