//! Durable compose queue; never sends input to an arbitrary live PTY.
use super::{ChatService, digest, load_chat, load_takeovers, load_turns, validate_id};
use crate::{
    harness::{
        HarnessError, HarnessKind, MAX_PROMPT, MessageQueueState, QueueAction, QueuedMessage,
        Result, TurnRequest, TurnState,
    },
    state::{StateError, StateStore, now_ms},
};
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};

const ADVERTISED_EVENTS: usize = 16;
const ADVERTISED_TURNS: usize = 8;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct StoredMessage {
    pub(super) record: QueuedMessage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) owner_report: Option<String>,
    original_digest: String,
    ordinal: i64,
    explicit_resume: bool,
}

pub(super) fn message_digest(request: &TurnRequest, attachments: &[String]) -> Result<String> {
    if attachments.is_empty() {
        digest(request)
    } else {
        digest(&(request, attachments))
    }
}

pub(super) fn validate_message(request: &TurnRequest, attachments: &[String]) -> Result<()> {
    validate_id(&request.id)?;
    crate::attachments::check_message_files(attachments)
        .map_err(|refused| HarnessError::Invalid(refused.to_string()))?;
    if request.text.trim().is_empty()
        || request.text.len() > MAX_PROMPT
        || request.text.contains('\0')
    {
        return Err(HarnessError::Invalid(
            "message must contain 1–256 KiB of text without NUL".into(),
        ));
    }
    Ok(())
}

pub(super) async fn load_queue(store: &StateStore, chat: &str) -> Result<Vec<StoredMessage>> {
    load_messages(store, chat, false).await
}

pub(super) async fn load_pending(store: &StateStore, chat: &str) -> Result<Vec<StoredMessage>> {
    load_messages(store, chat, true).await
}

async fn load_messages(
    store: &StateStore,
    chat: &str,
    pending_only: bool,
) -> Result<Vec<StoredMessage>> {
    let chat = chat.to_owned();
    let mut items: Vec<StoredMessage> = store
        .call(move |db, _| {
            let mut statement = db.prepare(if pending_only {
                "SELECT stored FROM harness_message_queue_v1 WHERE chat_id=?1 AND json_extract(stored,'$.record.state')='pending' ORDER BY ordinal"
            } else {
                "SELECT stored FROM harness_message_queue_v1 WHERE chat_id=?1 ORDER BY ordinal"
            })?;
            let encoded = statement
                .query_map([chat], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            encoded
                .into_iter()
                .map(|value| serde_json::from_str(&value).map_err(Into::into))
                .collect()
        })
        .await?;
    items.sort_by(|a, b| {
        b.record
            .priority
            .cmp(&a.record.priority)
            .then(a.ordinal.cmp(&b.ordinal))
    });
    Ok(items)
}

fn replace(
    db: &rusqlite::Connection,
    chat: &str,
    message: &StoredMessage,
    revision: i64,
) -> crate::state::Result<()> {
    let changed = db.execute(
        "UPDATE harness_message_queue_v1 SET stored=?3 WHERE chat_id=?1 AND id=?2 AND json_extract(stored,'$.record.revision')=?4 AND json_extract(stored,'$.record.state')='pending'",
        params![chat, message.record.id, serde_json::to_string(message)?, revision],
    )?;
    if changed != 1 {
        return Err(StateError::InvalidInput(
            "queued message changed or was dispatched".into(),
        ));
    }
    Ok(())
}

/// This transition and the new turn insertion share the same transaction.
/// A crash cannot leave a message both pending and already admitted.
pub(super) fn mark_dispatched(
    tx: &Transaction<'_>,
    chat: &str,
    mut message: StoredMessage,
    now: i64,
) -> crate::state::Result<()> {
    let revision = message.record.revision;
    message.record.revision += 1;
    message.record.state = MessageQueueState::Dispatched;
    message.record.updated_at_ms = now;
    message.record.blocked_reason = None;
    replace(tx, chat, &message, revision)
}

impl ChatService {
    pub async fn takes_pictures(&self, chat: &str) -> Result<Option<bool>> {
        let stored = load_chat(&self.store, chat)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat.into()))?;
        if stored.spec.kind != HarnessKind::Acp {
            return Ok(None);
        }
        let turns = load_turns(&self.store, chat).await?;
        for turn in turns.iter().rev().take(ADVERTISED_TURNS) {
            let advertised = self
                .events(chat, &turn.record.id, 0, ADVERTISED_EVENTS)
                .await?
                .into_iter()
                .find(|event| event.kind == "acp_capabilities");
            if let Some(event) = advertised {
                return Ok(event.data["prompt_image"].as_bool());
            }
        }
        Ok(None)
    }

    pub async fn enqueue(&self, chat: &str, request: TurnRequest) -> Result<QueuedMessage> {
        self.enqueue_guarded(chat, request, |_| Ok(())).await
    }

    pub async fn enqueue_with_attachments(
        &self,
        chat: &str,
        request: TurnRequest,
        attachments: Vec<String>,
    ) -> Result<QueuedMessage> {
        self.enqueue_message(chat, request, attachments, None, |_| Ok(()))
            .await
            .map(|(message, ())| message)
    }

    pub(crate) async fn enqueue_guarded<F>(
        &self,
        chat: &str,
        request: TurnRequest,
        guard: F,
    ) -> Result<QueuedMessage>
    where
        F: FnOnce(&rusqlite::Connection) -> crate::state::Result<()> + Send + 'static,
    {
        self.enqueue_message(chat, request, Vec::new(), None, guard)
            .await
            .map(|(message, ())| message)
    }

    pub(crate) async fn enqueue_message<F, T>(
        &self,
        chat: &str,
        request: TurnRequest,
        attachments: Vec<String>,
        owner_report: Option<String>,
        guard: F,
    ) -> Result<(QueuedMessage, T)>
    where
        F: FnOnce(&rusqlite::Connection) -> crate::state::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        validate_message(&request, &attachments)?;
        let original_digest = message_digest(&request, &attachments)?;
        let _guard = self.operations.lock().await;
        self.sessions.ensure_accepting()?;
        let stored_chat = load_chat(&self.store, chat)
            .await?
            .ok_or_else(|| HarnessError::NotFound(chat.into()))?;
        let messages = load_queue(&self.store, chat).await?;
        if let Some(previous) = messages.iter().find(|m| m.record.id == request.id) {
            if previous.original_digest != original_digest {
                return Err(HarnessError::Conflict(
                    "queue ID already describes another message".into(),
                ));
            }
            let result = self
                .store
                .call(move |db, _| {
                    let tx = db.transaction()?;
                    let result = guard(&tx)?;
                    tx.commit()?;
                    Ok(result)
                })
                .await?;
            return Ok((previous.record.clone(), result));
        }
        let turns = load_turns(&self.store, chat).await?;
        if turns.iter().any(|t| t.record.id == request.id) {
            return Err(HarnessError::Conflict(
                "message ID already belongs to a turn".into(),
            ));
        }
        let pending = messages
            .iter()
            .filter(|m| m.record.state == MessageQueueState::Pending)
            .count();
        if pending >= 64 || messages.len() >= 1000 || turns.len() + pending >= 1000 {
            return Err(HarnessError::Invalid(
                "conversation queue capacity reached".into(),
            ));
        }
        let project = match attachments.is_empty() {
            true => None,
            false => Some(
                self.projects
                    .owner_of(&stored_chat.spec.cwd)
                    .await?
                    .ok_or_else(|| {
                        HarnessError::Invalid(
                            "this conversation's folder belongs to no registered project, so it takes no files"
                                .into(),
                        )
                    })?,
            ),
        };
        let now = now_ms();
        let message = StoredMessage {
            owner_report,
            record: QueuedMessage {
                id: request.id,
                text: request.text,
                state: MessageQueueState::Pending,
                revision: 1,
                priority: 0,
                created_at_ms: now,
                updated_at_ms: now,
                blocked_reason: None,
                attachments,
            },
            original_digest,
            ordinal: messages.iter().map(|m| m.ordinal).max().unwrap_or(-1) + 1,
            explicit_resume: false,
        };
        let chat = chat.to_owned();
        let saved = message.clone();
        let result = self.store
            .call(move |db, _| {
                let tx = db.transaction()?;
                let result = guard(&tx)?;
                if let Some(project) = &project {
                    crate::attachments::use_in(
                        &tx,
                        project,
                        &chat,
                        &saved.record.id,
                        &saved.record.attachments,
                    )?;
                }
                tx.execute(
                    "INSERT INTO harness_message_queue_v1(chat_id,id,ordinal,stored) VALUES(?1,?2,?3,?4)",
                    params![chat, saved.record.id, saved.ordinal, serde_json::to_string(&saved)?],
                )?;
                tx.commit()?;
                Ok(result)
            })
            .await?;
        Ok((message.record, result))
    }

    /// Edit/cancel/promote only pending messages, using a compare-and-set revision.
    /// SendNext prioritizes a message; it does not interrupt a running process.
    pub async fn queue_action(
        &self,
        chat: &str,
        id: &str,
        action: QueueAction,
    ) -> Result<QueuedMessage> {
        let _guard = self.operations.lock().await;
        let messages = load_queue(&self.store, chat).await?;
        let mut item = messages
            .iter()
            .find(|m| m.record.id == id)
            .cloned()
            .ok_or_else(|| HarnessError::NotFound(id.into()))?;
        let revision = match &action {
            QueueAction::Edit {
                expected_revision, ..
            }
            | QueueAction::Cancel { expected_revision }
            | QueueAction::SendNext { expected_revision } => *expected_revision,
        };
        if matches!(&action, QueueAction::Cancel { .. })
            && item.record.state == MessageQueueState::Cancelled
        {
            return Ok(item.record);
        }
        if item.record.revision != revision || item.record.state != MessageQueueState::Pending {
            return Err(HarnessError::Conflict(
                "message changed or was already dispatched; refresh before editing".into(),
            ));
        }
        match action {
            QueueAction::Edit { text, .. } => {
                validate_message(
                    &TurnRequest {
                        id: id.into(),
                        text: text.clone(),
                    },
                    &item.record.attachments,
                )?;
                item.record.text = text;
            }
            QueueAction::Cancel { .. } => item.record.state = MessageQueueState::Cancelled,
            QueueAction::SendNext { .. } => {
                item.record.priority = messages
                    .iter()
                    .filter(|m| m.record.state == MessageQueueState::Pending)
                    .map(|m| m.record.priority)
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or_else(|| HarnessError::Invalid("queue priority exhausted".into()))?;
                let turns = load_turns(&self.store, chat).await?;
                let takeovers = load_takeovers(&self.store, chat).await?;
                // Priority selected while running is not permission to
                // automatically resume after a future failure or cancellation.
                item.explicit_resume = turns
                    .iter()
                    .chain(&takeovers)
                    .all(|turn| turn.record.state.is_terminal());
            }
        }
        item.record.revision += 1;
        item.record.updated_at_ms = now_ms();
        item.record.blocked_reason = None;
        let chat = chat.to_owned();
        let saved = item.clone();
        self.store
            .call(move |db, _| {
                let tx = db.transaction()?;
                replace(&tx, &chat, &saved, revision)?;
                if saved.record.state == MessageQueueState::Cancelled {
                    crate::attachments::release_in(&tx, &chat, &saved.record.id)?;
                }
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(item.record)
    }

    // Caller holds the same operations lock as ordinary turn admission.
    pub(super) async fn advance_queue(&self, chat: &str) -> Result<()> {
        let Some(mut item) = load_pending(&self.store, chat)
            .await?
            .into_iter()
            .find(|m| m.record.state == MessageQueueState::Pending)
        else {
            return Ok(());
        };
        let turns = load_turns(&self.store, chat).await?;
        let takeovers = load_takeovers(&self.store, chat).await?;
        let reason = if turns
            .iter()
            .chain(&takeovers)
            .any(|turn| turn.record.state == TurnState::Uncertain)
        {
            Some("An earlier invocation is uncertain; reconcile it before continuing.".to_owned())
        } else if turns
            .iter()
            .chain(&takeovers)
            .any(|turn| !turn.record.state.is_terminal())
        {
            Some("Waiting for the goblin to finish its current turn.".to_owned())
        } else if turns
            .last()
            .is_some_and(|turn| turn.record.provider_session_id.is_none())
        {
            Some("No confirmed provider session; preserve this message and inspect the previous turn.".to_owned())
        } else if !item.explicit_resume
            && (turns
                .last()
                .is_some_and(|turn| turn.record.state != TurnState::Completed)
                || takeovers.last().is_some_and(|turn| {
                    turn.record.updated_at_ms >= turns.last().map_or(0, |t| t.record.updated_at_ms)
                }))
        {
            Some(
                "Previous work needs review. Choose Send next to explicitly resume when safe."
                    .to_owned(),
            )
        } else {
            let request = TurnRequest {
                id: item.record.id.clone(),
                text: item.record.text.clone(),
            };
            let attachments = item.record.attachments.clone();
            match self
                .turn_locked(chat, request, attachments, false, Some(item.clone()))
                .await
            {
                Ok(_) => return Ok(()),
                Err(error) => Some(error.to_string()),
            }
        };
        if item.record.blocked_reason != reason {
            let revision = item.record.revision;
            item.record.blocked_reason = reason;
            item.record.updated_at_ms = now_ms();
            let chat = chat.to_owned();
            self.store
                .call(move |db, _| replace(db, &chat, &item, revision))
                .await?;
        }
        Ok(())
    }
}
