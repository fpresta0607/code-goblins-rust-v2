use goblins_core::{
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    environment::EnvironmentService,
    gates::{GateService, RunGate},
    harness::{ChatCreateRequest, ChatService, HarnessKind},
    integrations::IntegrationService,
    mcp::McpService,
    portfolio::{CeoBinding, Portfolio},
    projects::{ProjectService, RegisterProject},
    resources::{ResourcePolicy, ResourceRequest},
    secrets::{Keyring, SecretStore, SecretValue, StoreChoice},
    session::SessionService,
    tasks::{CreateTask, RepairBudget, TaskRecord, TaskService},
};
use rusqlite::Connection;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};
use tempfile::TempDir;

pub fn git(path: &Path, args: &[&str]) -> String {
    show(path, args).trim().to_owned()
}

pub fn show(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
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
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

pub fn commit(path: &Path, files: &[(&str, &str)]) -> String {
    for (name, text) in files {
        let file = path.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
        git(path, &["add", "--", name]);
    }
    git(path, &["commit", "-qm", "fixture files"]);
    git(path, &["rev-parse", "HEAD"])
}

fn repository(path: &Path, files: &[(&str, &str)]) -> String {
    fs::create_dir(path).unwrap();
    git(path, &["init", "--quiet", "-b", "main"]);
    commit(path, files)
}

fn resources() -> ResourceRequest {
    ResourceRequest {
        memory_bytes: 1024 * 1024,
        disk_bytes: 0,
        ..Default::default()
    }
}

pub struct StageFixture {
    pub root: TempDir,
    pub source: PathBuf,
    pub other: PathBuf,
    pub database: PathBuf,
    pub projects: Arc<ProjectService>,
    pub environment: Arc<EnvironmentService>,
    pub chats: Arc<ChatService>,
    pub bridge: Arc<BridgeService>,
    pub tasks: Arc<TaskService>,
}

impl StageFixture {
    pub async fn new(source_files: &[(&str, &str)], other_files: &[(&str, &str)]) -> Self {
        Self::with_keyring(source_files, other_files, None).await
    }

    pub async fn with_keyring(
        source_files: &[(&str, &str)],
        other_files: &[(&str, &str)],
        keyring: Option<Arc<dyn Keyring>>,
    ) -> Self {
        Self::build(source_files, other_files, keyring, true).await
    }

    pub async fn detached(source_files: &[(&str, &str)], other_files: &[(&str, &str)]) -> Self {
        Self::build(source_files, other_files, None, false).await
    }

    async fn build(
        source_files: &[(&str, &str)],
        other_files: &[(&str, &str)],
        keyring: Option<Arc<dyn Keyring>>,
        is_attached: bool,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let other = root.path().join("other");
        repository(&source, source_files);
        repository(&other, other_files);
        let state_dir = root.path().join("state");
        let sessions = SessionService::open(
            &state_dir,
            Path::new("/bin/true"),
            "context-test",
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
        for (id, path) in [("source", &source), ("other", &other)] {
            projects
                .register(RegisterProject {
                    id: id.into(),
                    name: id.into(),
                    cwd: path.clone(),
                })
                .await
                .unwrap();
        }
        let catalog = IntegrationService::open(sessions.store.clone())
            .await
            .unwrap();
        let mcp = McpService::open(sessions.store.clone(), catalog, projects.clone())
            .await
            .unwrap();
        let bridge = BridgeService::open(
            sessions.store.clone(),
            projects.clone(),
            mcp,
            &state_dir,
            "http://127.0.0.1:43219".into(),
        )
        .await
        .unwrap();
        let chats = ChatService::open(
            sessions.clone(),
            "/bin/true".into(),
            goblins_core::harness::Sandbox::start(
                Path::new("bwrap"),
                root.path().join("owner-home"),
            )
            .await,
        )
        .await
        .unwrap();
        let environment = EnvironmentService::open(
            sessions.store.clone(),
            Arc::new(SecretStore::new(match keyring {
                Some(keyring) => StoreChoice::Supplied(keyring),
                None => StoreChoice::File {
                    directory: root.path().join("secrets"),
                },
            })),
            projects.clone(),
            &state_dir,
        )
        .await
        .unwrap();
        if is_attached {
            chats.attach_environment(environment.clone()).unwrap();
        }
        let gates = GateService::open(sessions.clone(), projects.clone(), chats.clone())
            .await
            .unwrap();
        let tasks = TaskService::open(
            sessions,
            chats.clone(),
            gates,
            projects.clone(),
            bridge.clone(),
        )
        .await
        .unwrap();
        Self {
            database: state_dir.join("state.sqlite3"),
            root,
            source,
            other,
            projects,
            environment,
            chats,
            bridge,
            tasks,
        }
    }

    pub async fn hold_key(&self) -> String {
        let key = format!(
            "gbkey{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        self.environment
            .save_key("openrouter", &SecretValue::new(key.clone()).unwrap())
            .await
            .unwrap();
        key
    }

    pub async fn session(&self, chat_id: &str, project_id: &str) -> BridgeScope {
        let mut chat = self.request(chat_id, "Session", "Talk.").worker;
        chat.id = chat_id.into();
        chat.cwd = self.projects.get(project_id).await.unwrap().cwd;
        self.chats.create(chat).await.unwrap();
        self.chat_scope(chat_id, project_id)
    }

    pub async fn ceo(&self) -> BridgeScope {
        let scope = self.session("ceo", "source").await;
        Portfolio::open(self.projects.store.clone())
            .await
            .unwrap()
            .bind(CeoBinding {
                project_id: "source".into(),
                chat_id: "ceo".into(),
            })
            .await
            .unwrap();
        scope
    }

    pub fn request(&self, id: &str, title: &str, instruction: &str) -> CreateTask {
        let profile = ChatCreateRequest {
            id: format!("{id}-worker"),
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
        reviewer.id = format!("{id}-reviewer");
        reviewer.model = Some("fixture-reviewer".into());
        CreateTask {
            stage: None,
            id: id.into(),
            project_id: "source".into(),
            title: title.into(),
            instruction: instruction.into(),
            base: "HEAD".into(),
            worker: profile,
            reviewer,
            implementer: None,
            repairer: None,
            adversary: None,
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

    pub async fn planning(&self, id: &str, title: &str, instruction: &str) -> TaskRecord {
        self.tasks
            .create(self.request(id, title, instruction))
            .await
            .unwrap();
        self.tasks.tick().await.unwrap();
        self.tasks.finish_context_builds().await.unwrap();
        let task = self.tasks.get(id).await.unwrap();
        assert_eq!(task.steps.len(), 1, "{:?}", task.last_error);
        let stage: ChatCreateRequest =
            serde_json::from_value(self.stored(id)["actions"][0]["request"].clone()).unwrap();
        self.chats.create(stage).await.unwrap();
        task
    }

    pub fn stored(&self, id: &str) -> Value {
        let text: String = Connection::open(&self.database)
            .unwrap()
            .query_row(
                "SELECT stored FROM autonomous_tasks_v1 WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        serde_json::from_str(&text).unwrap()
    }

    pub fn prompt(&self, id: &str, stage: usize) -> String {
        self.stored(id)["actions"][stage]["turn"]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    pub fn stage_scope(&self, task: &TaskRecord) -> BridgeScope {
        BridgeScope {
            chat_id: task.steps[0].chat_id.clone().unwrap(),
            project_id: task.worktree_project_id.clone(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only: false,
        }
    }

    pub fn chat_scope(&self, chat_id: &str, project_id: &str) -> BridgeScope {
        BridgeScope {
            chat_id: chat_id.into(),
            project_id: project_id.into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only: false,
        }
    }

    pub async fn tool(
        &self,
        scope: &BridgeScope,
        name: &str,
        arguments: Value,
    ) -> anyhow::Result<Value> {
        self.bridge
            .call(
                scope,
                AgentToolCall {
                    name: name.into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
    }
}
