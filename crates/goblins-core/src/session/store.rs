use super::types::*;
use crate::{
    resources::{WaitCode, WaitReason},
    state::{StateError, StateStore},
    worker_ledger::conflicting_worker_project,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};

pub(super) async fn all(store: &StateStore) -> Result<Vec<StoredSession>> {
    select(
        store,
        "SELECT data FROM sessions ORDER BY priority DESC,created_at_ms,id",
    )
    .await
}

pub(super) async fn unsettled(store: &StateStore) -> Result<Vec<StoredSession>> {
    select(
        store,
        "SELECT data FROM sessions
         WHERE json_extract(data,'$.record.reservation_held') OR json_extract(data,'$.record.launch_state')='queued'
         ORDER BY priority DESC,created_at_ms,id",
    )
    .await
}

async fn select(store: &StateStore, sql: &'static str) -> Result<Vec<StoredSession>> {
    Ok(store
        .call(move |connection, _| {
            let mut statement = connection.prepare(sql)?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            let mut values: Vec<StoredSession> = rows
                .map(|row| Ok(serde_json::from_str(&row?)?))
                .collect::<crate::state::Result<_>>()?;
            for value in &mut values {
                value.record.unresolved_operations = unresolved(connection, &value.record.id)?;
            }
            Ok(values)
        })
        .await?)
}

pub(super) async fn get(store: &StateStore, id: &str) -> Result<StoredSession> {
    let id = id.to_owned();
    let search = id.clone();
    let value = store
        .call(move |connection, _| {
            let data = connection
                .query_row("SELECT data FROM sessions WHERE id=?1", [&search], |row| {
                    row.get::<_, String>(0)
                })
                .optional()?;
            data.map(|data| {
                let mut value: StoredSession = serde_json::from_str(&data)?;
                value.record.unresolved_operations = unresolved(connection, &search)?;
                Ok(value)
            })
            .transpose()
        })
        .await?;
    value.ok_or(SessionError::NotFound(id))
}

fn unresolved(connection: &Connection, id: &str) -> crate::state::Result<Vec<UnresolvedOperation>> {
    let mut statement=connection.prepare("SELECT op.operation_id,op.kind,op.state FROM session_operations op
        WHERE op.session_id=?1 AND op.state!='complete'
        AND NOT EXISTS (SELECT 1 FROM session_operation_acknowledgements ack WHERE ack.session_id=op.session_id AND ack.operation_id=op.operation_id)
        ORDER BY op.operation_id")?;
    Ok(statement
        .query_map([id], |row| {
            Ok(UnresolvedOperation {
                operation_id: row.get(0)?,
                kind: row.get(1)?,
                state: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Acknowledging an unknown result does not retract its cancellation intent.
pub(super) async fn has_unresolved_kill(store: &StateStore, id: &str) -> Result<bool> {
    let id = id.to_owned();
    Ok(store.call(move |connection, _| {
        Ok(connection.query_row("SELECT EXISTS(SELECT 1 FROM session_operations WHERE session_id=?1 AND kind='kill' AND state!='complete')", [id], |row| row.get(0))?)
    }).await?)
}

pub(super) enum Acknowledgement {
    Recorded,
    NotFound,
    KnownOutcome,
    Conflict,
}

/// The original operation remains pending/uncertain forever unless independent
/// evidence resolves it. This ledger only records the operator's acceptance.
pub(super) async fn acknowledge_operation(
    store: &StateStore,
    id: &str,
    operation_id: &str,
    note: &str,
) -> Result<Acknowledgement> {
    let (id, operation_id, note) = (id.to_owned(), operation_id.to_owned(), note.to_owned());
    Ok(store.call(move |connection, clock| {
        let tx = connection.transaction()?;
        let operation = tx.query_row("SELECT kind,state FROM session_operations WHERE session_id=?1 AND operation_id=?2", params![id,operation_id], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).optional()?;
        let Some((kind,state)) = operation else { return Ok(Acknowledgement::NotFound); };
        if state == "complete" { return Ok(Acknowledgement::KnownOutcome); }
        let previous:Option<String> = tx.query_row("SELECT note FROM session_operation_acknowledgements WHERE session_id=?1 AND operation_id=?2", params![id,operation_id], |row| row.get(0)).optional()?;
        if let Some(previous) = previous {
            return Ok(if previous == note { Acknowledgement::Recorded } else { Acknowledgement::Conflict });
        }
        tx.execute("INSERT INTO session_operation_acknowledgements(session_id,operation_id,note,acknowledged_at_ms) VALUES(?1,?2,?3,?4)", params![id,operation_id,note,clock.now_ms()])?;
        let payload = json!({"operation_id":operation_id,"kind":kind,"note":note,"outcome":"unknown","acknowledged":true});
        tx.execute("INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'session.operation_acknowledged',?2,?3)", params![id,serde_json::to_string(&payload)?,clock.now_ms()])?;
        tx.commit()?;
        Ok(Acknowledgement::Recorded)
    }).await?)
}

pub(super) async fn insert(
    store: &StateStore,
    value: &StoredSession,
    started_by: Option<crate::decided_by::Client>,
) -> Result<()> {
    let value = value.clone();
    store.call(move |connection,clock| {
        let tx=connection.transaction()?;
        tx.execute("INSERT INTO sessions(id,request_digest,priority,created_at_ms,data) VALUES(?1,?2,?3,?4,?5)",
            params![value.record.id,value.request_digest,value.record.priority,value.record.created_at_ms,serde_json::to_string(&value)?])?;
        tx.execute("INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'session.queued',?2,?3)",
            params![value.record.id,serde_json::to_string(&value.record)?,clock.now_ms()])?;
        if let Some(client) = &started_by {
            crate::decided_by::record_start(&tx, &value.record.id, client, clock.now_ms())?;
        }
        tx.commit()?;
        Ok(())
    }).await?;
    Ok(())
}

/// Records a launch that is about to happen, with no queued state before it.
pub(super) async fn insert_launching(store: &StateStore, value: &StoredSession) -> Result<bool> {
    let value = value.clone();
    Ok(store
        .call(move |db, clock| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if conflicting_worker_project(&tx, &value.request.cwd)?.is_some() {
                return Ok(false);
            }
            tx.execute("INSERT INTO sessions(id,request_digest,priority,created_at_ms,data) VALUES(?1,?2,?3,?4,?5)",
                params![value.record.id,value.request_digest,value.record.priority,value.record.created_at_ms,serde_json::to_string(&value)?])?;
            tx.execute("INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'session.launch_intent',?2,?3)",
                params![value.record.id,serde_json::to_string(&value.record)?,clock.now_ms()])?;
            tx.commit()?;
            Ok(true)
        })
        .await?)
}

pub(super) async fn save(store: &StateStore, value: &StoredSession, kind: &str) -> Result<()> {
    let value = value.clone();
    let kind = kind.to_owned();
    store
        .call(move |connection, clock| {
            let tx = connection.transaction()?;
            persist(&tx, &value, &kind, clock.now_ms())?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(())
}

pub(super) async fn claim_launch(store: &StateStore, value: &StoredSession) -> Result<bool> {
    let value = value.clone();
    Ok(store
        .call(move |db, clock| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let now = clock.now_ms();
            let data: String = tx.query_row(
                "SELECT data FROM sessions WHERE id=?1",
                [&value.record.id],
                |row| row.get(0),
            )?;
            let mut queued: StoredSession = serde_json::from_str(&data)?;
            if queued.record.launch_state != "queued"
                || queued.record.reservation_held
                || queued.request_digest != value.request_digest
            {
                return Ok(false);
            }
            if let Some(project) = conflicting_worker_project(&tx, &value.request.cwd)? {
                let reasons = vec![WaitReason {
                    code: WaitCode::ProjectWriter,
                    message: format!(
                        "A remote worker still holds the writer reservation for {project}"
                    ),
                    requested: None,
                    available: None,
                }];
                if queued.record.queue_reasons != reasons {
                    queued.record.queue_reasons = reasons;
                    queued.record.updated_at_ms = now;
                    persist(&tx, &queued, "session.waiting_project_writer", now)?;
                }
                tx.commit()?;
                return Ok(false);
            }
            persist(&tx, &value, "session.launch_intent", now)?;
            tx.commit()?;
            Ok(true)
        })
        .await?)
}

fn persist(
    db: &Connection,
    value: &StoredSession,
    kind: &str,
    now: i64,
) -> crate::state::Result<()> {
    if db.execute(
        "UPDATE sessions SET data=?2 WHERE id=?1",
        params![value.record.id, serde_json::to_string(value)?],
    )? != 1
    {
        return Err(StateError::InvalidInput(
            "session disappeared while updating".into(),
        ));
    }
    db.execute(
        "INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,?2,?3,?4)",
        params![
            value.record.id,
            kind,
            serde_json::to_string(&value.record)?,
            now
        ],
    )?;
    Ok(())
}

pub(super) enum Operation {
    New,
    Complete(Value),
    Uncertain,
    Conflict,
}

fn previous_operation(
    connection: &Connection,
    id: &str,
    operation_id: &str,
    kind: &str,
    digest: &str,
) -> crate::state::Result<Option<Operation>> {
    let previous=connection.query_row("SELECT kind,digest,state,result FROM session_operations WHERE session_id=?1 AND operation_id=?2",
        params![id,operation_id],|row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,Option<String>>(3)?))).optional()?;
    previous
        .map(|(old_kind, old_digest, state, value)| {
            Ok(if kind != old_kind || digest != old_digest {
                Operation::Conflict
            } else if state == "complete" {
                Operation::Complete(serde_json::from_str(&value.ok_or_else(|| {
                    StateError::InvalidInput("complete operation has no result".into())
                })?)?)
            } else {
                Operation::Uncertain
            })
        })
        .transpose()
}

/// A queued cancellation has no external side effect. Commit the cancelled
/// record and its idempotent result together, without an intermediate intent
/// from which a restarted scheduler could launch the queued task.
pub(super) async fn cancel_queued(
    store: &StateStore,
    id: &str,
    operation_id: &str,
    digest: &str,
) -> Result<Operation> {
    let (id, operation_id, digest) = (id.to_owned(), operation_id.to_owned(), digest.to_owned());
    Ok(store.call(move |connection,clock| {
        let tx=connection.transaction()?;
        if let Some(previous)=previous_operation(&tx,&id,&operation_id,"kill",&digest)? {
            return Ok(previous);
        }
        let data:String=tx.query_row("SELECT data FROM sessions WHERE id=?1",[&id],|row|row.get(0))?;
        let mut value:StoredSession=serde_json::from_str(&data)?;
        if value.record.launch_state!="queued" || value.record.reservation_held || value.run.is_some() {
            return Err(StateError::InvalidInput("only an unlaunched queued session can be cancelled locally".into()));
        }
        value.record.launch_state="cancelled".into();
        value.record.queue_reasons.clear();
        value.record.last_error=None;
        value.record.updated_at_ms=clock.now_ms();
        value.record.unresolved_operations=unresolved(&tx,&id)?;
        let response=serde_json::to_value(&value.record)?;
        tx.execute("INSERT INTO session_operations(session_id,operation_id,kind,digest,state,result) VALUES(?1,?2,'kill',?3,'complete',?4)",
            params![id,operation_id,digest,serde_json::to_string(&response)?])?;
        tx.execute("UPDATE sessions SET data=?2 WHERE id=?1",params![id,serde_json::to_string(&value)?])?;
        tx.execute("INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'session.cancelled',?2,?3)",
            params![id,serde_json::to_string(&response)?,clock.now_ms()])?;
        tx.commit()?;
        Ok(Operation::Complete(response))
    }).await?)
}

pub(super) async fn begin_operation(
    store: &StateStore,
    id: &str,
    operation_id: &str,
    kind: &str,
    digest: &str,
) -> Result<Operation> {
    let (id, operation_id, kind, digest) = (
        id.to_owned(),
        operation_id.to_owned(),
        kind.to_owned(),
        digest.to_owned(),
    );
    Ok(store.call(move |connection,clock| {
        let tx=connection.transaction()?;
        let result=if let Some(previous)=previous_operation(&tx,&id,&operation_id,&kind,&digest)? {
            previous
        } else {
            tx.execute("INSERT INTO session_operations(session_id,operation_id,kind,digest,state) VALUES(?1,?2,?3,?4,'pending')",params![id,operation_id,kind,digest])?;
            tx.execute("INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'session.operation_pending',?2,?3)",
                params![id,serde_json::to_string(&json!({"operation_id":operation_id,"kind":kind,"state":"pending"}))?,clock.now_ms()])?;
            Operation::New
        };
        tx.commit()?;
        Ok(result)
    }).await?)
}

pub(super) async fn finish_operation(
    store: &StateStore,
    id: &str,
    operation_id: &str,
    result: Option<&Value>,
) -> Result<()> {
    let (id, operation_id, value) = (id.to_owned(), operation_id.to_owned(), result.cloned());
    store.call(move |connection,clock| {
        let tx=connection.transaction()?;
        let kind:String=tx.query_row("SELECT kind FROM session_operations WHERE session_id=?1 AND operation_id=?2",params![id,operation_id],|row|row.get(0))?;
        let result=value.as_ref().map(serde_json::to_string).transpose()?;
        let state=if result.is_some(){"complete"}else{"uncertain"};
        if tx.execute("UPDATE session_operations SET state=?3,result=?4 WHERE session_id=?1 AND operation_id=?2 AND state='pending'",
            params![id,operation_id,state,result])? != 1 {
            return Err(StateError::InvalidInput("operation is missing or no longer pending".into()));
        }
        tx.execute("INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'session.operation_resolved',?2,?3)",
            params![id,serde_json::to_string(&json!({"operation_id":operation_id,"kind":kind,"state":state}))?,clock.now_ms()])?;
        tx.commit()?;
        Ok(())
    }).await?;
    Ok(())
}
