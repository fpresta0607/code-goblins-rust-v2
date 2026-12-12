//! Verification receipts and explicit shipping over existing repository tools.
//! A zero exit is accepted only while the actual worktree fingerprint is fresh.

mod delivery;
mod product;
mod train;
pub(crate) use delivery::SCHEMA as DELIVERY_SCHEMA;
pub use delivery::{CommitRecord, CommitRequest, MergeRecord, MergeRequest, SaveFile};
pub use train::{UpdateRecord, UpdateRequest, train_git_version};

pub(crate) const SCHEMA: Schema = Schema {
    module: "gates",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS gates_v1(project_id TEXT NOT NULL,id TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),PRIMARY KEY(project_id,id));
          CREATE TABLE IF NOT EXISTS ships_v1(project_id TEXT NOT NULL,operation_id TEXT NOT NULL,digest TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),PRIMARY KEY(project_id,operation_id));
          CREATE TABLE IF NOT EXISTS ship_fence_v1(singleton INTEGER PRIMARY KEY CHECK(singleton=1),token INTEGER NOT NULL);
          INSERT OR IGNORE INTO ship_fence_v1 VALUES(1,0);
          CREATE INDEX IF NOT EXISTS gates_unsettled_v1 ON gates_v1(project_id,id) WHERE json_extract(data,'$.record.status') IN ('dispatching','queued','running','cancelling');",
        "CREATE TABLE product_runs_v1(
            id TEXT PRIMARY KEY, project_id TEXT NOT NULL, chat_id TEXT NOT NULL, gate_id TEXT NOT NULL,
            product_digest TEXT NOT NULL, command TEXT NOT NULL, exit_code INTEGER,
            output_digest TEXT, stdout_digest TEXT, stderr_digest TEXT, finished_at_ms INTEGER NOT NULL
        );",
        "ALTER TABLE product_runs_v1 ADD COLUMN is_memory_capped INTEGER NOT NULL DEFAULT 0;",
    ],
};

#[derive(Debug, thiserror::Error)]
#[error("delivery operation not found")]
pub struct OperationNotFound;

#[derive(Debug, thiserror::Error)]
#[error(
    "task {task_id} is {reason}, so the owner approves head {head} in the Command Center before it merges; the owner records decision {sha256} for project {project_id}"
)]
pub struct CriticalMergeRefused {
    pub task_id: String,
    pub project_id: String,
    pub reason: String,
    pub head: String,
    pub sha256: String,
}

#[derive(Debug, thiserror::Error)]
#[error(
    "the merge train of project {project_id} is held by the owner ({reason}), so nothing in it merges until he releases it"
)]
pub struct MergeHeld {
    pub project_id: String,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
#[error(
    "the remote rejected the push: branch `{0}` already exists on the remote with different commits; {1}. Use a new branch name or reconcile it with the remote"
)]
struct PushRejected(String, String);

use crate::{
    harness::{ChatService, run_product_command},
    projects::{ProjectService, bounded_text, git_read, is_default_branch, run_read, validate_id},
    resources::ResourceRequest,
    session::{SessionError, SessionService, SessionStartRequest},
    state::{Schema, StateError, StateStore, now_ms},
    tasks::MAX_PRODUCT_STREAM,
    workspace::{self, Repo, WorkspaceFingerprint},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{process::Command, sync::Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunGate {
    pub id: String,
    pub argv: Vec<String>,
    #[serde(default)]
    pub resources: ResourceRequest,
    #[serde(default)]
    pub priority: i32,
    /// Caller-supplied identity of toolchain/configuration inputs outside Git.
    #[serde(default = "default_environment")]
    pub environment_digest: String,
}
fn default_environment() -> String {
    "local-default-v1".into()
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<Uuid>,
    pub id: String,
    pub project_id: String,
    pub session_id: String,
    pub status: String,
    pub command: Vec<String>,
    pub verified_fingerprint: Option<String>,
    pub head: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub error: Option<String>,
    pub input: WorkspaceFingerprint,
    pub environment_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_digest: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredGate {
    record: GateRecord,
    request: SessionStartRequest,
    digest: String,
    #[serde(default)]
    cancel_operation: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    product_folders: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipRequest {
    pub operation_id: String,
    pub gate_id: String,
    pub title: String,
    pub body: String,
    #[serde(default = "default_true")]
    pub draft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}
fn default_true() -> bool {
    true
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShipRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<Uuid>,
    pub operation_id: String,
    pub project_id: String,
    pub gate_id: String,
    pub head: String,
    pub state: String,
    pub url: Option<String>,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub fence: u64,
}
pub(crate) fn gh_command(cwd: &Path) -> Command {
    let mut command = Command::new("gh");
    command.current_dir(cwd);
    command
}

async fn remote_installation(repo: &Repo, branch: &str) -> Result<Uuid> {
    let reference = format!("refs/heads/{branch}");
    let listing = git_read(repo, &["ls-remote", "--refs", "origin", &reference], 4096)
        .await?
        .checked()?;
    let listing = std::str::from_utf8(&listing)?;
    let (head, name) = listing
        .trim_end()
        .split_once('\t')
        .context("no remote ref")?;
    ensure!(
        name == reference
            && matches!(head.len(), 40 | 64)
            && head.bytes().all(|b| b.is_ascii_hexdigit()),
        "unexpected remote ref"
    );
    git_read(
        repo,
        &[
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "origin",
            head,
        ],
        64 * 1024,
    )
    .await?
    .checked()?;
    let trailer = git_read(
        repo,
        &[
            "--no-replace-objects",
            "show",
            "--no-patch",
            "--format=%(trailers:key=Goblins-Installation,valueonly)",
            head,
        ],
        4096,
    )
    .await?
    .checked()?;
    Ok(Uuid::parse_str(std::str::from_utf8(&trailer)?.trim())?)
}

pub struct GateService {
    store: StateStore,
    sessions: Arc<SessionService>,
    projects: Arc<ProjectService>,
    chats: Arc<ChatService>,
    mutations: Mutex<()>,
    shipping: Mutex<()>,
    product_runs: product::Runs,
}

fn has_finished_build(status: &str) -> bool {
    matches!(
        status,
        "passed" | "failed" | "cancelled" | "stale" | "product_unavailable"
    )
}

fn remove_build(state: &Path, project: &str, session: &str) -> Result<()> {
    validate_id(project)?;
    validate_id(session)?;
    let build = product::location(state, project)
        .join("product-builds")
        .join(session);
    match std::fs::remove_dir_all(build) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(Into::into),
    }
}

impl GateService {
    pub async fn open(
        sessions: Arc<SessionService>,
        projects: Arc<ProjectService>,
        chats: Arc<ChatService>,
    ) -> Result<Arc<Self>> {
        let store = sessions.store.clone();
        store.call(|db,_| {
            let mut statement=db.prepare("SELECT data FROM ships_v1")?;
            let saved=statement.query_map([],|r|r.get::<_,String>(0))?.collect::<std::result::Result<Vec<_>,_>>()?;
            drop(statement);
            for text in saved {
                let mut record:ShipRecord=serde_json::from_str(&text)?;
                if record.state=="pending" {
                    record.state="uncertain".into();record.error=Some("controller restarted during shipping; inspect remote branch and pull request before retrying".into());
                    db.execute("UPDATE ships_v1 SET data=?1 WHERE project_id=?2 AND operation_id=?3",params![serde_json::to_string(&record)?,record.project_id,record.operation_id])?;
                }
            }
            Ok(())
        }).await?;
        let builds = store.call(|db, _| {
            let mut statement = db.prepare(
                "SELECT project_id,json_extract(data,'$.record.session_id'),json_extract(data,'$.record.status')
                 FROM gates_v1 WHERE json_array_length(data,'$.product_folders')>0",
            )?;
            let mut builds = Vec::new();
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                if has_finished_build(&row.get::<_, String>(2)?) {
                    builds.push((row.get::<_, String>(0)?, row.get::<_, String>(1)?));
                }
            }
            Ok(builds)
        }).await?;
        let state = sessions.state_dir.clone();
        tokio::task::spawn_blocking(move || {
            for (project, session) in builds {
                remove_build(&state, &project, &session)?;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await??;
        delivery::initialize(&store, &projects).await?;
        Ok(Arc::new(Self {
            store,
            sessions,
            projects,
            chats,
            mutations: Mutex::new(()),
            shipping: Mutex::new(()),
            product_runs: product::Runs::default(),
        }))
    }
    pub async fn list(&self, project_id: &str) -> Result<Vec<GateRecord>> {
        self.projects.get(project_id).await?;
        Ok(self
            .select(
                "SELECT data FROM gates_v1 WHERE project_id=?1 ORDER BY id",
                vec![project_id.to_owned()],
            )
            .await?
            .into_iter()
            .map(|g| g.record)
            .collect())
    }
    pub async fn recorded(&self, project_id: &str) -> Result<Vec<GateRecord>> {
        Ok(self
            .select(
                "SELECT data FROM gates_v1 WHERE project_id=?1 ORDER BY id",
                vec![project_id.to_owned()],
            )
            .await?
            .into_iter()
            .map(|gate| gate.record)
            .collect())
    }
    pub async fn get(&self, project_id: &str, id: &str) -> Result<GateRecord> {
        self.projects.get(project_id).await?;
        Ok(self
            .stored(project_id, id)
            .await?
            .context("verification gate does not exist")?
            .record)
    }
    pub async fn run(&self, project_id: &str, request: RunGate) -> Result<GateRecord> {
        self.run_with_product(project_id, request, Vec::new()).await
    }

    pub(crate) async fn run_with_product(
        &self,
        project_id: &str,
        request: RunGate,
        product_folders: Vec<String>,
    ) -> Result<GateRecord> {
        validate_id(&request.id)?;
        bounded_text(&request.environment_digest, 512, false)?;
        ensure!(!request.argv.is_empty(), "verification command is required");
        request.resources.validate()?;
        let project = self.projects.get(project_id).await?;
        let request_bytes = if product_folders.is_empty() {
            serde_json::to_vec(&request)?
        } else {
            serde_json::to_vec(&(&request, &product_folders))?
        };
        let digest = hex::encode(Sha256::digest(request_bytes));
        let _guard = self.mutations.lock().await;
        if let Some(old) = self.stored(project_id, &request.id).await? {
            ensure!(
                old.digest == digest,
                "gate id is already bound to another request"
            );
            return Ok(old.record);
        }
        self.ensure_writers_idle(&project.cwd, None).await?;
        let repo = self.projects.repo(&project.cwd).await?;
        let input = tokio::task::spawn_blocking(move || workspace::fingerprint(&repo)).await??;
        let session_id = format!("gate-{}", Uuid::new_v4());
        let mounts = product::prepare(
            &self.sessions.state_dir,
            project_id,
            &session_id,
            &project.cwd,
            &product_folders,
        )?;
        let now = now_ms();
        let mut command = request.argv.clone();
        if command[0].contains('/') {
            command[0] = crate::controller::executable_path(Path::new(&command[0]), &project.cwd)?
                .to_string_lossy()
                .into_owned();
        }
        let measured_as = project
            .cwd
            .strip_prefix(self.sessions.state_dir.join("worktrees"))
            .ok()
            .and_then(|inside| inside.components().next())
            .and_then(|parent| parent.as_os_str().to_str())
            .unwrap_or(project_id)
            .to_owned();
        let largest_build = self
            .store
            .call(move |db, _| crate::storage::largest_build_bytes(db, &measured_as))
            .await?;
        let mut resources = request.resources;
        resources.disk_bytes = resources.disk_bytes.max(largest_build);
        let session = SessionStartRequest {
            id: session_id.clone(),
            cwd: project.cwd.clone(),
            argv: product::bounded_build(
                &product::location(&self.sessions.state_dir, project_id),
                &session_id,
                &project.cwd,
                &product_folders,
                self.chats
                    .gate_launch(project_id, &project.cwd, &command, &mounts)
                    .await?,
            )?,
            resources,
            priority: request.priority,
        };
        let normalized = self.sessions.normalize_request(session)?;
        let record = GateRecord {
            installation_id: Some(self.sessions.installation_id()),
            id: request.id,
            project_id: project_id.into(),
            session_id,
            status: "dispatching".into(),
            command,
            verified_fingerprint: None,
            head: None,
            created_at_ms: now,
            updated_at_ms: now,
            error: None,
            input,
            environment_digest: request.environment_digest,
            product_digest: None,
        };
        let mut stored = StoredGate {
            record,
            request: normalized,
            digest,
            cancel_operation: None,
            product_folders,
        };
        {
            let _admission = self.sessions.hold_admission().await;
            self.sessions.ensure_accepting()?;
            self.save(&stored).await?; // Durable intent before enqueue; restart can finish it.
        }
        self.sessions.start(stored.request.clone()).await?;
        stored.record.status = "queued".into();
        self.save(&stored).await?;
        Ok(stored.record)
    }
    pub async fn tick(&self) -> Result<()> {
        let _guard = self.mutations.lock().await;
        for mut gate in self
            .select(
                "SELECT data FROM gates_v1 WHERE json_extract(data,'$.record.status') IN ('dispatching','queued','running','cancelling') ORDER BY project_id,id",
                Vec::new(),
            )
            .await?
        {
            if let Err(error) = self.advance_gate(&mut gate).await {
                if matches!(error.downcast_ref::<SessionError>(), Some(SessionError::Stopping)) {
                    return Ok(());
                }
                gate.record.status = "uncertain".into();
                gate.record.error = Some(format!(
                    "verification could not be reconciled; inspect this gate before another invocation: {error}"
                ));
                gate.record.updated_at_ms = now_ms();
                self.save(&gate).await?;
            }
        }
        Ok(())
    }
    async fn advance_gate(&self, gate: &mut StoredGate) -> Result<()> {
        if let Some(operation) = gate.cancel_operation.clone() {
            if gate.record.status == "cancelling" {
                self.advance_cancel(gate, &operation).await?;
            }
            return Ok(());
        }
        if !["dispatching", "queued", "running"].contains(&gate.record.status.as_str()) {
            return Ok(());
        }
        if gate.record.status == "dispatching" {
            self.sessions.start(gate.request.clone()).await?;
            gate.record.status = "queued".into();
            self.save(gate).await?;
        }
        let before = gate.record.clone();
        let session = self
            .sessions
            .status_matching(&gate.record.session_id, &gate.request)
            .await?;
        match session.launch_state.as_str() {
            "queued" => gate.record.status = "queued".into(),
            "running" => gate.record.status = "running".into(),
            "uncertain" => {
                gate.record.status = "uncertain".into();
                gate.record.error = Some("verification invocation needs reconciliation".into());
            }
            "cancelled" => gate.record.status = "cancelled".into(),
            "finished" => {
                let code = session
                    .terminal
                    .as_ref()
                    .and_then(|t| t.get("exit_code"))
                    .and_then(Value::as_i64);
                if !session.unresolved_operations.is_empty() {
                    gate.record.status = "uncertain".into();
                    gate.record.error =
                        Some("verification has an unresolved control operation".into());
                } else if code == Some(0) {
                    let repo = self.projects.repo(&gate.request.cwd).await?;
                    let scanned = tokio::task::spawn_blocking(move || {
                        Ok::<_, anyhow::Error>((
                            workspace::fingerprint(&repo)?,
                            workspace::inspect(&repo)?,
                        ))
                    })
                    .await?;
                    match scanned {
                        Ok((current, info)) if current == gate.record.input => {
                            let captured = if gate.product_folders.is_empty() {
                                Ok(None)
                            } else {
                                let root = product::location(
                                    &self.sessions.state_dir,
                                    &gate.record.project_id,
                                );
                                let session = gate.record.session_id.clone();
                                let folders = gate.product_folders.clone();
                                tokio::task::spawn_blocking(move || {
                                    product::seal(&root, &session, &folders)
                                })
                                .await?
                                .map(Some)
                            };
                            match captured {
                                Ok(digest) => {
                                    gate.record.status = "passed".into();
                                    gate.record.verified_fingerprint = Some(current.digest);
                                    gate.record.head = info.head;
                                    gate.record.error = None;
                                    gate.record.product_digest = digest;
                                }
                                Err(error) => {
                                    gate.record.status = "product_unavailable".into();
                                    gate.record.error = Some(error.to_string());
                                }
                            }
                        }
                        Ok(_) => {
                            gate.record.status = "stale".into();
                            gate.record.error = Some(
                                "files changed while the command ran; run verification again"
                                    .into(),
                            );
                        }
                        Err(_) => {
                            gate.record.status = "stale".into();
                            gate.record.error = Some(
                                "worktree could not be fingerprinted after verification".into(),
                            );
                        }
                    }
                } else {
                    gate.record.status = "failed".into();
                    gate.record.error = Some(format!(
                        "verification command exited with {}",
                        code.map_or("an unknown outcome".into(), |v| v.to_string())
                    ));
                }
            }
            _ => return Ok(()),
        }
        if gate.record == before {
            return Ok(());
        }
        gate.record.updated_at_ms = now_ms();
        self.save(gate).await?;
        Ok(())
    }
    pub async fn cancel(
        &self,
        project_id: &str,
        gate_id: &str,
        operation_id: &str,
    ) -> Result<GateRecord> {
        validate_id(operation_id)?;
        self.projects.get(project_id).await?;
        let _guard = self.mutations.lock().await;
        let mut gate = self
            .stored(project_id, gate_id)
            .await?
            .context("verification gate does not exist")?;
        if let Some(saved) = &gate.cancel_operation {
            ensure!(
                saved == operation_id,
                "gate cancellation already has another operation identity"
            );
        }
        if [
            "passed",
            "failed",
            "stale",
            "cancelled",
            "uncertain",
            "product_unavailable",
        ]
        .contains(&gate.record.status.as_str())
        {
            return Ok(gate.record);
        }
        gate.cancel_operation = Some(operation_id.into());
        gate.record.status = "cancelling".into();
        gate.record.updated_at_ms = now_ms();
        self.save(&gate).await?;
        self.advance_cancel(&mut gate, operation_id).await?;
        Ok(gate.record)
    }
    async fn advance_cancel(&self, gate: &mut StoredGate, operation_id: &str) -> Result<()> {
        match self
            .sessions
            .status_matching(&gate.record.session_id, &gate.request)
            .await
        {
            Err(crate::session::SessionError::NotFound(_)) => {
                gate.record.status = "cancelled".into();
                gate.record.error = None;
            }
            Err(error) => {
                gate.record.status = "uncertain".into();
                gate.record.error = Some(format!("gate cancellation needs inspection: {error}"));
            }
            Ok(_) => match self
                .sessions
                .kill(
                    &gate.record.session_id,
                    crate::session::SessionActionRequest {
                        operation_id: operation_id.into(),
                    },
                )
                .await
            {
                Ok(session)
                    if !session.reservation_held && session.unresolved_operations.is_empty() =>
                {
                    gate.record.status = "cancelled".into();
                    gate.record.error = None;
                }
                Ok(_) => {
                    gate.record.status = "uncertain".into();
                    gate.record.error = Some(
                        "gate cancellation is unconfirmed; its session keeps any reservation"
                            .into(),
                    );
                }
                Err(error) => {
                    gate.record.status = "uncertain".into();
                    gate.record.error =
                        Some(format!("gate cancellation needs inspection: {error}"));
                }
            },
        }
        gate.record.updated_at_ms = now_ms();
        self.save(gate).await
    }
    pub async fn assert_fresh(&self, project_id: &str, gate_id: &str) -> Result<GateRecord> {
        let gate = self.get(project_id, gate_id).await?;
        ensure!(gate.status == "passed", "gate has not passed");
        let project = self.projects.get(project_id).await?;
        self.ensure_writers_idle(&project.cwd, None).await?;
        let repo = self.projects.repo(&project.cwd).await?;
        let (fingerprint, info) = tokio::task::spawn_blocking(move || {
            Ok::<_, anyhow::Error>((workspace::fingerprint(&repo)?, workspace::inspect(&repo)?))
        })
        .await??;
        ensure!(
            gate.verified_fingerprint.as_deref() == Some(fingerprint.digest.as_str())
                && gate.head == info.head,
            "verification receipt is stale; files or HEAD changed"
        );
        Ok(gate)
    }
    pub(crate) async fn run_product(
        &self,
        project_id: &str,
        gate_id: &str,
        chat_id: &str,
        path: &str,
        arguments: &[String],
    ) -> Result<Value> {
        let run = self.product_runs.begin(chat_id)?;
        let gate = self.get(project_id, gate_id).await?;
        ensure!(gate.status == "passed", "gate has not passed");
        let digest = gate
            .product_digest
            .as_ref()
            .context("this gate has no built product")?;
        let snapshot = product::location(&self.sessions.state_dir, project_id)
            .join("products")
            .join(&gate.session_id);
        let checked = snapshot.clone();
        let expected = digest.clone();
        let (_run, ()) = run
            .through(move || product::verify(&checked, &expected))
            .await?;
        let launch = product::command(&snapshot, path, arguments)?;
        let sandbox = self.chats.sandbox().product_launch(&snapshot, launch)?;
        let ran = run_product_command(sandbox, MAX_PRODUCT_STREAM, Duration::from_secs(30)).await;
        let is_memory_capped = ran.is_ok() && self.chats.sandbox().caps_product_memory();
        let result = ran.and_then(|ran| {
            for stream in [&ran.stdout, &ran.stderr] {
                let text = String::from_utf8_lossy(stream);
                if !text.is_empty() {
                    bounded_text(&text, MAX_PRODUCT_STREAM, false)?;
                    ensure!(
                        serde_json::to_vec(&text)?.len() <= MAX_PRODUCT_STREAM + 2,
                        "product output cannot fit in a text attachment after JSON encoding"
                    );
                }
            }
            Ok(ran)
        });
        let receipt = Uuid::new_v4().to_string();
        let id = receipt.clone();
        let project = project_id.to_owned();
        let chat = chat_id.to_owned();
        let gate = gate_id.to_owned();
        let product = digest.clone();
        let argv = serde_json::to_string(
            &std::iter::once(path)
                .chain(arguments.iter().map(String::as_str))
                .collect::<Vec<_>>(),
        )?;
        let (status, output, stdout, stderr) = match &result {
            Ok(ran) => {
                let mut hash = Sha256::new();
                workspace::framed(&mut hash, &ran.stdout);
                workspace::framed(&mut hash, &ran.stderr);
                let stream = |bytes: &[u8]| {
                    hex::encode(Sha256::digest(String::from_utf8_lossy(bytes).as_bytes()))
                };
                (
                    Some(ran.status),
                    Some(hex::encode(hash.finalize())),
                    Some(stream(&ran.stdout)),
                    Some(stream(&ran.stderr)),
                )
            }
            Err(_) => (None, None, None, None),
        };
        self.store
            .call(move |db, clock| {
                db.execute(
                    "INSERT INTO product_runs_v1 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                    params![
                        id,
                        project,
                        chat,
                        gate,
                        product,
                        argv,
                        status,
                        output,
                        stdout,
                        stderr,
                        clock.now_ms(),
                        is_memory_capped
                    ],
                )?;
                Ok(())
            })
            .await?;
        let result = result?;
        Ok(serde_json::json!({
            "receipt_id": receipt,
            "product_digest": digest,
            "exit_code": result.status,
            "output": String::from_utf8_lossy(&result.stdout),
            "stderr": String::from_utf8_lossy(&result.stderr),
            "memory_capped": is_memory_capped,
        }))
    }

    pub async fn ship(&self, project_id: &str, request: ShipRequest) -> Result<ShipRecord> {
        validate_id(&request.operation_id)?;
        bounded_text(&request.title, 256, false)?;
        bounded_text(&request.body, 64 * 1024, true)?;
        self.store
            .call(|db, _| crate::away::require_readable(db))
            .await?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let _guard = self.shipping.lock().await;
        let project = self.projects.get(project_id).await?;
        if let Some((old_digest, record)) =
            self.ship_record(project_id, &request.operation_id).await?
        {
            ensure!(
                old_digest == digest,
                "ship operation id belongs to a different request"
            );
            return Ok(record);
        }
        let gate = self.assert_fresh(project_id, &request.gate_id).await?;
        let head = gate.head.context("shipping requires a committed HEAD")?;
        let repo = self.projects.repo(&project.cwd).await?;
        let inspected = repo.clone();
        let info = tokio::task::spawn_blocking(move || workspace::inspect(&inspected)).await??;
        let branch = match &request.branch {
            Some(branch) => {
                bounded_text(branch, 256, false)?;
                ensure!(!branch.starts_with('-'), "invalid branch name");
                git_read(&repo, &["check-ref-format", "--branch", branch], 4096)
                    .await?
                    .checked()?;
                branch.clone()
            }
            None => info
                .branch
                .context("create a named branch before shipping this detached worktree")?,
        };
        ensure!(
            !is_default_branch(&repo, &branch).await?,
            "shipping requires a task branch, not the default branch"
        );
        let clean = git_read(
            &repo,
            &[
                "status",
                "--porcelain",
                "--untracked-files=normal",
                "--ignore-submodules=all",
            ],
            1024 * 1024,
        )
        .await?
        .checked()?;
        ensure!(
            clean.is_empty(),
            "commit the verified changes and run verification again before shipping"
        );
        let mut record = ShipRecord {
            branch: Some(branch.clone()),
            installation_id: Some(self.sessions.installation_id()),
            operation_id: request.operation_id.clone(),
            project_id: project_id.into(),
            gate_id: request.gate_id.clone(),
            head: head.clone(),
            state: "pending".into(),
            url: None,
            error: None,
            created_at_ms: now_ms(),
            fence: 0,
        };
        let to_save = record.clone();
        let digest_to_save = digest.clone();
        record.fence = self
            .store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                crate::away::require_readable(&tx)?;
                crate::tasks::authorize_delivery(&tx, &to_save.project_id, &to_save.gate_id, None)?;
                crate::away::record_act(
                    &tx,
                    &crate::away::Act::Delivery {
                        operation: "ship".into(),
                        project_id: to_save.project_id.clone(),
                        operation_id: to_save.operation_id.clone(),
                    },
                    clock.now_ms(),
                )?;
                tx.execute(
                    "UPDATE ship_fence_v1 SET token=token+1 WHERE singleton=1",
                    [],
                )?;
                let token: i64 = tx.query_row(
                    "SELECT token FROM ship_fence_v1 WHERE singleton=1",
                    [],
                    |r| r.get(0),
                )?;
                let mut saved = to_save;
                saved.fence = token as u64;
                tx.execute(
                    "INSERT INTO ships_v1 VALUES(?1,?2,?3,?4)",
                    params![
                        saved.project_id,
                        saved.operation_id,
                        digest_to_save,
                        serde_json::to_string(&saved)?
                    ],
                )?;
                tx.commit()?;
                Ok(token as u64)
            })
            .await?;
        let outcome = self
            .perform_ship(repo.source_checkout(), &branch, &request, &record)
            .await;
        match outcome {
            Ok(url) => {
                record.state = "created".into();
                record.url = Some(url);
            }
            Err(error) if error.is::<PushRejected>() => {
                record.state = "failed".into();
                record.error = Some(error.to_string());
            }
            Err(_) => {
                record.state = "uncertain".into();
                record.error=Some("shipping stopped after durable intent; inspect the branch and pull request before taking another action".into());
            }
        }
        self.save_ship(&record).await?;
        Ok(record)
    }
    async fn perform_ship(
        &self,
        cwd: &std::path::Path,
        branch: &str,
        request: &ShipRequest,
        record: &ShipRecord,
    ) -> Result<String> {
        self.assert_ship_fence(record).await?;
        self.assert_fresh(&record.project_id, &request.gate_id)
            .await?;
        let push = format!("{}:refs/heads/{branch}", record.head);
        let repo = self.projects.repo(cwd).await?;
        let mut pushing = Command::from(repo.git_command());
        let pushed = run_read(
            pushing.args(["push", "--porcelain", "origin", &push]),
            128 * 1024,
            Duration::from_secs(120),
        )
        .await?;
        if pushed.status == 1
            && String::from_utf8_lossy(&pushed.stdout)
                .lines()
                .any(|line| line.starts_with('!') && line.contains("[rejected]"))
        {
            let origin = match remote_installation(&repo, branch).await {
                Ok(id) => format!("the remote commit records installation {id}"),
                Err(_) => "the originating installation is unknown".into(),
            };
            return Err(PushRejected(branch.into(), origin).into());
        }
        pushed.checked()?;
        self.assert_ship_fence(record).await?;
        self.assert_fresh(&record.project_id, &request.gate_id)
            .await?;
        let existing = run_read(
            gh_command(cwd).args(["pr", "view", branch, "--json", "url,headRefOid"]),
            64 * 1024,
            Duration::from_secs(30),
        )
        .await?;
        if existing.status == 0 {
            let value: Value = serde_json::from_slice(&existing.stdout)?;
            ensure!(
                value["headRefOid"].as_str() == Some(record.head.as_str()),
                "existing PR head differs from verified commit"
            );
            return value["url"]
                .as_str()
                .map(str::to_owned)
                .context("PR URL missing");
        }
        let directory = self.sessions.state_dir.join("shipping");
        crate::controller::private_dir(&directory)?;
        let plain = directory.join(format!("{}.md", Uuid::new_v4()));
        {
            use std::io::Write;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&plain)?;
            file.write_all(request.body.as_bytes())?;
            file.sync_all()?;
        }
        let mut command = Command::new("gh");
        command
            .current_dir(cwd)
            .args([
                "pr",
                "create",
                "--head",
                branch,
                "--title",
                &request.title,
                "--body-file",
            ])
            .arg(&plain);
        if request.draft {
            command.arg("--draft");
        }
        let result = run_read(&mut command, 64 * 1024, Duration::from_secs(120)).await;
        let _ = std::fs::remove_file(plain);
        let output = result?.checked()?;
        let url = String::from_utf8(output)?.trim().to_owned();
        let parsed = url::Url::parse(&url)?;
        ensure!(
            parsed.scheme() == "https",
            "gh returned an unexpected PR URL"
        );
        let observed = run_read(
            Command::new("gh")
                .current_dir(cwd)
                .args(["pr", "view", &url, "--json", "headRefOid"]),
            64 * 1024,
            Duration::from_secs(30),
        )
        .await?
        .checked()?;
        let observed: Value = serde_json::from_slice(&observed)?;
        ensure!(
            observed["headRefOid"].as_str() == Some(record.head.as_str()),
            "created PR HEAD differs from the verified commit"
        );
        Ok(url)
    }
    async fn assert_ship_fence(&self, record: &ShipRecord) -> Result<()> {
        let expected = record.fence;
        self.store
            .call(move |db, _| {
                crate::away::require_readable(db)?;
                let token: i64 = db.query_row(
                    "SELECT token FROM ship_fence_v1 WHERE singleton=1",
                    [],
                    |r| r.get(0),
                )?;
                if token as u64 != expected {
                    return Err(StateError::InvalidInput(
                        "shipping ownership changed".into(),
                    ));
                }
                Ok(())
            })
            .await?;
        Ok(())
    }
    pub(crate) async fn may_have_shipped(
        &self,
        project_id: &str,
        operation_id: &str,
    ) -> Result<bool> {
        Ok(self
            .ship_record(project_id, operation_id)
            .await?
            .is_some_and(|(_, record)| matches!(record.state.as_str(), "pending" | "uncertain")))
    }
    pub async fn ship_status(&self, project_id: &str, operation_id: &str) -> Result<ShipRecord> {
        self.ship_record(project_id, operation_id)
            .await?
            .map(|(_, r)| r)
            .ok_or_else(|| OperationNotFound.into())
    }
    async fn ship_record(
        &self,
        project_id: &str,
        operation_id: &str,
    ) -> Result<Option<(String, ShipRecord)>> {
        let p = project_id.to_owned();
        let id = operation_id.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                let found = db
                    .query_row(
                        "SELECT digest,data FROM ships_v1 WHERE project_id=?1 AND operation_id=?2",
                        params![p, id],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                    )
                    .optional()?;
                found
                    .map(|(digest, data)| Ok((digest, serde_json::from_str(&data)?)))
                    .transpose()
            })
            .await?)
    }
    async fn save_ship(&self, record: &ShipRecord) -> Result<()> {
        let record = record.clone();
        self.store
            .call(move |db, _| {
                db.execute(
                    "UPDATE ships_v1 SET data=?3 WHERE project_id=?1 AND operation_id=?2",
                    params![
                        record.project_id,
                        record.operation_id,
                        serde_json::to_string(&record)?
                    ],
                )?;
                Ok(())
            })
            .await?;
        Ok(())
    }
    async fn has_active_writer(&self, cwd: &PathBuf, except: Option<&str>) -> Result<bool> {
        Ok(self.sessions.list().await?.iter().any(|session| {
            session.cwd.starts_with(cwd)
                && Some(session.id.as_str()) != except
                && (session.reservation_held
                    || ["queued", "running", "uncertain"].contains(&session.launch_state.as_str()))
        }))
    }
    async fn ensure_writers_idle(&self, cwd: &PathBuf, except: Option<&str>) -> Result<()> {
        if self.has_active_writer(cwd, except).await? {
            bail!(
                "wait for project sessions to finish or use an isolated worktree before verification/shipping"
            );
        }
        Ok(())
    }
    pub async fn can_edit_files(&self, project_id: &str) -> Result<bool> {
        let project = self.projects.get(project_id).await?;
        Ok(!self.has_active_writer(&project.cwd, None).await?)
    }
    async fn stored(&self, project_id: &str, id: &str) -> Result<Option<StoredGate>> {
        Ok(self
            .select(
                "SELECT data FROM gates_v1 WHERE project_id=?1 AND id=?2",
                vec![project_id.to_owned(), id.to_owned()],
            )
            .await?
            .pop())
    }
    async fn select(&self, sql: &'static str, arguments: Vec<String>) -> Result<Vec<StoredGate>> {
        Ok(self
            .store
            .call(move |db, _| {
                let mut statement = db.prepare(sql)?;
                statement
                    .query_map(rusqlite::params_from_iter(arguments), |r| {
                        r.get::<_, String>(0)
                    })?
                    .map(|r| Ok(serde_json::from_str(&r?)?))
                    .collect()
            })
            .await?)
    }
    async fn save(&self, gate: &StoredGate) -> Result<()> {
        let saved = gate.clone();
        self.store.call(move|db,_|{db.execute("INSERT INTO gates_v1 VALUES(?1,?2,?3) ON CONFLICT(project_id,id) DO UPDATE SET data=excluded.data",params![saved.record.project_id,saved.record.id,serde_json::to_string(&saved)?])?;Ok(())}).await?;
        if !gate.product_folders.is_empty() && has_finished_build(&gate.record.status) {
            let state = self.sessions.state_dir.clone();
            let project = gate.record.project_id.clone();
            let session = gate.record.session_id.clone();
            tokio::task::spawn_blocking(move || remove_build(&state, &project, &session)).await??;
        }
        Ok(())
    }
}
