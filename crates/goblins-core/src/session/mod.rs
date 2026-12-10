//! Durable sessions and resource-aware dispatch over Herdr.
//!
//! Launch intent is committed before terminal.run. A response lost across a
//! restart is reconciled by immutable core identity and a unique launch label;
//! it is never repaired by starting another terminal. Uncertain work keeps its
//! resource reservation until an actual terminal outcome is established.

mod store;
mod types;
pub use types::*;

use crate::{
    controller::{Controller, executable_path, private_dir},
    herdr::{self, Herdr, ListRequest, RunRequest, SubscribeRequest, Terminal},
    resources::{self, EnforcementMode, ResourceMonitor, ResourcePolicy, ResourceRequest},
    state::{Clock, StateStore, SystemClock, now_ms},
    worker_ledger::WorkerLedger,
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::Mutex;
use types::{SavingFolders, StoredSession};
use uuid::Uuid;

pub struct SessionService {
    pub state_dir: PathBuf,
    pub store: StateStore,
    pub workers: WorkerLedger,
    controller: Controller,
    herdr: Herdr,
    policy: ResourcePolicy,
    enforcement: resources::EnforcementCapabilities,
    monitor: Mutex<ResourceMonitor>,
    operations: Mutex<()>,
    scheduler: Mutex<()>,
    saving: SavingFolders,
}

impl SessionService {
    pub async fn open(
        state_dir: &Path,
        hc_path: &Path,
        hc_session: &str,
        policy: ResourcePolicy,
    ) -> Result<Arc<Self>> {
        Self::open_with_clock(
            state_dir,
            hc_path,
            hc_session,
            policy,
            Arc::new(SystemClock),
        )
        .await
    }

    pub async fn open_with_clock(
        state_dir: &Path,
        hc_path: &Path,
        hc_session: &str,
        policy: ResourcePolicy,
        clock: Arc<dyn Clock>,
    ) -> Result<Arc<Self>> {
        policy.validate()?;
        let controller = Controller::open(state_dir)?;
        let store = StateStore::open_with_clock(controller.state_dir.join("state.sqlite3"), clock)?;
        let workers = WorkerLedger::open(store.clone()).await?;
        let hc_path = executable_path(
            hc_path,
            &std::env::current_dir().map_err(anyhow::Error::from)?,
        )?;
        let herdr_state = controller.state_dir.join("herdr");
        private_dir(&herdr_state)?;
        let socket = owned_herdr_socket(&controller.state_dir, hc_session)?;
        let herdr = Herdr::new(hc_path, hc_session)?
            .with_state_home(&herdr_state)?
            .with_socket(socket)?
            .with_timeout(Duration::from_secs(15))?;
        Ok(Arc::new(Self {
            state_dir: controller.state_dir.clone(),
            store,
            workers,
            controller,
            herdr,
            policy,
            enforcement: resources::probe_enforcement().await,
            monitor: Mutex::new(ResourceMonitor::new()),
            operations: Mutex::new(()),
            scheduler: Mutex::new(()),
            saving: SavingFolders::default(),
        }))
    }

    pub async fn mark_saving(&self, folder: &Path) -> SavingMark {
        let _guard = self.operations.lock().await;
        self.saving
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(folder.to_path_buf());
        SavingMark {
            folders: self.saving.clone(),
            folder: folder.to_path_buf(),
        }
    }

    /// Validate and resolve launch paths once before a higher-level coordinator
    /// saves its immutable child request. Matching saved requests never repeats
    /// filesystem normalization after dispatch or a restart.
    pub fn normalize_request(
        &self,
        mut request: SessionStartRequest,
    ) -> Result<SessionStartRequest> {
        validate_id(&request.id)?;
        request.resources.validate()?;
        if !(-1000..=1000).contains(&request.priority) {
            return Err(SessionError::Invalid(
                "priority must be between -1000 and 1000".into(),
            ));
        }
        if request.argv.is_empty()
            || request.argv.len() > 4096
            || request.argv.iter().any(|arg| arg.contains('\0'))
            || request.argv.iter().map(String::len).sum::<usize>() > 128 * 1024
        {
            return Err(SessionError::Invalid(
                "argv must contain an executable and at most 128 KiB of arguments without NUL"
                    .into(),
            ));
        }
        request.cwd = request
            .cwd
            .canonicalize()
            .map_err(|error| SessionError::Invalid(format!("project directory: {error}")))?;
        if !request.cwd.is_dir() || request.cwd.to_str().is_none() {
            return Err(SessionError::Invalid(
                "project path must be a UTF-8 directory".into(),
            ));
        }
        request.argv[0] = executable_path(Path::new(&request.argv[0]), &request.cwd)
            .map_err(|error| SessionError::Invalid(error.to_string()))?
            .to_str()
            .ok_or_else(|| SessionError::Invalid("resolved executable path must be UTF-8".into()))?
            .to_owned();
        Ok(request)
    }

    /// A durable enqueue. Scheduling is owned by tick, never by an HTTP retry.
    pub async fn start(&self, request: SessionStartRequest) -> Result<SessionRecord> {
        self.begin(request, None).await
    }

    /// Starts a terminal at once or not at all, so nothing of it waits in the
    /// queue to run later. `prepare` is asked right before the launch for the
    /// environment, which is not saved, and may still refuse. An error means
    /// nothing was started.
    pub(crate) async fn start_now(
        &self,
        request: SessionStartRequest,
        prepare: impl Future<Output = std::result::Result<BTreeMap<String, String>, String>>,
    ) -> Result<SessionRecord> {
        let request = self.normalize_request(request)?;
        let launch_id = Uuid::new_v4().to_string();
        let argv = resources::prepare_launch(
            &request.argv,
            &launch_id,
            &request.resources,
            &self.enforcement,
        )?;
        let digest = digest(&request)?;
        let _scheduling = self.scheduler.lock().await;
        let _guard = self.operations.lock().await;
        self.refuse_while_saving(&request.cwd)?;
        let snapshot = self.monitor.lock().await.snapshot(&request.cwd);
        let admission = resources::admit(
            &snapshot,
            &self.policy,
            &reservations(&store::unsettled(&self.store).await?),
            &request.resources,
            now_ms(),
        )?;
        if !admission.ready {
            let reasons: Vec<&str> = admission
                .reasons
                .iter()
                .map(|reason| reason.message.as_str())
                .collect();
            return Err(SessionError::Conflict(format!(
                "there is no room to start it now: {}",
                reasons.join("; ")
            )));
        }
        let core_id = self.herdr.hello().await?.core.id;
        let environment = prepare.await.map_err(SessionError::Invalid)?;
        let mut value = StoredSession {
            request_digest: digest,
            launch_id,
            record: SessionRecord {
                core_id: Some(core_id.clone()),
                launch_state: "launching".into(),
                reservation_held: true,
                ..new_record(&request)
            },
            run: None,
            request,
        };
        let run = RunRequest {
            expected_core_id: core_id,
            argv,
            cwd: value.request.cwd.clone(),
            name: format!("goblins-{}", &value.launch_id[..24]),
            labels: self.labels(&value),
            env: environment,
        };
        // The record keeps the launch without its environment, which is only
        // what the terminal is started with.
        value.run = Some(RunRequest {
            env: BTreeMap::new(),
            ..run.clone()
        });
        if !store::insert_launching(&self.store, &value).await? {
            return Err(SessionError::Conflict(
                "a remote worker holds the writer reservation of this folder".into(),
            ));
        }
        // The terminal may exist from here on, so what cannot be recorded now
        // is left for reconciliation and never reported as not started.
        let _ = self.launch(&mut value, &run).await;
        Ok(value.record)
    }

    async fn launch(&self, value: &mut StoredSession, run: &RunRequest) -> Result<()> {
        match self.herdr.run(run).await {
            Ok(snapshot) => self.apply_terminal(value, &snapshot.terminal).await,
            Err(error) => {
                value.record.launch_state = "uncertain".into();
                value.record.last_error = Some(error.to_string());
                value.record.updated_at_ms = now_ms();
                store::save(&self.store, value, "session.launch_uncertain").await
            }
        }
    }

    fn refuse_while_saving(&self, folder: &Path) -> Result<()> {
        if self
            .saving
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|saving| folder.starts_with(saving))
        {
            return Err(SessionError::Conflict(
                "a file is being saved in this folder; start the session after the save".into(),
            ));
        }
        Ok(())
    }

    pub async fn start_by(
        &self,
        request: SessionStartRequest,
        client: crate::decided_by::Client,
    ) -> Result<SessionRecord> {
        self.begin(request, Some(client)).await
    }

    async fn begin(
        &self,
        request: SessionStartRequest,
        started_by: Option<crate::decided_by::Client>,
    ) -> Result<SessionRecord> {
        let request = self.normalize_request(request)?;
        // Check required enforcement before accepting work; a missing boundary
        // cannot be silently downgraded to a monitoring-only reservation.
        let launch_id = Uuid::new_v4().to_string();
        resources::prepare_launch(
            &request.argv,
            &launch_id,
            &request.resources,
            &self.enforcement,
        )?;
        let digest = digest(&request)?;
        let _guard = self.operations.lock().await;
        match store::get(&self.store, &request.id).await {
            Ok(previous) if previous.request_digest == digest => return Ok(previous.record),
            Ok(_) => {
                return Err(SessionError::Conflict(
                    "session ID already describes a different request".into(),
                ));
            }
            Err(SessionError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
        self.refuse_while_saving(&request.cwd)?;
        let record = new_record(&request);
        store::insert(
            &self.store,
            &StoredSession {
                request_digest: digest,
                launch_id,
                request,
                run: None,
                record: record.clone(),
            },
            started_by,
        )
        .await?;
        Ok(record)
    }

    pub async fn list(&self) -> Result<Vec<SessionRecord>> {
        Ok(store::all(&self.store)
            .await?
            .into_iter()
            .map(|value| value.record)
            .collect())
    }

    pub fn session_limit(&self) -> usize {
        self.policy.max_concurrent_jobs as usize
    }

    /// Status is durable local truth. It does not launch a core or repeat work.
    pub async fn status(&self, id: &str) -> Result<SessionRecord> {
        Ok(store::get(&self.store, id).await?.record)
    }

    /// Bind a workflow observation to the exact request it previously froze.
    /// Do not resolve paths again: the executable or project may have moved
    /// since launch, and a reused session ID is not evidence of ownership.
    pub async fn status_matching(
        &self,
        id: &str,
        expected: &SessionStartRequest,
    ) -> Result<SessionRecord> {
        let value = store::get(&self.store, id).await?;
        if value.request_digest != digest(expected)? {
            return Err(SessionError::Conflict(
                "session ID belongs to a different frozen launch request".into(),
            ));
        }
        Ok(value.record)
    }

    /// The version the configured Herdr Core answers with. Asking may
    /// start the core, as any session launch would.
    pub async fn runtime_version(&self) -> Result<String> {
        Ok(self.herdr.hello().await?.version)
    }

    pub async fn resources(&self) -> Result<ResourceOverview> {
        let sessions = store::all(&self.store).await?;
        let active = reservations(&sessions);
        let snapshot = self.monitor.lock().await.snapshot(&self.state_dir);
        let admission = resources::admit(
            &snapshot,
            &self.policy,
            &active,
            &ResourceRequest::default(),
            now_ms(),
        )?;
        Ok(ResourceOverview {
            snapshot,
            policy: self.policy.clone(),
            budget: admission.budget,
            active_jobs: active.len(),
            queued_jobs: sessions
                .iter()
                .filter(|value| value.record.launch_state == "queued")
                .count(),
            enforcement: self.enforcement.clone(),
        })
    }

    /// Reconcile existing work first, then admit queued work by priority/FIFO.
    /// A blocked large task does not prevent a smaller independent task running.
    pub async fn tick(&self) -> Result<()> {
        let _tick = self.scheduler.lock().await;
        for observed in store::unsettled(&self.store).await? {
            // Keep one scheduler but release operation ownership between
            // sessions. A queued control need not wait for the whole fleet.
            if !observed.record.reservation_held {
                continue;
            }
            let _guard = self.operations.lock().await;
            let mut value = store::get(&self.store, &observed.record.id).await?;
            if !value.record.reservation_held {
                continue;
            }
            if let Err(error) = self.reconcile(&mut value).await {
                let message = error.to_string();
                if value.record.last_error.as_deref() != Some(&message)
                    || value.record.launch_state == "launching"
                {
                    if value.record.launch_state == "launching" {
                        value.record.launch_state = "uncertain".into();
                    }
                    value.record.last_error = Some(message);
                    value.record.updated_at_ms = now_ms();
                    store::save(&self.store, &value, "session.reconciliation_needed").await?;
                }
            }
        }
        let unsettled = store::unsettled(&self.store).await?;
        let mut active = reservations(&unsettled);
        let mut snapshots: BTreeMap<PathBuf, resources::ResourceSnapshot> = BTreeMap::new();
        for observed in unsettled {
            if observed.record.launch_state != "queued" {
                continue;
            }
            let _guard = self.operations.lock().await;
            let mut value = store::get(&self.store, &observed.record.id).await?;
            if value.record.launch_state != "queued" {
                continue;
            }
            // Also fail closed on an interrupted cancellation from an older
            // controller. New queued cancellations commit atomically below.
            if store::has_unresolved_kill(&self.store, &value.record.id).await? {
                let message = "Cancellation is unresolved; acknowledging it does not authorize this session to launch";
                if value.record.last_error.as_deref() != Some(message) {
                    value.record.last_error = Some(message.into());
                    value.record.updated_at_ms = now_ms();
                    store::save(&self.store, &value, "session.cancellation_unresolved").await?;
                }
                continue;
            }
            let snapshot = match snapshots.get(&value.request.cwd) {
                Some(snapshot) => snapshot.clone(),
                None => {
                    let snapshot = self.monitor.lock().await.snapshot(&value.request.cwd);
                    snapshots.insert(value.request.cwd.clone(), snapshot.clone());
                    snapshot
                }
            };
            let admission = resources::admit(
                &snapshot,
                &self.policy,
                &active,
                &value.request.resources,
                now_ms(),
            )?;
            if !admission.ready {
                if value.record.queue_reasons != admission.reasons {
                    value.record.queue_reasons = admission.reasons;
                    value.record.updated_at_ms = now_ms();
                    store::save(&self.store, &value, "session.waiting_capacity").await?;
                }
                continue;
            }
            // Connecting may start the configured Herdr core, but does not
            // start the agent. A hello failure leaves this task queued.
            let hello = match self.herdr.hello().await {
                Ok(hello) => hello,
                Err(error) => {
                    let message = error.to_string();
                    if value.record.last_error.as_deref() != Some(&message) {
                        value.record.last_error = Some(message);
                        value.record.updated_at_ms = now_ms();
                        store::save(&self.store, &value, "session.infrastructure_unavailable")
                            .await?;
                    }
                    continue;
                }
            };
            let run = RunRequest {
                expected_core_id: hello.core.id.clone(),
                argv: resources::prepare_launch(
                    &value.request.argv,
                    &value.launch_id,
                    &value.request.resources,
                    &self.enforcement,
                )?,
                cwd: value.request.cwd.clone(),
                name: format!("goblins-{}", &value.launch_id[..24]),
                labels: self.labels(&value),
                env: BTreeMap::new(),
            };
            value.record.core_id = Some(hello.core.id);
            value.record.launch_state = "launching".into();
            value.record.reservation_held = true;
            value.record.queue_reasons.clear();
            value.record.last_error = None;
            value.record.updated_at_ms = now_ms();
            value.run = Some(run.clone());
            // Once this intent is durable, only reconciliation may recover it.
            if !store::claim_launch(&self.store, &value).await? {
                continue;
            }
            active.push(value.request.resources.clone());
            self.launch(&mut value, &run).await?;
        }
        Ok(())
    }

    async fn reconcile(&self, value: &mut StoredSession) -> Result<()> {
        if value.record.launch_state == "cleanup_pending" {
            return self.finish(value).await;
        }
        let terminal = if value.record.address.is_some() {
            self.herdr.get(&value.identity()?).await?.terminal
        } else {
            let listed = self
                .herdr
                .list(&ListRequest {
                    all: true,
                    labels: self.labels(value),
                })
                .await?;
            if Some(&listed.core_id) != value.record.core_id.as_ref() {
                return Err(SessionError::Uncertain(
                    "Herdr core identity changed; existing reservations remain held".into(),
                ));
            }
            let matches: Vec<_> = listed
                .terminals
                .into_iter()
                .filter(|terminal| self.matches(value, terminal))
                .collect();
            if matches.len() != 1 {
                return Err(SessionError::Uncertain(format!(
                    "launch {} has {} matching terminals; it will not be started again",
                    value.launch_id,
                    matches.len()
                )));
            }
            matches.into_iter().next().expect("one terminal")
        };
        self.apply_terminal(value, &terminal).await
    }

    fn labels(&self, value: &StoredSession) -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "goblins.installation".into(),
                self.controller.installation_id.clone(),
            ),
            ("goblins.session".into(), value.record.id.clone()),
            ("goblins.launch".into(), value.launch_id.clone()),
        ])
    }

    fn matches(&self, value: &StoredSession, terminal: &Terminal) -> bool {
        value.run.as_ref().is_some_and(|run| {
            terminal.argv == run.argv
                && Path::new(&terminal.cwd) == run.cwd
                && self
                    .labels(value)
                    .iter()
                    .all(|(key, value)| terminal.labels.get(key) == Some(value))
        })
    }

    async fn apply_terminal(&self, value: &mut StoredSession, terminal: &Terminal) -> Result<()> {
        if !self.matches(value, terminal) {
            return Err(SessionError::Uncertain(
                "terminal metadata differs from the saved launch intent".into(),
            ));
        }
        if terminal.state != "live" && terminal.state != "finished" {
            return Err(SessionError::Uncertain(format!(
                "unknown terminal state {}",
                terminal.state
            )));
        }
        let before = serde_json::to_value(&value.record)?;
        value.record.address = Some(terminal.address.clone());
        value.record.terminal = Some(json!({
            "address":terminal.address,"state":terminal.state,"pid":terminal.pid,
            "exit_code":terminal.exit_code,"reason":terminal.reason,"status":terminal.status,
            "turn":terminal.turn,"reported":terminal.reported,
        }));
        value.record.last_error = None;
        if terminal.state == "finished" {
            // Separate completed invocation from teardown; verification is
            // still not_run, even when the executable exits with status zero.
            value.record.launch_state = "cleanup_pending".into();
            value.record.updated_at_ms = now_ms();
            store::save(&self.store, value, "session.exited").await?;
            self.finish(value).await
        } else {
            value.record.launch_state = "running".into();
            if serde_json::to_value(&value.record)? != before {
                value.record.updated_at_ms = now_ms();
                store::save(&self.store, value, "session.observed").await?;
            }
            Ok(())
        }
    }

    async fn finish(&self, value: &mut StoredSession) -> Result<()> {
        if value.request.resources.enforcement == EnforcementMode::Required {
            resources::stop_enforced_job(&value.launch_id, &self.enforcement)
                .await
                .map_err(|error| SessionError::Unavailable(error.to_string()))?;
        }
        value.record.launch_state = "finished".into();
        value.record.reservation_held = false;
        value.record.last_error = None;
        value.record.updated_at_ms = now_ms();
        store::save(&self.store, value, "session.retired").await
    }

    /// Resolve only an owned, currently live terminal, checking the immutable
    /// core identity before handing it to the existing framed attachment path.
    pub async fn terminal_target(&self, id: &str) -> Result<(Herdr, herdr::TerminalIdentity)> {
        let value = store::get(&self.store, id).await?;
        if !value.record.reservation_held || value.record.launch_state != "running" {
            return Err(SessionError::Conflict(
                "session is not a confirmed live terminal".into(),
            ));
        }
        let identity = value.identity()?;
        let current = self.herdr.get(&identity).await?;
        if current.terminal.state != "live" {
            return Err(SessionError::Conflict("terminal is no longer live".into()));
        }
        Ok((self.herdr.clone(), identity))
    }

    pub async fn read(&self, id: &str, lines: usize) -> Result<herdr::ReadResult> {
        if lines == 0 || lines > 10_000 {
            return Err(SessionError::Invalid(
                "lines must be between 1 and 10000".into(),
            ));
        }
        let value = store::get(&self.store, id).await?;
        Ok(self.herdr.read(&value.identity()?, lines).await?)
    }

    pub async fn events(&self, id: &str) -> Result<herdr::EventSubscription> {
        let value = store::get(&self.store, id).await?;
        let identity = value.identity()?;
        let subscription = self
            .herdr
            .events(&SubscribeRequest {
                terminal: Some(identity.address),
                labels: self.labels(&value),
            })
            .await?;
        if subscription.hello.core.id != identity.core_id {
            return Err(SessionError::Uncertain(
                "Herdr core identity changed".into(),
            ));
        }
        Ok(subscription)
    }

    pub async fn send(&self, id: &str, request: SessionSendRequest) -> Result<Value> {
        if request.text.is_empty() || request.text.len() > 128 * 1024 || request.text.contains('\0')
        {
            return Err(SessionError::Invalid(
                "input must contain 1-131072 bytes without NUL".into(),
            ));
        }
        let _guard = self.operations.lock().await;
        let value = store::get(&self.store, id).await?;
        let identity = value.identity()?;
        if let Some(response) = self
            .operation(id, &request.operation_id, "send", &request.text)
            .await?
        {
            return Ok(response);
        }
        let response = self
            .herdr
            .send(
                &identity,
                &herdr::SendRequest {
                    text: request.text,
                    force: false,
                    only_if: None,
                },
            )
            .await;
        self.complete_operation(
            id,
            &request.operation_id,
            response.map(|value| serde_json::to_value(value).expect("serializable Herdr response")),
        )
        .await
    }

    pub async fn interrupt(&self, id: &str, request: SessionActionRequest) -> Result<Value> {
        let _guard = self.operations.lock().await;
        let value = store::get(&self.store, id).await?;
        let identity = value.identity()?;
        if let Some(response) = self
            .operation(id, &request.operation_id, "interrupt", &())
            .await?
        {
            return Ok(response);
        }
        let response = self.herdr.interrupt(&identity).await;
        self.complete_operation(
            id,
            &request.operation_id,
            response.map(|value| serde_json::to_value(value).expect("serializable Herdr response")),
        )
        .await
    }

    pub async fn kill(&self, id: &str, request: SessionActionRequest) -> Result<SessionRecord> {
        let _guard = self.operations.lock().await;
        let mut value = store::get(&self.store, id).await?;
        if value.record.launch_state == "queued" {
            validate_id(&request.operation_id)?;
            let operation =
                store::cancel_queued(&self.store, id, &request.operation_id, &digest(&())?).await?;
            return match operation {
                store::Operation::Complete(response) => Ok(serde_json::from_value(response)?),
                store::Operation::Conflict => Err(SessionError::Conflict(
                    "operation ID was reused with another action or payload".into(),
                )),
                store::Operation::Uncertain => Err(SessionError::Uncertain(
                    "this cancellation was already attempted; inspect its durable operation".into(),
                )),
                store::Operation::New => Err(SessionError::Uncertain(
                    "queued cancellation did not commit a result".into(),
                )),
            };
        }
        if let Some(response) = self
            .operation(id, &request.operation_id, "kill", &())
            .await?
        {
            return Ok(serde_json::from_value(response)?);
        }
        if value.record.reservation_held {
            let identity = match value.identity() {
                Ok(identity) => identity,
                Err(error) => {
                    store::finish_operation(&self.store, id, &request.operation_id, None).await?;
                    return Err(SessionError::Uncertain(error.to_string()));
                }
            };
            match self.herdr.kill(&identity).await {
                Ok(snapshot) => {
                    if let Err(error) = self.apply_terminal(&mut value, &snapshot.terminal).await {
                        store::finish_operation(&self.store, id, &request.operation_id, None)
                            .await?;
                        return Err(error);
                    }
                }
                Err(error) => {
                    store::finish_operation(&self.store, id, &request.operation_id, None).await?;
                    return Err(SessionError::Uncertain(error.to_string()));
                }
            }
        }
        store::finish_operation(
            &self.store,
            id,
            &request.operation_id,
            Some(&serde_json::to_value(&value.record)?),
        )
        .await?;
        Ok(value.record)
    }

    /// The operator inspected this operation and accepts its unknown outcome.
    /// This does not assert success, replay input, release a reservation, or
    /// alter the underlying operation's permanent replay protection.
    pub async fn acknowledge_operation(
        &self,
        id: &str,
        operation_id: &str,
        note: String,
    ) -> Result<SessionRecord> {
        validate_id(id)?;
        validate_id(operation_id)?;
        let note = note.trim();
        if note.is_empty() || note.len() > 2048 || note.contains('\0') {
            return Err(SessionError::Invalid(
                "acknowledgement note must contain 1-2048 UTF-8 bytes without NUL".into(),
            ));
        }
        let _guard = self.operations.lock().await;
        store::get(&self.store, id).await?;
        match store::acknowledge_operation(&self.store, id, operation_id, note).await? {
            store::Acknowledgement::Recorded => Ok(store::get(&self.store, id).await?.record),
            store::Acknowledgement::NotFound => Err(SessionError::NotFound(format!(
                "operation {operation_id} in session {id}"
            ))),
            store::Acknowledgement::KnownOutcome => Err(SessionError::Conflict(
                "this operation already has a known result".into(),
            )),
            store::Acknowledgement::Conflict => Err(SessionError::Conflict(
                "this operation was already acknowledged with a different note".into(),
            )),
        }
    }

    async fn operation(
        &self,
        id: &str,
        operation_id: &str,
        kind: &str,
        payload: &impl Serialize,
    ) -> Result<Option<Value>> {
        validate_id(operation_id)?;
        match store::begin_operation(&self.store, id, operation_id, kind, &digest(payload)?).await?
        {
            store::Operation::New => Ok(None),
            store::Operation::Complete(value) => Ok(Some(value)),
            store::Operation::Conflict => Err(SessionError::Conflict(
                "operation ID was reused with another action or payload".into(),
            )),
            store::Operation::Uncertain => Err(SessionError::Uncertain(
                "this operation was already attempted; its input will not be sent twice".into(),
            )),
        }
    }

    async fn complete_operation(
        &self,
        id: &str,
        operation_id: &str,
        result: herdr::Result<Value>,
    ) -> Result<Value> {
        match result {
            Ok(value) => {
                store::finish_operation(&self.store, id, operation_id, Some(&value)).await?;
                Ok(value)
            }
            Err(error) => {
                store::finish_operation(&self.store, id, operation_id, None).await?;
                Err(SessionError::Uncertain(error.to_string()))
            }
        }
    }
}

/// Keep the socket short even when the installation state lives deep in a home
/// directory. The final directory is owner-checked and 0700, and the endpoint
/// includes the canonical installation path and requested session.
fn owned_herdr_socket(state_dir: &Path, session: &str) -> Result<PathBuf> {
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no arguments or memory preconditions.
        let uid = unsafe { libc::geteuid() };
        let root = PathBuf::from(format!("/tmp/goblins-hc-{uid}"));
        private_dir(&root)?;
        let mut hash = Sha256::new();
        hash.update(state_dir.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(session.as_bytes());
        Ok(root.join(format!("{}.sock", &hex::encode(hash.finalize())[..32])))
    }
    #[cfg(not(unix))]
    Err(SessionError::Unavailable(
        "Herdr endpoint ownership requires Linux, macOS, or WSL2".into(),
    ))
}

fn new_record(request: &SessionStartRequest) -> SessionRecord {
    let now = now_ms();
    SessionRecord {
        id: request.id.clone(),
        cwd: request.cwd.clone(),
        core_id: None,
        address: None,
        launch_state: "queued".into(),
        resources: request.resources.clone(),
        priority: request.priority,
        queue_reasons: Vec::new(),
        terminal: None,
        verification: "not_run".into(),
        reservation_held: false,
        last_error: None,
        unresolved_operations: Vec::new(),
        created_at_ms: now,
        updated_at_ms: now,
    }
}

fn reservations(values: &[StoredSession]) -> Vec<ResourceRequest> {
    values
        .iter()
        .filter(|value| value.record.reservation_held)
        .map(|value| value.request.resources.clone())
        .collect()
}

fn validate_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id == "."
        || id == ".."
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    {
        return Err(SessionError::Invalid(
            "identifiers must be 1-128 letters, digits, -, _, or .".into(),
        ));
    }
    Ok(())
}

fn digest(value: &impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(value)?)))
}
