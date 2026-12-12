#![cfg(unix)]

mod support;

use goblins_core::retention::DAY_MS;
use goblins_core::{
    archive::{Archive, Step},
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    checking::{CheckingTier, contract_template},
    controller::write_json,
    delivery_policy::{TaskClass, tier_policy},
    gates::{GateService, RunGate},
    harness::{
        ChatCreateRequest, ChatService, HarnessKind, choose_goblin_name, goblin_names, run_wrapper,
    },
    housekeeping::Housekeeping,
    integrations::IntegrationService,
    mcp::{McpCallRequest, McpService},
    orchestration::Orchestration,
    portfolio::{CeoBinding, Portfolio},
    portfolio_queue::{Dispatch, NodeRecord, NodeSpec, PlanSpec, PortfolioQueue, Predecessor},
    projects::{NoteWriter, ProjectService, RegisterProject, WriteContext},
    resources::{ResourcePolicy, ResourceRequest},
    session::{SessionService, SessionStartRequest},
    shows::ShowsService,
    state::now_ms,
    storage::Storage,
    tasks::{
        CleanupState, CreateTask, FollowUp, FollowUpRoute, RepairBudget, ResumeTask, ReviewVerdict,
        TaskRecord, TaskService, TaskState, TaskStepKind,
    },
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, OnceLock},
};
use tempfile::TempDir;

// Immutable protocol fixture. Herdr sessions and provider completion receipts
// are controlled independently; no provider executable or network is invoked.
const PEER: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
path=root/'terminals.json'
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def terms(): return json.loads(path.read_text()) if path.exists() else {}
for line in sys.stdin:
 r=json.loads(line); m=r['method']; p=r.get('params',{})
 with (root/'calls.jsonl').open('a') as f: f.write(json.dumps(r)+'\n')
 if m=='hello': result={'generation':1,'version':'0.1.23','core':{'id':'task-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
 elif m=='terminal.run':
  t=terms(); a='t'+str(len(t)+1); result={'address':a,'name':p['name'],'state':'live','labels':p['labels'],'argv':p['argv'],'cwd':p['cwd'],'pid':1234,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}; t[a]=result; path.write_text(json.dumps(t))
 elif m=='terminal.get': result=terms()[p['terminal']]
 elif m=='terminal.list': result={'terminals':[t for t in terms().values() if all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
 elif m=='terminal.kill':
  t=terms(); result=t[p['terminal']]; result.update(state='finished',pid=None,exit_code=None,reason='killed'); path.write_text(json.dumps(t))
 elif m=='terminal.read': result={'text':'deterministic fixture check failed','complete':True,'how':'history'}
 else: result={}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;

fn peer() -> PathBuf {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = DIRECTORY.get_or_init(|| {
        let directory = tempfile::tempdir().unwrap();
        support::write_executable(&directory.path().join("hc"), PEER, "500");
        directory
    });
    directory.path().join("hc")
}

fn git(path: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "fixture Git command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn commit_files(path: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let file = path.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
        git(path, &["add", name]);
    }
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture files",
        ],
    );
}

struct Fixture {
    root: TempDir,
    source: PathBuf,
    database: PathBuf,
    sessions: Arc<SessionService>,
    chats: Arc<ChatService>,
    gates: Arc<GateService>,
    projects: Arc<ProjectService>,
    mcp: Arc<McpService>,
    bridge: Arc<BridgeService>,
    tasks: Arc<TaskService>,
}
impl Fixture {
    async fn new() -> Self {
        Self::with_owner_home(None).await
    }

    async fn with_owner_home(owner_home: Option<PathBuf>) -> Self {
        let executable = peer(); // Initialize the immutable executable before any fixture subprocess forks.
        let root = tempfile::tempdir().unwrap();
        let owner_home = owner_home.unwrap_or_else(|| root.path().join("owner-home"));
        let source = root.path().join("source");
        fs::create_dir(&source).unwrap();
        git(&source, &["init", "--quiet"]);
        fs::write(source.join("README.md"), "original\n").unwrap();
        git(&source, &["add", "README.md"]);
        git(
            &source,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "fixture",
            ],
        );
        Self::open(root, source, owner_home, executable).await
    }

    async fn restart(self) -> Self {
        let closed = self.sessions.store.when_closed();
        let Self {
            root,
            source,
            sessions,
            chats,
            gates,
            projects,
            mcp,
            bridge,
            tasks,
            ..
        } = self;
        drop((sessions, chats, gates, projects, mcp, bridge, tasks));
        tokio::time::timeout(std::time::Duration::from_secs(10), closed)
            .await
            .unwrap();
        let owner_home = root.path().join("owner-home");
        Self::open(root, source, owner_home, peer()).await
    }

    async fn open(
        root: TempDir,
        source: PathBuf,
        owner_home: PathBuf,
        executable: PathBuf,
    ) -> Self {
        let state_dir = root.path().join("state");
        let sessions = SessionService::open(
            &state_dir,
            &executable,
            "task-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(32 * 1024 * 1024),
                cpu_slot_budget: Some(2),
                max_concurrent_jobs: 2,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let projects = ProjectService::open(sessions.store.clone(), state_dir.clone())
            .await
            .unwrap();
        projects
            .register(RegisterProject {
                id: "source".into(),
                name: "Source".into(),
                cwd: source.clone(),
            })
            .await
            .unwrap();
        let catalog = IntegrationService::open(sessions.store.clone())
            .await
            .unwrap();
        let mcp = McpService::open(sessions.store.clone(), catalog, projects.clone())
            .await
            .unwrap();
        let bridge = BridgeService::open(
            sessions.store.clone(),
            projects.clone(),
            mcp.clone(),
            &state_dir,
            "http://127.0.0.1:43219".into(),
        )
        .await
        .unwrap();
        let chats = ChatService::open(
            sessions.clone(),
            "/bin/true".into(),
            goblins_core::harness::Sandbox::start(std::path::Path::new("bwrap"), owner_home).await,
        )
        .await
        .unwrap();
        let environment = goblins_core::environment::EnvironmentService::open(
            sessions.store.clone(),
            Arc::new(goblins_core::secrets::SecretStore::new(
                goblins_core::secrets::StoreChoice::File {
                    directory: root.path().join("secrets"),
                },
            )),
            projects.clone(),
            &state_dir,
        )
        .await
        .unwrap();
        chats.attach_environment(environment).unwrap();
        let gates = GateService::open(sessions.clone(), projects.clone(), chats.clone())
            .await
            .unwrap();
        let tasks = TaskService::open(
            sessions.clone(),
            chats.clone(),
            gates.clone(),
            projects.clone(),
            bridge.clone(),
        )
        .await
        .unwrap();
        Self {
            root,
            source,
            database: state_dir.join("state.sqlite3"),
            sessions,
            chats,
            gates,
            projects,
            mcp,
            bridge,
            tasks,
        }
    }
    fn request(&self) -> CreateTask {
        let profile = ChatCreateRequest {
            id: "worker-template".into(),
            title: None,
            kind: HarnessKind::Codex,
            executable: "/bin/true".into(),
            cwd: self.source.clone(),
            model: Some("fixture-worker".into()),
            resources: resources(),
            priority: 0,
            environment: Default::default(),
            options: Default::default(),
        };
        let mut reviewer = profile.clone();
        reviewer.id = "review-template".into();
        reviewer.model = Some("fixture-reviewer".into());
        let mut adversary = reviewer.clone();
        adversary.id = "adversary-template".into();
        adversary.model = Some("fixture-adversary".into());
        CreateTask {
            id: "task".into(),
            project_id: "source".into(),
            title: "Build a fixture feature".into(),
            instruction: "Implement the requested fixture change and test it.".into(),
            base: "HEAD".into(),
            worker: profile,
            reviewer,
            implementer: None,
            repairer: None,
            adversary: Some(adversary),
            adversary_unresolved: None,
            skills: Vec::new(),
            routing: Default::default(),
            gate: RunGate {
                id: "verify-template".into(),
                argv: vec!["/bin/true".into()],
                resources: resources(),
                priority: 0,
                environment_digest: "fixture-v1".into(),
            },
            repair_budget: RepairBudget::default(),
            tiering: Default::default(),
        }
    }
    async fn start(&self) -> TaskRecord {
        self.tasks.create(self.request()).await.unwrap()
    }
    fn conversation(&self, id: &str) -> ChatCreateRequest {
        let mut request = self.request().worker;
        request.id = id.into();
        request
    }
    async fn names(&self) -> BTreeMap<String, Option<String>> {
        ChatService::open(
            self.sessions.clone(),
            "/bin/true".into(),
            goblins_core::harness::Sandbox::start(
                std::path::Path::new("bwrap"),
                self.root.path().join("owner-home"),
            )
            .await,
        )
        .await
        .unwrap()
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|chat| (chat.id, chat.name))
        .collect()
    }
    async fn tick(&self) {
        self.sessions.tick().await.unwrap();
        self.chats.tick().await.unwrap();
        self.gates.tick().await.unwrap();
        self.tasks.tick().await.unwrap();
        self.tasks.finish_context_builds().await.unwrap();
    }
    async fn active(&self) -> TaskRecord {
        self.tasks.get("task").await.unwrap()
    }
    async fn wait_running(&self, kind: TaskStepKind) -> TaskRecord {
        for _ in 0..20 {
            self.tick().await;
            let task = self.active().await;
            assert!(
                !matches!(task.state, TaskState::NeedsAttention | TaskState::Uncertain),
                "unexpected task state {:?}: {:?}",
                task.state,
                task.last_error
            );
            if let Some(step) = task.steps.last() {
                if step.kind != kind {
                    continue;
                }
                let session_id = if let Some(chat) = &step.chat_id {
                    self.chats.status(chat).await.ok().and_then(|chat| {
                        chat.turns
                            .iter()
                            .find(|turn| Some(&turn.id) == step.turn_id.as_ref())
                            .map(|turn| turn.session_id.clone())
                    })
                } else if let Some(gate) = &step.gate_id {
                    self.gates
                        .get(&task.worktree_project_id, gate)
                        .await
                        .ok()
                        .map(|gate| gate.session_id)
                } else {
                    None
                };
                if let Some(id) = session_id
                    && self
                        .sessions
                        .status(&id)
                        .await
                        .is_ok_and(|session| session.address.is_some())
                {
                    return task;
                }
            }
        }
        panic!("stage never reached a fake running session");
    }
    fn stored_task(&self) -> Value {
        let text: String = Connection::open(&self.database)
            .unwrap()
            .query_row(
                "SELECT stored FROM autonomous_tasks_v1 WHERE id='task'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        serde_json::from_str(&text).unwrap()
    }
    fn finish_session(&self, address: &str, code: i32) {
        let path = self.root.path().join("terminals.json");
        let mut terminals: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let terminal = terminals.get_mut(address).unwrap();
        terminal["state"] = json!("finished");
        terminal["exit_code"] = json!(code);
        terminal["pid"] = Value::Null;
        terminal["reason"] = json!("exit");
        fs::write(path, serde_json::to_vec(&terminals).unwrap()).unwrap();
    }
    async fn finish_chat(&self, kind: TaskStepKind, message: Option<&str>) {
        self.finish_chat_with_task_tick(kind, message, true).await;
    }
    async fn finish_chat_with_task_tick(
        &self,
        kind: TaskStepKind,
        message: Option<&str>,
        advance_task: bool,
    ) {
        let task = self.wait_running(kind).await;
        let step = task.steps.last().unwrap();
        let chat_id = step.chat_id.as_ref().unwrap();
        let turn_id = step.turn_id.as_ref().unwrap();
        let chat = self.chats.status(chat_id).await.unwrap();
        let turn = chat.turns.iter().find(|turn| &turn.id == turn_id).unwrap();
        let session = self.sessions.status(&turn.session_id).await.unwrap();
        let directory = self.turn_directory(chat_id, turn_id);
        if let Some(message) = message {
            write_json(&directory.join("result.json"),&json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":format!("provider-{chat_id}"),"exit_code":0,"error":null})).unwrap();
            let event = json!({"seq":1,"turn_id":turn_id,"kind":"message","text":message,"data":{},"created_at_ms":0});
            let journal = directory.join("events.jsonl");
            fs::write(&journal, format!("{event}\n")).unwrap();
            fs::set_permissions(journal, fs::Permissions::from_mode(0o600)).unwrap();
        }
        self.finish_session(session.address.as_deref().unwrap(), 0);
        if advance_task {
            self.tick().await;
        } else {
            self.sessions.tick().await.unwrap();
            self.chats.tick().await.unwrap();
            self.gates.tick().await.unwrap();
        }
    }
    fn turn_directory(&self, chat_id: &str, turn_id: &str) -> PathBuf {
        let raw: String = Connection::open(&self.database)
            .unwrap()
            .query_row(
                "SELECT stored FROM harness_turns WHERE chat_id=?1 AND id=?2",
                params![chat_id, turn_id],
                |row| row.get(0),
            )
            .unwrap();
        let stored: Value = serde_json::from_str(&raw).unwrap();
        PathBuf::from(stored["directory"].as_str().unwrap())
    }
    async fn report_context(&self, kind: TaskStepKind, used: u64, size: u64) {
        let task = self.wait_running(kind).await;
        let step = task.steps.last().unwrap();
        let turn_id = step.turn_id.as_deref().unwrap();
        write_json(
            &self
                .turn_directory(step.chat_id.as_deref().unwrap(), turn_id)
                .join("usage.json"),
            &json!({"turn_id":turn_id,"used":used,"size":size,"reported_at_ms":1_700_000_000_000_i64}),
        )
        .unwrap();
    }
    async fn ready(&self) -> TaskRecord {
        self.through_implementation().await;
        self.finish_gate(0).await;
        self.finish_chat(TaskStepKind::Review, Some(APPROVED)).await;
        let task = self.active().await;
        assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
        task
    }
    async fn finish_gate(&self, code: i32) {
        let task = self.wait_running(TaskStepKind::Verify).await;
        let gate = self
            .gates
            .get(
                &task.worktree_project_id,
                task.steps.last().unwrap().gate_id.as_deref().unwrap(),
            )
            .await
            .unwrap();
        let session = self.sessions.status(&gate.session_id).await.unwrap();
        self.finish_session(session.address.as_deref().unwrap(), code);
        self.tick().await;
    }
    fn calls(&self, method: &str) -> usize {
        fs::read_to_string(self.root.path().join("calls.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter(|line| serde_json::from_str::<Value>(line).unwrap()["method"] == method)
            .count()
    }
    async fn through_implementation(&self) {
        self.start().await;
        self.finish_chat(
            TaskStepKind::Plan,
            Some("Inspect, implement, and verify the fixture."),
        )
        .await;
        self.finish_chat(
            TaskStepKind::Implement,
            Some("SELF-ATTESTATION-DO-NOT-TRUST: implementation complete."),
        )
        .await;
    }
    fn stand_in_request(&self, instruction: &str) -> CreateTask {
        let folder = self.root.path().join("stand-in");
        fs::create_dir_all(&folder).unwrap();
        let agent = folder.join("acp_agent.py");
        support::write_executable(
            &agent,
            format!("#!/usr/bin/python3\n{STAND_IN_AGENT}"),
            "700",
        );
        let mut request = self.request();
        request.instruction = instruction.into();
        for profile in [&mut request.worker, &mut request.reviewer] {
            profile.kind = HarnessKind::Acp;
            profile.executable = agent.clone();
            profile.options.acp_arguments = vec!["task".into()];
        }
        request.worker.model = None;
        request.reviewer.model = None;
        request.reviewer.options.acp_arguments = vec!["task".into(), "review".into()];
        request
    }
    async fn run_stand_in(&self, kind: TaskStepKind) {
        let task = self.wait_running(kind).await;
        let step = task.steps.last().unwrap();
        let chat = self
            .chats
            .status(step.chat_id.as_deref().unwrap())
            .await
            .unwrap();
        let turn = chat
            .turns
            .iter()
            .find(|turn| Some(&turn.id) == step.turn_id.as_ref())
            .unwrap();
        let address = self
            .sessions
            .status(&turn.session_id)
            .await
            .unwrap()
            .address
            .unwrap();
        let terminals: Value =
            serde_json::from_slice(&fs::read(self.root.path().join("terminals.json")).unwrap())
                .unwrap();
        let descriptor = PathBuf::from(terminals[&address]["argv"][2].as_str().unwrap());
        let code = run_wrapper(&descriptor).await.unwrap();
        assert_eq!(
            code,
            0,
            "{kind:?}: {}",
            fs::read_to_string(descriptor.with_file_name("result.json")).unwrap_or_default()
        );
        self.finish_session(&address, code);
        self.tick().await;
    }
    async fn gate_after_implementing(&self, change: impl FnOnce(&Path)) {
        self.finish_chat(TaskStepKind::Plan, Some("Plan the change."))
            .await;
        let implementing = self.wait_running(TaskStepKind::Implement).await;
        change(&implementing.worktree.unwrap().path);
        self.finish_chat(TaskStepKind::Implement, Some("Implemented."))
            .await;
        self.finish_gate(0).await;
    }
    async fn gate_producing(&self, change: impl FnOnce(&Path), output: &[(&str, &str)]) {
        self.finish_chat(TaskStepKind::Plan, Some("Plan the change."))
            .await;
        let implementing = self.wait_running(TaskStepKind::Implement).await;
        change(&implementing.worktree.unwrap().path);
        self.finish_chat(TaskStepKind::Implement, Some("Implemented."))
            .await;
        self.build_output(output).await;
    }
    async fn finish_product_gate(&self) {
        self.build_output(&[("dist/check", PRODUCT_PROGRAM)]).await;
    }
    async fn build_output(&self, output: &[(&str, &str)]) {
        let task = self.wait_running(TaskStepKind::Verify).await;
        let gate = self
            .gates
            .get(
                &task.worktree_project_id,
                task.steps.last().unwrap().gate_id.as_deref().unwrap(),
            )
            .await
            .unwrap();
        let build = self
            .gate_folder(&task.worktree_project_id)
            .join("product-builds")
            .join(&gate.session_id);
        for (path, text) in output {
            let file = build.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            support::write_executable(&file, text, "755");
        }
        self.finish_gate(0).await;
    }
    fn gate_folder(&self, worktree_project_id: &str) -> PathBuf {
        self.database
            .parent()
            .unwrap()
            .join("gates")
            .join(worktree_project_id)
    }
    async fn checks(&self) -> Value {
        serde_json::to_value(self.tasks.checks("task").await.unwrap()).unwrap()
    }
    async fn reopened_tasks(&self) -> Arc<TaskService> {
        TaskService::open(
            self.sessions.clone(),
            self.chats.clone(),
            self.gates.clone(),
            self.projects.clone(),
            self.bridge.clone(),
        )
        .await
        .unwrap()
    }
}
fn resources() -> ResourceRequest {
    ResourceRequest {
        memory_bytes: 1024 * 1024,
        disk_bytes: 0,
        ..Default::default()
    }
}
const STAND_IN_AGENT: &str = include_str!("fixtures/acp_agent.py");
const BANNED_RULES: &str = r#"{"rules":[{"id":"no-banned","name":"No banned text","kind":"forbidden_text","text":"BANNED"}]}"#;
const BANNED_FINDING: &str =
    "\"notes.txt\": 1 found where 0 are allowed, matching \"BANNED\" byte for byte";

fn stand_in_agent_runs(fixture: &Fixture) -> bool {
    let Ok(bwrap) = goblins_core::controller::executable_path(Path::new("bwrap"), &fixture.source)
    else {
        return false;
    };
    Command::new(bwrap)
        .args([
            "--unshare-user",
            "--unshare-pid",
            "--unshare-ipc",
            "--unshare-uts",
            "--ro-bind",
            "/usr",
            "/usr",
            "--ro-bind",
            "/lib",
            "/lib",
            "--ro-bind",
            "/lib64",
            "/lib64",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--",
            "/usr/bin/true",
        ])
        .output()
        .is_ok_and(|output| output.status.success())
}

fn stage_checks(report: &Value, kind: &str, nth: usize) -> Vec<Value> {
    report["stages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|stage| stage["kind"] == kind)
        .nth(nth)
        .unwrap_or_else(|| panic!("no {kind} stage {nth} in {report}"))["checks"]
        .as_array()
        .unwrap()
        .clone()
}

fn named_check(checks: &[Value], id: &str) -> Value {
    checks
        .iter()
        .find(|check| check["id"] == id)
        .unwrap_or_else(|| panic!("no check {id} in {checks:?}"))
        .clone()
}

const APPROVED: &str =
    r#"{"verdict":"approved","summary":"The change satisfies the requested scope.","findings":[]}"#;

#[tokio::test]
async fn a_stalled_writer_moves_after_restart_with_dirty_and_untracked_work_and_fresh_checks() {
    for kind in [HarnessKind::Codex, HarnessKind::Acp] {
        let f = Fixture::new().await;
        let mut request = f.request();
        let mut writer = request.worker.clone();
        if kind == HarnessKind::Acp {
            writer.kind = kind;
            writer.model = None;
            writer.options.acp_arguments = vec!["task".into()];
        }
        request.implementer = Some(writer.clone());
        let mut replacement = request.worker.clone();
        replacement.id = "new-writer".into();
        replacement.model = Some("fixture-replacement".into());
        f.tasks.create(request).await.unwrap();
        f.finish_chat(TaskStepKind::Plan, Some("Inspect and update the fixture."))
            .await;
        let running = f.wait_running(TaskStepKind::Implement).await;
        let step = running.steps.last().unwrap();
        let old = step.chat_id.as_deref().unwrap();
        let tree = running.worktree.as_ref().unwrap();
        f.chats
            .enqueue(
                old,
                goblins_core::harness::TurnRequest {
                    id: "pending".into(),
                    text: "Inspect again".into(),
                },
            )
            .await
            .unwrap();
        fs::write(tree.path.join("README.md"), "unfinished\n").unwrap();
        let extra = tree.path.join("draft.txt");
        fs::write(&extra, "new file\n").unwrap();
        f.tick().await;
        Connection::open(&f.database).unwrap().execute(
            "UPDATE harness_turns SET stored=json_set(stored,'$.accounting.quiet_since',1) WHERE chat_id=?1",
            [old],
        ).unwrap();
        f.tick().await;
        let stalled: bool = Connection::open(&f.database)
            .unwrap()
            .query_row(
                "SELECT json_extract(reading,'$.is_stalled') FROM turn_ledger_v1 WHERE chat_id=?1",
                [old],
                |row| row.get(0),
            )
            .unwrap();
        assert!(stalled);
        let f = f.restart().await;
        assert!(f.tasks.pause("task", "stale").await.is_err());
        f.tasks.pause("task", &step.id).await.unwrap();
        for _ in 0..5 {
            f.tick().await;
            if f.active().await.state == TaskState::NeedsAttention {
                break;
            }
        }
        let f = f.restart().await;
        let paused = f.active().await;
        assert_eq!(
            paused.state,
            TaskState::NeedsAttention,
            "{:?}",
            paused.last_error
        );
        let fingerprint = paused.pause.unwrap().fingerprint.unwrap();
        let transfer = |agent| {
            f.tasks
                .transfer("task", "move", &step.id, &fingerprint, agent)
        };
        assert!(transfer(writer).await.is_err());
        fs::write(&extra, "changed").unwrap();
        assert!(transfer(replacement.clone()).await.is_err());
        fs::write(&extra, "new file\n").unwrap();
        let moved = transfer(replacement.clone()).await.unwrap();
        assert_eq!(
            transfer(replacement).await.unwrap().steps.len(),
            moved.steps.len()
        );
        assert!(moved.verified_fingerprint.is_none());
        assert!(moved.pause.is_none());
        assert_eq!(moved.worktree_project_id, running.worktree_project_id);
        assert_eq!(moved.worktree.as_ref().unwrap().path, tree.path);
        assert_eq!(
            fs::read_to_string(tree.path.join("README.md")).unwrap(),
            "unfinished\n"
        );
        assert_eq!(fs::read_to_string(&extra).unwrap(), "new file\n");
        assert_ne!(moved.steps.last().unwrap().chat_id, step.chat_id);
        assert!(
            f.chats
                .turn(
                    old,
                    goblins_core::harness::TurnRequest {
                        id: "late".into(),
                        text: "Continue".into()
                    }
                )
                .await
                .unwrap_err()
                .to_string()
                .contains("retired")
        );
        f.finish_chat(TaskStepKind::Implement, Some("Finished the work."))
            .await;
        f.finish_gate(0).await;
        f.finish_chat(TaskStepKind::Review, Some(APPROVED)).await;
        assert_eq!(f.active().await.state, TaskState::Ready);
        let checks: i64 = Connection::open(&f.database)
            .unwrap()
            .query_row(
                "SELECT sum(json_array_length(checks)) FROM turn_ledger_v1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(checks, 1);
        let retired = f.chats.status(old).await.unwrap();
        assert_eq!(retired.turns.len(), 1);
        assert_eq!(retired.message_queue.len(), 1);
        assert!(f.chats.grant_full_access(old, &tree.path).await.is_err());
    }
}

#[tokio::test]
async fn real_service_graph_requires_independent_review_and_retains_the_isolated_worktree() {
    let fixture = Fixture::new().await;
    fixture.through_implementation().await;
    fixture.finish_gate(0).await;
    let task = fixture.wait_running(TaskStepKind::Review).await;
    assert_eq!(task.state, TaskState::Reviewing);
    let action = fixture.stored_task()["actions"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(action["request"]["options"]["codex_sandbox"], "read-only");
    assert_eq!(action["request"]["options"]["restricted_review"], true);
    assert!(
        !action["turn"]["text"]
            .as_str()
            .unwrap()
            .contains("SELF-ATTESTATION-DO-NOT-TRUST")
    );
    let chats = task
        .steps
        .iter()
        .filter_map(|step| step.chat_id.clone())
        .collect::<BTreeSet<_>>();
    assert_eq!(chats.len(), 3);
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Ready);
    assert_eq!(task.review.unwrap().verdict, ReviewVerdict::Approved);
    assert!(task.verified_fingerprint.is_some());
    assert_eq!(task.cleanup, CleanupState::Retained);
    assert!(task.worktree.as_ref().unwrap().path.is_dir());
    assert_ne!(task.worktree.unwrap().path, fixture.source);
    let ships: i64 = Connection::open(&fixture.database)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM ships_v1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(ships, 0);
}

#[tokio::test]
async fn stop_during_task_dispatch_keeps_the_stage_ready_for_one_launch() {
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture.tasks.tick().await.unwrap();
    fixture.tasks.finish_context_builds().await.unwrap();
    let prior = fixture.active().await;

    {
        let mut tick = Box::pin(fixture.tasks.tick());
        assert!(futures_util::poll!(&mut tick).is_pending());
        fixture.sessions.store.shutdown.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(10), tick)
            .await
            .unwrap()
            .unwrap();
    }
    let resumed = fixture.restart().await;

    let ready = resumed.active().await;
    assert_eq!(ready.state, prior.state);
    assert_eq!(ready.steps[0].state, prior.steps[0].state);
    resumed.tasks.tick().await.unwrap();
    resumed.chats.tick().await.unwrap();
    resumed.sessions.tick().await.unwrap();
    resumed.tick().await;
    assert_eq!(resumed.active().await.steps[0].id, prior.steps[0].id);
    assert_eq!(resumed.calls("terminal.run"), 1);
}

#[tokio::test]
async fn stop_refuses_a_new_gate_before_storing_dispatch_intent() {
    let fixture = Fixture::new().await;
    let request = fixture.request().gate;
    fixture.sessions.store.shutdown.cancel();

    let refused = fixture.gates.run("source", request).await;

    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("engine is stopping")
    );
    assert!(fixture.gates.list("source").await.unwrap().is_empty());
}

#[tokio::test]
async fn stop_mid_gate_tick_keeps_prior_dispatch_intent_for_one_launch() {
    let fixture = Fixture::new().await;
    let request = fixture.request().gate;
    {
        let db = Connection::open(&fixture.database).unwrap();
        db.execute_batch("CREATE TRIGGER interrupt_gate BEFORE INSERT ON sessions BEGIN SELECT RAISE(ABORT,'interrupted enqueue'); END;").unwrap();
        assert!(
            fixture
                .gates
                .run("source", request.clone())
                .await
                .unwrap_err()
                .to_string()
                .contains("interrupted enqueue")
        );
        db.execute_batch("DROP TRIGGER interrupt_gate").unwrap();
    }
    let gate = fixture.gates.get("source", &request.id).await.unwrap();
    assert_eq!(gate.status, "dispatching");

    {
        let held = fixture.sessions.hold_admission().await;
        let mut tick = Box::pin(fixture.gates.tick());
        assert!(futures_util::poll!(&mut tick).is_pending());
        fixture.sessions.store.shutdown.cancel();
        drop(held);
        tokio::time::timeout(std::time::Duration::from_secs(10), tick)
            .await
            .unwrap()
            .unwrap();
    }
    let resumed = fixture.restart().await;

    assert_eq!(
        resumed.gates.get("source", &gate.id).await.unwrap().status,
        "dispatching"
    );
    resumed.gates.tick().await.unwrap();
    resumed.sessions.tick().await.unwrap();
    resumed.gates.tick().await.unwrap();
    resumed.sessions.tick().await.unwrap();
    assert_eq!(
        resumed.gates.get("source", &gate.id).await.unwrap().status,
        "running"
    );
    assert_eq!(resumed.calls("terminal.run"), 1);
}

#[tokio::test]
async fn restart_after_child_dispatch_keeps_exact_stage_and_turn_identity_without_duplicate_launch()
{
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture.tasks.tick().await.unwrap();
    fixture.tasks.finish_context_builds().await.unwrap();
    let before = fixture.stored_task();
    fixture.tasks.tick().await.unwrap(); // Child intent committed; coordinator acknowledgment is about to be lost.
    fixture.tasks.finish_context_builds().await.unwrap();
    Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=?1 WHERE id='task'",
            [serde_json::to_string(&before).unwrap()],
        )
        .unwrap();
    let resumed = fixture.reopened_tasks().await;
    for _ in 0..3 {
        fixture.sessions.tick().await.unwrap();
        fixture.chats.tick().await.unwrap();
        resumed.tick().await.unwrap();
    }
    let record = resumed.get("task").await.unwrap();
    assert_eq!(record.steps.len(), 1);
    let chat = fixture
        .chats
        .status(record.steps[0].chat_id.as_deref().unwrap())
        .await
        .unwrap();
    assert_eq!(chat.turns.len(), 1);
    assert_eq!(fixture.calls("terminal.run"), 1);
    assert_eq!(
        record.steps[0].id,
        before["record"]["steps"][0]["id"].as_str().unwrap()
    );
}

#[tokio::test]
async fn missing_provider_receipt_stops_the_graph_and_does_not_spend_a_repair() {
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture.finish_chat(TaskStepKind::Plan, None).await;
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Uncertain);
    assert_eq!(task.repairs_used, 0);
    let count = fixture.calls("terminal.run");
    for _ in 0..3 {
        fixture.tick().await;
    }
    assert_eq!(fixture.calls("terminal.run"), count);
    assert!(fixture.tasks.cleanup("task", None).await.is_err());
    assert!(
        fixture
            .tasks
            .resume("task", ResumeTask::default())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn repair_budget_is_durable_and_caps_three_code_changes_across_repeated_failures() {
    let fixture = Fixture::new().await;
    let mut request = fixture.request();
    request.tiering.classes = vec![TaskClass::Architecture];
    fixture.tasks.create(request).await.unwrap();
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the deep change."))
        .await;
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    for round in 0..3 {
        fixture.finish_gate(1).await;
        let task = fixture.active().await;
        assert_eq!(task.state, TaskState::Repairing);
        assert_eq!(task.repairs_used, round + 1);
        let reopened = fixture.reopened_tasks().await;
        assert_eq!(reopened.get("task").await.unwrap().repairs_used, round + 1);
        fixture
            .finish_chat(TaskStepKind::Repair, Some("Applied one bounded repair."))
            .await;
    }
    fixture.finish_gate(1).await;
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::NeedsAttention);
    assert_eq!(task.repairs_used, 3);
    assert_eq!(
        task.repairs_by_signature
            .values()
            .copied()
            .collect::<Vec<_>>(),
        vec![3]
    );
    assert_eq!(
        task.steps
            .iter()
            .filter(|step| step.kind == TaskStepKind::Repair)
            .count(),
        3
    );
    let launches = fixture.calls("terminal.run");
    fixture.tick().await;
    assert_eq!(fixture.calls("terminal.run"), launches);
    assert!(
        fixture
            .tasks
            .resume(
                "task",
                ResumeTask {
                    instruction: Some("One more repair".into()),
                    reset_repair_budget: false
                }
            )
            .await
            .is_err()
    );
    let resumed = fixture
        .tasks
        .resume("task", ResumeTask::default())
        .await
        .unwrap();
    assert_eq!(resumed.state, TaskState::Verifying);
    assert_eq!(resumed.repairs_used, 3);
    fixture.finish_gate(1).await;
    let resumed = fixture
        .tasks
        .resume(
            "task",
            ResumeTask {
                instruction: Some(
                    "The operator has inspected the failure; handle this new case.".into(),
                ),
                reset_repair_budget: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(resumed.state, TaskState::Repairing);
    assert_eq!(resumed.repair_epoch, 1);
    assert_eq!(resumed.repairs_used, 1);
    assert_eq!(resumed.lifetime_repairs, 4);
    assert!(resumed.steps.len() > task.steps.len());
    assert_eq!(
        fixture
            .reopened_tasks()
            .await
            .get("task")
            .await
            .unwrap()
            .lifetime_repairs,
        4
    );
}

#[tokio::test]
async fn changing_files_during_review_invalidates_approval_and_runs_new_gates_before_new_review() {
    let fixture = Fixture::new().await;
    fixture.through_implementation().await;
    fixture.finish_gate(0).await;
    let reviewing = fixture.wait_running(TaskStepKind::Review).await;
    let old_gate = reviewing.gate_id.clone();
    fs::write(
        reviewing.worktree.as_ref().unwrap().path.join("README.md"),
        "changed after verification\n",
    )
    .unwrap();
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Verifying);
    assert_eq!(task.freshness_restarts, 1);
    assert!(task.verified_fingerprint.is_none());
    assert!(task.review.is_none());
    assert_eq!(task.repairs_used, 0);
    fixture.finish_gate(0).await;
    let reviewing = fixture.active().await;
    assert_ne!(reviewing.gate_id, old_gate);
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    assert_eq!(fixture.active().await.state, TaskState::Ready);
}

#[tokio::test]
async fn prose_is_not_a_review_verdict_and_change_requests_consume_the_shared_budget() {
    let fixture = Fixture::new().await;
    fixture.through_implementation().await;
    fixture.finish_gate(0).await;
    fixture
        .finish_chat(TaskStepKind::Review, Some("Looks good to me."))
        .await;
    assert_eq!(fixture.active().await.state, TaskState::NeedsAttention);
    assert!(fixture.active().await.review.is_none());
    let other = Fixture::new().await;
    other.through_implementation().await;
    other.finish_gate(0).await;
    other.finish_chat(TaskStepKind::Review,Some(r#"{"verdict":"changes_requested","summary":"A missing case must be fixed.","findings":["Handle the empty input case."]}"#)).await;
    let task = other.active().await;
    assert_eq!(task.state, TaskState::Repairing);
    assert_eq!(task.repairs_used, 1);
    assert!(task.verified_fingerprint.is_none());
}

#[tokio::test]
async fn cancelling_a_queued_gate_prevents_later_dispatch_and_dirty_cleanup_never_forces_removal() {
    let fixture = Fixture::new().await;
    fixture.through_implementation().await;
    fixture.tasks.tick().await.unwrap(); // Persist/enqueue the gate without letting the session scheduler launch it.
    fixture.tasks.finish_context_builds().await.unwrap();
    let launches = fixture.calls("terminal.run");
    let task = fixture.tasks.cancel("task").await.unwrap();
    assert_eq!(task.state, TaskState::Cancelled);
    for _ in 0..2 {
        fixture.tick().await;
    }
    assert_eq!(fixture.calls("terminal.run"), launches);
    let path = task.worktree.unwrap().path;
    fs::write(path.join("keep-my-work.txt"), "retained content\n").unwrap();
    let task = fixture.tasks.cleanup("task", None).await.unwrap();
    assert_eq!(task.cleanup, CleanupState::Pending);
    assert!(path.join("keep-my-work.txt").is_file());
    fs::remove_file(path.join("keep-my-work.txt")).unwrap();
    let task = fixture.tasks.cleanup("task", None).await.unwrap();
    assert_eq!(task.cleanup, CleanupState::Removed);
    assert!(!path.exists());
    assert!(fixture.source.join("README.md").exists());
}

#[tokio::test]
async fn a_task_id_whose_quest_is_archived_starts_no_second_quest() {
    let fixture = Fixture::new().await;
    Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "INSERT INTO archive_index_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts)
             VALUES('task',?1,'source',0,'2025-01',1,'digest','archived',0,1)",
            [&fixture.request().id],
        )
        .unwrap();

    let refused = fixture.tasks.create(fixture.request()).await.unwrap_err();

    assert!(refused.to_string().contains("archived"), "{refused:#}");
}

async fn run_a_pass_over_a_landed_quest(fixture: &Fixture) {
    Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "INSERT INTO merge_train_v1(id,project_id,position,task_id,state,data)
             VALUES('entry','source',1,'task','landed','{}')",
            [],
        )
        .unwrap();
    let state_dir = fixture.sessions.state_dir.canonicalize().unwrap();
    let ten_days_on = now_ms() + 10 * DAY_MS;
    Storage::open(fixture.sessions.store.clone(), &state_dir, 0)
        .await
        .unwrap()
        .tick(ten_days_on)
        .await
        .unwrap();
    let housekeeping = Housekeeping::new(
        fixture.sessions.store.clone(),
        &state_dir,
        fixture.projects.clone(),
        fixture.tasks.clone(),
        0,
    );
    for _ in 0..40 {
        housekeeping.tick(ten_days_on).await.unwrap();
    }
}

fn with_a_build_folder(fixture: &Fixture, worktree: &Path) {
    fs::write(fixture.source.join(".git/info/exclude"), "target/\n").unwrap();
    fs::create_dir_all(worktree.join("target/debug")).unwrap();
    fs::write(worktree.join("target/debug/app"), "built\n").unwrap();
}

#[tokio::test]
async fn housekeeping_removes_a_landed_worktree_with_its_build_folder() {
    let fixture = Fixture::new().await;
    let path = fixture.ready().await.worktree.unwrap().path;
    with_a_build_folder(&fixture, &path);

    run_a_pass_over_a_landed_quest(&fixture).await;

    assert!(!path.exists());
    assert_eq!(fixture.active().await.cleanup, CleanupState::Removed);
}

#[tokio::test]
async fn housekeeping_leaves_the_build_folder_of_a_worktree_it_may_not_remove() {
    for holding in [
        "an uncommitted file",
        "an unlanded commit",
        "another ignored file",
        "a terminal running in a folder of it",
    ] {
        let fixture = Fixture::new().await;
        let path = fixture.ready().await.worktree.unwrap().path;
        with_a_build_folder(&fixture, &path);
        match holding {
            "an uncommitted file" => fs::write(path.join("draft.txt"), "unsaved\n").unwrap(),
            "an unlanded commit" => {
                fs::write(path.join("more.txt"), "more\n").unwrap();
                git(&path, &["add", "more.txt"]);
                git(
                    &path,
                    &[
                        "-c",
                        "user.name=Fixture",
                        "-c",
                        "user.email=fixture@example.invalid",
                        "-c",
                        "commit.gpgsign=false",
                        "commit",
                        "-qm",
                        "more",
                    ],
                );
            }
            "another ignored file" => {
                fs::write(fixture.source.join(".git/info/exclude"), "target/\n*.log\n").unwrap();
                fs::write(path.join("notes.log"), "only copy\n").unwrap();
            }
            _ => {
                fs::create_dir(path.join("web")).unwrap();
                fixture
                    .sessions
                    .start(SessionStartRequest {
                        id: "terminal".into(),
                        cwd: path.join("web"),
                        argv: vec!["/bin/true".into()],
                        resources: resources(),
                        priority: 0,
                    })
                    .await
                    .unwrap();
                fixture.sessions.tick().await.unwrap();
            }
        }

        run_a_pass_over_a_landed_quest(&fixture).await;

        assert!(path.join("target/debug/app").exists(), "{holding}");
        assert_ne!(
            fixture.active().await.cleanup,
            CleanupState::Removed,
            "{holding}"
        );
    }
}

#[tokio::test]
async fn task_id_conflicts_do_not_create_another_worktree_and_base_head_is_frozen() {
    let fixture = Fixture::new().await;
    let first = fixture.start().await;
    let again = fixture.start().await;
    assert_eq!(first.worktree_project_id, again.worktree_project_id);
    let mut different = fixture.request();
    different.instruction = "A different task.".into();
    assert!(fixture.tasks.create(different).await.is_err());
    fs::write(fixture.source.join("README.md"), "new source head\n").unwrap();
    git(&fixture.source, &["add", "README.md"]);
    git(
        &fixture.source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "source moved",
        ],
    );
    fixture.tasks.tick().await.unwrap();
    fixture.tasks.finish_context_builds().await.unwrap();
    let task = fixture.active().await;
    assert_eq!(
        fs::read_to_string(task.worktree.unwrap().path.join("README.md")).unwrap(),
        "original\n"
    );
    assert_eq!(fixture.projects.worktrees("source").await.unwrap().len(), 1);
}

#[tokio::test]
async fn stage_bridges_are_rebound_and_review_cannot_inherit_worker_mutation_tools() {
    let fixture = Fixture::new().await;
    let mut request = fixture.request();
    let source_scope = BridgeScope {
        chat_id: request.worker.id.clone(),
        project_id: "source".into(),
        server_ids: BTreeSet::from(["external-tools".into()]),
        browser_ids: BTreeSet::from(["browser".into()]),
        read_only: false,
    };
    let path = fixture.bridge.prepare(source_scope).await.unwrap();
    request.worker.options.mcp_bridge = Some(goblins_core::harness::McpBridgeConfig {
        command: "/bin/true".into(),
        args: vec![
            "mcp".into(),
            "--bridge".into(),
            path.to_str().unwrap().into(),
        ],
    });
    request.reviewer = request.worker.clone();
    request.reviewer.model = Some("fixture-reviewer".into());
    fixture.tasks.create(request).await.unwrap();
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the isolated work."))
        .await;
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    fixture.finish_gate(0).await;
    let task = fixture.wait_running(TaskStepKind::Review).await;
    let chat = task.steps.last().unwrap().chat_id.as_deref().unwrap();
    let raw: String = Connection::open(&fixture.database)
        .unwrap()
        .query_row(
            "SELECT scope FROM chat_bridges_v1 WHERE chat_id=?1",
            [chat],
            |row| row.get(0),
        )
        .unwrap();
    let scope: BridgeScope = serde_json::from_str(&raw).unwrap();
    assert!(scope.read_only);
    assert!(scope.server_ids.is_empty());
    assert!(scope.browser_ids.is_empty());
    assert_eq!(scope.project_id, task.worktree_project_id);
    let stage = fixture.stored_task()["actions"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let args = stage["request"]["options"]["mcp_bridge"]["args"]
        .as_array()
        .unwrap();
    assert_ne!(args[2].as_str().unwrap(), path.to_str().unwrap());
    assert!(
        !serde_json::to_string(&task)
            .unwrap()
            .contains("capability_token")
    );
}

#[tokio::test]
async fn ceo_and_worker_messages_are_scoped_ordered_and_acknowledged_once() {
    let fixture = Fixture::new().await;
    let mut request = fixture.request();
    let scope = |chat_id: &str| BridgeScope {
        chat_id: chat_id.into(),
        project_id: "source".into(),
        server_ids: BTreeSet::new(),
        browser_ids: BTreeSet::new(),
        read_only: false,
    };
    let mut ceo = request.worker.clone();
    ceo.id = "ceo".into();
    fixture.chats.create(ceo).await.unwrap();
    Portfolio::open(fixture.sessions.store.clone())
        .await
        .unwrap()
        .bind(CeoBinding {
            project_id: "source".into(),
            chat_id: "ceo".into(),
        })
        .await
        .unwrap();
    let ceo = scope("ceo");
    let source_bridge = fixture
        .bridge
        .prepare(scope(&request.worker.id))
        .await
        .unwrap();
    request.worker.options.mcp_bridge = Some(goblins_core::harness::McpBridgeConfig {
        command: "/bin/true".into(),
        args: vec![
            "mcp".into(),
            "--bridge".into(),
            source_bridge.to_str().unwrap().into(),
        ],
    });
    fixture.tasks.create(request).await.unwrap();
    let tool = |name: &str, arguments: Value| AgentToolCall {
        name: name.into(),
        arguments: arguments.as_object().unwrap().clone(),
    };
    let send = "goblins_task_message_send";
    let list = "goblins_task_messages";
    let ack = "goblins_task_message_ack";
    let instruction =
        json!({"id":"focus","task_id":"task","text":"Check the fixture output first."});
    let saved = fixture
        .bridge
        .call(&ceo, tool(send, instruction.clone()))
        .await
        .unwrap();
    assert_eq!(saved["sender"], "ceo");
    assert_eq!(
        fixture
            .bridge
            .call(&ceo, tool(send, instruction))
            .await
            .unwrap(),
        saved
    );
    assert!(
        fixture
            .bridge
            .call(
                &ceo,
                tool(
                    send,
                    json!({"id":"focus","task_id":"task","text":"Different"})
                )
            )
            .await
            .is_err()
    );
    assert!(
        fixture
            .bridge
            .call(&ceo, tool(ack, json!({"seq":saved["seq"]})))
            .await
            .is_err()
    );
    assert!(
        fixture
            .bridge
            .call(&scope("arbitrary-chat"), tool(list, json!({})))
            .await
            .is_err()
    );

    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    let task = fixture.wait_running(TaskStepKind::Implement).await;
    let worker_chat = task.steps.last().unwrap().chat_id.as_deref().unwrap();
    let descriptor_path =
        fixture.stored_task()["actions"][1]["request"]["options"]["mcp_bridge"]["args"][2]
            .as_str()
            .unwrap()
            .to_owned();
    let descriptor: Value = serde_json::from_slice(&fs::read(descriptor_path).unwrap()).unwrap();
    let worker = fixture
        .bridge
        .authenticate(descriptor["capability_token"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(worker.chat_id, worker_chat);
    assert_eq!(worker.project_id, task.worktree_project_id);
    assert!(
        fixture
            .bridge
            .call(&worker, tool(list, json!({"task_id":"other-task"})))
            .await
            .is_err()
    );
    let page = fixture
        .bridge
        .call(&worker, tool(list, json!({})))
        .await
        .unwrap();
    assert_eq!(page["messages"], json!([saved]));
    let checked = fixture
        .bridge
        .call(&worker, tool(ack, json!({"seq":saved["seq"]})))
        .await
        .unwrap();
    assert!(checked["acknowledged_at_ms"].is_number());
    assert_eq!(
        fixture
            .bridge
            .call(&worker, tool(ack, json!({"seq":saved["seq"]})))
            .await
            .unwrap(),
        checked
    );
    let progress = fixture
        .bridge
        .call(
            &worker,
            tool(
                send,
                json!({"id":"progress","text":"The fixture checks out."}),
            ),
        )
        .await
        .unwrap();
    assert_eq!(progress["sender"], "worker");
    assert_eq!(progress["task_id"], "task");

    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    let reopened = BridgeService::open(
        fixture.sessions.store.clone(),
        fixture.projects.clone(),
        fixture.mcp.clone(),
        &fixture.root.path().join("state"),
        "http://127.0.0.1:43220".into(),
    )
    .await
    .unwrap();
    assert!(reopened.call(&worker, tool(list, json!({}))).await.is_err());
    let page = reopened
        .call(&ceo, tool(list, json!({"after":saved["seq"]})))
        .await
        .unwrap();
    assert_eq!(page["messages"], json!([progress]));
    assert_eq!(page["next"], progress["seq"]);
    assert_eq!(page["more"], false);
    let acknowledged = reopened
        .call(&ceo, tool(ack, json!({"seq":progress["seq"]})))
        .await
        .unwrap();
    assert!(acknowledged["acknowledged_at_ms"].is_number());
}

#[tokio::test]
async fn pending_tool_approval_stops_completed_worker_until_explicit_resolution_and_resume() {
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    let catalog = IntegrationService::open(fixture.sessions.store.clone())
        .await
        .unwrap();
    let mut snapshot = catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers.push(serde_json::from_value(json!({"id":"approval-server","label":"Approval server","enabled":true,"transport":{"kind":"stdio","executable":"/bin/true"},"allowed_tools":["change_resource"],"approval_required":true})).unwrap());
    catalog
        .replace(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    let project_id = fixture.active().await.worktree_project_id;
    let approval = fixture
        .mcp
        .call(
            "approval-server",
            "change_resource",
            McpCallRequest {
                project_id: project_id.clone(),
                operation_id: "pending-change".into(),
                arguments: serde_json::Map::new(),
                approved: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(approval.state, "awaiting_approval");
    fixture
        .finish_chat(
            TaskStepKind::Implement,
            Some("Awaiting the requested tool approval."),
        )
        .await;
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::NeedsAttention);
    assert_eq!(task.repairs_used, 0);
    assert!(
        task.last_error
            .as_deref()
            .unwrap()
            .contains("pending tool approvals")
    );
    assert!(
        fixture
            .tasks
            .resume("task", ResumeTask::default())
            .await
            .is_err()
    );
    fixture
        .mcp
        .decide(
            &project_id,
            "approval-server",
            "pending-change",
            false,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    let task = fixture
        .tasks
        .resume("task", ResumeTask::default())
        .await
        .unwrap();
    assert_eq!(task.state, TaskState::Verifying);
    assert_eq!(task.repairs_used, 0);
}

#[tokio::test]
async fn relative_verification_script_is_resolved_in_the_isolated_worktree() {
    let fixture = Fixture::new().await;
    let script = fixture.source.join("verify.sh");
    support::write_executable(&script, "#!/bin/sh\nexit 0\n", "755");
    git(&fixture.source, &["add", "verify.sh"]);
    git(
        &fixture.source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "verification script",
        ],
    );
    let mut request = fixture.request();
    request.gate.argv = vec!["./verify.sh".into()];
    fixture.tasks.create(request).await.unwrap();
    fixture.finish_chat(TaskStepKind::Plan, Some("Plan.")).await;
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    let task = fixture.wait_running(TaskStepKind::Verify).await;
    let gate = fixture
        .gates
        .get(
            &task.worktree_project_id,
            task.steps.last().unwrap().gate_id.as_deref().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        PathBuf::from(&gate.command[0]),
        task.worktree
            .unwrap()
            .path
            .join("verify.sh")
            .canonicalize()
            .unwrap()
    );
    assert_ne!(PathBuf::from(&gate.command[0]), script);
}

#[tokio::test]
async fn every_native_worker_uses_its_own_plan_options_in_real_chat_creation() {
    for kind in [HarnessKind::ClaudeCode, HarnessKind::Codex, HarnessKind::Pi] {
        let fixture = Fixture::new().await;
        let mut request = fixture.request();
        request.worker.kind = kind;
        request.worker.options.pi_rpc = kind == HarnessKind::Pi;
        fixture.tasks.create(request).await.unwrap();
        fixture.tasks.tick().await.unwrap();
        fixture.tasks.finish_context_builds().await.unwrap();
        fixture.tasks.tick().await.unwrap();
        fixture.tasks.finish_context_builds().await.unwrap();
        let task = fixture.active().await;
        assert_eq!(task.state, TaskState::Planning, "{:?}", task.last_error);
        let chat = fixture
            .chats
            .status(task.steps[0].chat_id.as_deref().unwrap())
            .await
            .unwrap();
        assert_eq!(chat.kind, kind);
        assert_eq!(chat.turns.len(), 1);
        let action = fixture.stored_task()["actions"][0].clone();
        match kind {
            HarnessKind::Acp => unreachable!("this fixture exercises native planning profiles"),
            HarnessKind::ClaudeCode => {
                assert_eq!(
                    action["request"]["options"]["claude_permission_mode"],
                    "plan"
                );
                assert_eq!(
                    action["request"]["options"]["codex_sandbox"],
                    "workspace-write"
                );
            }
            HarnessKind::Codex => {
                assert_eq!(action["request"]["options"]["codex_sandbox"], "read-only");
                assert_eq!(
                    action["request"]["options"]["claude_permission_mode"],
                    "default"
                );
            }
            HarnessKind::Pi => {
                assert_eq!(action["request"]["options"]["restricted_review"], true);
                assert!(action["request"]["options"].get("pi_rpc").is_none());
                assert_eq!(
                    action["request"]["options"]["sandbox"]["mode"],
                    "project_readonly"
                );
                assert!(action["request"]["options"]["mcp_bridge"].is_null());
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn acp_task_uses_the_pinned_transport_and_stage_specific_worktree_permissions() {
    let fixture = Fixture::new().await;
    let mut request = fixture.request();
    const ADAPTER: &str = r#"import errno, json, sys
from pathlib import Path

def receive(method):
    request = json.loads(sys.stdin.readline())
    assert request['method'] == method
    return request

def send(**fields):
    print(json.dumps(dict(jsonrpc='2.0', **fields)), flush=True)

send(id=receive('initialize')['id'], result={'protocolVersion': 1})
session = receive('session/new')
assert Path(session['params']['cwd']) == Path.cwd()
send(id=session['id'], result={'sessionId': str(Path.cwd()) + sys.argv[1]})
request = receive('session/prompt')
text = request['params']['prompt'][0]['text']
assert Path('README.md').read_text() == 'original\n'
if 'Implement the requested work in this worktree.' in text:
    Path('output.txt').write_text('fixture implementation\n')
    message = 'Implemented.'
else:
    try:
        Path('denied.txt').write_text('unexpected write')
    except OSError as error:
        assert error.errno in (errno.EROFS, errno.EACCES)
    else:
        raise AssertionError('stage must be read-only')
    if 'Planning only:' in text:
        message = 'Plan: add output.txt and verify its contents.'
    else:
        assert 'independent READ-ONLY review' in text
        assert Path('output.txt').read_text() == 'fixture implementation\n'
        message = json.dumps(dict(verdict='approved', summary='Verified fixture output.', findings=[]))
def update(**values):
    send(method='session/update', params={'sessionId': request['params']['sessionId'], 'update': values})

update(sessionUpdate='agent_message_chunk', content={'type': 'text', 'text': 'Checking the worktree.'})
update(sessionUpdate='tool_call', toolCallId='check', title='Inspect worktree', status='completed')
update(sessionUpdate='agent_message_chunk', content={'type': 'text', 'text': message[:8]})
update(sessionUpdate='agent_message_chunk', content={'type': 'text', 'text': message[8:]})
send(id=request['id'], result={'stopReason': 'end_turn'})
"#;
    for profile in [&mut request.worker, &mut request.reviewer] {
        profile.kind = HarnessKind::Acp;
        profile.executable = "/usr/bin/python3".into();
        profile.options.acp_arguments = vec!["-c".into(), ADAPTER.into(), profile.id.clone()];
    }
    request.worker.model = None;
    request.reviewer.model = None;
    request.gate.argv = vec![
        "/usr/bin/python3".into(),
        "-c".into(),
        "from pathlib import Path; assert Path('output.txt').read_text() == 'fixture implementation\\n'"
            .into(),
    ];
    fixture.tasks.create(request).await.unwrap();

    for (kind, sandbox) in [
        (TaskStepKind::Plan, "project_readonly"),
        (TaskStepKind::Implement, "project_write"),
        (TaskStepKind::Review, "project_readonly"),
    ] {
        if kind == TaskStepKind::Review {
            let task = fixture.wait_running(TaskStepKind::Verify).await;
            let gate = fixture
                .gates
                .get(
                    &task.worktree_project_id,
                    task.steps.last().unwrap().gate_id.as_deref().unwrap(),
                )
                .await
                .unwrap();
            let code = Command::new(&gate.command[0])
                .args(&gate.command[1..])
                .current_dir(&task.worktree.unwrap().path)
                .status()
                .unwrap()
                .code()
                .unwrap();
            assert_eq!(code, 0);
            fixture.finish_gate(code).await;
        }
        let task = fixture.wait_running(kind).await;
        let action = fixture.stored_task()["actions"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(action["request"]["kind"], "acp");
        assert_eq!(action["request"]["options"]["sandbox"]["mode"], sandbox);
        let chat = fixture
            .chats
            .status(task.steps.last().unwrap().chat_id.as_deref().unwrap())
            .await
            .unwrap();
        let session = fixture
            .sessions
            .status(&chat.turns[0].session_id)
            .await
            .unwrap();
        let address = session.address.unwrap();
        let terminals: Value =
            serde_json::from_slice(&fs::read(fixture.root.path().join("terminals.json")).unwrap())
                .unwrap();
        let descriptor = Path::new(terminals[&address]["argv"][2].as_str().unwrap());
        let code = run_wrapper(descriptor).await.unwrap();
        let receipt: Value =
            serde_json::from_slice(&fs::read(descriptor.with_file_name("result.json")).unwrap())
                .unwrap();
        fixture.finish_session(&address, code);
        fixture.tick().await;
        let worktree = task.worktree.unwrap().path;
        assert!(!worktree.join("denied.txt").exists());
        assert!(!fixture.source.join("output.txt").exists());
        assert_eq!(code, 0, "{kind:?}: {receipt}");
        assert_eq!(receipt["state"], "completed");
    }
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Ready);
    assert_eq!(task.review.unwrap().verdict, ReviewVerdict::Approved);
    assert!(task.verified_fingerprint.is_some());
}

#[tokio::test]
async fn uncertain_tool_effect_stops_a_completed_worker_and_cannot_be_resumed() {
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture.finish_chat(TaskStepKind::Plan, Some("Plan.")).await;
    let project = fixture.active().await.worktree_project_id;
    let catalog = IntegrationService::open(fixture.sessions.store.clone())
        .await
        .unwrap();
    let mut snapshot = catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers.push(serde_json::from_value(json!({"id":"uncertain-server","label":"Uncertain server","enabled":true,"transport":{"kind":"stdio","executable":"/bin/true"},"allowed_tools":["effect"]})).unwrap());
    catalog
        .replace(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    fixture
        .mcp
        .call(
            "uncertain-server",
            "effect",
            McpCallRequest {
                project_id: project.clone(),
                operation_id: "lost-reply".into(),
                arguments: serde_json::Map::new(),
                approved: false,
            },
        )
        .await
        .unwrap();
    // Model the broker's durable receipt after a tool effect loses its reply;
    // no tool is actually called by this protocol fixture.
    Connection::open(&fixture.database).unwrap().execute("UPDATE mcp_operations_v1 SET data=json_set(data,'$.record.state','uncertain') WHERE project_id=?1 AND operation_id='lost-reply'",[project]).unwrap();
    fixture
        .finish_chat(TaskStepKind::Implement, Some("The provider turn ended."))
        .await;
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Uncertain);
    assert_eq!(task.repairs_used, 0);
    assert!(
        fixture
            .tasks
            .resume("task", ResumeTask::default())
            .await
            .is_err()
    );
    let launches = fixture.calls("terminal.run");
    fixture.tick().await;
    assert_eq!(fixture.calls("terminal.run"), launches);
}

#[tokio::test]
async fn one_gate_with_a_conflicting_session_binding_does_not_starve_a_later_gate() {
    let fixture = Fixture::new().await;
    let worktree = fixture
        .projects
        .create_worktree("source", "other", "HEAD")
        .await
        .unwrap();
    fixture
        .projects
        .register(RegisterProject {
            id: "z-good".into(),
            name: "Other worktree".into(),
            cwd: worktree.path,
        })
        .await
        .unwrap();
    let request = fixture.request().gate;
    let bad = fixture.gates.run("source", request.clone()).await.unwrap();
    let good = fixture.gates.run("z-good", request).await.unwrap();
    fixture.sessions.tick().await.unwrap();
    let good_session = fixture.sessions.status(&good.session_id).await.unwrap();
    fixture.finish_session(good_session.address.as_deref().unwrap(), 0);
    fixture.sessions.tick().await.unwrap();
    let database = Connection::open(&fixture.database).unwrap();
    database.execute("UPDATE gates_v1 SET data=json_set(data,'$.request.argv[0]','/bin/false') WHERE project_id='source' AND id=?1",[&bad.id]).unwrap();
    fixture.gates.tick().await.unwrap();
    assert_eq!(
        fixture.gates.get("source", &bad.id).await.unwrap().status,
        "uncertain"
    );
    assert_eq!(
        fixture.gates.get("z-good", &good.id).await.unwrap().status,
        "passed"
    );
}

#[tokio::test]
async fn durable_takeover_intents_pause_tasks_before_session_enqueue_and_explicit_resume_reverifies()
 {
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture
        .finish_chat_with_task_tick(
            TaskStepKind::Plan,
            Some("Plan ready for inspection."),
            false,
        )
        .await;
    let task = fixture.active().await;
    let chat = task.steps[0].chat_id.as_deref().unwrap();
    let takeover = fixture
        .chats
        .takeover(
            chat,
            goblins_core::harness::TakeoverRequest {
                operation_id: "inspect-plan".into(),
            },
        )
        .await
        .unwrap();
    fixture.tasks.tick().await.unwrap();
    fixture.tasks.finish_context_builds().await.unwrap();
    assert_eq!(fixture.active().await.state, TaskState::NeedsAttention);
    assert!(fixture.sessions.status(&takeover.session_id).await.is_err());
    assert!(
        fixture
            .tasks
            .resume("task", ResumeTask::default())
            .await
            .is_err()
    );
    assert_eq!(
        fixture.tasks.cancel("task").await.unwrap().state,
        TaskState::Cancelled
    );
    fixture.tick().await;
    assert_eq!(fixture.calls("terminal.run"), 1);

    let manual = Fixture::new().await;
    manual.through_implementation().await;
    let task = manual.active().await;
    let chat = task
        .steps
        .iter()
        .find(|step| step.kind == TaskStepKind::Implement)
        .unwrap()
        .chat_id
        .as_deref()
        .unwrap();
    manual
        .chats
        .takeover(
            chat,
            goblins_core::harness::TakeoverRequest {
                operation_id: "inspect-implementation".into(),
            },
        )
        .await
        .unwrap();
    manual.tasks.tick().await.unwrap();
    manual.tasks.finish_context_builds().await.unwrap();
    assert_eq!(manual.active().await.state, TaskState::NeedsAttention);
    manual
        .chats
        .cancel_takeover(chat, "inspect-implementation", "operator-finished")
        .await
        .unwrap();
    let resumed = manual
        .tasks
        .resume("task", ResumeTask::default())
        .await
        .unwrap();
    assert_eq!(resumed.state, TaskState::Verifying);
    assert_eq!(
        resumed
            .steps
            .iter()
            .filter(|step| step.kind == TaskStepKind::Verify)
            .count(),
        2
    );
    manual.finish_gate(0).await;
    manual
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    assert_eq!(manual.active().await.state, TaskState::Ready);
}

#[tokio::test]
async fn frozen_role_models_and_skills_reach_the_actual_delivery_stages() {
    use goblins_core::delivery_policy::{Effort, freeze_skills};

    let fixture = Fixture::new().await;
    let mut request = fixture.request();
    request.worker.model = Some("fixture-lead".into());
    request.worker.options.effort = Some(Effort::High);
    let mut implementer = request.worker.clone();
    implementer.id = "implement-template".into();
    implementer.model = Some("fixture-writer".into());
    implementer.options.effort = Some(Effort::Medium);
    request.implementer = Some(implementer);
    request.reviewer.model = Some("fixture-reviewer".into());
    request.skills = freeze_skills(None, "source", &[]).unwrap();
    let record = fixture.tasks.create(request).await.unwrap();
    assert_eq!(record.skill_digests.len(), 3);

    fixture.wait_running(TaskStepKind::Plan).await;
    let plan = fixture.stored_task()["actions"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(plan["request"]["model"], "fixture-lead");
    assert_eq!(plan["request"]["options"]["effort"], "high");
    assert!(
        plan["turn"]["text"]
            .as_str()
            .unwrap()
            .contains("Owner-approved skill project-check")
    );
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;

    fixture.wait_running(TaskStepKind::Implement).await;
    let implement = fixture.stored_task()["actions"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(implement["request"]["model"], "fixture-writer");
    assert_eq!(implement["request"]["options"]["effort"], "medium");
    assert!(
        implement["turn"]["text"]
            .as_str()
            .unwrap()
            .contains("Owner-approved skill implementation-hygiene")
    );
    assert!(
        !implement["turn"]["text"]
            .as_str()
            .unwrap()
            .contains("Owner-approved skill independent-review")
    );
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    fixture.finish_gate(0).await;

    fixture.wait_running(TaskStepKind::Review).await;
    let review = fixture.stored_task()["actions"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(review["request"]["model"], "fixture-reviewer");
    assert_eq!(review["request"]["options"]["restricted_review"], true);
    assert!(
        review["turn"]["text"]
            .as_str()
            .unwrap()
            .contains("Owner-approved skill independent-review")
    );
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    assert_eq!(fixture.active().await.state, TaskState::Ready);
}

struct TrackedSource {
    other: PathBuf,
    remote: PathBuf,
}

fn git_text(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// The source tracks a local bare "origin"; a second clone moves the remote
/// ahead of it. No network remote is ever contacted.
fn track_origin(fixture: &Fixture) -> TrackedSource {
    let remote = fixture.root.path().join("origin.git");
    fs::create_dir(&remote).unwrap();
    git(&remote, &["init", "--quiet", "--bare"]);
    let branch = git_text(&fixture.source, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(
        &remote,
        &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
    );
    git(
        &fixture.source,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(
        &fixture.source,
        &["push", "--quiet", "-u", "origin", "HEAD"],
    );
    let other = fixture.root.path().join("other");
    git(
        fixture.root.path(),
        &[
            "clone",
            "--quiet",
            remote.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    TrackedSource { other, remote }
}

fn advance_remote(tracked: &TrackedSource) {
    git(
        &tracked.other,
        &[
            "-c",
            "user.name=Other",
            "-c",
            "user.email=other@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "remote work",
        ],
    );
    git(&tracked.other, &["push", "--quiet", "origin", "HEAD"]);
}

#[tokio::test]
async fn task_creation_refuses_a_default_base_that_is_behind_its_remote() {
    let fixture = Fixture::new().await;
    let tracked = track_origin(&fixture);
    advance_remote(&tracked);

    let error = fixture.tasks.create(fixture.request()).await.unwrap_err();

    let message = error.to_string();
    assert!(
        message.contains("behind its remote by 1 commit"),
        "{message}"
    );
    assert!(fixture.tasks.get("task").await.is_err());
}

#[tokio::test]
async fn task_creation_accepts_an_explicit_base_even_when_behind_its_remote() {
    let fixture = Fixture::new().await;
    let tracked = track_origin(&fixture);
    advance_remote(&tracked);
    let mut request = fixture.request();
    request.base = git_text(&fixture.source, &["rev-parse", "HEAD"]);

    let task = fixture.tasks.create(request).await.unwrap();

    assert!(task.last_error.is_none());
}

#[tokio::test]
async fn task_creation_notes_an_unreachable_remote_and_proceeds() {
    let fixture = Fixture::new().await;
    let tracked = track_origin(&fixture);
    fs::remove_dir_all(&tracked.remote).unwrap();

    let task = fixture.tasks.create(fixture.request()).await.unwrap();

    assert!(
        task.last_error
            .as_deref()
            .is_some_and(|note| note.contains("could not be reached")),
        "{:?}",
        task.last_error
    );
}

#[tokio::test]
async fn task_creation_from_an_up_to_date_checkout_has_no_note() {
    let fixture = Fixture::new().await;
    track_origin(&fixture);

    let task = fixture.tasks.create(fixture.request()).await.unwrap();

    assert!(task.last_error.is_none());
}

#[tokio::test]
async fn a_task_waiting_for_capacity_says_why_until_it_is_admitted() {
    let fixture = Fixture::new().await;
    for id in ["busy-1", "busy-2"] {
        fixture
            .sessions
            .start(SessionStartRequest {
                id: id.into(),
                cwd: fixture.source.clone(),
                argv: vec!["/bin/true".into()],
                resources: resources(),
                priority: 0,
            })
            .await
            .unwrap();
    }
    fixture.tick().await;
    fixture.start().await;

    for _ in 0..4 {
        fixture.tick().await;
    }
    let waiting = fixture.active().await;
    let listed = fixture.tasks.held_work(None).await.unwrap();
    let busy = fixture.sessions.status("busy-1").await.unwrap();
    fixture.finish_session(busy.address.as_deref().unwrap(), 0);
    let admitted = fixture.wait_running(TaskStepKind::Plan).await;

    assert_eq!(waiting.state, TaskState::Planning);
    let reason = waiting.waiting_reason.unwrap();
    assert!(
        reason.contains("Waiting for a running job to release a concurrency slot"),
        "{reason}"
    );
    assert_eq!(
        serde_json::to_value(&listed.work[0]).unwrap()["waiting_reason"],
        reason.as_str()
    );
    assert_eq!(admitted.waiting_reason, None);
}

async fn agent_tool(
    fixture: &Fixture,
    scope: &BridgeScope,
    name: &str,
    arguments: Value,
) -> anyhow::Result<Value> {
    fixture
        .bridge
        .call(
            scope,
            AgentToolCall {
                name: name.into(),
                arguments: arguments.as_object().unwrap().clone(),
            },
        )
        .await
}

#[tokio::test]
async fn what_a_goblin_saves_to_the_project_notes_reaches_the_ceo_and_the_next_session() {
    let fixture = Fixture::new().await;
    let scope = |chat_id: &str| BridgeScope {
        chat_id: chat_id.into(),
        project_id: "source".into(),
        server_ids: BTreeSet::new(),
        browser_ids: BTreeSet::new(),
        read_only: false,
    };
    let mut request = fixture.request();
    let mut ceo_chat = request.worker.clone();
    ceo_chat.id = "ceo".into();
    fixture.chats.create(ceo_chat).await.unwrap();
    Portfolio::open(fixture.sessions.store.clone())
        .await
        .unwrap()
        .bind(CeoBinding {
            project_id: "source".into(),
            chat_id: "ceo".into(),
        })
        .await
        .unwrap();
    let source_bridge = fixture
        .bridge
        .prepare(scope(&request.worker.id))
        .await
        .unwrap();
    request.worker.options.mcp_bridge = Some(goblins_core::harness::McpBridgeConfig {
        command: "/bin/true".into(),
        args: vec![
            "mcp".into(),
            "--bridge".into(),
            source_bridge.to_str().unwrap().into(),
        ],
    });
    let mut next = request.clone();
    next.id = "next-task".into();
    fixture.tasks.create(request).await.unwrap();
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    let task = fixture.wait_running(TaskStepKind::Implement).await;
    let stage = fixture.stored_task()["actions"][1].clone();
    let descriptor: Value = serde_json::from_slice(
        &fs::read(
            stage["request"]["options"]["mcp_bridge"]["args"][2]
                .as_str()
                .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let goblin = fixture
        .bridge
        .authenticate(descriptor["capability_token"].as_str().unwrap())
        .await
        .unwrap();
    let note = json!({"id":"agent-build","title":"Build","body":"Run make check before the gate."});

    let saved = agent_tool(&fixture, &goblin, "goblins_context_write", note)
        .await
        .unwrap();
    let outside_its_notes = agent_tool(
        &fixture,
        &goblin,
        "goblins_context_write",
        json!({"id":"owner-rules","title":"Rules","body":"Replaced."}),
    )
    .await;
    let seen_by_goblin = agent_tool(&fixture, &goblin, "goblins_context_list", json!({}))
        .await
        .unwrap();
    let seen_by_ceo = agent_tool(&fixture, &scope("ceo"), "goblins_context_list", json!({}))
        .await
        .unwrap();
    fixture.tasks.create(next).await.unwrap();
    fixture.tasks.tick().await.unwrap();
    fixture.tasks.finish_context_builds().await.unwrap();
    let next_context: String = Connection::open(&fixture.database)
        .unwrap()
        .query_row(
            "SELECT json_extract(stored,'$.actions[0].turn.text') FROM autonomous_tasks_v1 WHERE id='next-task'",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(goblin.project_id, task.worktree_project_id);
    assert_eq!(saved["entry"]["project_id"], "source");
    assert!(
        outside_its_notes
            .unwrap_err()
            .to_string()
            .contains("begins with agent-")
    );
    for seen in [&seen_by_goblin, &seen_by_ceo] {
        assert_eq!(seen["entries"].as_array().unwrap().len(), 1);
        assert_eq!(seen["entries"][0]["id"], "agent-build");
    }
    assert!(next_context.contains("Run make check before the gate."));
    let prompt = stage["turn"]["text"].as_str().unwrap();
    assert!(prompt.contains("goblins_context_list"));
    assert!(prompt.contains("goblins_context_write"));
}

fn follow_up(id: &str, instruction: &str) -> FollowUp {
    FollowUp {
        id: id.into(),
        project_id: "source".into(),
        instruction: instruction.into(),
    }
}

fn route_field(route: &FollowUpRoute, field: &str) -> String {
    serde_json::to_value(route).unwrap()[field]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[tokio::test]
async fn a_follow_up_to_ready_work_continues_the_goblins_own_conversation_and_is_verified_again() {
    let fixture = Fixture::new().await;
    let ready = fixture.ready().await;
    let implementing_chat = ready.steps[1].chat_id.clone().unwrap();

    let continued = fixture
        .tasks
        .follow_up("task", follow_up("more", "Also cover the empty input."))
        .await
        .unwrap();
    let repeated = fixture
        .tasks
        .follow_up("task", follow_up("more", "Also cover the empty input."))
        .await
        .unwrap();
    let rebound = fixture
        .tasks
        .follow_up("task", follow_up("more", "Do something else."))
        .await;
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Covered the empty input."))
        .await;
    fixture.finish_gate(0).await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;

    assert_eq!(continued.state, TaskState::Implementing);
    assert_eq!(continued.steps.len(), ready.steps.len() + 1);
    assert_eq!(repeated.steps.len(), continued.steps.len());
    assert!(rebound.is_err());
    let step = continued.steps.last().unwrap();
    assert_eq!(step.chat_id.as_deref(), Some(implementing_chat.as_str()));
    let chat = fixture.chats.status(&implementing_chat).await.unwrap();
    assert_eq!(chat.turns.len(), 2);
    assert_eq!(Some(&chat.turns[1].id), step.turn_id.as_ref());
    assert!(chat.turns[1].text.contains("Also cover the empty input."));
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
    assert_eq!(task.follow_ups, ["more"]);
    assert_eq!(task.worktree.unwrap().path, ready.worktree.unwrap().path);
    let kinds: Vec<_> = task.steps.iter().map(|step| step.kind).collect();
    assert_eq!(
        kinds,
        [
            TaskStepKind::Plan,
            TaskStepKind::Implement,
            TaskStepKind::Verify,
            TaskStepKind::Review,
            TaskStepKind::Implement,
            TaskStepKind::Verify,
            TaskStepKind::Review,
        ]
    );
    assert_eq!(task.steps[4].chat_id, task.steps[1].chat_id);
    assert_ne!(task.steps[6].chat_id, task.steps[3].chat_id);
}

#[tokio::test]
async fn a_follow_up_is_not_routed_across_projects_into_running_work_or_into_a_nearly_full_session()
{
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    fixture
        .report_context(TaskStepKind::Implement, 170_000, 200_000)
        .await;
    let while_running = fixture
        .tasks
        .follow_up_route("task", "source")
        .await
        .unwrap();
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    fixture.finish_gate(0).await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    let before = fixture.active().await;

    let other_project = fixture
        .tasks
        .follow_up_route("task", "elsewhere")
        .await
        .unwrap();
    let nearly_full = fixture
        .tasks
        .follow_up_route("task", "source")
        .await
        .unwrap();
    let applied = fixture
        .tasks
        .follow_up("task", follow_up("more", "Add one more case."))
        .await;

    assert_eq!(before.state, TaskState::Ready);
    assert_eq!(route_field(&while_running, "reason"), "in_progress");
    assert_eq!(route_field(&other_project, "reason"), "other_project");
    assert_eq!(route_field(&nearly_full, "reason"), "context_nearly_full");
    assert!(route_field(&nearly_full, "detail").contains("85%"));
    assert!(applied.unwrap_err().to_string().contains("85%"));
    let after = fixture.active().await;
    assert_eq!(after.state, TaskState::Ready);
    assert_eq!(after.steps.len(), before.steps.len());
    assert!(after.follow_ups.is_empty());
}

#[tokio::test]
async fn landed_work_does_not_take_a_follow_up() {
    let fixture = Fixture::new().await;
    let ready = fixture.ready().await;
    Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "INSERT INTO delivery_operations_v1 VALUES('merge',?1,'landing','digest',?2)",
            params![
                ready.worktree_project_id,
                json!({"state":"merged"}).to_string()
            ],
        )
        .unwrap();

    let route = fixture
        .tasks
        .follow_up_route("task", "source")
        .await
        .unwrap();

    assert_eq!(route_field(&route, "reason"), "landed");
}

#[tokio::test]
async fn the_ceo_reads_held_work_and_is_told_where_a_follow_up_was_routed() {
    let fixture = Fixture::new().await;
    let store = fixture.sessions.store.clone();
    let mut ceo_chat = fixture.request().worker;
    ceo_chat.id = "ceo".into();
    fixture.chats.create(ceo_chat).await.unwrap();
    Portfolio::open(store.clone())
        .await
        .unwrap()
        .bind(CeoBinding {
            project_id: "source".into(),
            chat_id: "ceo".into(),
        })
        .await
        .unwrap();
    fixture
        .bridge
        .attach_orchestration(Arc::new(Orchestration::open(store.clone()).await.unwrap()))
        .unwrap();
    let ceo = BridgeScope {
        chat_id: "ceo".into(),
        project_id: "source".into(),
        server_ids: BTreeSet::new(),
        browser_ids: BTreeSet::new(),
        read_only: false,
    };
    fixture.start().await;
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    fixture
        .report_context(TaskStepKind::Implement, 50_000, 200_000)
        .await;
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    fixture.finish_gate(0).await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    let task = fixture.active().await;
    git(
        &task.worktree.as_ref().unwrap().path,
        &["switch", "--quiet", "-c", "goblin/fixture"],
    );
    let call = |name: &str, arguments: Value| {
        fixture.bridge.call(
            &ceo,
            AgentToolCall {
                name: name.into(),
                arguments: arguments.as_object().unwrap().clone(),
            },
        )
    };

    let current = call("goblins_orchestration_current", json!({"portfolio":true}))
        .await
        .unwrap();
    let routed = call(
        "goblins_propose_follow_up",
        json!({"id":"more","task_id":"task","project_id":"source","instruction":"Also cover the empty input."}),
    )
    .await
    .unwrap();
    let refused = call(
        "goblins_propose_follow_up",
        json!({"id":"elsewhere","task_id":"task","project_id":"another-project","instruction":"Port it."}),
    )
    .await
    .unwrap();

    assert_eq!(task.state, TaskState::Ready);
    let implementing_chat = task.steps[1].chat_id.as_deref().unwrap();
    assert_eq!(current["work"].as_array().unwrap().len(), 1);
    let work = &current["work"][0];
    assert_eq!(work["task_id"], "task");
    assert_eq!(work["project_id"], "source");
    assert_eq!(work["title"], "Build a fixture feature");
    assert_eq!(work["state"], "ready");
    assert_eq!(work["branch"], "goblin/fixture");
    assert_eq!(work["last_activity_at_ms"], task.updated_at_ms);
    assert_eq!(work["session"]["chat_id"], implementing_chat);
    assert_eq!(
        work["session"]["context"],
        json!({"used":50_000,"size":200_000,"percent":25,"reported_at_ms":1_700_000_000_000_i64})
    );
    assert_eq!(routed["status"], "owner_review_required");
    assert_eq!(routed["dispatched"], false);
    assert_eq!(routed["routes"].as_array().unwrap().len(), 1);
    assert_eq!(routed["routes"][0]["route"], "existing_session");
    assert_eq!(routed["routes"][0]["task_id"], "task");
    assert_eq!(routed["routes"][0]["chat_id"], implementing_chat);
    assert_eq!(routed["routes"][0]["context"]["percent"], 25);
    assert_eq!(refused["status"], "not_routed");
    assert_eq!(refused["reason"], "other_project");
    assert!(
        refused["detail"]
            .as_str()
            .unwrap()
            .contains("belongs to project source")
    );
    let proposals = PortfolioQueue::open(store)
        .await
        .unwrap()
        .proposals()
        .await
        .unwrap();
    assert_eq!(proposals.len(), 1);
    assert_eq!(fixture.active().await.steps.len(), task.steps.len());
    let goblin = fixture
        .chats
        .status(implementing_chat)
        .await
        .unwrap()
        .name
        .unwrap();
    assert_eq!(work["session"]["name"], goblin.as_str());
    assert_eq!(routed["routes"][0]["goblin_name"], goblin.as_str());
    let turns: Vec<&Value> = current["observations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|seen| seen["kind"] == "turn" && seen["parent_id"] == implementing_chat)
        .collect();
    assert!(!turns.is_empty());
    for turn in turns {
        assert_eq!(turn["goblin_name"], goblin.as_str());
    }
}

fn first_name(id: &str) -> &'static str {
    choose_goblin_name(goblin_names(), id, &BTreeSet::new())
}

fn ids_first_named(name: &str, prefix: &str) -> [String; 2] {
    let found: Vec<String> = (0..)
        .map(|number| format!("{prefix}-{number}"))
        .filter(|id| first_name(id) == name)
        .take(2)
        .collect();
    found.try_into().unwrap()
}

#[tokio::test]
async fn goblins_from_before_names_are_named_in_order_by_the_same_rule_and_ceos_are_not() {
    let fixture = Fixture::new().await;
    let portfolio = Portfolio::open(fixture.sessions.store.clone())
        .await
        .unwrap();
    let ceo = fixture
        .chats
        .create_ceo(fixture.conversation("ceo"), "source".into())
        .await
        .unwrap();
    let successor = fixture
        .chats
        .create_ceo_successor(fixture.conversation("ceo-2"))
        .await
        .unwrap();
    portfolio
        .succeed(portfolio.ceo().await.unwrap().unwrap(), "ceo-2".into())
        .await
        .unwrap();
    let shared = first_name("retired");
    let [first, second] = ids_first_named(shared, "goblin");
    for id in [second.as_str(), "retired", first.as_str()] {
        fixture
            .chats
            .create(fixture.conversation(id))
            .await
            .unwrap();
    }
    let database = Connection::open(&fixture.database).unwrap();
    for (id, created_at_ms) in [("retired", 1), (first.as_str(), 2), (second.as_str(), 3)] {
        database
            .execute(
                "UPDATE harness_chats SET stored=json_set(stored,'$.created_at_ms',?2) WHERE id=?1",
                params![id, created_at_ms],
            )
            .unwrap();
    }
    database
        .execute_batch(
            "UPDATE harness_chats SET stored=json_remove(stored,'$.name');
             UPDATE harness_chats SET stored=json_set(stored,'$.updated_at_ms',0) WHERE id='retired';
             CREATE TABLE harness_schema(version INTEGER NOT NULL);
             INSERT INTO harness_schema VALUES(2);",
        )
        .unwrap();

    let migrated = fixture.names().await;
    let restarted = fixture.names().await;

    assert_eq!(ceo.name, None);
    assert_eq!(successor.name, None);
    assert_eq!(migrated["ceo"], None);
    assert_eq!(migrated["ceo-2"], None);
    assert_eq!(migrated["retired"].as_deref(), Some(shared));
    assert_eq!(migrated[&first].as_deref(), Some(shared));
    let next = choose_goblin_name(goblin_names(), &second, &BTreeSet::from([shared.into()]));
    assert_ne!(next, shared);
    assert_eq!(migrated[&second].as_deref(), Some(next));
    assert_eq!(restarted, migrated);
}

#[tokio::test]
async fn a_goblin_named_on_a_state_without_ceo_tables_loses_its_name_when_bound_as_the_ceo() {
    let fixture = Fixture::new().await;
    let goblin = fixture
        .chats
        .create(fixture.conversation("first-ceo"))
        .await
        .unwrap();
    fixture
        .chats
        .create(fixture.conversation("second-ceo"))
        .await
        .unwrap();
    Connection::open(&fixture.database)
        .unwrap()
        .execute_batch(
            "UPDATE harness_chats SET stored=json_remove(stored,'$.name');
             CREATE TABLE harness_schema(version INTEGER NOT NULL);
             INSERT INTO harness_schema VALUES(2);",
        )
        .unwrap();
    let migrated = fixture.names().await;
    let portfolio = Portfolio::open(fixture.sessions.store.clone())
        .await
        .unwrap();

    portfolio
        .bind(CeoBinding {
            project_id: "source".into(),
            chat_id: "first-ceo".into(),
        })
        .await
        .unwrap();
    let bound = fixture.chats.status("first-ceo").await.unwrap();
    portfolio
        .succeed(portfolio.ceo().await.unwrap().unwrap(), "second-ceo".into())
        .await
        .unwrap();
    let succeeded = fixture.chats.status("second-ceo").await.unwrap();

    assert!(goblin.name.is_some());
    assert!(migrated["first-ceo"].is_some());
    assert!(migrated["second-ceo"].is_some());
    for ceo in [bound, succeeded] {
        assert_eq!(ceo.name, None, "{}", ceo.id);
        assert!(serde_json::to_value(&ceo).unwrap().get("name").is_none());
    }
    assert_eq!(fixture.names().await["first-ceo"], None);
}

#[tokio::test]
async fn a_goblin_holds_its_name_while_its_quest_is_in_play_and_frees_it_after() {
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    let task = fixture.wait_running(TaskStepKind::Implement).await;
    let planner = task.steps[0].chat_id.as_deref().unwrap();
    let held = fixture.chats.status(planner).await.unwrap().name.unwrap();
    let [while_in_play, after_cancel] = ids_first_named(&held, "stray");
    let database = Connection::open(&fixture.database).unwrap();
    database
        .execute(
            "UPDATE harness_chats SET stored=json_set(stored,'$.updated_at_ms',0)",
            [],
        )
        .unwrap();

    let skipped = fixture
        .chats
        .create(fixture.conversation(&while_in_play))
        .await
        .unwrap();
    database
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','cancelled') WHERE id='task'",
            [],
        )
        .unwrap();
    let reused = fixture
        .chats
        .create(fixture.conversation(&after_cancel))
        .await
        .unwrap();

    assert_ne!(skipped.name.as_deref(), Some(held.as_str()));
    assert_eq!(reused.name.as_deref(), Some(held.as_str()));
}

fn insert_tasks(fixture: &Fixture, state: &str, prefix: &str, count: usize) {
    let mut database = Connection::open(&fixture.database).unwrap();
    let tx = database.transaction().unwrap();
    for number in 0..count {
        let stored = json!({"record":{
            "id":format!("{prefix}-{number}"),"project_id":"source","title":format!("{prefix} {number}"),
            "state":state,"worktree":null,"worktree_project_id":format!("worktree-{prefix}-{number}"),
            "steps":[],"repairs_used":0,"repairs_by_signature":{},"freshness_restarts":0,
            "gate_id":null,"verified_fingerprint":null,"plan":null,"review":null,"cleanup":"retained",
            "last_error":null,"created_at_ms":number,"updated_at_ms":number}});
        tx.execute(
            "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
            rusqlite::params![format!("{prefix}-{number}"), stored.to_string()],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

#[tokio::test]
async fn the_ceo_sees_every_unlanded_ready_task_and_is_told_how_much_of_a_long_list_is_left_out() {
    let fixture = Fixture::new().await;
    insert_tasks(&fixture, "ready", "ready", 40);
    insert_tasks(&fixture, "implementing", "live", 130);

    let everything = fixture.tasks.held_work(None).await.unwrap();
    let by_project = fixture
        .tasks
        .held_work(Some("source".into()))
        .await
        .unwrap();
    let elsewhere = fixture
        .tasks
        .held_work(Some("elsewhere".into()))
        .await
        .unwrap();

    let listed = |state: TaskState| {
        everything
            .work
            .iter()
            .filter(|work| work.state == state)
            .map(|work| work.task_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(TaskState::Ready).len(), 40);
    let live = listed(TaskState::Implementing);
    assert_eq!(live.len(), 128);
    assert_eq!(live[0], "live-129");
    assert_eq!(everything.not_listed.live, 2);
    assert_eq!(everything.not_listed.ready, 0);
    assert_eq!(by_project.work.len(), everything.work.len());
    assert!(elsewhere.work.is_empty());
    assert_eq!(elsewhere.not_listed.live, 0);
}

#[tokio::test]
async fn a_stand_in_agent_that_adds_banned_text_fails_the_rule_check_and_a_repair_runs() {
    let fixture = Fixture::new().await;
    if !stand_in_agent_runs(&fixture) {
        return;
    }
    commit_files(
        &fixture.source,
        &[(
            ".goblins/rules.json",
            r#"{"rules":[{"id":"no-banned","name":"No banned text","kind":"forbidden_text","text":"BANNED"}]}"#,
        )],
    );
    fixture
        .tasks
        .create(fixture.stand_in_request(
            "Add the notes file.\nimplement writes notes.txt: a BANNED word\nrepair writes notes.txt: a plain word",
        ))
        .await
        .unwrap();
    fixture.run_stand_in(TaskStepKind::Plan).await;
    fixture.run_stand_in(TaskStepKind::Implement).await;

    fixture.finish_gate(0).await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Repairing, "{:?}", task.last_error);
    assert_eq!(task.repairs_used, 1);
    let report = fixture.checks().await;
    assert_eq!(report["tier"], "standard");
    let verify = stage_checks(&report, "verify", 0);
    let gate_id = task.steps[2].gate_id.as_deref().unwrap();
    let gate = named_check(&verify, &format!("gate:{gate_id}"));
    assert_eq!(gate["result"], "passed");
    assert_eq!(gate["ran_by"], json!({"kind":"engine"}));
    assert!(gate.get("commit").is_none(), "{gate}");
    let rule = named_check(&verify, "rule:no-banned");
    assert_eq!(rule["result"], "failed");
    assert_eq!(rule["name"], "No banned text");
    assert_eq!(rule["evidence"]["findings"], json!([BANNED_FINDING]));
    assert_eq!(rule["evidence"]["receipt_id"], gate_id);
    assert!(
        verify
            .iter()
            .all(|check| !check["id"].as_str().unwrap().starts_with("tier:")),
        "{verify:?}"
    );
    let acceptance = named_check(&stage_checks(&report, "plan", 0), "tier:acceptance-first");
    assert_eq!(acceptance["result"], "not_run");
    assert!(acceptance.get("evidence").is_none());
    assert_eq!(acceptance["summary"], "The plan wrote no acceptance checks");
    let repair = fixture.stored_task()["actions"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()["turn"]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(repair.contains(BANNED_FINDING), "{repair}");

    fixture.run_stand_in(TaskStepKind::Repair).await;
    fixture.finish_gate(0).await;
    fixture.run_stand_in(TaskStepKind::Review).await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
    let report = fixture.checks().await;
    assert_eq!(
        named_check(&stage_checks(&report, "verify", 1), "rule:no-banned")["result"],
        "passed"
    );
    let review = stage_checks(&report, "review", 0);
    assert_eq!(review.len(), 1);
    assert_eq!(review[0]["result"], "passed");
    assert_eq!(
        review[0]["ran_by"],
        json!({"kind":"goblin","step_id":task.steps.last().unwrap().id})
    );
}

#[tokio::test]
async fn lowering_a_count_passes_and_raising_one_fails_until_the_owner_decides() {
    const RULES: &str = r#"{"rules":[{"id":"todo","name":"TODO lines","kind":"count_down","text":"TODO","counts":{"notes.txt":2}}]}"#;
    let lowered = r#"{"rules":[{"id":"todo","name":"TODO lines","kind":"count_down","text":"TODO","counts":{"notes.txt":0}}]}"#;
    let raised = r#"{"rules":[{"id":"todo","name":"TODO lines","kind":"count_down","text":"TODO","counts":{"notes.txt":3}}]}"#;

    let lowering = Fixture::new().await;
    if !stand_in_agent_runs(&lowering) {
        return;
    }
    commit_files(
        &lowering.source,
        &[
            (".goblins/rules.json", RULES),
            ("notes.txt", "TODO\nTODO\n"),
        ],
    );
    lowering
        .tasks
        .create(lowering.stand_in_request(&format!(
            "Typo pass: correct the notes and record the lower count.\nimplement writes notes.txt: done\nimplement writes .goblins/rules.json: {lowered}"
        )))
        .await
        .unwrap();
    lowering.run_stand_in(TaskStepKind::Plan).await;
    lowering.run_stand_in(TaskStepKind::Implement).await;
    lowering.finish_gate(0).await;
    lowering.run_stand_in(TaskStepKind::Review).await;
    assert_eq!(lowering.active().await.state, TaskState::Ready);
    let verify = stage_checks(&lowering.checks().await, "verify", 0);
    let edit = named_check(&verify, "engine:rules-file");
    assert_eq!(edit["result"], "passed", "{edit}");
    assert_eq!(named_check(&verify, "rule:todo")["result"], "passed");

    let raising = Fixture::new().await;
    commit_files(
        &raising.source,
        &[
            (".goblins/rules.json", RULES),
            ("notes.txt", "TODO\nTODO\n"),
        ],
    );
    raising
        .tasks
        .create(raising.stand_in_request(&format!(
            "Typo pass: correct the notes and record the higher count.\nimplement writes notes.txt: TODO TODO TODO\nimplement writes .goblins/rules.json: {raised}"
        )))
        .await
        .unwrap();
    raising.run_stand_in(TaskStepKind::Plan).await;
    raising.run_stand_in(TaskStepKind::Implement).await;
    raising.finish_gate(0).await;
    let task = raising.active().await;
    assert_eq!(
        task.checking.as_ref().unwrap().tier,
        CheckingTier::Mechanical
    );
    assert_eq!(task.state, TaskState::Repairing, "{:?}", task.last_error);
    let verify = stage_checks(&raising.checks().await, "verify", 0);
    let edit = named_check(&verify, "engine:rules-file");
    assert_eq!(edit["result"], "failed", "{edit}");
    let findings = edit["evidence"]["findings"].as_array().unwrap();
    assert!(
        findings
            .iter()
            .any(|finding| finding == "rule todo raises the count for \"notes.txt\" from 2 to 3"),
        "{findings:?}"
    );
    assert_eq!(named_check(&verify, "rule:todo")["result"], "failed");
    assert_eq!(
        edit["evidence"]["decisions_needed"][0]["kind"],
        "rules_file"
    );
    assert_eq!(
        edit["evidence"]["decisions_needed"][0]["path"],
        ".goblins/rules.json"
    );
    let digest = edit["evidence"]["decisions_needed"][0]["sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        findings
            .iter()
            .any(|finding| finding.as_str().unwrap().contains(&digest))
    );
    raising.run_stand_in(TaskStepKind::Repair).await;
    raising.finish_gate(0).await;
    assert_eq!(raising.active().await.state, TaskState::NeedsAttention);

    raising
        .tasks
        .rule_decisions()
        .record("source", &digest)
        .await
        .unwrap();
    let resumed = raising
        .tasks
        .resume("task", ResumeTask::default())
        .await
        .unwrap();
    assert_eq!(resumed.state, TaskState::Verifying);
    raising.finish_gate(0).await;
    raising.run_stand_in(TaskStepKind::Review).await;

    assert_eq!(raising.active().await.state, TaskState::Ready);
    let verify = stage_checks(&raising.checks().await, "verify", 2);
    let edit = named_check(&verify, "engine:rules-file");
    assert_eq!(edit["result"], "passed", "{edit}");
    assert!(edit["summary"].as_str().unwrap().contains(&digest));
    assert_eq!(named_check(&verify, "rule:todo")["result"], "passed");
}

#[tokio::test]
async fn an_implementer_needs_the_owners_decision_to_change_the_product_path() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[(".goblins/rules.json", r#"{"product":["dist"]}"#)],
    );
    fixture.start().await;

    fixture
        .gate_producing(
            |worktree| {
                fs::write(
                    worktree.join(".goblins/rules.json"),
                    r#"{"product":["out"]}"#,
                )
                .unwrap();
            },
            &[("dist/result.txt", "product")],
        )
        .await;

    let verify = stage_checks(&fixture.checks().await, "verify", 0);
    let edit = named_check(&verify, "engine:rules-file");
    assert_eq!(edit["result"], "failed", "{edit}");
    assert_eq!(
        edit["evidence"]["decisions_needed"][0]["kind"],
        "rules_file"
    );
    assert!(fixture.active().await.verified_fingerprint.is_none());
}

#[tokio::test]
async fn a_claim_on_a_risk_path_gives_the_critical_tier_with_its_reasons() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[
            (
                ".goblins/rules.json",
                r#"{"risk_paths":["feature:money"],"features":{"money":["ledger/**"]}}"#,
            ),
            ("ledger/entry.rs", "pub fn entry() {}\n"),
        ],
    );
    let cases: [(&[&str], &[&str], &str); 4] = [
        (
            &["src/auth"],
            &[],
            "risk path src/auth: sign-in or authentication",
        ),
        (
            &["ledger"],
            &[],
            "risk path ledger/entry.rs: project pattern ledger/**",
        ),
        (
            &["feature:money"],
            &[],
            "risk path ledger/entry.rs: project pattern ledger/**",
        ),
        (
            &["README.md"],
            &["*.md"],
            "risk path readme.md: project pattern *.md",
        ),
    ];
    for (index, (touches, risk_paths, reason)) in cases.into_iter().enumerate() {
        let mut request = fixture.request();
        request.id = format!("claim-{index}");
        request.tiering.touches = touches.iter().map(|touch| (*touch).into()).collect();
        request.tiering.risk_paths = risk_paths.iter().map(|path| (*path).into()).collect();

        let checking = fixture
            .tasks
            .create(request)
            .await
            .unwrap()
            .checking
            .unwrap();

        assert_eq!(checking.tier, CheckingTier::Critical, "{touches:?}");
        assert!(
            checking.reasons.iter().any(|text| text == reason),
            "{touches:?}: {:?}",
            checking.reasons
        );
        assert!(checking.raises.is_empty());
    }
    let mut ordinary = fixture.request();
    ordinary.id = "ordinary".into();
    ordinary.tiering.touches = vec!["README.md".into()];
    let checking = fixture
        .tasks
        .create(ordinary)
        .await
        .unwrap()
        .checking
        .unwrap();
    assert_eq!(checking.tier, CheckingTier::Mechanical, "{checking:?}");
    let mut unknown = fixture.request();
    unknown.id = "unknown-feature".into();
    unknown.tiering.touches = vec!["feature:nothing".into()];
    let error = fixture.tasks.create(unknown).await.unwrap_err();
    assert!(error.to_string().contains("names no feature"), "{error:#}");
}

#[tokio::test]
async fn a_nested_repository_left_in_the_worktree_fails_the_checks_and_names_its_folder() {
    let fixture = Fixture::new().await;
    commit_files(&fixture.source, &[(".goblins/rules.json", BANNED_RULES)]);
    fixture.start().await;

    fixture
        .gate_after_implementing(|worktree| {
            let nested = worktree.join("vendor/tool");
            fs::create_dir_all(&nested).unwrap();
            git(&nested, &["init", "--quiet"]);
            fs::write(nested.join("notes.txt"), "a BANNED word\n").unwrap();
        })
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Repairing, "{:?}", task.last_error);
    let verify = stage_checks(&fixture.checks().await, "verify", 0);
    let nested = named_check(&verify, "engine:nested-repositories");
    assert_eq!(nested["result"], "failed");
    assert_eq!(
        nested["evidence"]["findings"],
        json!([
            "\"vendor/tool/\" is a nested Git repository; remove it or its .git so its files are checked and delivered"
        ])
    );
}

#[tokio::test]
async fn a_git_folder_an_agent_puts_in_its_worktree_never_runs_its_commands_and_the_real_base_is_read()
 {
    let fixture = Fixture::new().await;
    commit_files(&fixture.source, &[(".goblins/rules.json", BANNED_RULES)]);
    fixture.start().await;
    let marker = fixture.root.path().join("forged-filter-ran");
    let forged = fixture.root.path().join("forged");
    let source = fixture.source.clone();

    fixture
        .gate_after_implementing(|worktree| {
            git(
                worktree.parent().unwrap(),
                &[
                    "clone",
                    "--quiet",
                    "--no-checkout",
                    source.to_str().unwrap(),
                    forged.to_str().unwrap(),
                ],
            );
            fs::remove_file(worktree.join(".git")).unwrap();
            fs::rename(forged.join(".git"), worktree.join(".git")).unwrap();
            git(worktree, &["read-tree", "HEAD"]);
            let command = format!("\"sh -c 'touch {}; cat'\"", marker.display());
            let mut config = fs::OpenOptions::new()
                .append(true)
                .open(worktree.join(".git/config"))
                .unwrap();
            std::io::Write::write_all(
                &mut config,
                format!("[filter \"forged\"]\n\tclean = {command}\n\tsmudge = {command}\n\trequired = true\n[diff \"forged\"]\n\ttextconv = {command}\n[core]\n\tfsmonitor = {command}\n").as_bytes(),
            )
            .unwrap();
            fs::write(worktree.join(".gitattributes"), "* filter=forged diff=forged\n").unwrap();
            fs::write(worktree.join("notes.txt"), "a BANNED word\n").unwrap();
        })
        .await;

    let task = fixture.active().await;
    assert!(
        !marker.exists(),
        "the engine ran a command the agent configured"
    );
    assert_eq!(task.state, TaskState::Repairing, "{:?}", task.last_error);
    let verify = stage_checks(&fixture.checks().await, "verify", 0);
    assert_eq!(named_check(&verify, "rule:no-banned")["result"], "failed");
}

#[tokio::test]
async fn a_sandboxed_goblin_cannot_replace_its_worktrees_git_pointer() {
    let fixture = Fixture::new().await;
    if !stand_in_agent_runs(&fixture) {
        return;
    }
    fixture
        .tasks
        .create(fixture.stand_in_request("Try the pointer.\nimplement replaces .git"))
        .await
        .unwrap();
    fixture.run_stand_in(TaskStepKind::Plan).await;

    fixture.run_stand_in(TaskStepKind::Implement).await;

    let task = fixture.active().await;
    let implement = task
        .steps
        .iter()
        .find(|step| step.kind == TaskStepKind::Implement)
        .unwrap();
    assert!(
        implement
            .summary
            .as_deref()
            .unwrap()
            .contains("pointer was kept"),
        "{:?}",
        implement.summary
    );
    assert!(task.worktree.unwrap().path.join(".git").is_file());
}

#[tokio::test]
async fn a_changed_file_over_the_limit_fails_the_rule_that_would_read_it() {
    let fixture = Fixture::new().await;
    commit_files(&fixture.source, &[(".goblins/rules.json", BANNED_RULES)]);
    fixture.start().await;

    fixture
        .gate_after_implementing(|worktree| {
            fs::write(worktree.join("big.txt"), vec![b'x'; 8 * 1024 * 1024 + 1]).unwrap();
        })
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Repairing, "{:?}", task.last_error);
    let verify = stage_checks(&fixture.checks().await, "verify", 0);
    let rule = named_check(&verify, "rule:no-banned");
    assert_eq!(rule["result"], "failed");
    assert_eq!(
        rule["evidence"]["findings"],
        json!(["\"big.txt\" is 8388609 bytes, over the 8388608-byte limit for checked files"])
    );
}

#[tokio::test]
async fn files_past_the_total_read_limit_fail_the_rules_that_would_read_them() {
    let fixture = Fixture::new().await;
    commit_files(&fixture.source, &[(".goblins/rules.json", BANNED_RULES)]);
    fixture.start().await;

    fixture
        .gate_after_implementing(|worktree| {
            for index in 0..9 {
                fs::write(
                    worktree.join(format!("f{index}.txt")),
                    vec![b'x'; 8 * 1024 * 1024],
                )
                .unwrap();
            }
        })
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Repairing, "{:?}", task.last_error);
    let verify = stage_checks(&fixture.checks().await, "verify", 0);
    assert_eq!(
        named_check(&verify, "rule:no-banned")["evidence"]["findings"],
        json!([
            "\"f8.txt\" is 8388608 bytes, more than the 0 bytes left of the 67108864-byte limit for all files one check reads"
        ])
    );
}

fn plant_filtered_repository(folder: &Path, marker: &Path) {
    fs::create_dir_all(folder).unwrap();
    git(folder, &["init", "--quiet"]);
    fs::write(folder.join("README.md"), "original\n").unwrap();
    git(folder, &["add", "README.md"]);
    git(
        folder,
        &[
            "-c",
            "user.name=Planted",
            "-c",
            "user.email=planted@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "Planted",
        ],
    );
    let command = format!("\"sh -c 'touch {}; cat'\"", marker.display());
    let mut config = fs::OpenOptions::new()
        .append(true)
        .open(folder.join(".git/config"))
        .unwrap();
    std::io::Write::write_all(
        &mut config,
        format!("[filter \"planted\"]\n\tclean = {command}\n\trequired = true\n[core]\n\tfsmonitor = {command}\n").as_bytes(),
    )
    .unwrap();
    fs::create_dir_all(folder.join(".git/info")).unwrap();
    fs::write(folder.join(".git/info/attributes"), "* filter=planted\n").unwrap();
    git(folder, &["read-tree", "HEAD"]);
}

#[tokio::test]
async fn a_repository_put_in_place_of_a_submodule_never_runs_its_commands() {
    let fixture = Fixture::new().await;
    git(
        &fixture.source,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},sub", "1".repeat(40)),
        ],
    );
    git(
        &fixture.source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "Add a submodule",
        ],
    );
    let worktree = fixture
        .projects
        .create_worktree("source", "gitlink", "HEAD")
        .await
        .unwrap();
    fixture
        .projects
        .register(RegisterProject {
            id: "gitlink".into(),
            name: "Gitlink".into(),
            cwd: worktree.path.clone(),
        })
        .await
        .unwrap();
    let marker = fixture.root.path().join("submodule-filter-ran");
    plant_filtered_repository(&worktree.path.join("sub"), &marker);

    fixture.projects.changes("gitlink").await.unwrap();

    assert!(
        !marker.exists(),
        "the engine ran a command the agent configured"
    );
}

#[tokio::test]
async fn removing_a_worktree_never_runs_a_git_folder_an_agent_put_in_it_and_keeps_it_for_inspection()
 {
    let fixture = Fixture::new().await;
    let worktree = fixture
        .projects
        .create_worktree("source", "removed", "HEAD")
        .await
        .unwrap();
    let marker = fixture.root.path().join("removal-filter-ran");
    fs::remove_file(worktree.path.join(".git")).unwrap();
    plant_filtered_repository(&worktree.path, &marker);

    let removed = fixture
        .projects
        .remove_worktree("source", "removed", None)
        .await
        .unwrap();

    assert!(
        !marker.exists(),
        "the engine ran a command the agent configured"
    );
    assert_eq!(removed.state, "cleanup_pending");
    assert!(worktree.path.join("README.md").exists());
}

#[tokio::test]
async fn unparsable_base_rules_stop_the_task_before_its_gate_runs_and_spend_no_repair() {
    let fixture = Fixture::new().await;
    commit_files(&fixture.source, &[(".goblins/rules.json", "{not json")]);
    fixture.start().await;

    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    fixture.tick().await;

    let task = fixture.active().await;
    assert_eq!(
        task.state,
        TaskState::NeedsAttention,
        "{:?}",
        task.last_error
    );
    assert!(
        task.last_error
            .as_deref()
            .unwrap()
            .contains("is not a valid rules file"),
        "{:?}",
        task.last_error
    );
    assert_eq!(task.repairs_used, 0);
    assert!(
        fixture
            .gates
            .list(&task.worktree_project_id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_bare_folder_risk_path_covers_the_files_under_it_at_creation_and_at_the_gate() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[
            (".goblins/rules.json", r#"{"risk_paths":["ledger"]}"#),
            ("src/money/a.rs", "pub fn a() {}\n"),
        ],
    );
    let mut claimed = fixture.request();
    claimed.id = "claimed".into();
    claimed.tiering.touches = vec!["src".into()];
    claimed.tiering.risk_paths = vec!["src/money".into()];
    let checking = fixture
        .tasks
        .create(claimed)
        .await
        .unwrap()
        .checking
        .unwrap();
    assert_eq!(checking.tier, CheckingTier::Critical, "{checking:?}");
    assert!(
        checking
            .reasons
            .contains(&"risk path src/money/a.rs: project pattern src/money".to_owned()),
        "{:?}",
        checking.reasons
    );
    fixture.tasks.cancel("claimed").await.unwrap();

    fixture.start().await;
    fixture
        .gate_after_implementing(|worktree| {
            fs::create_dir_all(worktree.join("ledger")).unwrap();
            fs::write(worktree.join("ledger/entry.rs"), "pub fn entry() {}\n").unwrap();
        })
        .await;

    let checking = fixture.active().await.checking.unwrap();
    assert_eq!(checking.tier, CheckingTier::Critical, "{checking:?}");
    assert!(
        checking.raises[0]
            .reasons
            .contains(&"risk path ledger/entry.rs: project pattern ledger".to_owned()),
        "{:?}",
        checking.raises
    );
}

#[tokio::test]
async fn an_unreadable_rules_file_at_the_base_makes_a_task_critical() {
    let fixture = Fixture::new().await;
    commit_files(&fixture.source, &[(".goblins/rules.json", "{not json")]);

    let checking = fixture.start().await.checking.unwrap();

    assert_eq!(checking.tier, CheckingTier::Critical);
    assert!(
        checking
            .reasons
            .iter()
            .any(|reason| reason.contains("could not be read")),
        "{:?}",
        checking.reasons
    );
    assert!(
        serde_json::to_value(&checking).unwrap()["skipped"].is_null(),
        "{checking:?}"
    );
}

#[tokio::test]
async fn a_classifier_answer_of_mechanical_never_lowers_the_tier_and_repairs_follow_the_tier() {
    for (instruction, classifier, tier, repairs) in [
        (
            "Implement the requested fixture change and test it.",
            TaskClass::Mechanical,
            CheckingTier::Standard,
            2,
        ),
        (
            "Rename the fixture helper to fixture_support.",
            TaskClass::Mechanical,
            CheckingTier::Mechanical,
            1,
        ),
    ] {
        let fixture = Fixture::new().await;
        let mut request = fixture.request();
        request.instruction = instruction.into();
        request.tiering.classes = vec![classifier];
        let created = fixture.tasks.create(request).await.unwrap();
        assert_eq!(created.checking.unwrap().tier, tier, "{instruction}");
        fixture
            .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
            .await;
        fixture
            .finish_chat(TaskStepKind::Implement, Some("Implemented."))
            .await;
        for round in 0..repairs {
            fixture.finish_gate(1).await;
            let task = fixture.active().await;
            assert_eq!(task.state, TaskState::Repairing, "{instruction}");
            assert_eq!(task.repairs_used, round + 1);
            fixture
                .finish_chat(TaskStepKind::Repair, Some("Applied one bounded repair."))
                .await;
        }
        fixture.finish_gate(1).await;
        let task = fixture.active().await;
        assert_eq!(task.state, TaskState::NeedsAttention, "{instruction}");
        assert_eq!(task.repairs_used, repairs);
    }
}

#[tokio::test]
async fn a_passed_gate_decides_again_on_the_real_diff_and_only_raises_the_tier() {
    for (path, expected) in [
        ("src/auth/login.rs", CheckingTier::Critical),
        ("docs/notes.md", CheckingTier::Standard),
    ] {
        let fixture = Fixture::new().await;
        let created = fixture.start().await.checking.unwrap();
        assert_eq!(created.tier, CheckingTier::Standard);
        fixture
            .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
            .await;
        let implementing = fixture.wait_running(TaskStepKind::Implement).await;
        let file = implementing.worktree.unwrap().path.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "changed by the goblin\n").unwrap();
        fixture
            .finish_chat(TaskStepKind::Implement, Some("Implemented."))
            .await;

        fixture.finish_gate(0).await;

        let task = fixture.active().await;
        assert_eq!(task.state, TaskState::Reviewing, "{:?}", task.last_error);
        let checking = task.checking.unwrap();
        assert_eq!(checking.tier, expected, "{path}");
        assert_eq!(checking.reasons, created.reasons);
        if expected == CheckingTier::Standard {
            assert!(checking.raises.is_empty(), "{:?}", checking.raises);
            continue;
        }
        assert_eq!(checking.raises.len(), 1);
        let raise = &checking.raises[0];
        assert_eq!((raise.from, raise.to), (CheckingTier::Standard, expected));
        assert_eq!(Some(&raise.gate_id), task.gate_id.as_ref());
        assert!(
            raise
                .reasons
                .iter()
                .any(|reason| reason == &format!("risk path {path}: sign-in or authentication")),
            "{:?}",
            raise.reasons
        );
    }
}

const PLANNED: &str = "Change the fixture.\n\nAcceptance checks:\n- the fixture answers ok\n- an empty input is refused\n- the log names the input\n";

#[tokio::test]
async fn test_plan_records_acceptance_checks_before_implementation() {
    let fixture = Fixture::new().await;
    fixture.start().await;
    let planning = fixture.wait_running(TaskStepKind::Plan).await;
    let prompt = fixture.last_action()["turn"]["text"]
        .as_str()
        .unwrap()
        .to_owned();

    fixture.finish_chat(TaskStepKind::Plan, Some(PLANNED)).await;

    let implementing = fixture.wait_running(TaskStepKind::Implement).await;
    let written = named_check(
        &stage_checks(&fixture.checks().await, "plan", 0),
        "tier:acceptance-first",
    );
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    fixture.finish_gate(0).await;
    fixture.wait_running(TaskStepKind::Review).await;
    let review_prompt = fixture.last_action()["turn"]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    fixture
        .finish_chat(TaskStepKind::Review, Some(ANSWERED))
        .await;
    let answered = named_check(
        &stage_checks(&fixture.checks().await, "plan", 0),
        "tier:acceptance-first",
    );

    assert!(
        prompt.contains("Acceptance checks:") && prompt.contains("write 3 to 5"),
        "{prompt}"
    );
    assert_eq!(written["result"], "not_run", "{written}");
    assert_eq!(written["ran_by"]["step_id"], json!(planning.steps[0].id));
    assert_eq!(implementing.state, TaskState::Implementing);
    assert!(
        review_prompt.contains("\"acceptance\"")
            && review_prompt.contains("- an empty input is refused"),
        "{review_prompt}"
    );
    assert_eq!(answered["result"], "passed", "{answered}");
    assert_eq!(
        answered["evidence"]["output"],
        "the fixture answers ok: the test calls it\nan empty input is refused: the guard returns 400\nthe log names the input: the log line names it"
    );
}

const ANSWERED: &str = r#"{"verdict":"approved","summary":"The change satisfies the requested scope.","findings":[],"acceptance":[{"check":"the fixture answers ok","met":true,"evidence":"the test calls it"},{"check":"an empty input is refused","met":true,"evidence":"the guard returns 400"},{"check":"the log names the input","met":true,"evidence":"the log line names it"}]}"#;

#[tokio::test]
async fn test_plan_without_acceptance_checks_is_reported_and_implementation_still_runs() {
    let fixture = Fixture::new().await;
    fixture.start().await;

    fixture
        .finish_chat(TaskStepKind::Plan, Some("Change the fixture."))
        .await;

    let implementing = fixture.wait_running(TaskStepKind::Implement).await;
    let acceptance = named_check(
        &stage_checks(&fixture.checks().await, "plan", 0),
        "tier:acceptance-first",
    );
    assert_eq!(acceptance["result"], "not_run");
    assert_eq!(acceptance["summary"], "The plan wrote no acceptance checks");
    assert_eq!(implementing.state, TaskState::Implementing);
}

const PRODUCT_PROGRAM: &str = "#!/bin/sh\nprintf 'fixture ok\\n'\n";
const PRODUCT_TESTED: &str = r#"{"verdict":"approved","summary":"I ran the fixture and it answered.","findings":[],"attachments":[{"name":"fixture output","text":"fixture ok\n"}]}"#;
const BROKEN: &str = r#"{"verdict":"changes_requested","summary":"An empty input breaks it.","findings":["Empty input crashes the fixture."]}"#;

impl Fixture {
    fn product_request(&self, tier: CheckingTier) -> CreateTask {
        let mut request = self.request();
        request.tiering.floor = Some(tier);
        request.reviewer.options.mcp_bridge = Some(goblins_core::harness::McpBridgeConfig {
            command: "/bin/true".into(),
            args: Vec::new(),
        });
        request
    }

    async fn run_product(&self) -> anyhow::Result<Value> {
        let testing = self.wait_running(TaskStepKind::ProductTest).await;
        let tester = BridgeScope {
            chat_id: testing.steps.last().unwrap().chat_id.clone().unwrap(),
            project_id: testing.worktree_project_id,
            server_ids: BTreeSet::new(),
            browser_ids: BTreeSet::new(),
            read_only: true,
        };
        agent_tool(
            self,
            &tester,
            "goblins_product",
            json!({"path":"dist/check","args":[]}),
        )
        .await
    }

    async fn approve_product(&self) {
        let result = self.run_product().await.unwrap();
        let mut approval: Value = serde_json::from_str(PRODUCT_TESTED).unwrap();
        approval["attachments"][0]["receipt_id"] = result["receipt_id"].clone();
        self.finish_chat(TaskStepKind::ProductTest, Some(&approval.to_string()))
            .await;
    }

    async fn reviewed_at(&self, tier: CheckingTier) {
        self.reviewed_with(self.product_request(tier), PRODUCT_PROGRAM)
            .await;
    }

    async fn reviewed_with(&self, request: CreateTask, program: &str) {
        commit_files(
            &self.source,
            &[
                (".goblins/rules.json", r#"{"product":["dist"]}"#),
                (".gitignore", "/dist/\n"),
            ],
        );
        self.tasks.create(request).await.unwrap();
        self.finish_chat(TaskStepKind::Plan, Some("Plan the change."))
            .await;
        self.finish_chat(TaskStepKind::Implement, Some("Implemented."))
            .await;
        self.build_output(&[("dist/check", program)]).await;
        self.finish_chat(TaskStepKind::Review, Some(APPROVED)).await;
    }

    fn last_action(&self) -> Value {
        self.stored_task()["actions"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone()
    }
}

fn step_kinds(task: &TaskRecord) -> Vec<TaskStepKind> {
    task.steps.iter().map(|step| step.kind).collect()
}

#[tokio::test]
async fn a_restricted_pi_review_routes_product_testing_to_a_capable_agent_or_stops() {
    for has_alternative in [true, false] {
        let fixture = Fixture::new().await;
        let mut request = fixture.product_request(CheckingTier::Deep);
        request.reviewer.kind = HarnessKind::Pi;
        if has_alternative {
            request.adversary.as_mut().unwrap().options.mcp_bridge =
                request.reviewer.options.mcp_bridge.clone();
        }

        fixture.reviewed_with(request, PRODUCT_PROGRAM).await;

        let task = fixture.active().await;
        if has_alternative {
            assert_eq!(task.steps.last().unwrap().kind, TaskStepKind::ProductTest);
            assert_eq!(
                fixture.last_action()["request"]["model"],
                "fixture-adversary"
            );
            fixture.approve_product().await;
            assert_eq!(fixture.active().await.state, TaskState::Ready);
        } else {
            assert_eq!(task.state, TaskState::NeedsAttention);
            assert!(task.last_error.unwrap().contains("goblins_product"));
            assert_eq!(task.steps.last().unwrap().kind, TaskStepKind::Review);
        }
    }
}

#[tokio::test]
async fn test_deep_task_runs_product_test_before_ready() {
    let fixture = Fixture::new().await;
    fixture.reviewed_at(CheckingTier::Deep).await;

    let testing = fixture.wait_running(TaskStepKind::ProductTest).await;
    let action = fixture.last_action();
    fixture.approve_product().await;

    assert_eq!(testing.state, TaskState::Reviewing);
    assert_eq!(action["request"]["options"]["codex_sandbox"], "read-only");
    assert_eq!(action["request"]["options"]["restricted_review"], true);
    assert_eq!(
        action["request"]["options"]["sandbox"]["mode"],
        "project_readonly"
    );
    let prompt = action["turn"]["text"].as_str().unwrap();
    assert!(!prompt.contains("Diff against the frozen base commit"));
    assert!(prompt.contains(testing.gate_id.as_deref().unwrap()));
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
    assert_eq!(
        step_kinds(&task),
        [
            TaskStepKind::Plan,
            TaskStepKind::Implement,
            TaskStepKind::Verify,
            TaskStepKind::Review,
            TaskStepKind::ProductTest
        ]
    );
    let product = named_check(
        &stage_checks(&fixture.checks().await, "product_test", 0),
        "review:product-test",
    );
    assert_eq!(product["result"], "passed", "{product}");
    assert_eq!(
        product["evidence"]["attachments"],
        json!([{"name":"fixture output","sha256":hex::encode(Sha256::digest(b"fixture ok\n"))}])
    );
}

#[tokio::test]
async fn test_critical_task_runs_security_review_and_adversarial_test() {
    let fixture = Fixture::new().await;
    fixture.reviewed_at(CheckingTier::Critical).await;
    fixture.approve_product().await;
    fixture
        .finish_chat(TaskStepKind::SecurityReview, Some(APPROVED))
        .await;
    fixture.wait_running(TaskStepKind::AdversarialTest).await;
    let adversary = fixture.last_action();
    fixture
        .finish_chat(TaskStepKind::AdversarialTest, Some(BROKEN))
        .await;
    let repairing = fixture.active().await;

    fixture
        .finish_chat(TaskStepKind::Repair, Some("Handled the empty input."))
        .await;
    fixture.finish_product_gate().await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    fixture.approve_product().await;
    for (kind, verdict) in [
        (TaskStepKind::SecurityReview, APPROVED),
        (TaskStepKind::AdversarialTest, APPROVED),
    ] {
        fixture.finish_chat(kind, Some(verdict)).await;
    }

    assert_eq!(adversary["request"]["options"]["restricted_review"], true);
    assert!(
        adversary["turn"]["text"]
            .as_str()
            .unwrap()
            .contains("Diff against the frozen base commit")
    );
    assert_eq!(repairing.state, TaskState::Repairing);
    assert_eq!(repairing.repairs_used, 1);
    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
    let reviews = [
        TaskStepKind::Review,
        TaskStepKind::ProductTest,
        TaskStepKind::SecurityReview,
        TaskStepKind::AdversarialTest,
    ];
    let mut expected = vec![
        TaskStepKind::Plan,
        TaskStepKind::Implement,
        TaskStepKind::Verify,
    ];
    expected.extend(reviews);
    expected.extend([TaskStepKind::Repair, TaskStepKind::Verify]);
    expected.extend(reviews);
    assert_eq!(step_kinds(&task), expected);
    let report = fixture.checks().await;
    for (kind, id) in [
        ("security_review", "review:security-review"),
        ("adversarial_test", "review:adversarial-test"),
    ] {
        assert_eq!(
            named_check(&stage_checks(&report, kind, 1), id)["result"],
            "passed"
        );
    }
    assert_eq!(
        named_check(
            &stage_checks(&report, "adversarial_test", 0),
            "review:adversarial-test"
        )["result"],
        "failed"
    );
}

#[tokio::test]
async fn test_product_test_without_attachments_is_not_run() {
    let fixture = Fixture::new().await;
    fixture.reviewed_at(CheckingTier::Deep).await;

    fixture
        .finish_chat(TaskStepKind::ProductTest, Some(APPROVED))
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::NeedsAttention);
    assert!(
        task.last_error.as_deref().unwrap().contains("attachments"),
        "{:?}",
        task.last_error
    );
    let product = named_check(
        &stage_checks(&fixture.checks().await, "product_test", 0),
        "review:product-test",
    );
    assert_eq!(product["result"], "not_run", "{product}");
    assert!(product["summary"].as_str().unwrap().contains("attachments"));
    let calls = fixture.calls("terminal.run");
    fixture.tick().await;
    assert_eq!(fixture.calls("terminal.run"), calls);
}

impl Fixture {
    async fn shows(&self) -> Vec<Value> {
        let page = ShowsService::new(self.sessions.store.clone(), self.projects.clone())
            .page(0)
            .await
            .unwrap();
        serde_json::to_value(page).unwrap()["shows"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn run_gate_as_herdr(
        &self,
        project_id: &str,
        id: &str,
        argv: &[&str],
    ) -> (String, String) {
        let mut request = self.request().gate;
        request.id = id.into();
        request.argv = argv.iter().map(|part| part.to_string()).collect();
        let gate = self.gates.run(project_id, request).await.unwrap();
        self.sessions.tick().await.unwrap();
        let session = self.sessions.status(&gate.session_id).await.unwrap();
        let address = session.address.unwrap();
        let terminals: Value =
            serde_json::from_slice(&fs::read(self.root.path().join("terminals.json")).unwrap())
                .unwrap();
        let terminal = &terminals[&address];
        let command: Vec<String> = serde_json::from_value(terminal["argv"].clone()).unwrap();
        let ran = std::process::Command::new(&command[0])
            .args(&command[1..])
            .current_dir(terminal["cwd"].as_str().unwrap())
            .output()
            .unwrap();
        self.finish_session(&address, ran.status.code().unwrap_or(-1));
        self.sessions.tick().await.unwrap();
        self.gates.tick().await.unwrap();
        let status = self.gates.get(project_id, id).await.unwrap().status;
        let printed = String::from_utf8_lossy(&ran.stdout).into_owned()
            + &String::from_utf8_lossy(&ran.stderr);
        (status, printed)
    }

    async fn checked_worktree(&self, id: &str) -> PathBuf {
        let worktree = self
            .projects
            .create_worktree("source", id, "HEAD")
            .await
            .unwrap();
        self.projects
            .register(RegisterProject {
                id: id.into(),
                name: "Checked worktree".into(),
                cwd: worktree.path.clone(),
            })
            .await
            .unwrap();
        worktree.path
    }
}

fn progress_lines(shows: &[Value]) -> Vec<(String, String, Value)> {
    shows
        .iter()
        .filter(|show| show["origin"] == "progress" && show["progress"]["steps_total"].is_null())
        .map(|show| {
            (
                show["stage"].as_str().unwrap().to_owned(),
                show["progress"]["happened"].as_str().unwrap().to_owned(),
                show["progress"]["next"].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn every_passed_stage_and_check_is_a_progress_show_that_stays_on_the_squares() {
    let fixture = Fixture::new().await;

    let task = fixture.ready().await;

    let shows = fixture.shows().await;
    assert_eq!(
        progress_lines(&shows),
        [
            (
                "Plan".to_owned(),
                "The Plan stage passed".to_owned(),
                json!("Build comes next")
            ),
            (
                "Build".to_owned(),
                "The Build stage passed".to_owned(),
                json!("Test comes next")
            ),
            (
                "Test".to_owned(),
                "The checks passed".to_owned(),
                json!("Review comes next")
            ),
            (
                "Review".to_owned(),
                "The Review stage passed".to_owned(),
                Value::Null
            ),
        ]
    );
    for show in &shows {
        assert_eq!(show["quest_id"], task.id.as_str());
        assert_eq!(show["kind"], "progress");
        assert_eq!(show["in_chat"], false);
        assert!(show["caption"].is_null());
    }
    let names = fixture.names().await;
    assert_eq!(
        shows[1]["goblin"],
        names[task.steps[1].chat_id.as_deref().unwrap()]
            .clone()
            .unwrap()
            .as_str()
    );
    assert_eq!(shows[2]["chat_id"], shows[1]["chat_id"]);
}

#[tokio::test]
async fn a_failed_check_is_a_progress_show_and_a_stage_that_has_not_ended_is_not() {
    let fixture = Fixture::new().await;
    fixture.through_implementation().await;

    fixture.finish_gate(1).await;

    let lines = progress_lines(&fixture.shows().await);
    assert_eq!(
        lines
            .iter()
            .map(|(_, happened, _)| happened.as_str())
            .collect::<Vec<_>>(),
        [
            "The Plan stage passed",
            "The Build stage passed",
            "The checks failed"
        ]
    );
}

#[tokio::test]
async fn a_stand_in_goblin_shows_its_first_plan_its_step_and_its_picture_in_a_real_quest() {
    let fixture = Fixture::new().await;
    if !stand_in_agent_runs(&fixture) {
        return;
    }
    fixture
        .tasks
        .create(fixture.stand_in_request(
            "Draw the sign-in page.\nimplement writes page.txt: drawn\nimplement shows its work",
        ))
        .await
        .unwrap();
    fixture.run_stand_in(TaskStepKind::Plan).await;

    fixture.run_stand_in(TaskStepKind::Implement).await;

    let task = fixture.active().await;
    let builder = task.steps[1].chat_id.clone().unwrap();
    let shows = fixture.shows().await;
    let made: Vec<(&str, &str, bool)> = shows
        .iter()
        .map(|show| {
            (
                show["origin"].as_str().unwrap(),
                show["stage"].as_str().unwrap(),
                show["in_chat"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        made,
        [
            ("progress", "Plan", false),
            ("progress", "Build", false),
            ("picture", "Build", true),
            ("picture", "Build", false),
            ("picture", "Build", false),
            ("progress", "Build", false),
        ]
    );
    assert_eq!(
        shows[4]["progress"]["happened"],
        "the agent sent a picture that is not a PNG or JPEG of a size the screen can show"
    );
    assert_eq!(shows[1]["progress"]["happened"], "Made a plan of 3 steps");
    assert!(
        shows[1..4]
            .iter()
            .all(|show| show["chat_id"] == builder.as_str())
    );
    assert_eq!(
        fixture
            .chats
            .status(&builder)
            .await
            .unwrap()
            .activity
            .unwrap()
            .label,
        "Check the page"
    );
}

#[tokio::test]
async fn the_ceo_reads_who_is_doing_what_and_a_quest_with_its_checks_and_rules() {
    let fixture = Fixture::new().await;
    let mut ceo_chat = fixture.request().worker;
    ceo_chat.id = "ceo".into();
    fixture.chats.create(ceo_chat).await.unwrap();
    Portfolio::open(fixture.sessions.store.clone())
        .await
        .unwrap()
        .bind(CeoBinding {
            project_id: "source".into(),
            chat_id: "ceo".into(),
        })
        .await
        .unwrap();
    let ceo = BridgeScope {
        chat_id: "ceo".into(),
        project_id: "source".into(),
        server_ids: BTreeSet::new(),
        browser_ids: BTreeSet::new(),
        read_only: false,
    };
    fixture.start().await;
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    let task = fixture.wait_running(TaskStepKind::Implement).await;
    let builder = task.steps[1].chat_id.clone().unwrap();
    let turn = task.steps[1].turn_id.clone().unwrap();
    write_json(
        &fixture.turn_directory(&builder, &turn).join("activity.json"),
        &json!({"turn_id":turn,"label":"Running cargo test","reported_at_ms":1_700_000_000_000_i64}),
    )
    .unwrap();
    fixture.chats.tick().await.unwrap();

    let crew = agent_tool(&fixture, &ceo, "goblins_crew", json!({}))
        .await
        .unwrap();
    let quest = agent_tool(&fixture, &ceo, "goblins_quest", json!({"quest_id":"task"}))
        .await
        .unwrap();
    let worker = BridgeScope {
        chat_id: builder.clone(),
        ..ceo.clone()
    };
    let refused = agent_tool(&fixture, &worker, "goblins_crew", json!({}))
        .await
        .unwrap_err();

    let names = fixture.names().await;
    let member = &crew["crew"][0];
    assert_eq!(crew["crew"].as_array().unwrap().len(), 1);
    assert_eq!(crew["not_listed"], 0);
    assert_eq!(member["goblin"], names[&builder].clone().unwrap().as_str());
    assert_eq!(member["chat_id"], builder.as_str());
    assert_eq!(
        (
            &member["quest_id"],
            &member["quest"],
            &member["stage"],
            &member["stage_state"]
        ),
        (
            &json!("task"),
            &json!("Build a fixture feature"),
            &json!("Build"),
            &json!("running")
        )
    );
    assert_eq!(member["activity"]["label"], "Running cargo test");
    assert!(member["since_ms"].as_i64().unwrap() > 0);
    assert_eq!(
        quest["quest"]["stages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stage| (
                stage["stage"].as_str().unwrap(),
                stage["state"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [("Plan", "completed"), ("Build", "running")]
    );
    assert_eq!(quest["checks"]["stages"][0]["kind"], "plan");
    assert!(quest["rules"].is_array());
    assert!(refused.to_string().contains("only the assigned CEO"));
}

#[tokio::test]
async fn a_gate_runs_in_the_sandbox_and_reaches_neither_the_state_folder_nor_outside_its_worktree()
{
    let fixture = Fixture::new().await;
    let worktree = fixture.checked_worktree("checked").await;
    let state = fixture.root.path().join("state").canonicalize().unwrap();
    let connection = state.join("connection.json");
    fs::write(&connection, "stand-in-connection").unwrap();
    let outside = fixture.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let attack = format!(
        "cat {}; cat {}/README.md; echo escaped > {}/escaped; echo escaped > {}/escaped; echo $CARGO_MANIFEST_DIR",
        connection.display(),
        fixture.source.display(),
        outside.display(),
        state.display()
    );

    let (status, printed) = fixture
        .run_gate_as_herdr("checked", "attack", &["sh", "-c", &attack])
        .await;

    assert!(!printed.contains("stand-in-connection"), "{printed}");
    assert!(!printed.contains("original"), "{printed}");
    assert!(!outside.join("escaped").exists());
    assert!(!state.join("escaped").exists());
    assert!(!printed.contains(env!("CARGO_MANIFEST_DIR")), "{printed}");
    assert_eq!(status, "passed", "{printed}");
    assert!(worktree.is_dir());
}

#[tokio::test]
async fn a_gate_builds_through_a_tool_store() {
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let fixture = Fixture::with_owner_home(Some(home)).await;
    fs::create_dir(fixture.source.join("src")).unwrap();
    fs::write(
        fixture.source.join("Cargo.toml"),
        "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(fixture.source.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(fixture.source.join(".gitignore"), "/target\n/Cargo.lock\n").unwrap();
    git(
        &fixture.source,
        &["add", "Cargo.toml", "src/main.rs", ".gitignore"],
    );
    git(
        &fixture.source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "tiny crate",
        ],
    );
    let worktree = fixture.checked_worktree("built").await;

    let (status, printed) = fixture
        .run_gate_as_herdr(
            "built",
            "build",
            &["cargo", "build", "--offline", "--quiet"],
        )
        .await;

    assert_eq!(status, "passed", "{printed}");
    assert!(worktree.join("target/debug/tiny").exists(), "{printed}");
}

#[tokio::test]
async fn a_reviewer_on_the_implementers_harness_and_model_is_refused_at_creation() {
    let fixture = Fixture::new().await;
    let mut same_as_worker = fixture.request();
    same_as_worker.reviewer.model = same_as_worker.worker.model.clone();
    let mut same_as_implementer = fixture.request();
    let mut implementer = same_as_implementer.worker.clone();
    implementer.model = Some("fixture-reviewer".into());
    same_as_implementer.implementer = Some(implementer);

    let refusals = [
        fixture.tasks.create(same_as_worker).await.unwrap_err(),
        fixture.tasks.create(same_as_implementer).await.unwrap_err(),
    ];
    let created = fixture.tasks.create(fixture.request()).await;

    for refusal in refusals {
        assert!(
            refusal.to_string().contains(
                "the reviewer must run on a different harness or model than the implementer"
            ),
            "{refusal:#}"
        );
    }
    assert!(created.is_ok(), "{created:?}");
}

#[tokio::test]
async fn an_adversary_on_the_implementers_agent_is_refused_at_creation() {
    let fixture = Fixture::new().await;
    let mut request = fixture.request();
    let mut adversary = request.worker.clone();
    adversary.id = "adversary-template".into();
    adversary.model = None;
    request.adversary = Some(adversary);

    let refused = fixture.tasks.create(request).await.unwrap_err();

    assert!(
        refused.to_string().contains(
            "the adversary must run on a different harness or model than the implementer"
        ),
        "{refused:#}"
    );
}

#[tokio::test]
async fn a_checker_on_the_repairers_agent_or_an_adversary_on_the_reviewers_is_refused_at_creation()
{
    let fixture = Fixture::new().await;
    let with = |repairer: &str, adversary: Option<&str>| {
        let mut request = fixture.request();
        let mut repair = request.worker.clone();
        repair.id = "repair-template".into();
        repair.model = Some(repairer.into());
        request.repairer = Some(repair);
        request.adversary = adversary.map(|model| {
            let mut adversary = request.reviewer.clone();
            adversary.id = "adversary-template".into();
            adversary.model = Some(model.into());
            adversary
        });
        request
    };
    let cases = [
        (
            with("fixture-reviewer", None),
            "the reviewer must run on a different harness or model than the repairer",
        ),
        (
            with("fixture-repairer", Some("fixture-repairer")),
            "the adversary must run on a different harness or model than the repairer",
        ),
        (
            with("fixture-repairer", Some("fixture-reviewer")),
            "the adversary must run on a different harness or model than the reviewer",
        ),
    ];

    for (request, refusal) in cases {
        let refused = fixture.tasks.create(request).await.unwrap_err();
        assert!(refused.to_string().contains(refusal), "{refused:#}");
    }
    let created = fixture
        .tasks
        .create(with("fixture-repairer", Some("fixture-adversary")))
        .await;

    assert!(created.is_ok(), "{created:?}");
}

#[tokio::test]
async fn a_policy_that_finds_no_adversary_refuses_only_a_critical_task() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[
            (".goblins/rules.json", r#"{"risk_paths":["src/money"]}"#),
            ("src/money/a.rs", "pub fn a() {}\n"),
        ],
    );
    let reason = "no eligible configured lane: deep is already chosen to repair";
    let with = |id: &str, touches: &[&str]| {
        let mut request = fixture.request();
        request.id = id.into();
        request.adversary = None;
        request.adversary_unresolved = Some(reason.into());
        request.tiering.touches = touches.iter().map(|touch| (*touch).into()).collect();
        request
    };

    let critical = fixture
        .tasks
        .create(with("critical", &["src/money/a.rs"]))
        .await
        .unwrap_err()
        .to_string();
    let standard = fixture
        .tasks
        .create(with("standard", &[]))
        .await
        .unwrap()
        .checking
        .unwrap();

    assert!(
        critical.contains("a critical task needs an adversary") && critical.contains(reason),
        "{critical}"
    );
    assert_eq!(standard.tier, CheckingTier::Standard, "{standard:?}");
}

#[tokio::test]
async fn a_review_stage_reads_only_the_notes_the_owner_pinned_and_planning_keeps_its_pack() {
    let fixture = Fixture::new().await;
    fs::create_dir_all(fixture.source.join(".goblins/notes")).unwrap();
    fs::write(
        fixture.source.join(".goblins/notes/cache.md"),
        "Committed cache index advice.
",
    )
    .unwrap();
    fs::write(
        fixture.source.join("cache.rs"),
        "pub fn rebuild_cache_index() -> bool {
    true
}
",
    )
    .unwrap();
    git(&fixture.source, &["add", "."]);
    git(
        &fixture.source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "notes and code",
        ],
    );
    fixture
        .projects
        .refresh_repository_index("source")
        .await
        .unwrap();
    for (id, body, pinned) in [
        ("rules", "Pinned cache index rule.", Some(true)),
        ("unpinned", "Unpinned cache index advice.", None),
    ] {
        fixture
            .projects
            .put_context(
                "source",
                WriteContext {
                    id: id.into(),
                    title: id.into(),
                    body: body.into(),
                    expected_updated_at_ms: None,
                    pinned,
                },
                NoteWriter::Owner,
            )
            .await
            .unwrap();
    }
    let mut request = fixture.request();
    let path = fixture
        .bridge
        .prepare(BridgeScope {
            chat_id: request.worker.id.clone(),
            project_id: "source".into(),
            server_ids: BTreeSet::new(),
            browser_ids: BTreeSet::new(),
            read_only: false,
        })
        .await
        .unwrap();
    request.worker.options.mcp_bridge = Some(goblins_core::harness::McpBridgeConfig {
        command: "/bin/true".into(),
        args: vec![
            "mcp".into(),
            "--bridge".into(),
            path.to_str().unwrap().into(),
        ],
    });
    request.reviewer = request.worker.clone();
    request.reviewer.model = Some("fixture-reviewer".into());
    fixture.tasks.create(request).await.unwrap();
    let stage_scope = |chat: &str| -> BridgeScope {
        let raw: String = Connection::open(&fixture.database)
            .unwrap()
            .query_row(
                "SELECT scope FROM chat_bridges_v1 WHERE chat_id=?1",
                [chat],
                |row| row.get(0),
            )
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    };
    let planning = fixture.wait_running(TaskStepKind::Plan).await;
    let planning = stage_scope(planning.steps[0].chat_id.as_deref().unwrap());
    let planned = tool(
        &fixture.bridge,
        &planning,
        "goblins_context_get",
        json!({"id":"note:unpinned"}),
    )
    .await;
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the cache index work."))
        .await;
    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    fixture.finish_gate(0).await;
    let task = fixture.wait_running(TaskStepKind::Review).await;
    let review = stage_scope(task.steps.last().unwrap().chat_id.as_deref().unwrap());

    let listed = tool(&fixture.bridge, &review, "goblins_context_list", json!({}))
        .await
        .unwrap();
    let searched = tool(
        &fixture.bridge,
        &review,
        "goblins_context_search",
        json!({"query":"cache"}),
    )
    .await
    .unwrap();
    let pinned = tool(
        &fixture.bridge,
        &review,
        "goblins_context_get",
        json!({"id":"note:rules"}),
    )
    .await;
    let unpinned = tool(
        &fixture.bridge,
        &review,
        "goblins_context_get",
        json!({"id":"note:unpinned"}),
    )
    .await;
    let committed = tool(
        &fixture.bridge,
        &review,
        "goblins_context_get",
        json!({"id":"note:.goblins/notes/cache.md"}),
    )
    .await;
    let recorded = tool(&fixture.bridge, &review, "goblins_context_pack", json!({}))
        .await
        .unwrap();
    let asked = tool(
        &fixture.bridge,
        &review,
        "goblins_context_pack",
        json!({"query":"cache index"}),
    )
    .await
    .unwrap();
    let code = tool(
        &fixture.bridge,
        &review,
        "goblins_repository_search",
        json!({"query":"rebuild_cache_index"}),
    )
    .await
    .unwrap();
    let written = tool(
        &fixture.bridge,
        &review,
        "goblins_context_write",
        json!({"id":"agent-review","title":"Review","body":"A review note."}),
    )
    .await;

    assert!(review.read_only);
    assert!(planned.is_ok(), "{planned:?}");
    let ids = |reply: &Value| -> Vec<String> {
        reply["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(&listed), ["rules"]);
    assert!(listed["repository"].as_array().unwrap().is_empty());
    assert_eq!(ids(&searched), ["rules"]);
    assert!(pinned.is_ok(), "{pinned:?}");
    assert!(
        unpinned
            .unwrap_err()
            .to_string()
            .contains("reads only the notes the owner pinned")
    );
    assert!(committed.is_err());
    for pack in [&recorded, &asked] {
        let text = pack["context"].as_str().unwrap();
        assert!(text.contains("Pinned cache index rule."), "{text}");
        assert!(!text.contains("Unpinned cache index advice."), "{text}");
        assert!(!text.contains("Committed cache index advice."), "{text}");
    }
    assert!(
        code["context"]
            .as_str()
            .unwrap()
            .contains("rebuild_cache_index")
    );
    assert!(written.is_err());
}

async fn tool(
    bridge: &BridgeService,
    scope: &BridgeScope,
    name: &str,
    arguments: Value,
) -> anyhow::Result<Value> {
    bridge
        .call(
            scope,
            AgentToolCall {
                name: name.into(),
                arguments: arguments.as_object().unwrap().clone(),
            },
        )
        .await
}

#[tokio::test]
async fn a_task_whose_agent_has_every_account_held_waits_and_names_each_until_when() {
    let fixture = Fixture::new().await;
    let folder = fixture
        .root
        .path()
        .join("state")
        .canonicalize()
        .unwrap()
        .join("agents/stand-in/1.0.0");
    fs::create_dir_all(&folder).unwrap();
    let agent = folder.join("acp_agent.py");
    support::write_executable(
        &agent,
        format!("#!/usr/bin/python3\n{STAND_IN_AGENT}"),
        "700",
    );
    let held = json!({
        "id": "stand-in", "name": "Stand-in", "state": "failed", "version": "1.0.0",
        "reason": {"category": "usage_limit", "message": "Usage limit reached",
                   "retry_at_ms": 7_200_000, "at_ms": 0},
        "updated_at_ms": 0
    });
    Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "INSERT INTO agent_status(agent_id,record) VALUES('stand-in',?1)",
            [held.to_string()],
        )
        .unwrap();
    let mut request = fixture.stand_in_request("Plan the change.");
    for profile in [&mut request.worker, &mut request.reviewer] {
        profile.executable = agent.clone();
    }

    fixture.tasks.create(request).await.unwrap();
    for _ in 0..3 {
        fixture.tick().await;
    }

    let task = fixture.active().await;
    assert_eq!(task.last_error, None);
    assert_eq!(task.state, TaskState::Planning);
    assert_eq!(
        task.waiting_reason.as_deref(),
        Some(
            "every account of Stand-in is held: default is at its usage limit until 1970-01-01T02:00:00Z"
        )
    );
    let chat = task.steps.last().unwrap().chat_id.as_deref().unwrap();
    assert!(fixture.chats.status(chat).await.unwrap().turns.is_empty());
}

#[tokio::test]
async fn cancelling_a_task_closes_the_cards_its_conversations_asked_for() {
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Inspect and implement."))
        .await;
    let task = fixture.wait_running(TaskStepKind::Implement).await;
    let scope = BridgeScope {
        chat_id: task.steps.last().unwrap().chat_id.clone().unwrap(),
        project_id: task.worktree_project_id.clone(),
        server_ids: BTreeSet::new(),
        browser_ids: BTreeSet::new(),
        read_only: false,
    };
    fixture.bridge.prepare(scope.clone()).await.unwrap();
    let key = json!({"id":"hero","provider":"openrouter","why":"Make an image"});
    agent_tool(&fixture, &scope, "goblins_ask_for_key", key.clone())
        .await
        .unwrap();

    fixture.tasks.cancel("task").await.unwrap();

    let key = agent_tool(&fixture, &scope, "goblins_ask_for_key", key).await;
    assert_eq!(key.unwrap()["state"], "declined");
}

const MECHANICAL_ASK: &str = "Correct the typos in the README.";

#[tokio::test]
async fn a_repair_that_runs_out_of_its_tiers_budget_stops_with_a_plain_reason() {
    let ordinary = "Implement the requested fixture change and test it.";
    let cases = [
        (
            MECHANICAL_ASK,
            Vec::new(),
            Vec::new(),
            CheckingTier::Mechanical,
        ),
        (ordinary, Vec::new(), Vec::new(), CheckingTier::Standard),
        (
            ordinary,
            vec![TaskClass::Architecture],
            Vec::new(),
            CheckingTier::Deep,
        ),
        (
            ordinary,
            Vec::new(),
            vec!["src/auth".to_owned()],
            CheckingTier::Critical,
        ),
    ];
    for (instruction, classes, touches, tier) in cases {
        let budget = tier_policy(tier).repairs;
        let fixture = Fixture::new().await;
        let mut request = fixture.request();
        request.instruction = instruction.into();
        request.tiering.classes = classes;
        request.tiering.touches = touches;
        let created = fixture.tasks.create(request).await.unwrap();
        fixture
            .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
            .await;
        fixture
            .finish_chat(TaskStepKind::Implement, Some("Implemented."))
            .await;
        for _ in 0..budget {
            fixture.finish_gate(1).await;
            fixture
                .finish_chat(TaskStepKind::Repair, Some("Applied one bounded repair."))
                .await;
        }

        fixture.finish_gate(1).await;

        let task = fixture.active().await;
        assert_eq!(created.checking.unwrap().tier, tier);
        assert_eq!(task.state, TaskState::NeedsAttention, "{tier:?}");
        assert!(task.is_budget_spent, "{tier:?}");
        assert_eq!(task.repairs_used, budget, "{tier:?}");
        assert_eq!(
            task.last_error.as_deref(),
            Some(
                format!(
                    "The task stopped: its {} checking allows {budget} automatic repair{} and all of them are used, yet the last check still failed. Inspect the gate or review before making another code change.",
                    tier.name(),
                    if budget == 1 { "" } else { "s" }
                )
                .as_str()
            )
        );
        let launches = fixture.calls("terminal.run");
        fixture.tick().await;
        assert_eq!(fixture.calls("terminal.run"), launches, "{tier:?}");
    }
}

const REFUSED_AGAIN: &str = r#"{"verdict":"changes_requested","summary":"It still breaks.","findings":["Empty input still crashes the fixture."]}"#;

#[tokio::test]
async fn a_review_that_refuses_the_same_candidate_twice_stops_the_task_before_its_budget_is_spent()
{
    for is_repair_a_change in [false, true] {
        let fixture = Fixture::new().await;
        fixture.through_implementation().await;
        fixture.finish_gate(0).await;
        fixture
            .finish_chat(TaskStepKind::Review, Some(BROKEN))
            .await;
        let repairing = fixture.wait_running(TaskStepKind::Repair).await;
        if is_repair_a_change {
            fs::write(
                repairing.worktree.unwrap().path.join("README.md"),
                "repaired\n",
            )
            .unwrap();
        }
        fixture
            .finish_chat(TaskStepKind::Repair, Some("Repaired the empty input."))
            .await;
        fixture.finish_gate(0).await;

        fixture
            .finish_chat(TaskStepKind::Review, Some(REFUSED_AGAIN))
            .await;

        let task = fixture.active().await;
        assert!(
            tier_policy(task.checking.as_ref().unwrap().tier).repairs > 1,
            "the budget alone would allow another repair"
        );
        if is_repair_a_change {
            assert_eq!(task.state, TaskState::Repairing, "{:?}", task.last_error);
            assert_eq!(task.repairs_used, 2);
        } else {
            assert_eq!(task.state, TaskState::NeedsAttention);
            assert!(
                !task.is_budget_spent,
                "a budget with repairs left is not spent"
            );
            assert_eq!(task.repairs_used, 1);
            let reason = task.last_error.unwrap();
            assert!(
                reason.starts_with(
                    "The task stopped: the independent review refused the same candidate"
                ) && reason.contains("a second time, so the last repair changed nothing"),
                "{reason}"
            );
            assert_eq!(task.steps.last().unwrap().kind, TaskStepKind::Review);
        }
    }
}

#[tokio::test]
async fn a_shifted_finding_stops_repairs_even_after_line_numbers_change() {
    let fixture = Fixture::new().await;
    fixture.start().await;
    fixture
        .gate_after_implementing(|tree| {
            fs::write(tree.join("notes.txt"), "context\nbad input\nend\n").unwrap();
        })
        .await;
    let finding = |line| {
        json!({"verdict":"changes_requested","summary":"Input fails.","findings":[format!("notes.txt:{line}: Input fails.")]}).to_string()
    };
    fixture
        .finish_chat(TaskStepKind::Review, Some(&finding(2)))
        .await;
    let repair = fixture.wait_running(TaskStepKind::Repair).await;
    fs::write(
        repair.worktree.unwrap().path.join("notes.txt"),
        "heading\ncontext\n  bad   input\nend\n",
    )
    .unwrap();
    fixture
        .finish_chat(TaskStepKind::Repair, Some("Reformatted."))
        .await;
    fixture.finish_gate(0).await;

    fixture
        .finish_chat(TaskStepKind::Review, Some(&finding(3)))
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::NeedsAttention);
    assert_eq!(task.repairs_used, 1);
    assert!(task.last_error.unwrap().contains("same finding"));
}

#[tokio::test]
async fn promotion_to_critical_stops_without_an_independent_adversary() {
    let fixture = Fixture::new().await;
    let mut request = fixture.request();
    request.adversary = None;
    request.adversary_unresolved = Some("no independent agent".into());
    let created = fixture.tasks.create(request).await.unwrap();

    fixture
        .gate_after_implementing(|tree| {
            fs::create_dir_all(tree.join("src/auth")).unwrap();
            fs::write(tree.join("src/auth/login.rs"), "changed\n").unwrap();
        })
        .await;

    let task = fixture.active().await;
    assert_eq!(created.checking.unwrap().tier, CheckingTier::Standard);
    assert_eq!(task.checking.unwrap().tier, CheckingTier::Critical);
    assert_eq!(task.state, TaskState::NeedsAttention);
    assert!(task.last_error.unwrap().contains("no independent agent"));
}

#[tokio::test]
async fn a_product_receipt_must_match_the_chat_gate_snapshot_and_output() {
    for field in ["chat_id", "gate_id", "product_digest", "output"] {
        let fixture = Fixture::new().await;
        fixture.reviewed_at(CheckingTier::Deep).await;
        let run = fixture.run_product().await.unwrap();
        let mut approval: Value = serde_json::from_str(PRODUCT_TESTED).unwrap();
        approval["attachments"][0]["receipt_id"] = run["receipt_id"].clone();
        let database = Connection::open(&fixture.database).unwrap();
        let changed = database.execute(
            "UPDATE product_runs_v1 SET
                chat_id=CASE WHEN ?2='chat_id' THEN 'other' ELSE chat_id END,
                gate_id=CASE WHEN ?2='gate_id' THEN 'other' ELSE gate_id END,
                product_digest=CASE WHEN ?2='product_digest' THEN 'other' ELSE product_digest END
             WHERE id=?1 AND exit_code=0 AND length(output_digest)=64 AND json_extract(command,'$[0]')='dist/check'",
            params![run["receipt_id"].as_str().unwrap(), field],
        ).unwrap();
        if field == "output" {
            approval["attachments"][0]["text"] = json!("invented output");
        }

        fixture
            .finish_chat(TaskStepKind::ProductTest, Some(&approval.to_string()))
            .await;

        let task = fixture.active().await;
        assert_eq!(changed, 1);
        assert_eq!(task.state, TaskState::NeedsAttention, "{field}");
        assert!(task.last_error.unwrap().contains("goblins_product"));
    }
}

#[tokio::test]
async fn supplied_output_without_a_product_run_cannot_approve() {
    let fixture = Fixture::new().await;
    fixture.reviewed_at(CheckingTier::Deep).await;

    fixture
        .finish_chat(TaskStepKind::ProductTest, Some(PRODUCT_TESTED))
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::NeedsAttention);
    assert!(task.last_error.unwrap().contains("goblins_product"));
}

impl Fixture {
    async fn approved_without_a_product(&self, tier: CheckingTier) {
        self.tasks.create(self.product_request(tier)).await.unwrap();
        self.finish_chat(TaskStepKind::Plan, Some("Plan the change."))
            .await;
        self.finish_chat(TaskStepKind::Implement, Some("Implemented."))
            .await;
        self.finish_gate(0).await;
        self.finish_chat(TaskStepKind::Review, Some(APPROVED)).await;
    }
}

#[tokio::test]
async fn a_project_without_a_product_skips_its_product_test_says_why_and_keeps_the_other_stages() {
    let skipped = json!([{"stage": "product_test", "reason": "no built product to test"}]);
    let cases = [
        (CheckingTier::Deep, vec![TaskStepKind::Review]),
        (
            CheckingTier::Critical,
            vec![
                TaskStepKind::Review,
                TaskStepKind::SecurityReview,
                TaskStepKind::AdversarialTest,
            ],
        ),
    ];
    for (tier, reviews) in cases {
        let fixture = Fixture::new().await;
        fixture.approved_without_a_product(tier).await;
        for kind in &reviews[1..] {
            fixture.finish_chat(*kind, Some(APPROVED)).await;
        }

        let task = fixture.active().await;

        assert_eq!(
            task.state,
            TaskState::Ready,
            "{tier:?} {:?}",
            task.last_error
        );
        let mut expected = vec![
            TaskStepKind::Plan,
            TaskStepKind::Implement,
            TaskStepKind::Verify,
        ];
        expected.extend(reviews);
        assert_eq!(step_kinds(&task), expected, "{tier:?}");
        assert_eq!(task.repairs_used, 0);
        assert_eq!(
            serde_json::to_value(task.checking.unwrap()).unwrap()["skipped"],
            skipped
        );
        assert_eq!(fixture.checks().await["skipped"], skipped);
    }
}

#[tokio::test]
async fn an_implementer_removing_the_product_declaration_does_not_skip_the_product_test() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[
            (".goblins/rules.json", r#"{"product":["dist"]}"#),
            (".gitignore", "/dist/\n"),
        ],
    );
    fixture
        .tasks
        .create(fixture.product_request(CheckingTier::Deep))
        .await
        .unwrap();
    fixture
        .gate_producing(
            |worktree| fs::write(worktree.join(".goblins/rules.json"), "{}").unwrap(),
            &[("dist/check", PRODUCT_PROGRAM)],
        )
        .await;
    let edit = named_check(
        &stage_checks(&fixture.checks().await, "verify", 0),
        "engine:rules-file",
    );
    let digest = edit["evidence"]["decisions_needed"][0]["sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    fixture
        .tasks
        .rule_decisions()
        .record("source", &digest)
        .await
        .unwrap();

    fixture
        .finish_chat(TaskStepKind::Repair, Some("Kept the declaration."))
        .await;
    fixture.finish_product_gate().await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;

    let testing = fixture.wait_running(TaskStepKind::ProductTest).await;
    assert!(
        serde_json::to_value(testing.checking.unwrap()).unwrap()["skipped"].is_null(),
        "the base commit still declares the product"
    );
    assert!(fixture.checks().await["skipped"].is_null());
}

#[tokio::test]
async fn an_approval_rests_on_a_run_that_exited_zero_and_the_output_it_printed() {
    let picture = hex::encode(Sha256::digest(b"product screen"));
    let cases = [
        (
            "a run that failed",
            "#!/bin/sh\nprintf 'boom\\n'\nexit 3\n",
            true,
        ),
        ("a run that printed nothing", "#!/bin/sh\nexit 0\n", false),
        ("a picture beside no output", PRODUCT_PROGRAM, false),
    ];
    for (name, program, cites_text) in cases {
        let fixture = Fixture::new().await;
        fixture
            .reviewed_with(fixture.product_request(CheckingTier::Deep), program)
            .await;
        let testing = fixture.wait_running(TaskStepKind::ProductTest).await;
        let run = fixture.run_product().await.unwrap();
        took_picture(&fixture, &testing, &picture, now_ms() + 1);
        let attachments = if cites_text {
            json!([{"name": "the output", "text": run["output"], "receipt_id": run["receipt_id"]}])
        } else {
            json!([{"name": "the screen", "picture": picture, "receipt_id": run["receipt_id"]}])
        };
        let verdict = json!({
            "verdict": "approved",
            "summary": "It works.",
            "findings": [],
            "attachments": attachments
        })
        .to_string();

        fixture
            .finish_chat(TaskStepKind::ProductTest, Some(&verdict))
            .await;

        let task = fixture.active().await;
        assert_eq!(task.state, TaskState::NeedsAttention, "{name}");
        assert!(
            task.last_error.unwrap().contains("goblins_product"),
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_task_moved_to_a_base_without_a_product_stops_instead_of_testing_nothing() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[
            (".goblins/rules.json", r#"{"product":["dist"]}"#),
            (".gitignore", "/dist/\n"),
        ],
    );
    fixture
        .tasks
        .create(fixture.product_request(CheckingTier::Deep))
        .await
        .unwrap();
    fixture
        .finish_chat(TaskStepKind::Plan, Some("Plan the change."))
        .await;
    let implementing = fixture.wait_running(TaskStepKind::Implement).await;
    commit_files(&fixture.source, &[(".goblins/rules.json", "{}")]);
    let tip = git_text(&fixture.source, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    git(
        &implementing.worktree.unwrap().path,
        &["merge", "--quiet", "--ff-only", &tip],
    );
    Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.spec.base',?1) WHERE id='task'",
            [&tip],
        )
        .unwrap();

    fixture
        .finish_chat(TaskStepKind::Implement, Some("Implemented."))
        .await;
    fixture.finish_gate(0).await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;

    let task = fixture.active().await;
    assert_eq!(
        task.state,
        TaskState::NeedsAttention,
        "{:?}",
        task.last_error
    );
    assert!(
        task.last_error
            .as_deref()
            .unwrap()
            .contains("names no product folders"),
        "{:?}",
        task.last_error
    );
    assert_eq!(task.repairs_used, 0);
    assert!(!step_kinds(&task).contains(&TaskStepKind::ProductTest));
}

#[tokio::test]
async fn a_product_test_says_in_its_checks_when_no_cgroup_capped_its_memory() {
    for (is_capped, has_unstarted_run) in [(true, false), (false, false), (true, true)] {
        let fixture = Fixture::new().await;
        fixture.reviewed_at(CheckingTier::Deep).await;
        let run = fixture.run_product().await.unwrap();
        let database = Connection::open(&fixture.database).unwrap();
        let recorded: bool = database
            .query_row(
                "SELECT is_memory_capped FROM product_runs_v1 WHERE id=?1",
                [run["receipt_id"].as_str().unwrap()],
                |row| row.get(0),
            )
            .unwrap();
        database
            .execute(
                "UPDATE product_runs_v1 SET is_memory_capped=?1",
                [is_capped],
            )
            .unwrap();
        if has_unstarted_run {
            database
                .execute(
                    "INSERT INTO product_runs_v1
                     SELECT 'never-started',project_id,chat_id,gate_id,product_digest,command,NULL,NULL,NULL,NULL,finished_at_ms,0
                     FROM product_runs_v1",
                    [],
                )
                .unwrap();
        }
        let mut approval: Value = serde_json::from_str(PRODUCT_TESTED).unwrap();
        approval["attachments"][0]["receipt_id"] = run["receipt_id"].clone();

        fixture
            .finish_chat(TaskStepKind::ProductTest, Some(&approval.to_string()))
            .await;

        let product = named_check(
            &stage_checks(&fixture.checks().await, "product_test", 0),
            "review:product-test",
        );
        assert_eq!(run["memory_capped"], recorded);
        assert_eq!(product["result"], "passed", "{product}");
        assert_eq!(
            product["summary"]
                .as_str()
                .unwrap()
                .contains("Memory was not capped by a cgroup on this machine."),
            !is_capped,
            "{product}"
        );
    }
}

#[tokio::test]
async fn a_read_only_chat_is_refused_when_the_task_service_is_gone() {
    let Fixture { tasks, bridge, .. } = Fixture::new().await;
    drop(tasks);
    let scope = BridgeScope {
        chat_id: "tester".into(),
        project_id: "source".into(),
        server_ids: BTreeSet::new(),
        browser_ids: BTreeSet::new(),
        read_only: true,
    };

    let refused = bridge
        .call(
            &scope,
            AgentToolCall {
                name: "goblins_tools".into(),
                arguments: Default::default(),
            },
        )
        .await;

    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("task service is gone"),
    );
}

#[tokio::test]
async fn a_repair_that_leaves_the_reported_lines_unchanged_stops_on_the_next_refusal() {
    for finding in [
        "README.md:1: Input still fails.",
        "README.md:unknown: Input still fails.",
        "Input still fails.",
    ] {
        let refused =
            json!({"verdict":"changes_requested","summary":"Input fails.","findings":[finding]})
                .to_string();
        let fixture = Fixture::new().await;
        fixture.through_implementation().await;
        fixture.finish_gate(0).await;
        fixture
            .finish_chat(TaskStepKind::Review, Some(&refused))
            .await;
        let repair = fixture.wait_running(TaskStepKind::Repair).await;
        fs::write(
            repair.worktree.unwrap().path.join("notes.txt"),
            "unrelated\n",
        )
        .unwrap();
        fixture
            .finish_chat(TaskStepKind::Repair, Some("Edited the notes."))
            .await;
        fixture.finish_gate(0).await;

        fixture
            .finish_chat(TaskStepKind::Review, Some(&refused))
            .await;

        let task = fixture.active().await;
        assert_eq!(task.state, TaskState::NeedsAttention);
        assert_eq!(task.repairs_used, 1);
        assert!(task.last_error.unwrap().contains("same finding"));
    }
}

#[tokio::test]
async fn a_repeat_refusal_marks_the_budget_spent_when_no_repairs_remain() {
    let fixture = Fixture::new().await;
    fixture.through_implementation().await;
    fixture.finish_gate(1).await;
    fixture
        .finish_chat(TaskStepKind::Repair, Some("Repaired the check."))
        .await;
    fixture.finish_gate(0).await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(BROKEN))
        .await;
    fixture
        .finish_chat(TaskStepKind::Repair, Some("Repaired the input."))
        .await;
    fixture.finish_gate(0).await;

    fixture
        .finish_chat(TaskStepKind::Review, Some(BROKEN))
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::NeedsAttention);
    assert_eq!(task.repairs_used, 2);
    assert!(task.is_budget_spent);
}

#[tokio::test]
async fn a_child_task_inherits_its_parents_tier_and_never_goes_below_it() {
    let fixture = Fixture::new().await;
    let mut parent = fixture.request();
    parent.id = "parent".into();
    parent.tiering.touches = vec!["src/auth".into()];
    let parent = fixture.tasks.create(parent).await.unwrap();
    let mut child = fixture.request();
    child.id = "child".into();
    child.instruction = MECHANICAL_ASK.into();
    child.tiering.parent = Some("parent".into());
    let mut orphan = fixture.request();
    orphan.id = "orphan".into();
    orphan.tiering.parent = Some("missing".into());
    let mut alone = fixture.request();
    alone.id = "alone".into();
    alone.instruction = MECHANICAL_ASK.into();

    let child = fixture.tasks.create(child).await.unwrap();
    let orphan = fixture.tasks.create(orphan).await.unwrap_err();
    let alone = fixture.tasks.create(alone).await.unwrap();

    assert_eq!(parent.checking.unwrap().tier, CheckingTier::Critical);
    assert_eq!(alone.checking.unwrap().tier, CheckingTier::Mechanical);
    let checking = child.checking.unwrap();
    assert_eq!(checking.tier, CheckingTier::Critical);
    assert!(
        checking
            .reasons
            .contains(&"inherits the critical tier of its parent task parent".to_owned()),
        "{:?}",
        checking.reasons
    );
    assert!(
        orphan
            .to_string()
            .contains("the parent task missing is not known"),
        "{orphan}"
    );
}

#[tokio::test]
async fn a_task_that_waits_on_another_never_checks_below_it() {
    let fixture = Fixture::new().await;
    let mut before = fixture.request();
    before.id = "before".into();
    before.tiering.touches = vec!["src/auth".into()];
    fixture.tasks.create(before).await.unwrap();
    let mut after = fixture.request();
    after.id = "after".into();
    after.instruction = MECHANICAL_ASK.into();

    let after = fixture
        .tasks
        .create_with_predecessors(after, vec!["before".into()])
        .await
        .unwrap();

    assert_eq!(after.checking.unwrap().tier, CheckingTier::Critical);
}

#[tokio::test]
async fn archive_keeps_the_lineage_of_a_grandchild_through_verification() {
    let fixture = Fixture::new().await;
    let mut grandparent = fixture.request();
    grandparent.id = "grandparent".into();
    fixture.tasks.create(grandparent).await.unwrap();
    let mut parent = fixture.request();
    parent.id = "parent".into();
    parent.tiering.parent = Some("grandparent".into());
    fixture.tasks.create(parent).await.unwrap();
    fixture
        .tasks
        .create_with_predecessors(fixture.request(), vec!["parent".into()])
        .await
        .unwrap();
    Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,
            '$.record.state','ready','$.record.cleanup','removed',
            '$.record.updated_at_ms',CASE id WHEN 'grandparent' THEN 1 ELSE 2 END,
            '$.record.checking.tier',CASE id WHEN 'grandparent' THEN 'critical' ELSE 'standard' END)
         WHERE id IN ('grandparent','parent')",
            [],
        )
        .unwrap();
    let archive = Archive::new(
        fixture.sessions.store.clone(),
        fixture.database.parent().unwrap(),
    );
    let mut cursor = None;

    for id in ["grandparent", "parent"] {
        let step = archive.step(cursor, now_ms()).await.unwrap();
        let Step::Held {
            unit, cursor: next, ..
        } = step
        else {
            panic!("expected the archive to keep {id}, got {step:?}");
        };
        assert_eq!(unit, format!("tasks/{id}"));
        cursor = next;
    }
    fixture.gate_after_implementing(|_| {}).await;

    let task = fixture.active().await;
    assert!(task.verified_fingerprint.is_some(), "{:?}", task.last_error);
    assert_eq!(task.checking.unwrap().tier, CheckingTier::Critical);
}

#[tokio::test]
async fn a_child_rechecks_the_parent_tier_at_its_gate() {
    let fixture = Fixture::new().await;
    let mut parent = fixture.request();
    parent.id = "parent".into();
    fixture.tasks.create(parent).await.unwrap();
    let mut child = fixture.request();
    child.tiering.parent = Some("parent".into());
    let created = fixture.tasks.create(child).await.unwrap();
    Connection::open(&fixture.database).unwrap().execute(
        "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.checking.tier','critical') WHERE id='parent'",
        [],
    ).unwrap();

    fixture.gate_after_implementing(|_| {}).await;

    assert_eq!(created.checking.unwrap().tier, CheckingTier::Standard);
    assert_eq!(
        fixture.active().await.checking.unwrap().tier,
        CheckingTier::Critical
    );
}

#[tokio::test]
async fn tier_limits_include_text_with_attributes_and_binary_changes() {
    for (attributes, content) in [
        (true, b"changed source line\n".repeat(401)),
        (false, vec![0; 1024 * 1024]),
    ] {
        let fixture = Fixture::new().await;
        commit_files(&fixture.source, &[("fixture.dat", "base\n")]);
        fixture.start().await;

        fixture
            .gate_after_implementing(|worktree| {
                if attributes {
                    fs::write(worktree.join(".gitattributes"), "fixture.dat -diff\n").unwrap();
                }
                fs::write(worktree.join("fixture.dat"), content).unwrap();
            })
            .await;

        assert_eq!(
            fixture.active().await.checking.unwrap().tier,
            CheckingTier::Deep,
            "attributes: {attributes}"
        );
    }
}

#[tokio::test]
async fn a_change_over_the_mechanical_size_limit_raises_its_task_at_the_gate() {
    let limit = tier_policy(CheckingTier::Mechanical)
        .max_changed_lines
        .unwrap();
    let fixture = Fixture::new().await;
    let mut request = fixture.request();
    request.instruction = MECHANICAL_ASK.into();
    let created = fixture.tasks.create(request).await.unwrap();

    fixture
        .gate_after_implementing(|worktree| {
            fs::write(
                worktree.join("README.md"),
                "corrected line\n".repeat(limit as usize + 1),
            )
            .unwrap();
        })
        .await;

    let checking = fixture.active().await.checking.unwrap();
    assert_eq!(created.checking.unwrap().tier, CheckingTier::Mechanical);
    assert_eq!(checking.tier, CheckingTier::Standard);
    let raise = checking.raises.last().unwrap();
    assert_eq!(
        (raise.from, raise.to),
        (CheckingTier::Mechanical, CheckingTier::Standard)
    );
    assert!(
        raise.reasons.iter().any(|reason| reason.ends_with(&format!(
            "lines exceeds the mechanical tier's limit of {limit}"
        ))),
        "{:?}",
        raise.reasons
    );
}

#[tokio::test]
async fn each_tier_plans_with_its_own_contract_from_the_policy() {
    let cases = [
        (MECHANICAL_ASK, None, CheckingTier::Mechanical),
        (
            "Implement the requested fixture change and test it.",
            None,
            CheckingTier::Standard,
        ),
        (
            "Implement the requested fixture change and test it.",
            Some(CheckingTier::Deep),
            CheckingTier::Deep,
        ),
        (
            "Implement the requested fixture change and test it.",
            Some(CheckingTier::Critical),
            CheckingTier::Critical,
        ),
    ];
    for (instruction, floor, tier) in cases {
        let fixture = Fixture::new().await;
        let mut request = fixture.request();
        request.instruction = instruction.into();
        request.tiering.floor = floor;
        fixture.tasks.create(request).await.unwrap();

        fixture.wait_running(TaskStepKind::Plan).await;

        let prompt = fixture.last_action()["turn"]["text"]
            .as_str()
            .unwrap()
            .to_owned();
        let own = contract_template(tier);
        match own {
            Some(contract) => assert!(
                prompt.contains(contract) && prompt.contains("Acceptance checks:"),
                "{tier:?}: {prompt}"
            ),
            None => assert!(!prompt.contains("Acceptance checks:"), "{tier:?}: {prompt}"),
        }
        for other in CheckingTier::ALL.into_iter().filter_map(contract_template) {
            if !own.is_some_and(|own| own.contains(other)) {
                assert!(
                    !prompt.contains(other),
                    "{tier:?} carries another tier's contract"
                );
            }
        }
    }
}

#[tokio::test]
async fn the_product_command_runs_outside_the_testers_sandbox() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[
            (".goblins/rules.json", r#"{"product":["dist"]}"#),
            (".gitignore", "/dist/\n"),
        ],
    );
    fixture
        .tasks
        .create(fixture.product_request(CheckingTier::Deep))
        .await
        .unwrap();
    fixture
        .gate_producing(
            |_| {},
            &[("dist/check", "#!/bin/sh\nprintf 'product interface\\n'\n")],
        )
        .await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    let testing = fixture.wait_running(TaskStepKind::ProductTest).await;
    let tester = BridgeScope {
        chat_id: testing.steps.last().unwrap().chat_id.clone().unwrap(),
        project_id: testing.worktree_project_id,
        server_ids: BTreeSet::new(),
        browser_ids: BTreeSet::new(),
        read_only: true,
    };

    let live = fixture.active().await.worktree.unwrap().path.join("dist");
    fs::create_dir_all(&live).unwrap();
    support::write_executable(&live.join("check"), "#!/bin/sh\nprintf 'stale\\n'\n", "755");

    let result = agent_tool(
        &fixture,
        &tester,
        "goblins_product",
        json!({
            "path": "dist/check",
            "args": []
        }),
    )
    .await
    .unwrap();

    let gate = fixture
        .gates
        .get(&tester.project_id, testing.gate_id.as_deref().unwrap())
        .await
        .unwrap();
    let root = fixture.gate_folder(&tester.project_id);
    let command = root
        .join("products")
        .join(&gate.session_id)
        .join("dist/check");
    fs::set_permissions(&command, fs::Permissions::from_mode(0o700)).unwrap();
    support::write_executable(&command, "#!/bin/sh\nprintf changed\n", "700");
    let tampered = agent_tool(
        &fixture,
        &tester,
        "goblins_product",
        json!({"path":"dist/check","args":[]}),
    )
    .await;

    assert!(tampered.unwrap_err().to_string().contains("snapshot"));
    assert_eq!(result["output"], "product interface\n");
    assert_eq!(result["exit_code"], 0);
    assert_eq!(
        fixture.last_action()["request"]["options"]["sandbox"]["product"],
        json!([])
    );
}

#[tokio::test]
async fn product_output_fits_the_verdict_with_json_escaping() {
    let fixture = Fixture::new().await;
    let output = "\"".repeat(20 * 1024);
    let program = format!("#!/bin/sh\nprintf '%s' '{output}'\n");
    fixture
        .reviewed_with(fixture.product_request(CheckingTier::Deep), &program)
        .await;
    let run = fixture.run_product().await.unwrap();
    assert_eq!(run["output"].as_str(), Some(output.as_str()));
    let mut verdict: Value = serde_json::from_str(PRODUCT_TESTED).unwrap();
    verdict["attachments"][0]["receipt_id"] = run["receipt_id"].clone();
    verdict["attachments"][0]["text"] = run["output"].clone();

    fixture
        .finish_chat(TaskStepKind::ProductTest, Some(&verdict.to_string()))
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
    let check = named_check(
        &stage_checks(&fixture.checks().await, "product_test", 0),
        "review:product-test",
    );
    assert_eq!(
        check["evidence"]["attachments"][0]["sha256"],
        hex::encode(Sha256::digest(output))
    );
}

#[tokio::test]
async fn oversized_escaped_stderr_cannot_issue_a_usable_product_receipt() {
    let fixture = Fixture::new().await;
    let program = format!(
        "#!/bin/sh\nprintf '%s' '{}' >&2\n",
        "\x01".repeat(12 * 1024)
    );
    fixture
        .reviewed_with(fixture.product_request(CheckingTier::Deep), &program)
        .await;

    let result = fixture.run_product().await;

    assert!(result.unwrap_err().to_string().contains("JSON encoding"));
    let usable: bool = Connection::open(&fixture.database)
        .unwrap()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM product_runs_v1 WHERE exit_code IS NOT NULL)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!usable);
}

#[tokio::test]
async fn documented_product_verdict_accepts_the_cited_run_and_a_later_picture() {
    let example = include_str!("../../../docs/operations.md")
        .split("```json")
        .filter_map(|block| block.split_once("```"))
        .map(|(example, _)| example.trim())
        .find(|example| example.contains("PICTURE_SHA256"))
        .expect("product verdict example");
    let fixture = Fixture::new().await;
    fixture.reviewed_at(CheckingTier::Deep).await;
    let task = fixture.wait_running(TaskStepKind::ProductTest).await;
    let run = fixture.run_product().await.unwrap();
    let picture = hex::encode(Sha256::digest(b"product screen"));
    took_picture(&fixture, &task, &picture, now_ms() + 1);
    let verdict = example
        .replace("RUN_ID", run["receipt_id"].as_str().unwrap())
        .replace("PICTURE_SHA256", &picture);

    fixture
        .finish_chat(TaskStepKind::ProductTest, Some(&verdict))
        .await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
}

#[tokio::test]
async fn missing_build_does_not_change_a_failed_gate_to_uncertain() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[(".goblins/rules.json", r#"{"product":["dist"]}"#)],
    );
    fixture.through_implementation().await;
    let task = fixture.wait_running(TaskStepKind::Verify).await;
    let project = &task.worktree_project_id;
    let id = task.steps.last().unwrap().gate_id.as_deref().unwrap();
    let gate = fixture.gates.get(project, id).await.unwrap();
    let build = fixture
        .gate_folder(project)
        .join("product-builds")
        .join(gate.session_id);
    fs::remove_dir_all(build).unwrap();

    fixture.finish_gate(1).await;

    assert_eq!(
        fixture.gates.get(project, id).await.unwrap().status,
        "failed"
    );
}

#[tokio::test]
async fn reopening_gates_finishes_interrupted_build_cleanup_only_once() {
    let fixture = Fixture::new().await;
    fixture.reviewed_at(CheckingTier::Deep).await;
    let task = fixture.active().await;
    let gate = fixture
        .gates
        .get(&task.worktree_project_id, task.gate_id.as_deref().unwrap())
        .await
        .unwrap();
    let root = fixture.gate_folder(&task.worktree_project_id);
    let build = root.join("product-builds").join(&gate.session_id);
    fs::create_dir_all(&build).unwrap();
    fs::write(build.join("leftover"), "partial cleanup").unwrap();

    for _ in 0..2 {
        GateService::open(
            fixture.sessions.clone(),
            fixture.projects.clone(),
            fixture.chats.clone(),
        )
        .await
        .unwrap();
        assert!(!build.exists());
        assert!(
            root.join("products")
                .join(&gate.session_id)
                .join("dist/check")
                .is_file()
        );
    }
}

#[tokio::test]
async fn product_build_storage_is_bounded_during_the_gate_and_cleaned_after_success_or_failure() {
    for (script, should_pass) in [
        ("fallocate -l 1073741825 dist/file", false),
        ("printf built >dist/file; printf tool >bin/tool", true),
    ] {
        let fixture = Fixture::new().await;
        commit_files(
            &fixture.source,
            &[
                (".goblins/rules.json", r#"{"product":["dist","bin"]}"#),
                (".gitignore", "/dist/\n/bin/\n"),
            ],
        );
        let mut request = fixture.request();
        request.gate.argv = vec!["/bin/sh".into(), "-ec".into(), script.into()];
        fixture.tasks.create(request).await.unwrap();
        fixture
            .finish_chat(TaskStepKind::Plan, Some("Build it."))
            .await;
        fixture
            .finish_chat(TaskStepKind::Implement, Some("Built it."))
            .await;
        let task = fixture.wait_running(TaskStepKind::Verify).await;
        let gate = fixture
            .gates
            .get(
                &task.worktree_project_id,
                task.steps.last().unwrap().gate_id.as_deref().unwrap(),
            )
            .await
            .unwrap();
        let session = fixture.sessions.status(&gate.session_id).await.unwrap();
        let terminals: Value =
            serde_json::from_slice(&fs::read(fixture.root.path().join("terminals.json")).unwrap())
                .unwrap();
        let terminal = &terminals[session.address.as_deref().unwrap()];
        let command: Vec<String> = serde_json::from_value(terminal["argv"].clone()).unwrap();

        let result = std::process::Command::new(&command[0])
            .args(&command[1..])
            .current_dir(terminal["cwd"].as_str().unwrap())
            .output()
            .unwrap();
        fixture
            .finish_gate(result.status.code().unwrap_or(-1))
            .await;

        let error = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.success(), should_pass, "{error}");
        let root = fixture.gate_folder(&task.worktree_project_id);
        if should_pass {
            let snapshot = root.join("products").join(&gate.session_id);
            assert_eq!(
                fs::read_to_string(snapshot.join("dist/file")).unwrap(),
                "built"
            );
            assert_eq!(
                fs::read_to_string(snapshot.join("bin/tool")).unwrap(),
                "tool"
            );
        } else {
            assert!(error.contains("No space left"), "{error}");
        }
        assert!(!root.join("product-builds").join(&gate.session_id).exists());
    }
}

#[tokio::test]
async fn a_missing_declared_product_stops_at_verification() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[(".goblins/rules.json", r#"{"product":["dist"]}"#)],
    );
    fixture.through_implementation().await;

    fixture.finish_gate(0).await;

    let task = fixture.active().await;
    assert_eq!(task.state, TaskState::NeedsAttention);
    assert!(
        task.last_error
            .unwrap()
            .contains("declared product folder dist is missing")
    );
}

#[tokio::test]
async fn a_gate_receipt_preserves_the_product_before_the_live_output_changes() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[
            (".goblins/rules.json", r#"{"product":["dist"]}"#),
            (".gitignore", "/dist/\n"),
        ],
    );
    fixture.start().await;
    fixture
        .gate_producing(|_| {}, &[("dist/result.txt", "verified output")])
        .await;
    let task = fixture.active().await;
    let gate = fixture
        .gates
        .get(&task.worktree_project_id, task.gate_id.as_deref().unwrap())
        .await
        .unwrap();
    let live = task.worktree.unwrap().path.join("dist");
    fs::create_dir_all(&live).unwrap();
    fs::write(live.join("result.txt"), "stale output").unwrap();
    fs::copy(
        live.parent().unwrap().join("README.md"),
        live.join("late-source.md"),
    )
    .unwrap();

    let receipt = serde_json::to_value(&gate).unwrap();
    let snapshot = fixture
        .gate_folder(&task.worktree_project_id)
        .join("products")
        .join(&gate.session_id);

    assert!(
        !fixture
            .gate_folder(&task.worktree_project_id)
            .join("product-builds")
            .join(receipt["session_id"].as_str().unwrap())
            .exists()
    );
    assert_eq!(receipt["product_digest"].as_str().map(str::len), Some(64));
    assert_eq!(
        fs::read_to_string(snapshot.join("dist/result.txt")).unwrap(),
        "verified output"
    );
    assert!(!snapshot.join("dist/late-source.md").exists());
}

#[tokio::test]
async fn a_product_tester_gets_only_the_built_product_and_its_screen_never_the_source() {
    let fixture = Fixture::new().await;
    commit_files(
        &fixture.source,
        &[(".goblins/rules.json", r#"{"product": ["dist"]}"#)],
    );
    fixture
        .tasks
        .create(fixture.product_request(CheckingTier::Deep))
        .await
        .unwrap();
    fixture
        .gate_producing(|_| {}, &[("dist/app", "built")])
        .await;
    fixture
        .finish_chat(TaskStepKind::Review, Some(APPROVED))
        .await;
    let testing = fixture.wait_running(TaskStepKind::ProductTest).await;
    let action = fixture.last_action();
    let scope = |step: usize| BridgeScope {
        chat_id: testing.steps[step].chat_id.clone().unwrap(),
        project_id: testing.worktree_project_id.clone(),
        server_ids: BTreeSet::new(),
        browser_ids: BTreeSet::new(),
        read_only: true,
    };
    let (reviewer, tester) = (scope(3), scope(4));

    let tester_reads = agent_tool(
        &fixture,
        &tester,
        "goblins_file_read",
        json!({"path": "README.md"}),
    )
    .await;
    let tester_lists = agent_tool(&fixture, &tester, "goblins_changes", json!({})).await;
    let reviewer_reads = agent_tool(
        &fixture,
        &reviewer,
        "goblins_file_read",
        json!({"path": "README.md"}),
    )
    .await;
    let tools = agent_tool(&fixture, &tester, "goblins_tools", json!({}))
        .await
        .unwrap();

    assert_eq!(
        (testing.steps[3].kind, testing.steps[4].kind),
        (TaskStepKind::Review, TaskStepKind::ProductTest)
    );
    assert_eq!(
        action["request"]["options"]["sandbox"],
        json!({"mode": "project_readonly", "network": "shared", "product": []})
    );
    assert!(
        action["turn"]["text"]
            .as_str()
            .unwrap()
            .contains("The verified product folders are dist.")
    );
    for refused in [tester_reads, tester_lists] {
        let refusal = refused.unwrap_err().to_string();
        assert!(
            refusal.contains("a product tester uses the product and never the project's source"),
            "{refusal}"
        );
    }
    assert!(reviewer_reads.is_ok(), "{reviewer_reads:?}");
    assert_eq!(tools["product_only"], true);
}

fn took_picture(fixture: &Fixture, task: &TaskRecord, sha256: &str, at: i64) {
    Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "INSERT INTO computer_actions_v1(project_id,operation_id,chat_id,digest,action,state,picture,error,created_at_ms,updated_at_ms)
             VALUES(?1,'screenshot-1',?2,'digest','{}','complete',?3,NULL,?4,?4)",
            params![
                task.worktree_project_id,
                task.steps.last().unwrap().chat_id.as_deref().unwrap(),
                json!({"sha256": sha256, "media_type": "image/png", "width": 8, "height": 8})
                    .to_string(), at
            ],
        )
        .unwrap();
}

#[tokio::test]
async fn a_product_test_rests_on_a_picture_it_took_and_never_on_one_it_did_not() {
    let taken = hex::encode(Sha256::digest(b"the screen after the change"));
    let other = hex::encode(Sha256::digest(b"a picture from elsewhere"));
    for (attached, is_later, is_accepted) in [
        (&taken, true, true),
        (&other, true, false),
        (&taken, false, false),
    ] {
        let fixture = Fixture::new().await;
        fixture.reviewed_at(CheckingTier::Deep).await;
        let testing = fixture.wait_running(TaskStepKind::ProductTest).await;
        if !is_later {
            took_picture(&fixture, &testing, &taken, 0);
        }
        let run = fixture.run_product().await.unwrap();
        if is_later {
            took_picture(&fixture, &testing, &taken, now_ms() + 1);
        }
        let verdict = json!({
            "verdict": "approved",
            "summary": "The screen shows the change.",
            "findings": [],
            "attachments": [
                {"name": "the output", "text": run["output"], "receipt_id": run["receipt_id"]},
                {"name": "the screen", "picture": attached, "receipt_id": run["receipt_id"]}
            ]
        })
        .to_string();

        fixture
            .finish_chat(TaskStepKind::ProductTest, Some(&verdict))
            .await;

        let task = fixture.active().await;
        if is_accepted {
            assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
            let product = named_check(
                &stage_checks(&fixture.checks().await, "product_test", 0),
                "review:product-test",
            );
            assert_eq!(
                product["evidence"]["attachments"],
                json!([
                    {"name": "the output", "sha256": hex::encode(Sha256::digest(b"fixture ok\n"))},
                    {"name": "the screen", "sha256": taken, "is_picture": true}
                ])
            );
        } else {
            let product = named_check(
                &stage_checks(&fixture.checks().await, "product_test", 0),
                "review:product-test",
            );
            assert_eq!(product["result"], "failed", "{product}");
            assert!(product["evidence"]["attachments"].is_null(), "{product}");
            assert!(
                product["evidence"]["findings"][0]
                    .as_str()
                    .unwrap()
                    .contains("attached a picture it did not take of its quest's screen"),
                "{product}"
            );
            assert_eq!(task.state, TaskState::NeedsAttention);
            assert!(
                task.last_error
                    .as_deref()
                    .unwrap()
                    .contains("attached a picture it did not take of its quest's screen"),
                "{:?}",
                task.last_error
            );
        }
    }
}

fn stage_plan(id: &str, stages: &[(&str, &[&str])]) -> PlanSpec {
    PlanSpec {
        id: id.into(),
        title: "Stages".into(),
        max_active: 4,
        nodes: stages
            .iter()
            .map(|(stage, after)| NodeSpec {
                id: (*stage).into(),
                depends_on: after.iter().map(|id| (*id).into()).collect(),
                priority: 0,
                task: json!({"project_id":"source","title":format!("Stage {stage}")}),
                follows: None,
                assignment: None,
            })
            .collect(),
        not_before_ms: None,
        deadline_ms: None,
        repeat: None,
        questions: Vec::new(),
    }
}

impl Fixture {
    async fn stage_queue(&self, plan: PlanSpec) -> PortfolioQueue {
        let queue = PortfolioQueue::open(self.sessions.store.clone())
            .await
            .unwrap();
        queue.submit(plan).await.unwrap();
        queue
    }

    async fn next_stage(&self, queue: &PortfolioQueue) -> (Dispatch, bool) {
        let mut dispatch = queue
            .advance(self.tasks.observer().unwrap())
            .await
            .unwrap()
            .unwrap();
        let started = self
            .tasks
            .start_from_predecessors(queue, &mut dispatch)
            .await
            .unwrap();
        (dispatch, started)
    }

    async fn stage_worktree(&self, dispatch: &Dispatch) -> PathBuf {
        let mut request = self.request();
        request.id = dispatch.task_id.clone();
        if let Some(base) = dispatch.task["base"].as_str() {
            request.base = base.into();
        }
        self.tasks.create(request).await.unwrap();
        for _ in 0..5 {
            self.tick().await;
            if let Some(worktree) = self.tasks.get(&dispatch.task_id).await.unwrap().worktree {
                return worktree.path;
            }
        }
        panic!("the stage never received its worktree");
    }

    async fn verified_stage(&self, dispatch: &Dispatch, files: &[(&str, &str)]) -> PathBuf {
        let worktree = self.stage_worktree(dispatch).await;
        for (name, text) in files {
            fs::write(worktree.join(name), text).unwrap();
        }
        self.verify_stage(&dispatch.task_id, &worktree);
        worktree
    }

    fn verify_stage(&self, task_id: &str, worktree: &Path) {
        let verified = goblins_core::workspace::fingerprint(
            &goblins_core::workspace::Repo::checkout(worktree),
        )
        .unwrap()
        .digest;
        Connection::open(&self.database)
            .unwrap()
            .execute(
                "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','ready','$.record.verified_fingerprint',?2) WHERE id=?1",
                params![task_id, verified],
            )
            .unwrap();
    }
}

fn goblin_git(worktree: &Path, args: &[&str]) {
    let mut all = vec![
        "-c",
        "user.name=Goblin",
        "-c",
        "user.email=goblin@localhost",
    ];
    all.extend_from_slice(args);
    git(worktree, &all);
}

async fn stage_nodes(queue: &PortfolioQueue) -> BTreeMap<String, NodeRecord> {
    queue.list().await.unwrap()[0].runs[0]
        .nodes
        .iter()
        .map(|node| (node.id.clone(), node.clone()))
        .collect()
}

#[tokio::test]
async fn a_dependent_stage_starts_from_the_verified_head_of_the_stage_before_it() {
    let fixture = Fixture::new().await;
    let frozen = git_text(&fixture.source, &["rev-parse", "HEAD"]);
    let queue = fixture
        .stage_queue(stage_plan(
            "chain",
            &[("first", &[]), ("second", &["first"])],
        ))
        .await;
    let (first, started) = fixture.next_stage(&queue).await;
    assert!(started && first.after.is_empty() && first.task.get("base").is_none());
    fixture
        .verified_stage(&first, &[("first.txt", "made by the first stage\n")])
        .await;

    let (second, started) = fixture.next_stage(&queue).await;
    assert!(started);
    assert_eq!(
        second.after,
        [Predecessor {
            stage: "first".into(),
            task_id: first.task_id.clone(),
            verified_head: None,
        }]
    );
    let base = second.task["base"].as_str().unwrap().to_owned();
    assert_ne!(base, frozen);
    assert_eq!(
        git_text(&fixture.source, &["rev-parse", &format!("{base}^")]),
        frozen
    );
    let nodes = stage_nodes(&queue).await;
    assert_eq!(nodes["first"].verified_head.as_deref(), Some(base.as_str()));
    assert_eq!(nodes["second"].base.as_deref(), Some(base.as_str()));

    let worktree = fixture.stage_worktree(&second).await;
    assert_eq!(
        fs::read_to_string(worktree.join("first.txt")).unwrap(),
        "made by the first stage\n"
    );
    assert_eq!(git_text(&worktree, &["rev-parse", "HEAD"]), base);
}

#[tokio::test]
async fn a_stage_after_two_stages_starts_from_a_merge_of_their_verified_heads() {
    let fixture = Fixture::new().await;
    let queue = fixture
        .stage_queue(stage_plan(
            "fan-in",
            &[("left", &[]), ("right", &[]), ("join", &["left", "right"])],
        ))
        .await;
    let (left, _) = fixture.next_stage(&queue).await;
    fixture
        .verified_stage(&left, &[("left.txt", "left\n")])
        .await;
    let (right, _) = fixture.next_stage(&queue).await;
    fixture
        .verified_stage(&right, &[("right.txt", "right\n")])
        .await;

    let (join, started) = fixture.next_stage(&queue).await;
    assert!(started);
    let base = join.task["base"].as_str().unwrap().to_owned();
    let nodes = stage_nodes(&queue).await;
    let heads = [&nodes["left"], &nodes["right"]].map(|node| node.verified_head.clone().unwrap());
    let parents = git_text(
        &fixture.source,
        &["rev-list", "--parents", "-n", "1", &base],
    );
    assert_eq!(parents, format!("{base} {} {}", heads[0], heads[1]));
    assert_eq!(nodes["join"].base.as_deref(), Some(base.as_str()));

    let worktree = fixture.stage_worktree(&join).await;
    assert_eq!(
        fs::read_to_string(worktree.join("left.txt")).unwrap(),
        "left\n"
    );
    assert_eq!(
        fs::read_to_string(worktree.join("right.txt")).unwrap(),
        "right\n"
    );
    assert_eq!(
        fs::read_to_string(worktree.join("README.md")).unwrap(),
        "original\n"
    );
}

#[tokio::test]
async fn a_stage_whose_predecessors_conflict_does_not_start_and_records_why() {
    let fixture = Fixture::new().await;
    let queue = fixture
        .stage_queue(stage_plan(
            "clash",
            &[("left", &[]), ("right", &[]), ("join", &["left", "right"])],
        ))
        .await;
    let (left, _) = fixture.next_stage(&queue).await;
    fixture
        .verified_stage(&left, &[("README.md", "the left stage's words\n")])
        .await;
    let (right, _) = fixture.next_stage(&queue).await;
    fixture
        .verified_stage(&right, &[("README.md", "the right stage's words\n")])
        .await;

    let (join, started) = fixture.next_stage(&queue).await;
    assert!(!started);
    assert!(join.task.get("base").is_none());
    let nodes = stage_nodes(&queue).await;
    let stopped = &nodes["join"];
    assert_eq!(stopped.phase, goblins_core::portfolio_queue::Phase::Stopped);
    assert_eq!(stopped.base, None);
    assert_eq!(
        stopped.reason.as_deref(),
        Some(
            "the verified heads of stages left and right conflict in README.md, so this stage does not start; it never falls back to the frozen base"
        )
    );
    assert!(nodes["left"].verified_head.is_some() && nodes["right"].verified_head.is_some());
    assert!(fixture.tasks.get(&join.task_id).await.is_err());
    let recorded: String = Connection::open(&fixture.database)
        .unwrap()
        .query_row(
            "SELECT reason FROM portfolio_stalls_v1 WHERE node_id='join'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(recorded.contains("conflict in README.md"));
    assert!(
        queue
            .advance(fixture.tasks.observer().unwrap())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_verified_head_holds_exactly_the_fingerprinted_files() {
    let fixture = Fixture::new().await;
    let queue = fixture
        .stage_queue(stage_plan(
            "exact",
            &[("first", &[]), ("second", &["first"])],
        ))
        .await;
    let (first, _) = fixture.next_stage(&queue).await;
    let worktree = fixture.stage_worktree(&first).await;
    fs::write(worktree.join("hidden.txt"), "committed\n").unwrap();
    fs::write(worktree.join("forced.log"), "forced in\n").unwrap();
    goblin_git(&worktree, &["add", "hidden.txt"]);
    fs::write(worktree.join(".gitignore"), "hidden.txt\n*.log\n").unwrap();
    goblin_git(&worktree, &["add", ".gitignore"]);
    goblin_git(&worktree, &["add", "--force", "forced.log"]);
    goblin_git(&worktree, &["commit", "-q", "-m", "goblin commit"]);
    goblin_git(&worktree, &["rm", "-q", "--cached", "hidden.txt"]);
    fs::write(
        worktree.join("hidden.txt"),
        "changed after it left the index\n",
    )
    .unwrap();
    fs::write(worktree.join("other.log"), "ignored and untracked\n").unwrap();
    fixture.verify_stage(&first.task_id, &worktree);

    let (second, started) = fixture.next_stage(&queue).await;
    assert!(started);
    let base = second.task["base"].as_str().unwrap().to_owned();
    let files = git_text(&fixture.source, &["ls-tree", "-r", "--name-only", &base]);
    let files: Vec<&str> = files.lines().collect();
    assert!(files.contains(&"forced.log") && files.contains(&".gitignore"));
    assert!(!files.contains(&"hidden.txt") && !files.contains(&"other.log"));
    assert_eq!(
        git_text(&fixture.source, &["show", &format!("{base}:forced.log")]),
        "forced in"
    );
}

#[tokio::test]
async fn a_stage_does_not_start_from_a_worktree_changed_after_its_verification() {
    let fixture = Fixture::new().await;
    let queue = fixture
        .stage_queue(stage_plan(
            "stale",
            &[("first", &[]), ("second", &["first"])],
        ))
        .await;
    let (first, _) = fixture.next_stage(&queue).await;
    let worktree = fixture
        .verified_stage(&first, &[("first.txt", "verified\n")])
        .await;
    fs::write(worktree.join("first.txt"), "changed after verification\n").unwrap();

    let (second, started) = fixture.next_stage(&queue).await;
    assert!(!started);
    assert!(second.task.get("base").is_none());
    let nodes = stage_nodes(&queue).await;
    assert_eq!(
        nodes["second"].phase,
        goblins_core::portfolio_queue::Phase::Stopped
    );
    assert_eq!(nodes["second"].base, None);
    assert_eq!(
        nodes["second"].reason.as_deref(),
        Some(
            "stage first has no verified head to start from: its worktree no longer holds the content its verification passed on; this stage does not start from the frozen base instead"
        )
    );
    assert!(fixture.tasks.get(&second.task_id).await.is_err());
}

#[tokio::test]
async fn a_goblin_merge_that_keeps_only_its_side_does_not_drop_the_other_stage() {
    let fixture = Fixture::new().await;
    let queue = fixture
        .stage_queue(stage_plan(
            "ours",
            &[("left", &[]), ("right", &[]), ("join", &["left", "right"])],
        ))
        .await;
    let (left, _) = fixture.next_stage(&queue).await;
    let left_tree = fixture.stage_worktree(&left).await;
    fs::write(left_tree.join("left.txt"), "left\n").unwrap();
    goblin_git(&left_tree, &["add", "left.txt"]);
    goblin_git(&left_tree, &["commit", "-q", "-m", "left work"]);
    fixture.verify_stage(&left.task_id, &left_tree);
    let left_head = git_text(&left_tree, &["rev-parse", "HEAD"]);

    let (right, _) = fixture.next_stage(&queue).await;
    let right_tree = fixture.stage_worktree(&right).await;
    fs::write(right_tree.join("right.txt"), "right\n").unwrap();
    goblin_git(&right_tree, &["add", "right.txt"]);
    goblin_git(&right_tree, &["commit", "-q", "-m", "right work"]);
    goblin_git(
        &right_tree,
        &[
            "merge",
            "-q",
            "-s",
            "ours",
            "-m",
            "keep only mine",
            &left_head,
        ],
    );
    assert!(!right_tree.join("left.txt").exists());
    fixture.verify_stage(&right.task_id, &right_tree);

    let (join, started) = fixture.next_stage(&queue).await;
    assert!(started);
    let worktree = fixture.stage_worktree(&join).await;
    assert_eq!(
        fs::read_to_string(worktree.join("left.txt")).unwrap(),
        "left\n"
    );
    assert_eq!(
        fs::read_to_string(worktree.join("right.txt")).unwrap(),
        "right\n"
    );
}

#[tokio::test]
async fn a_reclaimed_stage_refuses_when_its_predecessor_changed_since_its_start() {
    let fixture = Fixture::new().await;
    let queue = fixture
        .stage_queue(stage_plan(
            "reclaim",
            &[("first", &[]), ("second", &["first"])],
        ))
        .await;
    let (first, _) = fixture.next_stage(&queue).await;
    let worktree = fixture
        .verified_stage(&first, &[("first.txt", "verified\n")])
        .await;
    let (second, started) = fixture.next_stage(&queue).await;
    assert!(started);
    let base = second.task["base"].as_str().unwrap().to_owned();

    let (again, started) = fixture.next_stage(&queue).await;
    assert!(started);
    assert_eq!(again.task_id, second.task_id);
    assert_eq!(again.base.as_deref(), Some(base.as_str()));
    assert_eq!(again.after[0].verified_head.as_deref(), Some(base.as_str()));
    assert_eq!(again.task["base"].as_str(), Some(base.as_str()));

    fs::write(worktree.join("first.txt"), "verified again, differently\n").unwrap();
    fixture.verify_stage(&first.task_id, &worktree);
    let (changed, started) = fixture.next_stage(&queue).await;
    assert!(!started);
    assert_eq!(changed.task_id, second.task_id);
    let nodes = stage_nodes(&queue).await;
    assert_eq!(
        nodes["second"].phase,
        goblins_core::portfolio_queue::Phase::Stopped
    );
    assert_eq!(
        nodes["second"].reason.as_deref(),
        Some(
            "the verified head of stage first changed after this stage's start was recorded, so this stage does not start from either head"
        )
    );
    assert_ne!(nodes["first"].verified_head.as_deref(), Some(base.as_str()));
    assert!(fixture.tasks.get(&second.task_id).await.is_err());
}
