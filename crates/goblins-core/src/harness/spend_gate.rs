use super::{
    ChatService, HarnessError, LaunchDescriptor, MAX_DESCRIPTOR, Result, StoredTurn, TurnState,
    wrapper,
};
use crate::{
    agents::{SpendGate, SpendTurn, gate_in, launch_effort_in, offered_model_in, task_of_chat},
    controller::{private_dir, write_json},
    decision_model::ModelCatalog,
    environment::ResolvedEnvironment,
    secrets::SecretAddress,
    state::{Result as StateResult, StateError, now_ms},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub(super) struct SpendLaunch {
    task: String,
    chat: String,
    turn: String,
    agent: String,
    model: Option<String>,
    sources: BTreeMap<String, BTreeSet<SecretAddress>>,
}

impl SpendLaunch {
    pub(super) fn save(&self, db: &Connection, session: &str) -> StateResult<()> {
        db.execute(
            "INSERT INTO spend_launches_v1(session_id,binding) VALUES(?1,?2)",
            params![session, serde_json::to_string(self)?],
        )?;
        Ok(())
    }

    fn gate(&self, db: &Connection, now: i64) -> StateResult<SpendGate> {
        let mut keys = Vec::new();
        for (provider, addresses) in &self.sources {
            let mut versions = Vec::new();
            for address in addresses {
                let address = serde_json::to_string(address)?;
                let (generation, ready) = db
                    .query_row(
                        "SELECT generation,ready FROM credential_generations_v1 WHERE address=?1",
                        [&address],
                        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?)),
                    )
                    .optional()?
                    .unwrap_or((0, true));
                if !ready {
                    return Ok(SpendGate::Held(format!(
                        "waiting for the {provider} key to finish saving"
                    )));
                }
                versions.push((address, generation));
            }
            keys.push((provider.clone(), serde_json::to_string(&versions)?));
        }
        gate_in(
            db,
            &SpendTurn {
                chat_id: &self.chat,
                turn_id: &self.turn,
                agent_id: &self.agent,
                model: self.model.as_deref(),
                keys: &keys,
            },
            ModelCatalog::embedded(),
            now,
        )
    }
}

fn session_gate(db: &Connection, session: &str, now: i64) -> StateResult<Option<SpendGate>> {
    let binding: Option<String> = db
        .query_row(
            "SELECT binding FROM spend_launches_v1 WHERE session_id=?1",
            [session],
            |row| row.get(0),
        )
        .optional()?;
    let Some(binding) = binding else {
        return Ok(None);
    };
    let launch: SpendLaunch = serde_json::from_str(&binding)?;
    if task_of_chat(db, &launch.chat)?.is_none_or(|(task, _, _)| task != launch.task) {
        return Ok(Some(SpendGate::Held(
            "the quest no longer owns this turn".into(),
        )));
    }
    Ok(Some(launch.gate(db, now)?))
}

pub(crate) fn held_in(db: &Connection, session: &str, now: i64) -> StateResult<Option<String>> {
    match session_gate(db, session, now)? {
        Some(SpendGate::Held(reason)) => Ok(Some(reason)),
        _ => Ok(None),
    }
}

impl ChatService {
    pub(super) async fn spend_gate(
        &self,
        chat_id: &str,
        descriptor: &mut LaunchDescriptor,
    ) -> Result<Option<SpendLaunch>> {
        let Some(environment) = self.environment.get() else {
            return Ok(None);
        };
        let Some(agent) = environment.agent_of(&descriptor.executable) else {
            return Ok(None);
        };
        let variables: BTreeMap<_, _> = environment
            .providers()
            .iter()
            .flat_map(|provider| provider.variables.iter().map(|name| (name, &provider.id)))
            .collect();
        let mut sources = BTreeMap::<String, BTreeSet<SecretAddress>>::new();
        for (name, address) in &descriptor.delivered.secrets {
            if let Some(provider) = variables.get(name) {
                sources
                    .entry((*provider).clone())
                    .or_default()
                    .insert(address.clone());
            }
        }
        let chat = chat_id.to_owned();
        let turn = descriptor.turn_id.clone();
        let model = descriptor.model.clone();
        let effort = descriptor.options.effort;
        let (effort, binding) = self
            .store
            .call(move |db, clock| {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let effort = launch_effort_in(&tx, &agent, model.as_deref(), effort)?;
                if sources.is_empty() {
                    tx.execute(
                        "DELETE FROM spend_requests_v1 WHERE state='pending' AND chat_id=?1",
                        [&chat],
                    )?;
                    tx.commit()?;
                    return Ok((effort, Ok(None)));
                }
                let Some((task, _, _)) = task_of_chat(&tx, &chat)? else {
                    return Ok((effort, Ok(None)));
                };
                let model = offered_model_in(&tx, &agent, model)?;
                let mut launch = SpendLaunch {
                    task,
                    chat,
                    turn,
                    agent,
                    model,
                    sources,
                };
                let result = match launch.gate(&tx, clock.now_ms())? {
                    SpendGate::Clear(providers) => {
                        launch.sources.retain(|provider, _| {
                            providers.iter().any(|(approved, _)| approved == provider)
                        });
                        Ok(Some(launch))
                    }
                    SpendGate::Held(reason) => Err(reason),
                };
                tx.commit()?;
                Ok((effort, result))
            })
            .await?;
        descriptor.options.effort = effort;
        let Some(binding) = binding.map_err(HarnessError::AccountsHeld)? else {
            return Ok(None);
        };
        let keep = |name: &String| !variables.contains_key(name);
        descriptor.delivered.secrets.retain(|name, _| {
            variables
                .get(name)
                .is_none_or(|provider| binding.sources.contains_key(*provider))
        });
        descriptor.delivered.plain.retain(|name, _| keep(name));
        descriptor.environment.inherit.retain(keep);
        descriptor.environment.set.retain(|name, _| keep(name));
        descriptor
            .environment
            .secret_files
            .retain(|name, _| keep(name));
        descriptor
            .environment
            .secret_environment
            .retain(|name, _| keep(name));
        descriptor.model = binding.model.clone();
        descriptor.delivered.spend_database = Some(self.sessions.state_dir.join("state.sqlite3"));
        Ok(Some(binding))
    }

    pub(super) async fn check_queued_spend(&self, session: &str) -> Result<()> {
        let session = session.to_owned();
        let held = self
            .store
            .call(move |db, clock| {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let reason = held_in(&tx, &session, clock.now_ms())?;
                tx.commit()?;
                Ok(reason)
            })
            .await?;
        if let Some(reason) = held {
            return Err(HarnessError::AccountsHeld(reason));
        }
        Ok(())
    }

    pub(super) async fn hold_before_launch(&self, chat: &str, turn: &mut StoredTurn) -> Result<()> {
        let session: String = wrapper::read_private(&turn.directory.join("spend-held.json"), 256)?;
        if session != turn.record.session_id {
            return Err(HarnessError::Conflict(
                "spend hold belongs to another session".into(),
            ));
        }
        let descriptor: LaunchDescriptor =
            wrapper::read_private(&turn.directory.join("launch.json"), MAX_DESCRIPTOR)?;
        let nonce = Uuid::new_v4().to_string();
        let directory = turn.directory.with_file_name(&nonce);
        private_dir(&directory)?;
        let path = directory.join("launch.json");
        write_json(&path, &descriptor)?;
        let mut queued = turn.clone();
        queued.directory = directory;
        queued.record.session_id = format!("chat-{nonce}");
        queued.session_request.id = queued.record.session_id.clone();
        queued.session_request.argv[2] = path.to_string_lossy().into_owned();
        queued.record.state = TurnState::Queued;
        queued.record.updated_at_ms = now_ms();
        let chat = chat.to_owned();
        let saved = serde_json::to_string(&queued)?;
        let next = queued.record.session_id.clone();
        let id = queued.record.id.clone();
        self.store
            .call(move |db, _| {
                let tx = db.transaction()?;
                if tx.execute(
                    "UPDATE spend_launches_v1 SET session_id=?1 WHERE session_id=?2",
                    params![next, session],
                )? != 1
                {
                    return Err(StateError::Conflict("missing spend binding".into()));
                }
                tx.execute(
                    "UPDATE harness_turns SET stored=?3 WHERE chat_id=?1 AND id=?2",
                    params![chat, id, saved],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        *turn = queued;
        Ok(())
    }
}

pub(in crate::harness) async fn resolve(
    descriptor: &LaunchDescriptor,
    directory: &Path,
) -> Result<Option<ResolvedEnvironment>> {
    let Some(path) = &descriptor.delivered.spend_database else {
        return Ok(Some(descriptor.delivered.resolve().await?));
    };
    let nonce = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| HarnessError::Invalid("missing turn directory".into()))?;
    let session = format!("chat-{nonce}");
    let check = || -> StateResult<Option<SpendGate>> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let gate = session_gate(&tx, &session, now_ms())?;
        tx.commit()?;
        Ok(gate)
    };
    if let Some(SpendGate::Clear(before)) = check()? {
        let values = descriptor.delivered.resolve().await;
        if let Some(SpendGate::Clear(after)) = check()?
            && before == after
        {
            return Ok(Some(values?));
        }
    }
    write_json(&directory.join("spend-held.json"), &session)?;
    Ok(None)
}
