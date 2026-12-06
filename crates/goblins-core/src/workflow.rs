//! Durable project-level development graphs over the session scheduler.
//!
//! This module never launches a process or interprets a coding harness's tool
//! loop. Each execution node submits one idempotent SessionStartRequest to the
//! sole execution owner. Zero exit status means invocation success only.

use crate::{
    controller::executable_path,
    resources::ResourceRequest,
    session::{
        SessionActionRequest, SessionError, SessionRecord, SessionService, SessionStartRequest,
    },
    state::{StateError, StateStore, now_ms},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};
use thiserror::Error;
use tokio::sync::Mutex;
use uuid::Uuid;

const MODULE_VERSION: i64 = 1;
const MAX_NODES: usize = 128;
const MAX_EDGES: usize = 4096;
const MAX_SPEC_BYTES: usize = 2 * 1024 * 1024;

pub type Result<T> = std::result::Result<T, WorkflowError>;

#[derive(Debug, Error)]
pub enum WorkflowError {
    #[error("invalid workflow: {0}")]
    Invalid(String),
    #[error("workflow conflicts with durable state: {0}")]
    Conflict(String),
    #[error("workflow does not exist: {0}")]
    NotFound(String),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Session(#[from] SessionError),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowSpec {
    #[serde(default)]
    pub title: Option<String>,
    pub nodes: Vec<WorkflowNodeSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowNodeSpec {
    pub id: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub action: WorkflowAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkflowAction {
    Session {
        cwd: PathBuf,
        argv: Vec<String>,
        #[serde(default)]
        resources: ResourceRequest,
        #[serde(default)]
        priority: i32,
    },
    Approval {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowState {
    Running,
    WaitingApproval,
    NeedsAttention,
    Cancelling,
    Cancelled,
    Failed,
    Succeeded,
}

impl WorkflowState {
    fn terminal(self) -> bool {
        matches!(self, Self::Cancelled | Self::Failed | Self::Succeeded)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowNodeState {
    Pending,
    Dispatching,
    Queued,
    Running,
    Uncertain,
    AwaitingApproval,
    Approved,
    Succeeded,
    Failed,
    Blocked,
    Cancelled,
}

impl WorkflowNodeState {
    fn satisfies_dependency(self) -> bool {
        matches!(self, Self::Succeeded | Self::Approved)
    }
    fn blocks_dependency(self) -> bool {
        matches!(self, Self::Failed | Self::Blocked | Self::Cancelled)
    }
    fn has_session(self) -> bool {
        matches!(
            self,
            Self::Dispatching | Self::Queued | Self::Running | Self::Uncertain
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkflowNodeRecord {
    pub id: String,
    pub depends_on: Vec<String>,
    pub session_id: Option<String>,
    pub state: WorkflowNodeState,
    pub exit_code: Option<i64>,
    pub last_error: Option<String>,
    pub approval_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkflowRecord {
    pub id: String,
    pub title: Option<String>,
    pub state: WorkflowState,
    pub nodes: Vec<WorkflowNodeRecord>,
    /// Script/agent exit status is not a freshness-bound verification receipt.
    pub verification: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone)]
struct StoredWorkflow {
    digest: String,
    instance_id: String,
    spec: WorkflowSpec,
    record: WorkflowRecord,
    cancel_requested: bool,
}

/// Keep one instance alongside the single SessionService/controller and share
/// its Arc between API handlers and the scheduler loop.
pub struct WorkflowService {
    sessions: Arc<SessionService>,
    store: StateStore,
    operations: Mutex<()>,
}

impl WorkflowService {
    pub async fn open(sessions: Arc<SessionService>) -> Result<Arc<Self>> {
        let store = sessions.store.clone();
        initialize(&store).await?;
        Ok(Arc::new(Self {
            sessions,
            store,
            operations: Mutex::new(()),
        }))
    }

    /// Validate the entire DAG before accepting it. This only persists intent;
    /// tick submits dependency-ready nodes to the session queue.
    pub async fn submit(&self, id: &str, mut spec: WorkflowSpec) -> Result<WorkflowRecord> {
        validate_id(id)?;
        validate_spec(&mut spec)?;
        let digest = digest(&spec)?;
        let _guard = self.operations.lock().await;
        if let Some(previous) = load(&self.store, id).await? {
            if previous.digest != digest {
                return Err(WorkflowError::Conflict(
                    "the workflow ID already describes another graph".into(),
                ));
            }
            return Ok(previous.record);
        }
        // Resolve all cwd/executable paths before any node is queued, then keep
        // these exact paths across restarts. A repeated accepted request above
        // remains idempotent even if its original project has since moved.
        normalize_commands(&mut spec)?;
        let instance_id = Uuid::new_v4().to_string();
        let now = now_ms();
        let nodes = spec
            .nodes
            .iter()
            .map(|node| {
                let (session_id, approval_message) = match &node.action {
                    WorkflowAction::Session { .. } => {
                        (Some(child_id(&instance_id, &node.id)), None)
                    }
                    WorkflowAction::Approval { message } => (None, Some(message.clone())),
                };
                WorkflowNodeRecord {
                    id: node.id.clone(),
                    depends_on: node.depends_on.clone(),
                    session_id,
                    state: WorkflowNodeState::Pending,
                    exit_code: None,
                    last_error: None,
                    approval_message,
                }
            })
            .collect();
        let record = WorkflowRecord {
            id: id.into(),
            title: spec.title.clone(),
            state: WorkflowState::Running,
            nodes,
            verification: "not_run".into(),
            created_at_ms: now,
            updated_at_ms: now,
        };
        insert(
            &self.store,
            &StoredWorkflow {
                digest,
                instance_id,
                spec,
                record: record.clone(),
                cancel_requested: false,
            },
        )
        .await?;
        Ok(record)
    }

    pub async fn list(&self) -> Result<Vec<WorkflowRecord>> {
        Ok(load_all(&self.store)
            .await?
            .into_iter()
            .map(|value| value.record)
            .collect())
    }

    pub async fn status(&self, id: &str) -> Result<WorkflowRecord> {
        Ok(self.get(id).await?.record)
    }

    pub async fn approve(&self, id: &str, node_id: &str) -> Result<WorkflowRecord> {
        let _guard = self.operations.lock().await;
        let mut value = self.get(id).await?;
        if value.cancel_requested {
            return Err(WorkflowError::Conflict(
                "a cancelled workflow cannot be approved".into(),
            ));
        }
        let node = value
            .record
            .nodes
            .iter_mut()
            .find(|node| node.id == node_id)
            .ok_or_else(|| WorkflowError::Invalid("approval node does not exist".into()))?;
        if node.state == WorkflowNodeState::Approved {
            return Ok(value.record);
        }
        if node.state != WorkflowNodeState::AwaitingApproval {
            return Err(WorkflowError::Conflict(
                "this node is not waiting for approval".into(),
            ));
        }
        node.state = WorkflowNodeState::Approved;
        node.last_error = None;
        update_state(&mut value);
        save(&self.store, &mut value).await?;
        Ok(value.record)
    }

    /// Persist cancellation before attempting a child mutation. Repeated calls
    /// use stable per-node operation IDs and cannot start additional work.
    pub async fn cancel(&self, id: &str) -> Result<WorkflowRecord> {
        let _guard = self.operations.lock().await;
        let mut value = self.get(id).await?;
        if value.record.state.terminal() {
            return Ok(value.record);
        }
        if !value.cancel_requested {
            value.cancel_requested = true;
            value.record.state = WorkflowState::Cancelling;
            save(&self.store, &mut value).await?;
        }
        self.cancel_children(&mut value).await?;
        Ok(value.record)
    }

    /// Coordinates nodes only. The caller also runs SessionService::tick, which
    /// alone performs capacity admission, launch, and terminal reconciliation.
    pub async fn tick(&self) -> Result<()> {
        let _guard = self.operations.lock().await;
        for mut value in load_all(&self.store).await? {
            if value.record.state.terminal() {
                continue;
            }
            if value.cancel_requested {
                self.cancel_children(&mut value).await?;
                continue;
            }
            let before = value.record.clone();
            for index in 0..value.record.nodes.len() {
                if value.record.nodes[index].state.has_session() {
                    self.observe_or_submit(&mut value, index).await;
                }
            }
            // Propagate failures through the whole DAG even when its serialized
            // order differs from the topological order.
            loop {
                let states: BTreeMap<_, _> = value
                    .record
                    .nodes
                    .iter()
                    .map(|node| (node.id.clone(), node.state))
                    .collect();
                let mut changed = false;
                for node in &mut value.record.nodes {
                    if node.state == WorkflowNodeState::Pending
                        && node
                            .depends_on
                            .iter()
                            .any(|id| states[id].blocks_dependency())
                    {
                        node.state = WorkflowNodeState::Blocked;
                        node.last_error =
                            Some("A prerequisite failed, was cancelled, or is blocked".into());
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
            for index in 0..value.record.nodes.len() {
                if value.record.nodes[index].state != WorkflowNodeState::Pending {
                    continue;
                }
                let ready = value.record.nodes[index].depends_on.iter().all(|id| {
                    value
                        .record
                        .nodes
                        .iter()
                        .any(|node| &node.id == id && node.state.satisfies_dependency())
                });
                if !ready {
                    continue;
                }
                if matches!(
                    value.spec.nodes[index].action,
                    WorkflowAction::Approval { .. }
                ) {
                    value.record.nodes[index].state = WorkflowNodeState::AwaitingApproval;
                } else {
                    value.record.nodes[index].state = WorkflowNodeState::Dispatching;
                    // A crash from this point resumes the same durable child ID.
                    save(&self.store, &mut value).await?;
                    self.observe_or_submit(&mut value, index).await;
                }
            }
            update_state(&mut value);
            if value.record != before {
                save(&self.store, &mut value).await?;
            }
        }
        Ok(())
    }

    async fn observe_or_submit(&self, value: &mut StoredWorkflow, index: usize) {
        let request = session_request(value, index);
        let result = match self.sessions.status_matching(&request.id, &request).await {
            Ok(record) => Ok(record),
            Err(SessionError::NotFound(_)) => self.sessions.start(request).await,
            Err(error) => Err(error),
        };
        match result {
            Ok(record) => apply_session(&mut value.record.nodes[index], &record),
            Err(error) => {
                value.record.nodes[index].state = if matches!(error, SessionError::Invalid(_)) {
                    WorkflowNodeState::Failed
                } else {
                    WorkflowNodeState::Uncertain
                };
                value.record.nodes[index].last_error = Some(error.to_string());
            }
        }
    }

    async fn cancel_children(&self, value: &mut StoredWorkflow) -> Result<()> {
        let before = value.record.clone();
        for index in 0..value.record.nodes.len() {
            let state = value.record.nodes[index].state;
            if matches!(
                state,
                WorkflowNodeState::Pending | WorkflowNodeState::AwaitingApproval
            ) {
                value.record.nodes[index].state = WorkflowNodeState::Cancelled;
                continue;
            }
            if !state.has_session() {
                continue;
            }
            let request = session_request(value, index);
            match self.sessions.status_matching(&request.id, &request).await {
                Err(SessionError::NotFound(_)) if state == WorkflowNodeState::Dispatching => {
                    value.record.nodes[index].state = WorkflowNodeState::Cancelled;
                }
                Ok(record)
                    if matches!(record.launch_state.as_str(), "finished" | "cancelled")
                        && !record.reservation_held =>
                {
                    value.record.nodes[index].state = WorkflowNodeState::Cancelled;
                    value.record.nodes[index].exit_code = record
                        .terminal
                        .as_ref()
                        .and_then(|terminal| terminal["exit_code"].as_i64());
                    value.record.nodes[index].last_error = None;
                }
                Ok(_) => {
                    let operation_id = format!(
                        "wf-cancel-{}",
                        &child_id(&value.instance_id, &value.record.nodes[index].id)[3..]
                    );
                    match self
                        .sessions
                        .kill(&request.id, SessionActionRequest { operation_id })
                        .await
                    {
                        Ok(record)
                            if matches!(record.launch_state.as_str(), "finished" | "cancelled")
                                && !record.reservation_held =>
                        {
                            value.record.nodes[index].state = WorkflowNodeState::Cancelled;
                            value.record.nodes[index].last_error = None;
                        }
                        Ok(_) => {}
                        Err(error) => {
                            value.record.nodes[index].state = WorkflowNodeState::Uncertain;
                            value.record.nodes[index].last_error = Some(error.to_string());
                        }
                    }
                }
                Err(error) => {
                    value.record.nodes[index].state = WorkflowNodeState::Uncertain;
                    value.record.nodes[index].last_error = Some(error.to_string());
                }
            }
        }
        update_state(value);
        if value.record != before {
            save(&self.store, value).await?;
        }
        Ok(())
    }

    async fn get(&self, id: &str) -> Result<StoredWorkflow> {
        load(&self.store, id)
            .await?
            .ok_or_else(|| WorkflowError::NotFound(id.into()))
    }
}

fn apply_session(node: &mut WorkflowNodeRecord, session: &SessionRecord) {
    node.last_error = session.last_error.clone();
    node.exit_code = session
        .terminal
        .as_ref()
        .and_then(|terminal| terminal["exit_code"].as_i64());
    if !session.unresolved_operations.is_empty() {
        node.state = WorkflowNodeState::Uncertain;
        node.last_error = Some(format!(
            "Session has {} unresolved operations; dependent nodes remain stopped",
            session.unresolved_operations.len()
        ));
        return;
    }
    node.state = match session.launch_state.as_str() {
        "queued" => WorkflowNodeState::Queued,
        "launching" | "running" | "cleanup_pending" => WorkflowNodeState::Running,
        "uncertain" => WorkflowNodeState::Uncertain,
        "cancelled" => WorkflowNodeState::Cancelled,
        "finished" if !session.reservation_held => {
            let killed = session
                .terminal
                .as_ref()
                .and_then(|terminal| terminal["reason"].as_str())
                == Some("killed");
            if node.exit_code == Some(0) && !killed {
                WorkflowNodeState::Succeeded
            } else {
                node.last_error = Some(match node.exit_code {
                    Some(code) => format!("Invocation did not complete successfully (exit {code})"),
                    None => "Invocation ended without a confirmed exit code".into(),
                });
                WorkflowNodeState::Failed
            }
        }
        _ => {
            node.last_error =
                Some("Session outcome is unresolved; dependent nodes remain stopped".into());
            WorkflowNodeState::Uncertain
        }
    };
}

fn session_request(value: &StoredWorkflow, index: usize) -> SessionStartRequest {
    let WorkflowAction::Session {
        cwd,
        argv,
        resources,
        priority,
    } = &value.spec.nodes[index].action
    else {
        unreachable!("only execution nodes have child requests")
    };
    SessionStartRequest {
        id: value.record.nodes[index]
            .session_id
            .clone()
            .expect("execution nodes have child IDs"),
        cwd: cwd.clone(),
        argv: argv.clone(),
        resources: resources.clone(),
        priority: *priority,
    }
}

fn update_state(value: &mut StoredWorkflow) {
    let nodes = &value.record.nodes;
    value.record.state = if value.cancel_requested {
        if nodes.iter().any(|node| node.state.has_session()) {
            WorkflowState::Cancelling
        } else {
            WorkflowState::Cancelled
        }
    } else if nodes
        .iter()
        .any(|node| node.state == WorkflowNodeState::Uncertain)
    {
        WorkflowState::NeedsAttention
    } else if nodes.iter().all(|node| node.state.satisfies_dependency()) {
        WorkflowState::Succeeded
    } else if nodes.iter().any(|node| node.state.has_session()) {
        WorkflowState::Running
    } else if nodes
        .iter()
        .any(|node| node.state == WorkflowNodeState::AwaitingApproval)
    {
        WorkflowState::WaitingApproval
    } else if nodes.iter().any(|node| node.state.blocks_dependency()) {
        WorkflowState::Failed
    } else {
        WorkflowState::Running
    };
}

/// Structural validation and canonical ordering, with no execution or writes.
pub fn validate_spec(spec: &mut WorkflowSpec) -> Result<()> {
    if spec.nodes.is_empty() || spec.nodes.len() > MAX_NODES {
        return Err(WorkflowError::Invalid(
            "graphs must contain between 1 and 128 nodes".into(),
        ));
    }
    if spec
        .title
        .as_ref()
        .is_some_and(|title| title.len() > 256 || title.contains('\0'))
    {
        return Err(WorkflowError::Invalid(
            "workflow title exceeds 256 bytes or contains NUL".into(),
        ));
    }
    let mut ids = BTreeSet::new();
    let mut edges = 0;
    for node in &mut spec.nodes {
        validate_id(&node.id)?;
        if !ids.insert(node.id.clone()) {
            return Err(WorkflowError::Invalid(format!(
                "duplicate node {}",
                node.id
            )));
        }
        node.depends_on.sort();
        if node.depends_on.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(WorkflowError::Invalid(format!(
                "node {} repeats a dependency",
                node.id
            )));
        }
        edges += node.depends_on.len();
        match &node.action {
            WorkflowAction::Session {
                argv,
                resources,
                priority,
                ..
            } => {
                resources
                    .validate()
                    .map_err(|error| WorkflowError::Invalid(error.to_string()))?;
                if argv.is_empty()
                    || argv.len() > 4096
                    || argv[0].is_empty()
                    || argv.iter().any(|arg| arg.contains('\0'))
                    || argv.iter().map(String::len).sum::<usize>() > 128 * 1024
                {
                    return Err(WorkflowError::Invalid(format!(
                        "node {} has invalid or oversized argv",
                        node.id
                    )));
                }
                if !(-1000..=1000).contains(priority) {
                    return Err(WorkflowError::Invalid(
                        "node priority must be between -1000 and 1000".into(),
                    ));
                }
            }
            WorkflowAction::Approval { message } => {
                if message.is_empty() || message.len() > 4096 || message.contains('\0') {
                    return Err(WorkflowError::Invalid(
                        "approval message must contain 1-4096 bytes without NUL".into(),
                    ));
                }
            }
        }
    }
    if edges > MAX_EDGES {
        return Err(WorkflowError::Invalid(
            "graph exceeds 4096 dependency edges".into(),
        ));
    }
    let mut incoming: BTreeMap<_, _> = spec
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.depends_on.len()))
        .collect();
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for node in &spec.nodes {
        for dependency in &node.depends_on {
            if !ids.contains(dependency) {
                return Err(WorkflowError::Invalid(format!(
                    "node {} references missing dependency {dependency}",
                    node.id
                )));
            }
            children
                .entry(dependency.clone())
                .or_default()
                .push(node.id.clone());
        }
    }
    let mut ready: VecDeque<_> = incoming
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| id.clone())
        .collect();
    let mut visited = 0;
    while let Some(id) = ready.pop_front() {
        visited += 1;
        for child in children.get(&id).into_iter().flatten() {
            let count = incoming.get_mut(child).expect("validated node ID");
            *count -= 1;
            if *count == 0 {
                ready.push_back(child.clone());
            }
        }
    }
    if visited != spec.nodes.len() {
        return Err(WorkflowError::Invalid(
            "workflow dependencies contain a cycle".into(),
        ));
    }
    spec.nodes.sort_by(|a, b| a.id.cmp(&b.id));
    let encoded =
        serde_json::to_vec(spec).map_err(|error| WorkflowError::Invalid(error.to_string()))?;
    if encoded.len() > MAX_SPEC_BYTES {
        return Err(WorkflowError::Invalid("graph exceeds 2 MiB".into()));
    }
    Ok(())
}

fn normalize_commands(spec: &mut WorkflowSpec) -> Result<()> {
    for node in &mut spec.nodes {
        if let WorkflowAction::Session { cwd, argv, .. } = &mut node.action {
            *cwd = cwd.canonicalize().map_err(|error| {
                WorkflowError::Invalid(format!("node {} project directory: {error}", node.id))
            })?;
            if !cwd.is_dir() {
                return Err(WorkflowError::Invalid(format!(
                    "node {} project is not a directory",
                    node.id
                )));
            }
            argv[0] = executable_path(Path::new(&argv[0]), cwd)
                .map_err(|error| {
                    WorkflowError::Invalid(format!("node {} executable: {error}", node.id))
                })?
                .to_str()
                .ok_or_else(|| WorkflowError::Invalid("executable path must be UTF-8".into()))?
                .into();
        }
    }
    Ok(())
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
        return Err(WorkflowError::Invalid(
            "identifiers must be 1-128 letters, digits, -, _, or .".into(),
        ));
    }
    Ok(())
}

fn child_id(instance_id: &str, node_id: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(instance_id.as_bytes());
    hash.update([0]);
    hash.update(node_id.as_bytes());
    format!("wf-{}", hex::encode(hash.finalize()))
}

fn digest(value: &impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(
        serde_json::to_vec(value).map_err(|error| WorkflowError::Invalid(error.to_string()))?,
    )))
}

async fn initialize(store: &StateStore) -> Result<()> {
    store.call(|connection, _| {
        let tx = connection.transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS workflow_schema (singleton INTEGER PRIMARY KEY CHECK(singleton=1),version INTEGER NOT NULL);")?;
        let version = tx.query_row("SELECT version FROM workflow_schema WHERE singleton=1", [], |row| row.get::<_, i64>(0)).optional()?;
        if let Some(version) = version && version != MODULE_VERSION { return Err(StateError::InvalidInput(format!("unsupported workflow schema {version}"))); }
        tx.execute_batch("CREATE TABLE IF NOT EXISTS workflows (
            id TEXT PRIMARY KEY NOT NULL,digest TEXT NOT NULL,instance_id TEXT UNIQUE NOT NULL,
            spec TEXT NOT NULL CHECK(json_valid(spec)),record TEXT NOT NULL CHECK(json_valid(record)),
            cancel_requested INTEGER NOT NULL CHECK(cancel_requested IN (0,1)),
            created_at_ms INTEGER NOT NULL,updated_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS workflow_nodes (
            workflow_id TEXT NOT NULL REFERENCES workflows(id),node_id TEXT NOT NULL,
            session_id TEXT UNIQUE,PRIMARY KEY(workflow_id,node_id)
        );")?;
        if version.is_none() { tx.execute("INSERT INTO workflow_schema(singleton,version) VALUES(1,?1)", [MODULE_VERSION])?; }
        tx.commit()?;
        Ok(())
    }).await?;
    Ok(())
}

async fn insert(store: &StateStore, value: &StoredWorkflow) -> Result<()> {
    let value = value.clone();
    store.call(move |connection, _| {
        let tx = connection.transaction()?;
        tx.execute("INSERT INTO workflows(id,digest,instance_id,spec,record,cancel_requested,created_at_ms,updated_at_ms) VALUES(?1,?2,?3,?4,?5,0,?6,?6)", params![value.record.id,value.digest,value.instance_id,serde_json::to_string(&value.spec)?,serde_json::to_string(&value.record)?,value.record.created_at_ms])?;
        for node in &value.record.nodes {
            tx.execute("INSERT INTO workflow_nodes(workflow_id,node_id,session_id) VALUES(?1,?2,?3)", params![value.record.id,node.id,node.session_id])?;
        }
        tx.commit()?;
        Ok(())
    }).await?;
    Ok(())
}

async fn save(store: &StateStore, value: &mut StoredWorkflow) -> Result<()> {
    value.record.updated_at_ms = now_ms();
    let value = value.clone();
    store
        .call(move |connection, _| {
            if connection.execute(
                "UPDATE workflows SET record=?2,cancel_requested=?3,updated_at_ms=?4 WHERE id=?1",
                params![
                    value.record.id,
                    serde_json::to_string(&value.record)?,
                    value.cancel_requested,
                    value.record.updated_at_ms
                ],
            )? != 1
            {
                return Err(StateError::InvalidInput(
                    "workflow disappeared while updating".into(),
                ));
            }
            Ok(())
        })
        .await?;
    Ok(())
}

fn decode(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, String, String, bool)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
    ))
}

fn stored(tuple: (String, String, String, String, bool)) -> crate::state::Result<StoredWorkflow> {
    let (digest, instance_id, spec, record, cancel_requested) = tuple;
    Ok(StoredWorkflow {
        digest,
        instance_id,
        spec: serde_json::from_str(&spec)?,
        record: serde_json::from_str(&record)?,
        cancel_requested,
    })
}

async fn load(store: &StateStore, id: &str) -> Result<Option<StoredWorkflow>> {
    let id = id.to_owned();
    Ok(store.call(move |connection, _| {
        connection.query_row("SELECT digest,instance_id,spec,record,cancel_requested FROM workflows WHERE id=?1", [id], decode).optional()?.map(stored).transpose()
    }).await?)
}

async fn load_all(store: &StateStore) -> Result<Vec<StoredWorkflow>> {
    Ok(store.call(|connection, _| {
        let mut statement = connection.prepare("SELECT digest,instance_id,spec,record,cancel_requested FROM workflows ORDER BY created_at_ms,id")?;
        statement.query_map([], decode)?.map(|row| stored(row?)).collect()
    }).await?)
}
