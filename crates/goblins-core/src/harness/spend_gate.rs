use super::{
    ChatService, HarnessError, LaunchDescriptor, MAX_DESCRIPTOR, Result, StoredTurn, TurnState,
    wrapper,
};
use crate::{
    agents::{SpendGate, SpendTurn, gate_in, launch_effort_in, offered_model_in, task_of_chat},
    controller::{private_dir, write_json},
    decision_model::ModelCatalog,
    environment::{self, ResolvedEnvironment},
    integrations::{HarnessVendor, competing_api_keys},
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
    agent: Option<String>,
    model: Option<String>,
    sources: BTreeMap<String, BTreeSet<SecretAddress>>,
    #[serde(default)]
    other_secrets: BTreeSet<SecretAddress>,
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
        for address in self.sources.values().flatten().chain(&self.other_secrets) {
            if !environment::is_entitled(db, self.agent.as_deref(), address)? {
                return Ok(SpendGate::Held(format!(
                    "the agent no longer has access to {}",
                    address.label()
                )));
            }
        }
        let Some(agent) = self.agent.as_deref() else {
            return Ok(if self.sources.is_empty() {
                SpendGate::Clear(Vec::new())
            } else {
                SpendGate::Held("the quest needs an installed agent to use a provider key".into())
            });
        };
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
                agent_id: agent,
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
        Some(SpendGate::Clear(_)) => Ok(None),
        None => recover_queued(db, session, now),
    }
}

enum Admission {
    Clear(Option<SpendLaunch>),
    Held(String),
}

fn prepare(
    db: &Connection,
    chat: &str,
    descriptor: &mut LaunchDescriptor,
    now: i64,
) -> StateResult<Admission> {
    let database = Path::new(
        db.path()
            .ok_or_else(|| StateError::InvalidInput("missing state database".into()))?,
    );
    let state = database
        .parent()
        .ok_or_else(|| StateError::InvalidInput("missing state directory".into()))?;
    let agent = environment::agent_in(&state.join("agents"), &descriptor.executable);
    if !descriptor.interactive
        && let Some(agent) = &agent
    {
        descriptor.options.effort = launch_effort_in(
            db,
            agent,
            descriptor.model.as_deref(),
            descriptor.options.effort,
        )?;
    }
    let Some((task, _, _)) = task_of_chat(db, chat)? else {
        return Ok(Admission::Clear(None));
    };
    let providers = environment::seeded_providers()
        .map_err(|error| StateError::InvalidInput(error.to_string()))?;
    let mut variables = BTreeMap::new();
    for provider in &providers {
        for name in &provider.variables {
            variables.insert(name.to_ascii_uppercase(), provider.id.as_str());
        }
    }
    for (vendor, provider) in [
        (HarnessVendor::ClaudeCode, "anthropic"),
        (HarnessVendor::Codex, "openai"),
    ] {
        for name in competing_api_keys(vendor) {
            variables.insert((*name).to_owned(), provider);
        }
    }
    let plan = &descriptor.environment;
    if let Some(name) = plan
        .secret_files
        .keys()
        .chain(plan.secret_environment.keys())
        .chain(plan.secret_environment.values())
        .chain(plan.inherit.iter())
        .chain(plan.set.keys())
        .chain(descriptor.delivered.plain.keys())
        .find(|name| variables.contains_key(&name.to_ascii_uppercase()))
    {
        return Ok(Admission::Held(format!(
            "{name} must come from a saved key or secret variable for this quest"
        )));
    }
    if descriptor.kind != crate::harness::HarnessKind::Acp
        && matches!(
            descriptor.containment,
            crate::harness::Containment::Uncontained
        )
        && plan.mode == crate::harness::EnvironmentMode::InheritCore
    {
        descriptor
            .environment
            .unset
            .extend(variables.keys().cloned());
    }
    if descriptor.interactive {
        return Ok(Admission::Clear(None));
    }
    let mut sources = BTreeMap::<String, BTreeSet<SecretAddress>>::new();
    let mut other_secrets = BTreeSet::new();
    for (name, address) in &descriptor.delivered.secrets {
        if let Some(provider) = variables.get(&name.to_ascii_uppercase()) {
            sources
                .entry((*provider).to_owned())
                .or_default()
                .insert(address.clone());
        } else {
            other_secrets.insert(address.clone());
        }
    }
    let model = if sources.is_empty() {
        descriptor.model.clone()
    } else if let Some(agent) = &agent {
        offered_model_in(db, agent, descriptor.model.clone())?
            .filter(|model| !model.trim().is_empty())
    } else {
        None
    };
    let mut launch = SpendLaunch {
        task,
        chat: chat.to_owned(),
        turn: descriptor.turn_id.clone(),
        agent,
        model,
        sources,
        other_secrets,
    };
    let approved = match launch.gate(db, now)? {
        SpendGate::Clear(approved) => approved,
        SpendGate::Held(reason) => return Ok(Admission::Held(reason)),
    };
    launch
        .sources
        .retain(|provider, _| approved.iter().any(|(allowed, _)| allowed == provider));
    descriptor.delivered.secrets.retain(|name, _| {
        variables
            .get(&name.to_ascii_uppercase())
            .is_none_or(|provider| launch.sources.contains_key(*provider))
    });
    descriptor.model = launch.model.clone();
    descriptor.delivered.spend_database = Some(database.to_owned());
    Ok(Admission::Clear(Some(launch)))
}

fn recover_queued(db: &Connection, session: &str, now: i64) -> StateResult<Option<String>> {
    let turn: Option<(String, String)> = db
        .query_row(
            "SELECT chat_id,json_extract(stored,'$.directory') FROM harness_turns
         WHERE json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled')
         AND json_extract(stored,'$.record.session_id')=?1",
            [session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((chat, directory)) = turn else {
        return Ok(None);
    };
    if task_of_chat(db, &chat)?.is_none() {
        return Ok(None);
    }
    let path = Path::new(&directory).join("launch.json");
    let mut descriptor: LaunchDescriptor = wrapper::read_private(&path, MAX_DESCRIPTOR)
        .map_err(|error| StateError::InvalidInput(error.to_string()))?;
    match prepare(db, &chat, &mut descriptor, now)? {
        Admission::Held(reason) => Ok(Some(reason)),
        Admission::Clear(None) => Ok(None),
        Admission::Clear(Some(binding)) => {
            wrapper::validate_descriptor(&descriptor)
                .map_err(|error| StateError::InvalidInput(error.to_string()))?;
            write_json(&path, &descriptor)
                .map_err(|error| StateError::InvalidInput(error.to_string()))?;
            binding.save(db, session)?;
            Ok(None)
        }
    }
}

impl ChatService {
    pub(super) async fn spend_gate(
        &self,
        chat_id: &str,
        mut descriptor: LaunchDescriptor,
    ) -> Result<(LaunchDescriptor, Option<SpendLaunch>)> {
        let chat = chat_id.to_owned();
        let (descriptor, admission) = self
            .store
            .call(move |db, clock| {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let admission = prepare(&tx, &chat, &mut descriptor, clock.now_ms())?;
                tx.commit()?;
                Ok((descriptor, admission))
            })
            .await?;
        match admission {
            Admission::Clear(binding) => Ok((descriptor, binding)),
            Admission::Held(reason) => Err(HarnessError::AccountsHeld(reason)),
        }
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
