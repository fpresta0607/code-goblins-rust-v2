//! Owner questions are immutable once created. Answers do not grant tool permissions.
use crate::{
    decided_by::{self, Client, Decision},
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
        "ALTER TABLE owner_questions ADD COLUMN chat_id TEXT;",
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
pub struct Card {
    #[serde(flatten)]
    pub question: Question,
    pub answer: Option<Answer>,
    pub created_at_ms: i64,
    pub answered_at_ms: Option<i64>,
    pub decided_by: Option<Client>,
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

pub(crate) fn ask_in(db: &Connection, question: &Question, now: i64) -> Result<bool> {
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
    Ok(inserted == 1)
}

pub(crate) fn answer_in(
    db: &Connection,
    project: &str,
    id: &str,
    answer: &Answer,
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
    if let Some(prior) = prior {
        if prior != encoded {
            return Err(invalid("another decision was already recorded"));
        }
        return Ok(false);
    }
    db.execute("UPDATE owner_questions SET answer=?3,answered_at_ms=?4 WHERE project_id=?1 AND id=?2 AND answer IS NULL",
        params![project,id,encoded,now])?;
    Ok(true)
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
        chat_id: Option<String>,
        also: F,
    ) -> Result<()>
    where
        F: FnOnce(&Connection, bool) -> Result<()> + Send + 'static,
    {
        validate(&question)?;
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let is_new = ask_in(&tx, &question, clock.now_ms())?;
                if let Some(chat_id) = chat_id {
                    tx.execute(
                        "UPDATE owner_questions SET chat_id=?3 WHERE project_id=?1 AND id=?2 AND chat_id IS NULL",
                        params![question.project_id, question.id, chat_id],
                    )?;
                }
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
                crate::away::require_readable(&tx)?;
                if matches!(client, Client::Phone { .. }) {
                    let is_bridge_id = id.strip_prefix("agent-").is_some_and(|hash| {
                        hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                    });
                    let is_forbidden: bool = tx.query_row(
                        "SELECT EXISTS(
                            SELECT 1 FROM owner_questions q LEFT JOIN harness_chats c ON c.id=q.chat_id
                            WHERE q.project_id=?1 AND q.id=?2 AND (q.chat_id IS NOT NULL OR ?3)
                            AND COALESCE(json_extract(c.stored,'$.spec.options.sandbox.mode'),'')
                                NOT IN ('project_write','project_readonly')
                        )",
                        params![project, id, is_bridge_id],
                        |row| row.get(0),
                    )?;
                    if is_forbidden {
                        return Err(StateError::Forbidden(
                            "a phone can only answer a goblin in a sandboxed chat".into(),
                        ));
                    }
                }
                if answer_in(&tx, &project, &id, &answer, clock.now_ms())? {
                    decided_by::record(
                        &tx,
                        Decision::Question,
                        &[&project, &id],
                        &client,
                        clock.now_ms(),
                    )?;
                    crate::away::record_act(
                        &tx,
                        &crate::away::Act::AnsweredQuestion {
                            project_id: project.clone(),
                            question_id: id.clone(),
                        },
                        clock.now_ms(),
                    )?;
                }
                let decided = decided_by::read(&tx, Decision::Question, &[&project, &id])?;
                tx.commit()?;
                Ok(decided)
            })
            .await
    }

    pub async fn decision(&self, project: String, id: String) -> Result<Option<Answer>> {
        self.0
            .call(move |db, _| {
                let answer: Option<String> = db
                    .query_row(
                        "SELECT answer FROM owner_questions WHERE project_id=?1 AND id=?2",
                        params![project, id],
                        |r| r.get(0),
                    )
                    .optional()?
                    .ok_or_else(|| invalid("unknown project question"))?;
                Ok(answer.as_deref().map(serde_json::from_str).transpose()?)
            })
            .await
    }

    pub async fn cards(&self) -> Result<Vec<Card>> {
        self.0.call(|db, _| {
            let routed_to_ceo = crate::away::silenced_items(
                db,
                &[crate::away::RoutedKind::Question, crate::away::RoutedKind::Held],
            )?;
            let mut stmt = db.prepare("SELECT question,answer,created_at_ms,answered_at_ms FROM owner_questions ORDER BY (answer IS NOT NULL),created_at_ms DESC,project_id,id")?;
            let mut rows = stmt.query([])?;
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
                cards.push(Card { question,
                    answer: answer.as_deref().map(serde_json::from_str).transpose()?,
                    created_at_ms: row.get(2)?, answered_at_ms: row.get(3)?, decided_by });
            }
            Ok(cards)
        }).await
    }
}
