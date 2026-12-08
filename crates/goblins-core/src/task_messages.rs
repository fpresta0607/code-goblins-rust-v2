//! Durable coordination between the assigned CEO and the current task worker.
use crate::{
    bridge::BridgeScope,
    projects::{bounded_text, validate_id},
    state::{Result, StateError, StateStore},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

const PAGE: usize = 32;
const MAX_TEXT: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SendMessage {
    pub id: String,
    pub task_id: Option<String>,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListMessages {
    pub task_id: Option<String>,
    #[serde(default)]
    pub after: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AcknowledgeMessage {
    pub seq: i64,
}

#[derive(Serialize)]
pub(crate) struct TaskMessage {
    seq: i64,
    task_id: String,
    sender: String,
    id: String,
    text: String,
    created_at_ms: i64,
    acknowledged_at_ms: Option<i64>,
}

#[derive(Serialize)]
pub(crate) struct MessagePage {
    messages: Vec<TaskMessage>,
    next: i64,
    more: bool,
}

pub(crate) struct TaskMessages(StateStore);

impl TaskMessages {
    pub async fn open(store: StateStore) -> Result<Self> {
        store.call(|db, _| {
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS task_messages_v1 (
                    seq INTEGER PRIMARY KEY AUTOINCREMENT, task_id TEXT NOT NULL,
                    chat_id TEXT NOT NULL, request_id TEXT NOT NULL,
                    sender TEXT NOT NULL CHECK(sender IN ('ceo','worker')),
                    body TEXT NOT NULL, created_at_ms INTEGER NOT NULL,
                    UNIQUE(chat_id,request_id));
                CREATE INDEX IF NOT EXISTS task_messages_by_task_v1 ON task_messages_v1(task_id,seq);
                CREATE TABLE IF NOT EXISTS task_message_receipts_v1 (
                    seq INTEGER PRIMARY KEY REFERENCES task_messages_v1(seq),
                    acknowledged_by TEXT NOT NULL, acknowledged_at_ms INTEGER NOT NULL);",
            )?;
            Ok(())
        }).await?;
        Ok(Self(store))
    }

    pub async fn send(&self, scope: BridgeScope, request: SendMessage) -> Result<TaskMessage> {
        validate_id(&request.id).map_err(|error| invalid(&error.to_string()))?;
        bounded_text(&request.text, MAX_TEXT, false)
            .map_err(|error| invalid(&error.to_string()))?;
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let (role, task) = audience(&tx, &scope, request.task_id.as_deref())?;
                let task =
                    task.ok_or_else(|| invalid("the CEO must select a task for an instruction"))?;
                tx.execute(
                "INSERT INTO task_messages_v1(task_id,chat_id,request_id,sender,body,created_at_ms)
                 VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(chat_id,request_id) DO NOTHING",
                params![task, scope.chat_id, request.id, role, request.text, clock.now_ms()],
            )?;
                let message = tx.query_row(
                    &format!("{SELECT} AND m.chat_id=?1 AND m.request_id=?2"),
                    params![scope.chat_id, request.id],
                    read_message,
                )?;
                if message.task_id != task || message.text != request.text || message.sender != role
                {
                    return Err(invalid(
                        "message ID is already bound to a different request",
                    ));
                }
                tx.commit()?;
                Ok(message)
            })
            .await
    }

    pub async fn list(&self, scope: BridgeScope, request: ListMessages) -> Result<MessagePage> {
        if request.after < 0 {
            return Err(invalid("message cursor must be nonnegative"));
        }
        self.0
            .call(move |db, _| {
                let (_, task) = audience(db, &scope, request.task_id.as_deref())?;
                let mut query = db.prepare(&format!(
                    "{SELECT} AND m.seq>?1 AND (?2 IS NULL OR m.task_id=?2) ORDER BY m.seq LIMIT ?3"
                ))?;
                let mut messages = query
                    .query_map(params![request.after, task, PAGE as i64 + 1], read_message)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                let more = messages.len() > PAGE;
                messages.truncate(PAGE);
                let next = messages.last().map_or(request.after, |message| message.seq);
                Ok(MessagePage {
                    messages,
                    next,
                    more,
                })
            })
            .await
    }

    pub async fn acknowledge(&self, scope: BridgeScope, seq: i64) -> Result<TaskMessage> {
        if seq <= 0 {
            return Err(invalid("message sequence must be positive"));
        }
        self.0.call(move |db, clock| {
            let tx = db.transaction()?;
            let (role, task) = audience(&tx, &scope, None)?;
            let message = tx.query_row(
                &format!("{SELECT} AND m.seq=?1 AND m.sender<>?2 AND (?3 IS NULL OR m.task_id=?3)"),
                params![seq, role, task],
                read_message,
            ).optional()?.ok_or_else(|| invalid("message is outside the receiving role's task scope"))?;
            tx.execute(
                "INSERT INTO task_message_receipts_v1 VALUES (?1,?2,?3) ON CONFLICT(seq) DO NOTHING",
                params![seq, scope.chat_id, clock.now_ms()],
            )?;
            let acknowledged_at_ms = tx.query_row(
                "SELECT acknowledged_at_ms FROM task_message_receipts_v1 WHERE seq=?1",
                [seq],
                |row| row.get(0),
            )?;
            tx.commit()?;
            Ok(TaskMessage { acknowledged_at_ms: Some(acknowledged_at_ms), ..message })
        }).await
    }
}

const SELECT: &str =
    "SELECT m.seq,m.task_id,m.sender,m.request_id,m.body,m.created_at_ms,r.acknowledged_at_ms
    FROM task_messages_v1 m JOIN autonomous_tasks_v1 t ON t.id=m.task_id
    LEFT JOIN task_message_receipts_v1 r ON r.seq=m.seq
    LEFT JOIN project_archives_v1 a ON a.project_id=json_extract(t.stored,'$.record.project_id')
    WHERE a.project_id IS NULL";

fn read_message(row: &Row<'_>) -> rusqlite::Result<TaskMessage> {
    Ok(TaskMessage {
        seq: row.get(0)?,
        task_id: row.get(1)?,
        sender: row.get(2)?,
        id: row.get(3)?,
        text: row.get(4)?,
        created_at_ms: row.get(5)?,
        acknowledged_at_ms: row.get(6)?,
    })
}

fn audience(
    db: &Connection,
    scope: &BridgeScope,
    requested_task: Option<&str>,
) -> Result<(&'static str, Option<String>)> {
    if scope.read_only {
        return Err(invalid(
            "task messages require the assigned CEO or a writable task stage",
        ));
    }
    if let Some(task) = requested_task {
        validate_id(task).map_err(|error| invalid(&error.to_string()))?;
    }
    let ceo: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM portfolio_ceo_v1 WHERE singleton=1 AND project_id=?1 AND chat_id=?2)",
        params![scope.project_id, scope.chat_id],
        |row| row.get(0),
    )?;
    if ceo {
        if let Some(task) = requested_task {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM autonomous_tasks_v1 t
                   LEFT JOIN project_archives_v1 a ON a.project_id=json_extract(t.stored,'$.record.project_id')
                   WHERE t.id=?1 AND a.project_id IS NULL)",
                [task], |row| row.get(0),
            )?;
            if !exists {
                return Err(invalid("task does not exist"));
            }
        }
        return Ok(("ceo", requested_task.map(str::to_owned)));
    }
    // Derive the worker's task from its authenticated scope and current stage.
    // A caller-provided task ID only narrows access.
    let task = db.query_row(
        "SELECT t.id FROM autonomous_tasks_v1 t
         LEFT JOIN project_archives_v1 a ON a.project_id=json_extract(t.stored,'$.record.project_id')
         WHERE a.project_id IS NULL AND json_extract(t.stored,'$.record.worktree_project_id')=?1
           AND json_extract(t.stored,'$.record.steps[#-1].chat_id')=?2
           AND json_extract(t.stored,'$.record.steps[#-1].kind') IN ('implement','repair')",
        params![scope.project_id, scope.chat_id],
        |row| row.get::<_, String>(0),
    ).optional()?.filter(|id| requested_task.is_none_or(|requested| requested == id))
        .ok_or_else(|| invalid("task messages are outside this chat's current role"))?;
    Ok(("worker", Some(task)))
}

fn invalid(reason: &str) -> StateError {
    StateError::InvalidInput(reason.into())
}
