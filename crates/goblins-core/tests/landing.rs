#![cfg(unix)]
#![recursion_limit = "256"]

mod support;

use goblins_core::{
    away::{Away, Requester},
    backup,
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    checking::{CheckingTier, TierRequest},
    controller::write_json,
    gates::{GateService, MergeRequest, RunGate},
    harness::{ChatCreateRequest, ChatService, HarnessKind},
    integrations::IntegrationService,
    mcp::McpService,
    portfolio::{CeoBinding, Portfolio},
    projects::{ProjectService, RegisterProject},
    resources::{ResourcePolicy, ResourceRequest},
    rules::critical_merge_digest,
    session::SessionService,
    tasks::{
        CleanupState, CreateTask, Entry, EntryState, LandRequest, Lander, RepairBudget, TaskRecord,
        TaskService, TaskState, TaskStepKind,
    },
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, OnceLock},
};
use tempfile::TempDir;

const URL: &str = "https://example.invalid/acme/project/pull/1";
const PLANNED: &str = "Write the notes.\n\nAcceptance checks:\n- notes.txt holds the line\n- nothing else changes\n- the checks pass\n";
const APPROVED: &str = r#"{"verdict":"approved","summary":"The notes say what was asked.","findings":[],"acceptance":[{"check":"notes.txt holds the line","met":true,"evidence":"notes.txt reads the line"},{"check":"nothing else changes","met":true,"evidence":"the diff holds only notes.txt"},{"check":"the checks pass","met":true,"evidence":"the gate receipt passed"}]}"#;
const EVIDENCE: &str = "Acceptance checks, project checks and the independent review passed.";
const PRODUCT_TESTED: &str = r#"{"verdict":"approved","summary":"I read the notes as a user would.","findings":[],"attachments":[{"name":"notes","text":"the line\n"}]}"#;
const PASSED_STAGE: &str = r#"{"verdict":"approved","summary":"Nothing found.","findings":[]}"#;

const HERDR: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['GOBLINS_LANDING_ROOT'])
path=root/'terminals.json'
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def terms(): return json.loads(path.read_text()) if path.exists() else {}
for line in sys.stdin:
 r=json.loads(line); m=r['method']; p=r.get('params',{})
 if m=='hello': result={'generation':1,'version':'0.1.23','core':{'id':'landing-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
 elif m=='terminal.run':
  t=terms(); a='t'+str(len(t)+1); result={'address':a,'name':p['name'],'state':'live','labels':p['labels'],'argv':p['argv'],'cwd':p['cwd'],'pid':1234,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}; t[a]=result; path.write_text(json.dumps(t))
 elif m=='terminal.get': result=terms()[p['terminal']]
 elif m=='terminal.list': result={'terminals':[t for t in terms().values() if all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
 elif m=='terminal.kill':
  t=terms(); result=t[p['terminal']]; result.update(state='finished',pid=None,exit_code=None,reason='killed'); path.write_text(json.dumps(t))
 elif m=='terminal.read': result={'text':'fixture check','complete':True,'how':'history'}
 else: result={}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;

const GH: &str = r#"#!/usr/bin/python3
import json,os,subprocess,sys
from pathlib import Path
root=Path(os.environ['GOBLINS_LANDING_ROOT'])
state_file=root/'github.json'
state=json.loads(state_file.read_text())
prs=state.setdefault('prs',{})
args=sys.argv[1:]
call={'argv':args,'cwd':os.getcwd()}
if '--body-file' in args: call['body']=Path(args[args.index('--body-file')+1]).read_text()
with (root/'gh-calls.jsonl').open('a') as f: f.write(json.dumps(call)+'\n')
def option(name): return args[args.index(name)+1]
def save(): state_file.write_text(json.dumps(state))
def fail(message):
 print(message,file=sys.stderr)
 sys.exit(1)
def git(*command): return subprocess.check_output(['/usr/bin/git',*command],text=True).strip()
def find(target):
 pr=next((pr for pr in prs.values() if target in [pr['branch'],pr['url']]),None)
 if pr is not None and pr['state']=='OPEN':
  pushed=git('ls-remote',pr['origin'],'refs/heads/'+pr['branch']).split()
  if pushed: pr['headRefOid']=pushed[0]
 return pr
if args[:2]==['pr','view']:
 pr=find(args[2])
 if pr is None: fail('fixture: no pull request')
 save()
 if pr['branch'] in state.get('failing_views',[]): fail('fixture: the host\u202e did not\u2028answer\x1b')
 print(json.dumps({key:pr.get(key) for key in option('--json').split(',')}))
elif args[:2]==['pr','create']:
 branch=option('--head')
 if find(branch) is not None: fail('fixture: duplicate PR creation')
 if branch in state.get('failing_creates',[]): fail('fixture: the host did not answer')
 remote=git('ls-remote','--exit-code','origin','refs/heads/'+branch).split()[0]
 pr={'url':'https://example.invalid/acme/project/pull/'+str(len(prs)+1),'branch':branch,'headRefOid':remote,'state':'OPEN','isDraft':'--draft' in args,'autoMergeRequest':None,'title':option('--title'),'origin':git('remote','get-url','origin')}
 prs[branch]=pr
 save()
 print(pr['url'])
elif args[:2]==['pr','ready']:
 find(args[2])['isDraft']=False
 save()
elif args[:2]==['pr','merge']:
 pr=find(args[2])
 if pr is None or args[2]!=pr['url']: fail('fixture: wrong merge target')
 if '--auto' in args or '--admin' in args: fail('fixture: unsafe merge flag')
 if '--squash' not in args: fail('fixture: expected squash policy')
 if option('--match-head-commit')!=pr['headRefOid']: fail('fixture: changed HEAD')
 if pr['state']!='OPEN': fail('fixture: the pull request is not open')
 if pr['branch'] in state.get('queued_branches',[]):
  save()
  sys.exit(0)
 origin=['--git-dir',pr['origin']]
 merged=subprocess.run(['/usr/bin/git',*origin,'merge-tree','--write-tree','refs/heads/main',pr['headRefOid']],capture_output=True,text=True)
 if merged.returncode!=0: fail('fixture: the pull request does not merge cleanly')
 identity={**os.environ,'GIT_AUTHOR_NAME':'Host','GIT_AUTHOR_EMAIL':'host@example.invalid','GIT_COMMITTER_NAME':'Host','GIT_COMMITTER_EMAIL':'host@example.invalid'}
 if state.get('advance_before_merge'):
  other=subprocess.check_output(['/usr/bin/git',*origin,'commit-tree','refs/heads/main^{tree}','-p','refs/heads/main','-m','Someone else merged'],text=True,env=identity).strip()
  git(*origin,'update-ref','refs/heads/main',other)
  merged=subprocess.run(['/usr/bin/git',*origin,'merge-tree','--write-tree','refs/heads/main',pr['headRefOid']],capture_output=True,text=True)
 subject=next((arg.split('=',1)[1] for arg in args if arg.startswith('--subject=')),pr['title'])
 message=subject+('\n\n'+call['body'] if 'body' in call else '')
 squash=subprocess.check_output(['/usr/bin/git',*origin,'commit-tree',merged.stdout.split()[0],'-p','refs/heads/main','-m',message],text=True,env=identity).strip()
 git(*origin,'update-ref','refs/heads/main',squash)
 pr['state']='MERGED'
 pr['mergeCommit']={'oid':squash}
 save()
 if state.get('lose_merge_reply'): fail('fixture: reply lost after merge')
else: fail('fixture: unexpected gh command')
"#;

fn executables() -> &'static Path {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    DIRECTORY
        .get_or_init(|| {
            let directory = tempfile::tempdir().unwrap();
            for (name, source) in [("gh", GH), ("hc", HERDR)] {
                let path = directory.path().join(name);
                support::write_executable(&path, source, "500");
            }
            directory
        })
        .path()
}

fn isolated_case(name: &str) {
    if std::env::var("GOBLINS_LANDING_CHILD").as_deref() == Ok(name) {
        let root = PathBuf::from(std::env::var_os("GOBLINS_LANDING_ROOT").unwrap());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(run_case(name, root));
        return;
    }
    let bin = executables();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir(&home).unwrap();
    let path = std::env::join_paths([bin, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .current_dir(root.path())
        .env_clear()
        .env("PATH", path)
        .env("HOME", &home)
        .env("GOBLINS_LANDING_CHILD", name)
        .env("GOBLINS_LANDING_ROOT", root.path())
        .env("GOBLINS_LANDING_BIN", bin)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "isolated landing case {name} failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "the isolated test filter must execute exactly its requested case"
    );
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "fixture Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn resources() -> ResourceRequest {
    ResourceRequest {
        memory_bytes: 1024 * 1024,
        disk_bytes: 0,
        ..Default::default()
    }
}

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    goblin_commit: Option<(&'static str, &'static str)>,
    floor: Option<CheckingTier>,
    parent: Option<String>,
    gate: Vec<String>,
    projects: Arc<ProjectService>,
    sessions: Arc<SessionService>,
    chats: Arc<ChatService>,
    gates: Arc<GateService>,
    bridge: Arc<BridgeService>,
    tasks: Arc<TaskService>,
}

fn repository(source: &Path, remote: &Path) {
    fs::create_dir(source).unwrap();
    fs::create_dir(remote).unwrap();
    git(
        remote,
        &["init", "--quiet", "--bare", "--initial-branch", "main"],
    );
    git(source, &["init", "--quiet", "--initial-branch", "main"]);
    for (key, value) in [
        ("user.name", "Fixture"),
        ("user.email", "fixture@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        git(source, &["config", key, value]);
    }
    fs::write(source.join("README.md"), "original\n").unwrap();
    git(source, &["add", "README.md"]);
    git(source, &["commit", "--quiet", "-m", "fixture"]);
    git(
        source,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(source, &["push", "--quiet", "origin", "main"]);
    git(
        source,
        &["branch", "--quiet", "--set-upstream-to", "origin/main"],
    );
}

impl Fixture {
    async fn new(root: PathBuf) -> Self {
        let source = root.join("source");
        repository(&source, &root.join("origin.git"));
        fs::write(root.join("github.json"), "{}").unwrap();
        let hc = PathBuf::from(std::env::var_os("GOBLINS_LANDING_BIN").unwrap()).join("hc");
        Self::open(root, source, &hc).await
    }

    async fn open(root: PathBuf, source: PathBuf, hc: &Path) -> Self {
        let state_dir = root.join("state");
        let sessions = SessionService::open(
            &state_dir,
            hc,
            "landing-test",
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
        if projects.get("source").await.is_err() {
            projects
                .register(RegisterProject {
                    id: "source".into(),
                    name: "Source".into(),
                    cwd: source.clone(),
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
            goblins_core::harness::Sandbox::start(Path::new("bwrap"), root.join("owner-home"))
                .await,
        )
        .await
        .unwrap();
        let environment = goblins_core::environment::EnvironmentService::open(
            sessions.store.clone(),
            Arc::new(goblins_core::secrets::SecretStore::new(
                goblins_core::secrets::StoreChoice::File {
                    directory: root.join("secrets"),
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
            goblin_commit: None,
            floor: None,
            parent: None,
            gate: vec!["/bin/true".into()],
            projects,
            sessions,
            chats,
            gates,
            bridge,
            tasks,
        }
    }

    async fn add_project(&self, id: &str) -> PathBuf {
        let source = self.root.join(id);
        repository(&source, &self.root.join(format!("{id}-origin.git")));
        self.projects
            .register(RegisterProject {
                id: id.into(),
                name: id.into(),
                cwd: source.clone(),
            })
            .await
            .unwrap();
        source
    }

    async fn reopened(self) -> Self {
        let hc = PathBuf::from(std::env::var_os("GOBLINS_LANDING_BIN").unwrap()).join("hc");
        let (root, source) = (self.root.clone(), self.source.clone());
        drop(self);
        Self::open(root, source, &hc).await
    }

    fn task_branch(&self) -> String {
        format!(
            "goblins/{:08x}/task",
            self.sessions.installation_id().as_fields().0
        )
    }

    fn database(&self) -> Connection {
        Connection::open(self.root.join("state/state.sqlite3")).unwrap()
    }

    fn profile(&self, id: &str) -> ChatCreateRequest {
        self.profile_in(id, &self.source)
    }

    fn profile_in(&self, id: &str, source: &Path) -> ChatCreateRequest {
        ChatCreateRequest {
            id: id.into(),
            title: None,
            kind: HarnessKind::Codex,
            executable: "/bin/true".into(),
            cwd: source.to_path_buf(),
            model: None,
            resources: resources(),
            priority: 0,
            environment: Default::default(),
            options: Default::default(),
        }
    }

    async fn tick(&self) {
        self.sessions.tick().await.unwrap();
        self.chats.tick().await.unwrap();
        self.gates.tick().await.unwrap();
        self.tasks.tick().await.unwrap();
        self.tasks.finish_context_builds().await.unwrap();
        self.tasks.tick_landing().await.unwrap();
    }

    async fn task(&self) -> TaskRecord {
        self.tasks.get("task").await.unwrap()
    }

    fn terminals(&self) -> Value {
        serde_json::from_slice(
            &fs::read(self.root.join("terminals.json")).unwrap_or_else(|_| b"{}".to_vec()),
        )
        .unwrap()
    }

    fn finish_live_terminals(&self) {
        let mut terminals = self.terminals();
        for terminal in terminals.as_object_mut().unwrap().values_mut() {
            if terminal["state"] == "live" {
                terminal["state"] = json!("finished");
                terminal["exit_code"] = json!(0);
                terminal["pid"] = Value::Null;
                terminal["reason"] = json!("exit");
            }
        }
        fs::write(
            self.root.join("terminals.json"),
            serde_json::to_vec(&terminals).unwrap(),
        )
        .unwrap();
    }

    async fn running(&self, task_id: &str, kind: TaskStepKind) -> TaskRecord {
        for _ in 0..20 {
            self.tick().await;
            let task = self.tasks.get(task_id).await.unwrap();
            assert!(
                !matches!(task.state, TaskState::NeedsAttention | TaskState::Uncertain),
                "{:?}: {:?}",
                task.state,
                task.last_error
            );
            if task.steps.last().is_some_and(|step| step.kind == kind)
                && self
                    .terminals()
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|terminal| terminal["state"] == "live")
            {
                return task;
            }
        }
        panic!("the task never ran its {kind:?} stage");
    }

    async fn finish_chat(&self, task_id: &str, kind: TaskStepKind, message: &str) {
        let task = self.running(task_id, kind).await;
        let step = task.steps.last().unwrap();
        let (chat_id, turn_id) = (
            step.chat_id.as_ref().unwrap(),
            step.turn_id.as_ref().unwrap(),
        );
        let raw: String = self
            .database()
            .query_row(
                "SELECT stored FROM harness_turns WHERE chat_id=?1 AND id=?2",
                params![chat_id, turn_id],
                |row| row.get(0),
            )
            .unwrap();
        let stored: Value = serde_json::from_str(&raw).unwrap();
        let directory = PathBuf::from(stored["directory"].as_str().unwrap());
        write_json(&directory.join("result.json"),&json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":format!("provider-{chat_id}"),"exit_code":0,"error":null})).unwrap();
        let event = json!({"seq":1,"turn_id":turn_id,"kind":"message","text":message,"data":{},"created_at_ms":0});
        let journal = directory.join("events.jsonl");
        fs::write(&journal, format!("{event}\n")).unwrap();
        fs::set_permissions(journal, fs::Permissions::from_mode(0o600)).unwrap();
        self.finish_live_terminals();
        self.tick().await;
    }

    async fn finish_gate(&self, task_id: &str) {
        let task = self.running(task_id, TaskStepKind::Verify).await;
        let gate = self
            .gates
            .get(
                &task.worktree_project_id,
                task.steps.last().unwrap().gate_id.as_deref().unwrap(),
            )
            .await
            .unwrap();
        let dist = self
            .root
            .join("state/gates")
            .join(&task.worktree_project_id)
            .join("product-builds")
            .join(gate.session_id)
            .join("dist");
        if dist.is_dir() {
            support::write_executable(
                &dist.join("check"),
                "#!/bin/sh\nprintf 'the line\\n'\n",
                "755",
            );
        }
        self.finish_live_terminals();
        self.tick().await;
    }

    async fn ready(&self, plan: &str) -> TaskRecord {
        let source = self.source.clone();
        self.ready_task("task", "source", &source, plan).await
    }

    async fn ready_task(
        &self,
        task_id: &str,
        project_id: &str,
        source: &Path,
        plan: &str,
    ) -> TaskRecord {
        self.ready_writing(
            task_id,
            project_id,
            source,
            plan,
            &[("notes.txt", "the line\n")],
        )
        .await
    }

    async fn ready_writing(
        &self,
        task_id: &str,
        project_id: &str,
        source: &Path,
        plan: &str,
        files: &[(&str, &str)],
    ) -> TaskRecord {
        self.tasks
            .create(CreateTask {
                id: task_id.into(),
                project_id: project_id.into(),
                title: "Write the notes".into(),
                instruction: "Write the notes file with one line.".into(),
                base: "HEAD".into(),
                worker: ChatCreateRequest {
                    model: Some("worker-model".into()),
                    ..self.profile_in(&format!("{task_id}-worker"), source)
                },
                reviewer: ChatCreateRequest {
                    model: Some("review-model".into()),
                    options: goblins_core::harness::HarnessOptions {
                        mcp_bridge: Some(goblins_core::harness::McpBridgeConfig {
                            command: "/bin/true".into(),
                            args: Vec::new(),
                        }),
                        ..Default::default()
                    },
                    ..self.profile_in(&format!("{task_id}-review"), source)
                },
                implementer: None,
                repairer: None,
                adversary: Some(ChatCreateRequest {
                    model: Some("adversary-model".into()),
                    ..self.profile_in(&format!("{task_id}-adversary"), source)
                }),
                adversary_unresolved: None,
                skills: Vec::new(),
                routing: Default::default(),
                gate: RunGate {
                    id: "verify-template".into(),
                    argv: self.gate.clone(),
                    resources: resources(),
                    priority: 0,
                    environment_digest: "landing-v1".into(),
                },
                repair_budget: RepairBudget::default(),
                tiering: TierRequest {
                    floor: self.floor,
                    parent: self.parent.clone(),
                    ..Default::default()
                },
            })
            .await
            .unwrap();
        self.finish_chat(task_id, TaskStepKind::Plan, plan).await;
        let implementing = self.running(task_id, TaskStepKind::Implement).await;
        let worktree = implementing.worktree.unwrap().path;
        for (name, text) in files {
            let path = worktree.join(name);
            if text.is_empty() {
                fs::remove_file(&path).unwrap();
                continue;
            }
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            if name.starts_with(".githooks/") {
                support::write_executable(&path, text, "755");
            } else {
                fs::write(&path, text).unwrap();
            }
        }
        if let Some((name, message)) = self.goblin_commit {
            fs::write(worktree.join(name), "the goblin's own commit\n").unwrap();
            git(&worktree, &["add", name]);
            git(&worktree, &["commit", "--quiet", "-m", message]);
        }
        self.finish_chat(task_id, TaskStepKind::Implement, "Wrote the notes.")
            .await;
        self.finish_gate(task_id).await;
        self.finish_chat(task_id, TaskStepKind::Review, APPROVED)
            .await;
        for _ in 0..3 {
            let task = self.tasks.get(task_id).await.unwrap();
            if task.state == TaskState::Ready {
                break;
            }
            let kind = task.steps.last().unwrap().kind;
            let verdict = if kind == TaskStepKind::ProductTest {
                let testing = self.running(task_id, kind).await;
                let run = self
                    .bridge
                    .call(
                        &BridgeScope {
                            chat_id: testing.steps.last().unwrap().chat_id.clone().unwrap(),
                            project_id: testing.worktree_project_id,
                            server_ids: BTreeSet::new(),
                            browser_ids: BTreeSet::new(),
                            read_only: true,
                        },
                        AgentToolCall {
                            name: "goblins_product".into(),
                            arguments: json!({"path":"dist/check","args":[]})
                                .as_object()
                                .unwrap()
                                .clone(),
                        },
                    )
                    .await
                    .unwrap();
                let mut approval: Value = serde_json::from_str(PRODUCT_TESTED).unwrap();
                approval["attachments"][0]["receipt_id"] = run["receipt_id"].clone();
                approval.to_string()
            } else {
                PASSED_STAGE.to_owned()
            };
            self.finish_chat(task_id, kind, &verdict).await;
        }
        let task = self.tasks.get(task_id).await.unwrap();
        assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
        task
    }

    async fn bind_ceo(&self) -> BridgeScope {
        self.chats.create(self.profile("ceo")).await.unwrap();
        Portfolio::open(self.sessions.store.clone())
            .await
            .unwrap()
            .bind(CeoBinding {
                project_id: "source".into(),
                chat_id: "ceo".into(),
            })
            .await
            .unwrap();
        BridgeScope {
            chat_id: "ceo".into(),
            project_id: "source".into(),
            server_ids: BTreeSet::new(),
            browser_ids: BTreeSet::new(),
            read_only: false,
        }
    }

    async fn ceo_lands(&self, scope: &BridgeScope, id: &str) -> anyhow::Result<Value> {
        self.bridge
            .call(
                scope,
                AgentToolCall {
                    name: "goblins_land".into(),
                    arguments: json!({"id":id,"task_id":"task","evidence":EVIDENCE})
                        .as_object()
                        .unwrap()
                        .clone(),
                },
            )
            .await
    }

    async fn land(&self, task_id: &str, id: &str) -> Entry {
        self.tasks
            .land(
                task_id,
                LandRequest {
                    id: id.into(),
                    evidence: None,
                },
                Lander::Owner,
            )
            .await
            .unwrap()
    }

    async fn ticked_until(&self, id: &str, state: EntryState) -> Entry {
        for _ in 0..12 {
            self.tick().await;
            let entry = self.tasks.landing(id).await.unwrap();
            if entry.state == state {
                return entry;
            }
            self.finish_live_terminals();
        }
        panic!(
            "{id} never reached {state:?}: {:?}",
            self.tasks.landing(id).await
        );
    }

    async fn approve(&self, entry: &Entry) {
        let digest = critical_merge_digest(
            &entry.project_id,
            &entry.task_id,
            entry.gate_id.as_deref().unwrap(),
            entry.head.as_deref().unwrap(),
        );
        self.tasks
            .rule_decisions()
            .record(&entry.project_id, &digest)
            .await
            .unwrap();
    }

    async fn checks(&self) -> Value {
        serde_json::to_value(self.tasks.checks("task").await.unwrap()).unwrap()
    }

    async fn settle(&self, id: &str) -> EntryState {
        for _ in 0..12 {
            self.tick().await;
            self.finish_live_terminals();
            let state = self.tasks.landing(id).await.unwrap().state;
            if !state.is_active() && state != EntryState::Queued {
                return state;
            }
        }
        self.tasks.landing(id).await.unwrap().state
    }

    fn gh_calls(&self, action: &str) -> usize {
        fs::read_to_string(self.root.join("gh-calls.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter(|line| serde_json::from_str::<Value>(line).unwrap()["argv"][1] == action)
            .count()
    }

    fn configure(&self, update: impl FnOnce(&mut Value)) {
        let path = self.root.join("github.json");
        let mut state = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        update(&mut state);
        fs::write(path, serde_json::to_vec(&state).unwrap()).unwrap();
    }

    fn ends(&self) -> Vec<(String, String)> {
        let db = self.database();
        let mut query = db
            .prepare("SELECT entry_id,state FROM merge_train_ends_v1 ORDER BY seq")
            .unwrap();
        query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }
}

async fn run_case(name: &str, root: PathBuf) {
    let fixture = Fixture::new(root).await;
    match name {
        "test_ceo_lands_a_standard_task_without_owner_action" => {
            Box::pin(ceo_lands_a_standard_task_without_owner_action(fixture)).await
        }
        "test_landing_keeps_the_worktree_and_removal_refuses_ignored_files_until_confirmed" => {
            Box::pin(
                landing_keeps_the_worktree_and_removal_refuses_ignored_files_until_confirmed(
                    fixture,
                ),
            )
            .await
        }
        "test_land_refuses_a_task_with_a_required_check_not_run" => {
            Box::pin(land_refuses_a_task_with_a_required_check_not_run(fixture)).await
        }
        "test_land_while_away_records_the_decision" => {
            Box::pin(land_while_away_records_the_decision(fixture)).await
        }
        "test_restart_mid_landing_never_repeats_a_merge" => {
            Box::pin(restart_mid_landing_never_repeats_a_merge(fixture)).await
        }
        "test_the_ceo_never_lands_again_while_a_push_or_merge_may_have_happened" => {
            Box::pin(the_ceo_never_lands_again_while_a_push_or_merge_may_have_happened(fixture))
                .await
        }
        "test_the_ceo_never_lands_again_while_a_push_may_have_happened" => {
            Box::pin(the_ceo_never_lands_again_while_a_push_may_have_happened(
                fixture,
            ))
            .await
        }
        "test_resume_is_refused_unless_the_worktree_holds_exactly_its_commit" => {
            Box::pin(resume_is_refused_unless_the_worktree_holds_exactly_its_commit(fixture)).await
        }
        "test_a_failed_landing_resumes_from_its_committed_head" => {
            Box::pin(a_failed_landing_resumes_from_its_committed_head(fixture)).await
        }
        "test_an_error_before_a_step_acts_is_retried_and_not_a_failure" => {
            Box::pin(an_error_before_a_step_acts_is_retried_and_not_a_failure(
                fixture,
            ))
            .await
        }
        "test_one_projects_stuck_merge_queue_does_not_stop_another_projects_train" => {
            Box::pin(one_projects_stuck_merge_queue_does_not_stop_another_projects_train(fixture))
                .await
        }
        "test_an_entry_past_its_deadline_becomes_uncertain_and_the_owner_can_remove_it" => {
            Box::pin(
                an_entry_past_its_deadline_becomes_uncertain_and_the_owner_can_remove_it(fixture),
            )
            .await
        }
        "test_the_squash_carries_only_the_engines_text_whatever_the_goblin_committed" => {
            Box::pin(
                the_squash_carries_only_the_engines_text_whatever_the_goblin_committed(fixture),
            )
            .await
        }
        "test_two_tasks_ride_one_train_and_the_failing_one_returns_to_its_worker" => {
            Box::pin(two_tasks_ride_one_train_and_the_failing_one_returns_to_its_worker(fixture))
                .await
        }
        "test_a_check_that_fails_only_on_the_combined_tree_returns_the_task_before_any_merge" => {
            Box::pin(
                a_check_that_fails_only_on_the_combined_tree_returns_the_task_before_any_merge(
                    fixture,
                ),
            )
            .await
        }
        "test_second_entry_is_verified_again_after_the_first_merges" => {
            Box::pin(second_entry_is_verified_again_after_the_first_merges(
                fixture,
            ))
            .await
        }
        "test_the_train_update_runs_nothing_a_goblin_left_in_its_worktree" => {
            Box::pin(the_train_update_runs_nothing_a_goblin_left_in_its_worktree(
                fixture,
            ))
            .await
        }
        "test_a_path_the_tip_adds_over_an_ignored_file_stops_the_update_and_keeps_the_file" => {
            Box::pin(
                a_path_the_tip_adds_over_an_ignored_file_stops_the_update_and_keeps_the_file(
                    fixture,
                ),
            )
            .await
        }
        "test_hold_stops_merges_and_release_resumes_in_order" => {
            Box::pin(hold_stops_merges_and_release_resumes_in_order(fixture)).await
        }
        "test_a_critical_head_waits_for_the_owner_and_a_train_update_asks_again" => {
            Box::pin(a_critical_head_waits_for_the_owner_and_a_train_update_asks_again(fixture))
                .await
        }
        "test_the_ceo_never_lands_a_task_that_changed_an_input_of_its_gate" => {
            Box::pin(the_ceo_never_lands_a_task_that_changed_an_input_of_its_gate(fixture)).await
        }
        "test_a_git_failure_that_is_not_a_conflict_is_the_owners_and_returns_nothing" => {
            Box::pin(
                a_git_failure_that_is_not_a_conflict_is_the_owners_and_returns_nothing(fixture),
            )
            .await
        }
        "test_a_conflict_over_a_name_with_hidden_characters_reaches_every_reader_clean" => {
            Box::pin(
                a_conflict_over_a_name_with_hidden_characters_reaches_every_reader_clean(fixture),
            )
            .await
        }
        "test_a_merge_onto_a_tip_that_moved_after_verification_is_reported" => {
            Box::pin(a_merge_onto_a_tip_that_moved_after_verification_is_reported(fixture)).await
        }
        "test_a_tip_adding_thousands_of_files_and_paths_under_a_file_merges_or_stops_cleanly" => {
            Box::pin(
                a_tip_adding_thousands_of_files_and_paths_under_a_file_merges_or_stops_cleanly(
                    fixture,
                ),
            )
            .await
        }
        "test_a_path_whose_parent_the_worktree_holds_as_a_file_stops_the_update" => {
            Box::pin(a_path_whose_parent_the_worktree_holds_as_a_file_stops_the_update(fixture))
                .await
        }
        "test_a_tracked_file_the_tip_turns_into_a_folder_merges_without_returning_the_task" => {
            Box::pin(
                a_tracked_file_the_tip_turns_into_a_folder_merges_without_returning_the_task(
                    fixture,
                ),
            )
            .await
        }
        "test_a_resumed_merge_with_conflict_markers_left_is_refused_naming_the_files" => {
            Box::pin(
                a_resumed_merge_with_conflict_markers_left_is_refused_naming_the_files(fixture),
            )
            .await
        }
        "test_markers_a_merge_of_the_tip_kept_are_refused_before_the_forge_merges" => {
            Box::pin(markers_a_merge_of_the_tip_kept_are_refused_before_the_forge_merges(fixture))
                .await
        }
        "test_a_child_whose_parent_rose_is_verified_again_before_it_lands" => {
            Box::pin(a_child_whose_parent_rose_is_verified_again_before_it_lands(
                fixture,
            ))
            .await
        }
        "test_reverification_blocks_shipping" => {
            Box::pin(reverification_blocks_shipping(fixture)).await
        }
        "test_a_raised_parent_blocks_direct_merge" => {
            Box::pin(a_raised_parent_blocks_direct_merge(fixture)).await
        }
        "test_the_update_waits_while_the_task_is_not_ready" => {
            Box::pin(the_update_waits_while_the_task_is_not_ready(fixture)).await
        }
        "test_removing_a_landed_worktree_while_away_is_on_is_refused_and_changes_nothing" => {
            Box::pin(
                removing_a_landed_worktree_while_away_is_on_is_refused_and_changes_nothing(fixture),
            )
            .await
        }
        "test_an_unreadable_away_switch_lands_nothing" => {
            Box::pin(an_unreadable_away_switch_lands_nothing(fixture)).await
        }
        other => panic!("unknown case {other}"),
    }
}

async fn ceo_lands_a_standard_task_without_owner_action(fixture: Fixture) {
    let task = fixture.ready(PLANNED).await;
    let scope = fixture.bind_ceo().await;

    let queued = fixture.ceo_lands(&scope, "land-notes").await.unwrap();
    let state = fixture.settle("land-notes").await;

    assert_eq!(queued["entry"]["state"], "queued");
    assert_eq!(queued["entry"]["lander"], "ceo");
    assert_eq!(state, EntryState::Landed);
    let entry = fixture.tasks.landing("land-notes").await.unwrap();
    let head = entry.head.clone().unwrap();
    let installation = fixture.sessions.installation_id();
    assert_eq!(task.installation_id, Some(installation));
    assert_eq!(entry.installation_id, Some(installation));
    assert_eq!(
        entry.branch,
        format!("goblins/{}/task", &installation.to_string()[..8])
    );
    assert_eq!(
        git(
            &fixture.root.join("origin.git"),
            &["rev-parse", &format!("refs/heads/{}", entry.branch)]
        ),
        head
    );
    assert_eq!(fixture.gh_calls("merge"), 1);
    let merge = fs::read_to_string(fixture.root.join("gh-calls.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|call| call["argv"][1] == "merge")
        .unwrap();
    assert_eq!(
        merge["argv"].as_array().unwrap()[..8],
        json!([
            "pr",
            "merge",
            URL,
            "--squash",
            "--match-head-commit",
            head,
            "--subject=Write the notes",
            "--body-file"
        ])
        .as_array()
        .unwrap()[..]
    );
    assert_eq!(merge["argv"].as_array().unwrap().len(), 9);
    assert_eq!(merge["body"], json!(entry.body));
    assert_eq!(
        fixture.ends(),
        [("land-notes".to_owned(), "landed".to_owned())]
    );
    let after = fixture.task().await;
    assert_eq!(after.cleanup, CleanupState::Retained);
    assert!(task.worktree.unwrap().path.join("notes.txt").exists());
    let repeated = fixture.ceo_lands(&scope, "land-notes").await.unwrap();
    assert_eq!(repeated["entry"]["state"], "landed");
    assert_eq!(fixture.gh_calls("merge"), 1);

    let snapshot = fixture.root.join("snapshot");
    let copy = fixture.root.join("copy");
    fs::create_dir(&copy).unwrap();
    backup::write(&fixture.sessions.state_dir, &snapshot).unwrap();
    backup::clone(&snapshot, &copy.join("state")).unwrap();
    let hc = PathBuf::from(std::env::var_os("GOBLINS_LANDING_BIN").unwrap()).join("hc");
    let cloned = Fixture::open(copy, fixture.source.clone(), &hc).await;
    assert_ne!(cloned.sessions.installation_id(), installation);
    assert_eq!(cloned.task().await.installation_id, Some(installation));
    assert_eq!(cloned.tasks.landing("land-notes").await.unwrap(), entry);
    let project = &entry.worktree_project_id;
    let gates = &cloned.gates;
    let gate = gates
        .get(project, entry.gate_id.as_ref().unwrap())
        .await
        .unwrap();
    let commit = gates
        .commit_status(project, &entry.operation("commit"))
        .await
        .unwrap();
    let update = gates
        .update_status(project, &entry.operation("update"))
        .await
        .unwrap();
    let ship = gates
        .ship_status(project, &entry.operation("ship"))
        .await
        .unwrap();
    let merge = gates
        .merge_status(project, &entry.operation("merge"))
        .await
        .unwrap();
    for recorded in [
        gate.installation_id,
        commit.installation_id,
        update.installation_id,
        ship.installation_id,
        merge.installation_id,
    ] {
        assert_eq!(recorded, Some(installation));
    }
    assert_eq!(commit.branch, entry.branch);
    assert_eq!(ship.branch.as_ref(), Some(&entry.branch));
}

async fn landing_keeps_the_worktree_and_removal_refuses_ignored_files_until_confirmed(
    fixture: Fixture,
) {
    let task = fixture.ready(PLANNED).await;
    let worktree = task.worktree.unwrap();
    fs::write(fixture.source.join(".git/info/exclude"), "*.env\n").unwrap();
    fs::write(worktree.path.join("local.env"), "only copy\n").unwrap();
    fs::write(worktree.path.join("hidden\u{202e}vne.env"), "a copy\n").unwrap();
    fixture
        .tasks
        .land(
            "task",
            LandRequest {
                id: "land-notes".into(),
                evidence: None,
            },
            Lander::Owner,
        )
        .await
        .unwrap();

    let state = fixture.settle("land-notes").await;
    let refused = fixture.tasks.cleanup("task", None).await.unwrap_err();
    let other = fixture
        .tasks
        .cleanup("task", Some("another-worktree"))
        .await
        .unwrap_err();

    assert_eq!(state, EntryState::Landed);
    assert!(
        refused.to_string().contains("local.env")
            && refused
                .to_string()
                .contains(&format!("discard_ignored={}", worktree.id)),
        "{refused:#}"
    );
    assert!(other.to_string().contains("local.env"), "{other:#}");
    assert!(
        refused.to_string().contains("hiddenvne.env") && !refused.to_string().contains('\u{202e}'),
        "{refused:#}"
    );
    assert_eq!(
        fs::read_to_string(worktree.path.join("local.env")).unwrap(),
        "only copy\n"
    );
    assert_eq!(fixture.task().await.cleanup, CleanupState::Retained);
    let removed = fixture
        .tasks
        .cleanup("task", Some(&worktree.id))
        .await
        .unwrap();
    assert_eq!(removed.cleanup, CleanupState::Removed);
    assert!(!worktree.path.exists());
    assert_eq!(
        fixture.tasks.landing("land-notes").await.unwrap().state,
        EntryState::Landed
    );
}

async fn land_refuses_a_task_with_a_required_check_not_run(fixture: Fixture) {
    fixture.ready("Write the notes.").await;
    let scope = fixture.bind_ceo().await;

    let refused = fixture.ceo_lands(&scope, "land-notes").await.unwrap_err();

    assert!(
        refused.to_string().contains("tier:acceptance-first"),
        "{refused:#}"
    );
    assert!(fixture.tasks.landing("land-notes").await.is_err());
    let owner = fixture
        .tasks
        .land(
            "task",
            LandRequest {
                id: "owner-land".into(),
                evidence: None,
            },
            Lander::Owner,
        )
        .await
        .unwrap_err();
    assert!(
        owner.to_string().contains("tier:acceptance-first"),
        "{owner:#}"
    );
    let mut worker = scope.clone();
    worker.chat_id = "worker".into();
    assert!(
        fixture
            .ceo_lands(&worker, "goblin-land")
            .await
            .unwrap_err()
            .to_string()
            .contains("only the assigned CEO")
    );
    assert_eq!(fixture.gh_calls("merge"), 0);
}

async fn land_while_away_records_the_decision(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    let scope = fixture.bind_ceo().await;
    let away = Away::open(fixture.sessions.store.clone()).await.unwrap();
    away.turn_on(Requester::OwnerApi).await.unwrap();

    let queued = fixture.ceo_lands(&scope, "land-away").await.unwrap();
    let state = fixture.settle("land-away").await;

    let decision = queued["entry"]["away_decision"].as_i64().unwrap();
    let (request_id, record): (String, String) = fixture
        .database()
        .query_row(
            "SELECT request_id,record FROM away_records_v1 WHERE seq=?1",
            [decision],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let record: Value = serde_json::from_str(&record).unwrap();
    assert_eq!(request_id, "land-away");
    assert_eq!(record["outcome"], "decided");
    assert_eq!(record["decided"], "land");
    let evidence = record["evidence"].as_str().unwrap();
    assert!(
        evidence.starts_with(EVIDENCE)
            && evidence.contains("Checking tier standard")
            && evidence.contains("verification receipt"),
        "{evidence}"
    );
    assert_eq!(
        record["subject"],
        json!({"kind":"landing","task_id":"task"})
    );
    assert_eq!(record["task_id"], "task");
    assert_eq!(state, EntryState::Landed);
    assert_eq!(fixture.task().await.cleanup, CleanupState::Retained);
    assert_eq!(fixture.gh_calls("merge"), 1);
}

async fn restart_mid_landing_never_repeats_a_merge(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    fixture.configure(|state| state["lose_merge_reply"] = json!(true));
    let entry = fixture
        .tasks
        .land(
            "task",
            LandRequest {
                id: "land-notes".into(),
                evidence: None,
            },
            Lander::Owner,
        )
        .await
        .unwrap();
    for _ in 0..12 {
        fixture.tick().await;
        fixture.finish_live_terminals();
        if fixture.gh_calls("merge") == 1 {
            break;
        }
    }
    assert_eq!(fixture.gh_calls("merge"), 1);
    let merge_operation = format!("{}-merge", entry.id);
    fixture
        .database()
        .execute(
            "UPDATE delivery_operations_v1 SET data=json_set(data,'$.state','pending') WHERE kind='merge' AND operation_id=?1",
            [&merge_operation],
        )
        .unwrap();
    let fixture = fixture.reopened().await;

    for _ in 0..6 {
        fixture.tick().await;
    }

    let stuck = fixture.tasks.landing("land-notes").await.unwrap();
    assert_eq!(stuck.state, EntryState::Uncertain, "{stuck:?}");
    assert_eq!(fixture.gh_calls("merge"), 1);
    assert_eq!(
        fixture.ends(),
        [("land-notes".to_owned(), "uncertain".to_owned())]
    );
    let removed = fixture.tasks.remove_landing("land-notes").await.unwrap();
    assert_eq!(removed.state, EntryState::Removed);
    fixture.tick().await;
    assert_eq!(fixture.gh_calls("merge"), 1);
}

async fn the_ceo_never_lands_again_while_a_push_or_merge_may_have_happened(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    let scope = fixture.bind_ceo().await;
    fixture.configure(|state| state["queued_branches"] = json!([fixture.task_branch()]));
    fixture.land("task", "land-queued").await;
    fixture
        .ticked_until("land-queued", EntryState::Requested)
        .await;
    fixture.tasks.remove_landing("land-queued").await.unwrap();

    let after_a_merge = fixture
        .ceo_lands(&scope, "ceo-after-merge")
        .await
        .unwrap_err();

    assert!(
        after_a_merge
            .to_string()
            .contains("a merge of its pull request may already have happened"),
        "{after_a_merge:#}"
    );
}

async fn the_ceo_never_lands_again_while_a_push_may_have_happened(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    let scope = fixture.bind_ceo().await;
    fixture.configure(|state| state["failing_creates"] = json!([fixture.task_branch()]));
    fixture.land("task", "land-pushed").await;
    fixture
        .ticked_until("land-pushed", EntryState::Uncertain)
        .await;
    let removed = fixture.tasks.remove_landing("land-pushed").await.unwrap();

    let after_a_push = fixture
        .ceo_lands(&scope, "ceo-after-push")
        .await
        .unwrap_err();
    let by_the_owner = fixture.land("task", "owner-after-push").await;

    assert!(removed.has_possible_merge);
    assert!(
        after_a_push
            .to_string()
            .contains("a push of its last landing may already have happened"),
        "{after_a_push:#}"
    );
    assert_eq!(by_the_owner.state, EntryState::Queued);
}

async fn resume_is_refused_unless_the_worktree_holds_exactly_its_commit(fixture: Fixture) {
    let task = fixture.ready(PLANNED).await;
    let worktree = task.worktree.unwrap().path;
    let tree = git(&fixture.source, &["rev-parse", "HEAD^{tree}"]);
    let elsewhere = git(
        &fixture.source,
        &["commit-tree", &tree, "-m", "Someone else's branch"],
    );
    git(
        &fixture.source,
        &[
            "push",
            "--quiet",
            "origin",
            &format!("{elsewhere}:refs/heads/{}", fixture.task_branch()),
        ],
    );
    fixture.land("task", "land-notes").await;
    assert_eq!(fixture.settle("land-notes").await, EntryState::Failed);
    let again = |id: &'static str| {
        let tasks = fixture.tasks.clone();
        async move {
            tasks
                .land(
                    "task",
                    LandRequest {
                        id: id.into(),
                        evidence: None,
                    },
                    Lander::Owner,
                )
                .await
                .unwrap_err()
                .to_string()
        }
    };

    fs::write(
        worktree.join("notes.txt"),
        "a later line
",
    )
    .unwrap();
    let tracked = again("after-a-tracked-change").await;
    fs::write(
        worktree.join("notes.txt"),
        "the line
",
    )
    .unwrap();
    fs::write(
        worktree.join("new.txt"),
        "untracked
",
    )
    .unwrap();
    let untracked = again("after-an-untracked-file").await;
    fs::remove_file(worktree.join("new.txt")).unwrap();
    git(
        &worktree,
        &["commit", "--quiet", "--allow-empty", "-m", "Another head"],
    );
    let moved = again("after-another-head").await;
    git(&worktree, &["reset", "--quiet", "--soft", "HEAD~1"]);
    let database = fixture.database();
    database
        .execute(
            "UPDATE merge_train_v1 SET data=json_set(data,'$.head',NULL) WHERE id='land-notes'",
            [],
        )
        .unwrap();
    database
        .execute(
            "UPDATE delivery_operations_v1 SET data=json_set(data,'$.state','uncertain') WHERE kind='commit' AND operation_id='land-notes-commit'",
            [],
        )
        .unwrap();
    let unconfirmed = again("after-an-uncertain-commit").await;

    for refused in [tracked, untracked, moved, unconfirmed] {
        assert!(
            refused.contains("verification receipt is stale"),
            "{refused}"
        );
    }
    assert_eq!(fixture.ends().len(), 1);
}

async fn a_failed_landing_resumes_from_its_committed_head(fixture: Fixture) {
    let task = fixture.ready(PLANNED).await;
    let worktree = task.worktree.unwrap().path;
    let tree = git(&fixture.source, &["rev-parse", "HEAD^{tree}"]);
    let elsewhere = git(
        &fixture.source,
        &["commit-tree", &tree, "-m", "Someone else's branch"],
    );
    git(
        &fixture.source,
        &[
            "push",
            "--quiet",
            "origin",
            &format!("{elsewhere}:refs/heads/{}", fixture.task_branch()),
        ],
    );
    fixture.land("task", "land-notes").await;
    let failed = fixture.settle("land-notes").await;
    let first = fixture.tasks.landing("land-notes").await.unwrap();
    git(
        &fixture.source,
        &[
            "push",
            "--quiet",
            "origin",
            &format!(":refs/heads/{}", first.branch),
        ],
    );

    let resumed = fixture.land("task", "land-again").await;
    let landed = fixture.settle("land-again").await;

    assert_eq!(failed, EntryState::Failed);
    assert!(
        first
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("already exists on the remote")),
        "{first:?}"
    );
    assert_eq!(resumed.head, first.head);
    assert_eq!(landed, EntryState::Landed);
    let second = fixture.tasks.landing("land-again").await.unwrap();
    assert_eq!(second.head, first.head);
    assert_eq!(
        git(&worktree, &["rev-list", "--count", "origin/main..HEAD"]),
        "1"
    );
    assert_eq!(fixture.gh_calls("merge"), 1);
    assert_eq!(
        fixture.ends(),
        [
            ("land-notes".to_owned(), "failed".to_owned()),
            ("land-again".to_owned(), "landed".to_owned())
        ]
    );
}

async fn an_error_before_a_step_acts_is_retried_and_not_a_failure(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    fixture.land("task", "land-notes").await;
    fixture
        .ticked_until("land-notes", EntryState::Merging)
        .await;
    fixture.configure(|state| state["failing_views"] = json!([fixture.task_branch()]));

    fixture.tick().await;
    let waiting = fixture.tasks.landing("land-notes").await.unwrap();
    fixture.configure(|state| state["failing_views"] = json!([]));
    let landed = fixture.settle("land-notes").await;

    assert_eq!(waiting.state, EntryState::Merging, "{waiting:?}");
    assert!(
        waiting
            .note
            .as_deref()
            .is_some_and(|note| note.contains("the host did not answer")
                && !note.contains('\u{202e}')
                && !note.contains('\u{1b}')),
        "{waiting:?}"
    );
    assert_eq!(landed, EntryState::Landed);
    assert_eq!(
        fixture.tasks.landing("land-notes").await.unwrap().note,
        None
    );
    assert_eq!(fixture.gh_calls("merge"), 1);
    assert_eq!(
        fixture.ends(),
        [("land-notes".to_owned(), "landed".to_owned())]
    );
}

async fn one_projects_stuck_merge_queue_does_not_stop_another_projects_train(fixture: Fixture) {
    let second = fixture.add_project("second").await;
    fixture.ready(PLANNED).await;
    fixture
        .ready_task("other", "second", &second, PLANNED)
        .await;
    fixture.configure(|state| state["queued_branches"] = json!([fixture.task_branch()]));
    fixture.land("task", "land-task").await;
    fixture
        .ticked_until("land-task", EntryState::Requested)
        .await;
    fixture.configure(|state| state["failing_views"] = json!([fixture.task_branch()]));

    fixture.land("other", "land-other").await;
    let other = fixture.settle("land-other").await;
    let stuck = fixture.tasks.landing("land-task").await.unwrap();
    let removed = fixture.tasks.remove_landing("land-task").await.unwrap();

    assert_eq!(other, EntryState::Landed);
    assert_eq!(stuck.state, EntryState::Requested);
    assert!(
        stuck
            .note
            .as_deref()
            .is_some_and(|note| note.contains("the host did not answer")
                && !note.contains('\u{202e}')
                && !note.contains('\u{1b}')),
        "{stuck:?}"
    );
    assert!(stuck.deadline_ms.is_some());
    assert_eq!(removed.state, EntryState::Removed);
    assert!(removed.has_possible_merge);
    assert!(
        removed
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("may have happened")),
        "{removed:?}"
    );
    let listed = fixture.tasks.train("source").await.unwrap();
    assert!(
        listed
            .entries
            .iter()
            .any(|entry| entry.id == "land-task" && entry.state == EntryState::Removed),
        "{listed:?}"
    );
    assert_eq!(
        git(
            &fixture.root.join("second-origin.git"),
            &["cat-file", "-p", "main:notes.txt"]
        ),
        "the line"
    );
}

async fn an_entry_past_its_deadline_becomes_uncertain_and_the_owner_can_remove_it(
    fixture: Fixture,
) {
    fixture.ready(PLANNED).await;
    fixture.land("task", "land-notes").await;
    let verifying = fixture
        .ticked_until("land-notes", EntryState::Verifying)
        .await;
    fixture.tick().await;
    fixture
        .database()
        .execute(
            "UPDATE merge_train_v1 SET data=json_set(data,'$.deadline_ms',0) WHERE id='land-notes'",
            [],
        )
        .unwrap();

    fixture.tick().await;
    let expired = fixture.tasks.landing("land-notes").await.unwrap();
    let removed = fixture.tasks.remove_landing("land-notes").await.unwrap();

    assert!(verifying.deadline_ms.is_some_and(|deadline| deadline > 0));
    assert_eq!(expired.state, EntryState::Uncertain);
    assert!(
        expired.reason.as_deref().is_some_and(
            |reason| reason.contains("verification step did not finish by its deadline")
        ),
        "{expired:?}"
    );
    assert_eq!(removed.state, EntryState::Removed);
    assert!(!removed.has_possible_merge);
    assert_eq!(
        removed.reason.as_deref(),
        Some("the owner removed it from the merge train")
    );
    assert_eq!(
        fixture.ends(),
        [
            ("land-notes".to_owned(), "uncertain".to_owned()),
            ("land-notes".to_owned(), "removed".to_owned())
        ]
    );
    assert_eq!(fixture.gh_calls("merge"), 0);
}

async fn the_squash_carries_only_the_engines_text_whatever_the_goblin_committed(
    mut fixture: Fixture,
) {
    fixture.goblin_commit = Some((
        "extra.txt",
        "Fixes #7 and resolves https://github.com/acme/project/issues/8 for @someone",
    ));
    fixture.ready(PLANNED).await;
    fixture.land("task", "land-notes").await;

    let landed = fixture.settle("land-notes").await;

    assert_eq!(landed, EntryState::Landed);
    let entry = fixture.tasks.landing("land-notes").await.unwrap();
    let merge = fs::read_to_string(fixture.root.join("gh-calls.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|call| call["argv"][1] == "merge")
        .unwrap();
    assert_eq!(merge["argv"][6], format!("--subject={}", entry.title));
    assert_eq!(merge["body"], json!(entry.body));
    let squashed = git(
        &fixture.root.join("origin.git"),
        &["log", "-1", "--format=%B", "main"],
    );
    for engine_text in [merge.to_string(), squashed] {
        assert!(
            !engine_text.contains("Fixes #7")
                && !engine_text.contains("issues/8")
                && !engine_text.contains("@someone"),
            "{engine_text}"
        );
    }
    assert_eq!(
        git(
            &fixture.root.join("origin.git"),
            &["cat-file", "-p", "main:extra.txt"]
        ),
        "the goblin's own commit"
    );
}

async fn two_tasks_ride_one_train_and_the_failing_one_returns_to_its_worker(fixture: Fixture) {
    let source = fixture.source.clone();
    fixture
        .ready_writing(
            "first",
            "source",
            &source,
            PLANNED,
            &[("notes.txt", "first line\n")],
        )
        .await;
    let second = fixture
        .ready_writing(
            "second",
            "source",
            &source,
            PLANNED,
            &[("notes.txt", "second line\n")],
        )
        .await;
    git(&source, &["config", "rerere.enabled", "true"]);
    git(&source, &["config", "rerere.autoUpdate", "true"]);
    fixture.land("first", "land-first").await;
    fixture.land("second", "land-second").await;

    let first_state = fixture.settle("land-first").await;
    let second_state = fixture.settle("land-second").await;

    assert_eq!(first_state, EntryState::Landed);
    assert_eq!(second_state, EntryState::Failed);
    let failed = fixture.tasks.landing("land-second").await.unwrap();
    assert!(
        failed
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("notes.txt")),
        "{failed:?}"
    );
    let returned = fixture.tasks.get("second").await.unwrap();
    assert_eq!(returned.state, TaskState::Repairing, "{returned:?}");
    assert_eq!(returned.steps.last().unwrap().kind, TaskStepKind::Repair);
    let repair: String = fixture
        .database()
        .query_row(
            "SELECT json_extract(stored,'$.actions[#-1].turn.text') FROM autonomous_tasks_v1 WHERE id='second'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        repair.contains("notes.txt") && repair.contains("conflict"),
        "{repair}"
    );
    let worktree = second.worktree.unwrap().path;
    let notes = fs::read_to_string(worktree.join("notes.txt")).unwrap();
    assert!(
        notes.contains("<<<<<<<") && notes.contains("first line") && notes.contains("second line"),
        "{notes}"
    );
    assert_eq!(git(&worktree, &["rev-parse", "HEAD"]), failed.head.unwrap());
    assert_eq!(
        git(&worktree, &["rev-parse", "MERGE_HEAD"]),
        git(&fixture.root.join("origin.git"), &["rev-parse", "main"])
    );
    assert_eq!(
        fs::read_dir(source.join(".git/rr-cache")).map_or(0, |recorded| recorded.count()),
        0
    );
    let woken: String = fixture
        .database()
        .query_row(
            "SELECT reason FROM merge_train_ends_v1 WHERE entry_id='land-second'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        woken.contains("notes.txt") && woken.contains("does not merge into this task cleanly"),
        "{woken}"
    );
    assert_eq!(
        git(
            &fixture.root.join("origin.git"),
            &["cat-file", "-p", "main:notes.txt"]
        ),
        "first line"
    );
    assert_eq!(fixture.gh_calls("merge"), 1);
    assert_eq!(
        fixture.ends(),
        [
            ("land-first".to_owned(), "landed".to_owned()),
            ("land-second".to_owned(), "failed".to_owned())
        ]
    );
}

async fn second_entry_is_verified_again_after_the_first_merges(fixture: Fixture) {
    let source = fixture.source.clone();
    fixture
        .ready_writing(
            "first",
            "source",
            &source,
            PLANNED,
            &[("first.txt", "first\n")],
        )
        .await;
    let second = fixture
        .ready_writing(
            "second",
            "source",
            &source,
            PLANNED,
            &[("second.txt", "second\n")],
        )
        .await;
    fixture.land("first", "land-first").await;
    fixture.land("second", "land-second").await;

    let first_state = fixture.settle("land-first").await;
    let tip = git(&fixture.root.join("origin.git"), &["rev-parse", "main"]);
    let second_state = fixture.settle("land-second").await;

    assert_eq!(first_state, EntryState::Landed);
    assert_eq!(second_state, EntryState::Landed);
    let entry = fixture.tasks.landing("land-second").await.unwrap();
    assert_eq!(entry.round, 1);
    let head = entry.head.clone().unwrap();
    let worktree = second.worktree.unwrap().path;
    assert_eq!(git(&worktree, &["rev-parse", "HEAD^2"]), tip);
    let gate = fixture
        .gates
        .get(&second.worktree_project_id, &entry.operation("verify"))
        .await
        .unwrap();
    assert_eq!(gate.status, "passed");
    assert_eq!(gate.head.as_deref(), Some(head.as_str()));
    assert_eq!(entry.gate_id.as_deref(), Some(gate.id.as_str()));
    let origin = fixture.root.join("origin.git");
    assert_eq!(git(&origin, &["cat-file", "-p", "main:first.txt"]), "first");
    assert_eq!(
        git(&origin, &["cat-file", "-p", "main:second.txt"]),
        "second"
    );
    assert_eq!(fixture.gh_calls("merge"), 2);
}

async fn a_check_that_fails_only_on_the_combined_tree_returns_the_task_before_any_merge(
    fixture: Fixture,
) {
    let source = fixture.source.clone();
    fs::create_dir_all(source.join(".goblins")).unwrap();
    fs::write(
        source.join(".goblins/rules.json"),
        r#"{"rules":[{"id":"todo","name":"TODO lines","kind":"count_down","text":"TODO","counts":{"notes.txt":1}}]}"#,
    )
    .unwrap();
    fs::write(source.join("notes.txt"), "a\nb\nc\nd\ne\n").unwrap();
    git(&source, &["add", ".goblins/rules.json", "notes.txt"]);
    git(
        &source,
        &["commit", "--quiet", "-m", "Count the TODO lines"],
    );
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture
        .ready_writing(
            "first",
            "source",
            &source,
            PLANNED,
            &[("notes.txt", "TODO first\na\nb\nc\nd\ne\n")],
        )
        .await;
    let second = fixture
        .ready_writing(
            "second",
            "source",
            &source,
            PLANNED,
            &[("notes.txt", "a\nb\nc\nd\ne\nTODO second\n")],
        )
        .await;
    fixture.land("first", "land-first").await;
    fixture.land("second", "land-second").await;

    let first_state = fixture.settle("land-first").await;
    let second_state = fixture.settle("land-second").await;

    assert_eq!(first_state, EntryState::Landed);
    assert_eq!(second_state, EntryState::Failed);
    let failed = fixture.tasks.landing("land-second").await.unwrap();
    assert!(
        failed.reason.as_deref().is_some_and(|reason| reason
            .contains("the project's rules failed on the task merged with the default branch")),
        "{failed:?}"
    );
    assert_eq!(
        fs::read_to_string(second.worktree.unwrap().path.join("notes.txt")).unwrap(),
        "TODO first\na\nb\nc\nd\ne\nTODO second\n"
    );
    assert_eq!(
        fixture.tasks.get("second").await.unwrap().state,
        TaskState::Repairing
    );
    assert_eq!(fixture.gh_calls("merge"), 1);
    assert_eq!(
        git(
            &fixture.root.join("origin.git"),
            &["cat-file", "-p", "main:notes.txt"]
        ),
        "TODO first\na\nb\nc\nd\ne"
    );
    assert_eq!(
        fixture.ends(),
        [
            ("land-first".to_owned(), "landed".to_owned()),
            ("land-second".to_owned(), "failed".to_owned())
        ]
    );
}

async fn the_train_update_runs_nothing_a_goblin_left_in_its_worktree(fixture: Fixture) {
    let source = fixture.source.clone();
    fs::write(source.join("README.md"), "a\nb\nc\nd\ne\n").unwrap();
    git(&source, &["commit", "--quiet", "-am", "Five lines"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    let marker = fixture.root.join("ran");
    let hook = format!(
        "#!/bin/sh\nmkdir -p {0}\ntouch {0}/hook-$(basename $0)\n",
        marker.display()
    );
    let task = fixture
        .ready_writing(
            "task",
            "source",
            &source,
            PLANNED,
            &[
                ("README.md", "a\nb\nc\nd\ngoblin\n"),
                (".gitattributes", "* merge=evil filter=evil\n"),
                (".githooks/post-merge", &hook),
                (".githooks/pre-merge-commit", &hook),
                (".githooks/prepare-commit-msg", &hook),
                (".githooks/commit-msg", &hook),
                (".githooks/reference-transaction", &hook),
                (".githooks/monitor", &hook),
            ],
        )
        .await;
    fs::write(source.join("README.md"), "upstream\nb\nc\nd\ne\n").unwrap();
    git(&source, &["commit", "--quiet", "-am", "Upstream change"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    fs::create_dir_all(source.join(".git/rr-cache")).unwrap();
    for (key, value) in [
        (
            "merge.evil.driver",
            format!("mkdir -p {0} && touch {0}/merge-driver", marker.display()),
        ),
        (
            "filter.evil.smudge",
            format!(
                "sh -c 'mkdir -p {0} && touch {0}/smudge && cat'",
                marker.display()
            ),
        ),
        ("core.hooksPath", ".githooks".to_owned()),
        ("core.fsmonitor", ".githooks/monitor".to_owned()),
        ("rerere.enabled", "true".to_owned()),
    ] {
        git(&source, &["config", key, &value]);
    }
    let worktree = task.worktree.unwrap().path;
    assert_eq!(
        git(
            &worktree,
            &[
                "-c",
                "core.fsmonitor=false",
                "check-attr",
                "merge",
                "--",
                "README.md"
            ]
        ),
        "README.md: merge: evil"
    );
    fixture.land("task", "land-notes").await;

    let landed = fixture.settle("land-notes").await;

    assert_eq!(landed, EntryState::Landed);
    assert!(
        !marker.exists(),
        "{:?}",
        fs::read_dir(&marker).map(|found| found
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>())
    );
    assert_eq!(
        fs::read_to_string(worktree.join("README.md")).unwrap(),
        "upstream\nb\nc\nd\ngoblin\n"
    );
    assert_eq!(
        fs::read_dir(source.join(".git/rr-cache")).unwrap().count(),
        0
    );
    assert_eq!(
        git(
            &fixture.root.join("origin.git"),
            &["cat-file", "-p", "main:README.md"]
        ),
        "upstream\nb\nc\nd\ngoblin"
    );
}

async fn a_path_the_tip_adds_over_an_ignored_file_stops_the_update_and_keeps_the_file(
    fixture: Fixture,
) {
    let source = fixture.source.clone();
    fs::write(source.join(".gitignore"), "build/\n").unwrap();
    git(&source, &["add", ".gitignore"]);
    git(&source, &["commit", "--quiet", "-m", "Ignore builds"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    let task = fixture.ready(PLANNED).await;
    let worktree = task.worktree.unwrap().path;
    fs::create_dir_all(worktree.join("build")).unwrap();
    fs::write(worktree.join("build/output.txt"), "the goblin's build\n").unwrap();
    fs::create_dir_all(source.join("build")).unwrap();
    fs::write(source.join("build/output.txt"), "upstream\n").unwrap();
    git(&source, &["add", "--force", "build/output.txt"]);
    git(&source, &["commit", "--quiet", "-m", "Track a build file"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture.land("task", "land-notes").await;

    let state = fixture.settle("land-notes").await;

    assert_eq!(
        state,
        EntryState::Failed,
        "{:?} {:?}",
        fixture.tasks.landing("land-notes").await,
        fs::read_to_string(worktree.join("build/output.txt"))
    );
    assert_eq!(
        fs::read_to_string(worktree.join("build/output.txt")).unwrap(),
        "the goblin's build\n"
    );
    assert_eq!(fixture.task().await.state, TaskState::Repairing);
    assert_eq!(fixture.gh_calls("merge"), 0);
}

async fn hold_stops_merges_and_release_resumes_in_order(fixture: Fixture) {
    let source = fixture.source.clone();
    fixture
        .ready_writing(
            "first",
            "source",
            &source,
            PLANNED,
            &[("first.txt", "first\n")],
        )
        .await;
    fixture
        .ready_writing(
            "second",
            "source",
            &source,
            PLANNED,
            &[("second.txt", "second\n")],
        )
        .await;
    let hold = fixture
        .tasks
        .hold_train("source", "the default branch is broken")
        .await
        .unwrap();
    fixture.land("first", "land-first").await;
    fixture.land("second", "land-second").await;

    let waiting = fixture
        .ticked_until("land-first", EntryState::Merging)
        .await;
    for _ in 0..4 {
        fixture.tick().await;
    }
    let held = fixture.tasks.landing("land-first").await.unwrap();
    let listed = fixture.tasks.train("source").await.unwrap();
    let refused = fixture
        .gates
        .merge(
            &waiting.worktree_project_id,
            MergeRequest {
                operation_id: "owner-merge".into(),
                ship_operation_id: waiting.operation("ship"),
                gate_id: waiting.gate_id.clone().unwrap(),
                expected_head: waiting.head.clone().unwrap(),
                auto: false,
                ready: true,
                subject: None,
                body: None,
            },
        )
        .await
        .unwrap_err();
    fixture.tasks.release_train("source").await.unwrap();
    let first = fixture.settle("land-first").await;
    let second = fixture.settle("land-second").await;

    assert_eq!(hold.reason, "the default branch is broken");
    assert_eq!(held.state, EntryState::Merging);
    assert_eq!(
        fixture.tasks.landing("land-second").await.unwrap().position,
        held.position + 1
    );
    assert_eq!(listed.hold, Some(hold));
    assert!(
        refused.to_string().contains("held by the owner"),
        "{refused:#}"
    );
    assert_eq!(first, EntryState::Landed);
    assert_eq!(second, EntryState::Landed);
    let merges: Vec<String> = fs::read_to_string(fixture.root.join("gh-calls.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|call| call["argv"][1] == "merge")
        .map(|call| call["argv"][2].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        merges,
        [
            "https://example.invalid/acme/project/pull/1",
            "https://example.invalid/acme/project/pull/2"
        ]
    );
    assert_eq!(
        git(
            &fixture.root.join("origin.git"),
            &["log", "--format=%s", "-2", "main"]
        ),
        "Write the notes\nWrite the notes"
    );
}

async fn a_critical_head_waits_for_the_owner_and_a_train_update_asks_again(mut fixture: Fixture) {
    fs::create_dir_all(fixture.source.join(".goblins")).unwrap();
    fs::write(
        fixture.source.join(".goblins/rules.json"),
        r#"{"product":["dist"]}"#,
    )
    .unwrap();
    git(&fixture.source, &["add", ".goblins/rules.json"]);
    git(
        &fixture.source,
        &["commit", "--quiet", "-m", "Declare product"],
    );
    git(&fixture.source, &["push", "--quiet", "origin", "main"]);
    fixture.floor = Some(CheckingTier::Critical);
    let task = fixture.ready(PLANNED).await;
    let stages = task.steps.len();
    fixture.land("task", "land-critical").await;
    let parked = fixture
        .ticked_until("land-critical", EntryState::AwaitingOwner)
        .await;
    let waiting = fixture.checks().await;
    let source = fixture.source.clone();
    fs::write(source.join("README.md"), "upstream\n").unwrap();
    git(&source, &["commit", "--quiet", "-am", "Upstream change"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture.approve(&parked).await;

    let parked_again = fixture
        .ticked_until("land-critical", EntryState::AwaitingOwner)
        .await;
    let merges_before_the_second_decision = fixture.gh_calls("merge");
    fixture.approve(&parked_again).await;
    let landed = fixture.settle("land-critical").await;
    let entry = fixture.tasks.landing("land-critical").await.unwrap();
    let reported = fixture.checks().await;

    assert_eq!(parked.round, 0);
    assert_eq!(parked_again.round, 1);
    assert_ne!(parked_again.head, parked.head);
    assert_eq!(merges_before_the_second_decision, 0);
    assert_eq!(landed, EntryState::Landed);
    assert_eq!(entry.head, parked_again.head);
    assert_eq!(fixture.gh_calls("merge"), 1);
    assert_eq!(fixture.task().await.steps.len(), stages);
    let approval = |report: &Value| {
        report["stages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|stage| stage["kind"] == "verify")
            .unwrap()["checks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|check| check["id"].as_str().unwrap().starts_with("tier:"))
            .map(|check| (check["id"].clone(), check["result"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        approval(&waiting),
        [
            (json!("tier:merge-train"), json!("not_run")),
            (json!("tier:owner-approval"), json!("not_run"))
        ]
    );
    assert_eq!(
        approval(&reported),
        [
            (json!("tier:merge-train"), json!("passed")),
            (json!("tier:owner-approval"), json!("passed"))
        ]
    );
    assert_eq!(
        fixture.ends(),
        [
            ("land-critical".to_owned(), "awaiting_owner".to_owned()),
            ("land-critical".to_owned(), "awaiting_owner".to_owned()),
            ("land-critical".to_owned(), "landed".to_owned())
        ]
    );
}

async fn the_ceo_never_lands_a_task_that_changed_an_input_of_its_gate(mut fixture: Fixture) {
    let source = fixture.source.clone();
    fs::create_dir_all(source.join("tools")).unwrap();
    fs::write(source.join("check.sh"), "exit 0\n").unwrap();
    fs::write(source.join("tools/run.sh"), "exit 0\n").unwrap();
    fs::write(source.join("Makefile"), "test:\n\ttrue\n").unwrap();
    fs::write(source.join(".gitignore"), "local/\n.npmrc\nnode_modules/\n").unwrap();
    git(
        &source,
        &["add", "check.sh", "tools/run.sh", "Makefile", ".gitignore"],
    );
    git(&source, &["commit", "--quiet", "-m", "Add the checks"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    let absolute = source.join("tools/run.sh").to_str().unwrap().to_owned();
    let cases = [
        (
            "shell",
            vec!["/bin/sh", "check.sh"],
            ("check.sh", "exit 0\n\n"),
            Some("check.sh"),
        ),
        (
            "absolute",
            vec!["/bin/sh", absolute.as_str()],
            ("tools/run.sh", "exit 0\n\n"),
            Some("tools/run.sh"),
        ),
        (
            "manifest",
            vec!["/bin/true"],
            ("Makefile", "test:\n\tfalse\n"),
            Some("Makefile"),
        ),
        (
            "ignored",
            vec!["/bin/sh", "local/gate.sh"],
            ("local/gate.sh", "exit 0\n"),
            Some("local/gate.sh"),
        ),
        (
            "directory",
            vec!["/bin/true", "./tests/"],
            ("tests/case.txt", "a case\n"),
            Some("tests/case.txt"),
        ),
        (
            "npmrc",
            vec!["/bin/true"],
            (".npmrc", "script-shell=/bin/true\n"),
            Some(".npmrc"),
        ),
        (
            "nested",
            vec!["/bin/true"],
            ("crates/app/.cargo/config.toml", "[build]\n"),
            Some("crates/app/.cargo/config.toml"),
        ),
        (
            "flag",
            vec!["/bin/true", "--config=ci/gate.toml"],
            ("ci/gate.toml", "strict = false\n"),
            Some("ci/gate.toml"),
        ),
        (
            "runner",
            vec!["/bin/true"],
            ("web/vitest.config.ts", "export default {}\n"),
            Some("web/vitest.config.ts"),
        ),
        (
            "packages",
            vec!["/bin/true"],
            ("node_modules/dep/package.json", "{}\n"),
            None,
        ),
    ];
    let mut landings = Vec::new();
    for (task_id, gate, file, _) in &cases {
        fixture.gate = gate.iter().map(|argument| (*argument).to_owned()).collect();
        fixture
            .ready_writing(
                task_id,
                "source",
                &source,
                PLANNED,
                &[("notes.txt", "the line\n"), *file],
            )
            .await;
        landings.push(
            fixture
                .tasks
                .land(
                    task_id,
                    LandRequest {
                        id: format!("ceo-{task_id}"),
                        evidence: Some(EVIDENCE.into()),
                    },
                    Lander::Ceo,
                )
                .await
                .map_err(|error| error.to_string()),
        );
    }
    let owner = fixture.land("shell", "owner-shell").await;

    for ((task_id, _, _, touched), landing) in cases.iter().zip(&landings) {
        match touched {
            Some(touched) => {
                let refused = landing.as_ref().unwrap_err();
                assert!(
                    refused.contains("only the owner lands it")
                        && refused.contains(&format!("({touched})"))
                        && refused.contains("does not count the files those load in turn, a build script with another name, programs found through PATH such as node_modules/.bin"),
                    "{task_id}: {refused}"
                );
            }
            None => assert_eq!(
                landing.as_ref().map(|entry| entry.state),
                Ok(EntryState::Queued),
                "{task_id}"
            ),
        }
    }
    assert_eq!(owner.state, EntryState::Queued);
}

async fn a_merge_onto_a_tip_that_moved_after_verification_is_reported(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    fixture.configure(|state| state["advance_before_merge"] = json!(true));
    fixture.land("task", "land-notes").await;

    let state = fixture.settle("land-notes").await;

    assert_eq!(state, EntryState::Landed);
    let landed = fixture.tasks.landing("land-notes").await.unwrap();
    let woken: String = fixture
        .database()
        .query_row(
            "SELECT reason FROM merge_train_ends_v1 WHERE entry_id='land-notes'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    for text in [landed.reason.clone().unwrap_or_default(), woken] {
        assert!(
            text.contains("not the tip") && text.contains("it was verified on"),
            "{text}"
        );
    }
}

async fn a_tip_adding_thousands_of_files_and_paths_under_a_file_merges_or_stops_cleanly(
    fixture: Fixture,
) {
    let task = fixture
        .ready_writing(
            "task",
            "source",
            &fixture.source.clone(),
            PLANNED,
            &[("notes.txt", "the line\n")],
        )
        .await;
    let source = fixture.source.clone();
    fs::create_dir_all(source.join("generated")).unwrap();
    for number in 0..3000 {
        fs::write(
            source.join(format!(
                "generated/a-rather-long-file-name-for-the-listing-{number:05}.txt"
            )),
            format!("{number}\n"),
        )
        .unwrap();
    }
    git(&source, &["add", "generated"]);
    git(&source, &["commit", "--quiet", "-m", "Generate many files"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture.land("task", "land-many").await;

    let landed = fixture.settle("land-many").await;

    assert_eq!(landed, EntryState::Landed);
    let worktree = task.worktree.unwrap().path;
    assert!(
        worktree
            .join("generated/a-rather-long-file-name-for-the-listing-02999.txt")
            .exists()
    );
    let entry = fixture.tasks.landing("land-many").await.unwrap();
    assert_eq!(entry.round, 1);
}

async fn a_path_whose_parent_the_worktree_holds_as_a_file_stops_the_update(fixture: Fixture) {
    let task = fixture.ready(PLANNED).await;
    let worktree = task.worktree.unwrap().path;
    fs::write(worktree.join("cache"), "the goblin's cache file\n").unwrap();
    let source = fixture.source.clone();
    fs::write(source.join(".git/info/exclude"), "cache\n").unwrap();
    fs::create_dir_all(source.join("cache")).unwrap();
    fs::write(source.join("cache/entry.txt"), "upstream\n").unwrap();
    git(&source, &["add", "--force", "cache/entry.txt"]);
    git(&source, &["commit", "--quiet", "-m", "Track a cache entry"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture.land("task", "land-notes").await;

    let state = fixture.settle("land-notes").await;

    assert_eq!(state, EntryState::Failed);
    let failed = fixture.tasks.landing("land-notes").await.unwrap();
    assert!(
        failed
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("cache/entry.txt")),
        "{failed:?}"
    );
    assert_eq!(
        fs::read_to_string(worktree.join("cache")).unwrap(),
        "the goblin's cache file\n"
    );
}

async fn a_tracked_file_the_tip_turns_into_a_folder_merges_without_returning_the_task(
    fixture: Fixture,
) {
    let source = fixture.source.clone();
    fs::write(source.join("docs"), "a file\n").unwrap();
    git(&source, &["add", "docs"]);
    git(&source, &["commit", "--quiet", "-m", "Add the docs file"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    let task = fixture.ready(PLANNED).await;
    git(&source, &["rm", "--quiet", "docs"]);
    fs::create_dir(source.join("docs")).unwrap();
    fs::write(source.join("docs/readme.txt"), "now a folder\n").unwrap();
    git(&source, &["add", "docs/readme.txt"]);
    git(
        &source,
        &[
            "commit",
            "--quiet",
            "-m",
            "Turn the docs file into a folder",
        ],
    );
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture.land("task", "land-notes").await;

    let state = fixture.settle("land-notes").await;

    assert_eq!(
        state,
        EntryState::Landed,
        "{:?}",
        fixture.tasks.landing("land-notes").await
    );
    assert_eq!(
        fs::read_to_string(task.worktree.unwrap().path.join("docs/readme.txt")).unwrap(),
        "now a folder\n"
    );
    assert_eq!(fixture.task().await.state, TaskState::Ready);
}

async fn a_resumed_merge_with_conflict_markers_left_is_refused_naming_the_files(fixture: Fixture) {
    let source = fixture.source.clone();
    fixture
        .ready_writing(
            "first",
            "source",
            &source,
            PLANNED,
            &[("notes.txt", "first line\n")],
        )
        .await;
    let second = fixture
        .ready_writing(
            "second",
            "source",
            &source,
            PLANNED,
            &[("notes.txt", "second line\n")],
        )
        .await;
    fixture.land("first", "land-first").await;
    fixture.land("second", "land-second").await;
    fixture.settle("land-first").await;
    assert_eq!(fixture.settle("land-second").await, EntryState::Failed);
    fixture
        .database()
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','ready') WHERE id='second'",
            [],
        )
        .unwrap();

    let refused = fixture
        .tasks
        .land(
            "second",
            LandRequest {
                id: "land-again".into(),
                evidence: None,
            },
            Lander::Owner,
        )
        .await
        .unwrap_err()
        .to_string();
    fs::write(
        second.worktree.unwrap().path.join("notes.txt"),
        "first line\nsecond line\n",
    )
    .unwrap();
    let after_resolving = fixture
        .tasks
        .land(
            "second",
            LandRequest {
                id: "land-resolved".into(),
                evidence: None,
            },
            Lander::Owner,
        )
        .await
        .map_err(|error| error.to_string());

    assert!(
        refused.contains("conflict marker lines remain") && refused.contains("notes.txt"),
        "{refused}"
    );
    assert!(
        after_resolving
            .as_ref()
            .err()
            .is_none_or(|error| !error.contains("conflict marker")),
        "{after_resolving:?}"
    );
}

async fn markers_a_merge_of_the_tip_kept_are_refused_before_the_forge_merges(fixture: Fixture) {
    let source = fixture.source.clone();
    let lines = "a\nb\nc\nd\ne\nf\ng\nh\n";
    for name in ["narrow.txt", "wide.txt", "conflicts.md"] {
        fs::write(source.join(name), lines).unwrap();
    }
    fs::write(
        source.join(".gitattributes"),
        "wide.txt conflict-marker-size=10\n",
    )
    .unwrap();
    git(&source, &["add", "--all"]);
    git(
        &source,
        &["commit", "--quiet", "-m", "Add the shared files"],
    );
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture
        .ready_writing(
            "task",
            "source",
            &source,
            PLANNED,
            &[
                ("notes.txt", "the line\n"),
                (
                    "narrow.txt",
                    "<<<<<<< ours\na\n=======\nA\n>>>>>>> theirs\nb\nc\nd\ne\nf\ng\nh\n",
                ),
                (
                    "wide.txt",
                    "<<<<<<<<<< ours\na\n==========\nA\n>>>>>>>>>> theirs\nb\nc\nd\ne\nf\ng\nh\n",
                ),
            ],
        )
        .await;
    fs::write(source.join("narrow.txt"), "a\nb\nc\nd\ne\nf\ng\nupstream\n").unwrap();
    fs::write(source.join("wide.txt"), "a\nb\nc\nd\ne\nf\ng\nupstream\n").unwrap();
    fs::write(
        source.join("conflicts.md"),
        "<<<<<<< a conflict looks like this\n=======\n>>>>>>> in a file\n",
    )
    .unwrap();
    git(
        &source,
        &["commit", "--quiet", "-am", "Change the shared files"],
    );
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture.land("task", "land-notes").await;

    let state = fixture.settle("land-notes").await;

    let failed = fixture.tasks.landing("land-notes").await.unwrap();
    assert_eq!(state, EntryState::Failed, "{failed:?}");
    let reason = failed.reason.clone().unwrap_or_default();
    assert!(
        reason.contains("conflict marker lines remain")
            && reason.contains("narrow.txt")
            && reason.contains("wide.txt")
            && !reason.contains("conflicts.md"),
        "{reason}"
    );
    assert!(failed.returned, "{failed:?}");
    assert_eq!(fixture.task().await.state, TaskState::Repairing);
    assert_eq!(fixture.gh_calls("create"), 0);
    assert_eq!(fixture.gh_calls("merge"), 0);
}

async fn a_child_whose_parent_rose_is_verified_again_before_it_lands(mut fixture: Fixture) {
    let source = fixture.source.clone();
    fixture
        .ready_task("parent", "source", &source, PLANNED)
        .await;
    fixture.parent = Some("parent".into());
    let child = fixture.ready(PLANNED).await;
    fixture
        .database()
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.checking.tier','critical') WHERE id='parent'",
            [],
        )
        .unwrap();

    let refused = fixture
        .tasks
        .land(
            "task",
            LandRequest {
                id: "land-notes".into(),
                evidence: None,
            },
            Lander::Owner,
        )
        .await
        .unwrap_err();

    assert_eq!(child.checking.unwrap().tier, CheckingTier::Standard);
    assert!(
        refused.to_string().contains("higher inherited tier"),
        "{refused:#}"
    );
    let task = fixture.tasks.get("task").await.unwrap();
    assert_ne!(task.state, TaskState::Ready);
    assert_eq!(task.checking.unwrap().tier, CheckingTier::Critical);
    assert!(fixture.tasks.landing("land-notes").await.is_err());
    assert_eq!(fixture.gh_calls("merge"), 0);
}

async fn reverification_blocks_shipping(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    fixture.land("task", "land-notes").await;
    fixture
        .ticked_until("land-notes", EntryState::Shipping)
        .await;
    fixture.database().execute(
        "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','verifying') WHERE id='task'", [],
    ).unwrap();

    fixture.tasks.tick_landing().await.unwrap();

    let entry = fixture.tasks.landing("land-notes").await.unwrap();
    assert_eq!(entry.state, EntryState::Failed, "{entry:?}");
    assert_eq!(fixture.gh_calls("create"), 0);
}

async fn a_raised_parent_blocks_direct_merge(mut fixture: Fixture) {
    let source = fixture.source.clone();
    fixture
        .ready_task("parent", "source", &source, PLANNED)
        .await;
    fixture.parent = Some("parent".into());
    fixture.ready(PLANNED).await;
    fixture.land("task", "land-notes").await;
    let waiting = fixture
        .ticked_until("land-notes", EntryState::Merging)
        .await;
    fixture.database().execute(
        "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.checking.tier','critical') WHERE id='parent'", [],
    ).unwrap();

    let refused = fixture
        .gates
        .merge(
            &waiting.worktree_project_id,
            MergeRequest {
                operation_id: "owner-merge".into(),
                ship_operation_id: waiting.operation("ship"),
                gate_id: waiting.gate_id.clone().unwrap(),
                expected_head: waiting.head.clone().unwrap(),
                auto: false,
                ready: true,
                subject: None,
                body: None,
            },
        )
        .await;
    fixture.tasks.tick_landing().await.unwrap();

    assert!(refused.unwrap_err().to_string().contains("inherited tier"));
    assert_eq!(fixture.task().await.state, TaskState::Verifying);
    assert_eq!(
        fixture.tasks.landing("land-notes").await.unwrap().state,
        EntryState::Failed
    );
    assert_eq!(fixture.gh_calls("merge"), 0);
}

async fn the_update_waits_while_the_task_is_not_ready(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    let source = fixture.source.clone();
    fs::write(source.join("README.md"), "upstream\n").unwrap();
    git(&source, &["commit", "--quiet", "-am", "Upstream change"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture.land("task", "land-notes").await;
    let updating = fixture
        .ticked_until("land-notes", EntryState::Updating)
        .await;
    fixture
        .database()
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','repairing') WHERE id='task'",
            [],
        )
        .unwrap();

    fixture.tasks.tick_landing().await.unwrap();
    let waiting = fixture.tasks.landing("land-notes").await.unwrap();
    fixture.tick().await;
    let invalidated = fixture.tasks.landing("land-notes").await.unwrap();

    assert_eq!(fixture.task().await.state, TaskState::Verifying);
    assert_eq!(invalidated.state, EntryState::Failed);
    assert!(invalidated.reason.unwrap().contains("verification again"));
    assert_eq!(waiting.state, EntryState::Updating);
    assert_eq!(waiting.head, updating.head);
    assert!(
        waiting
            .note
            .as_deref()
            .is_some_and(|note| note.contains("no longer ready")),
        "{waiting:?}"
    );
}

async fn removing_a_landed_worktree_while_away_is_on_is_refused_and_changes_nothing(
    fixture: Fixture,
) {
    let task = fixture.ready(PLANNED).await;
    fixture.land("task", "land-notes").await;
    assert_eq!(fixture.settle("land-notes").await, EntryState::Landed);
    let away = Away::open(fixture.sessions.store.clone()).await.unwrap();
    away.turn_on(Requester::OwnerApi).await.unwrap();

    let worktree = task.worktree.unwrap();
    let refused = fixture
        .projects
        .remove_worktree(&worktree.project_id, &worktree.id, None)
        .await
        .unwrap_err();

    assert!(
        refused.to_string().contains("the owner's alone"),
        "{refused:#}"
    );
    assert!(worktree.path.exists());
    let stored = fixture
        .projects
        .worktrees(&worktree.project_id)
        .await
        .unwrap()
        .into_iter()
        .find(|record| record.id == worktree.id)
        .unwrap();
    assert_ne!(stored.state, "removed");
    assert_ne!(stored.state, "cleanup_pending");
}

async fn a_git_failure_that_is_not_a_conflict_is_the_owners_and_returns_nothing(fixture: Fixture) {
    let task = fixture.ready(PLANNED).await;
    let source = fixture.source.clone();
    fs::write(source.join("README.md"), "upstream\n").unwrap();
    git(&source, &["commit", "--quiet", "-am", "Upstream change"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    let worktree = task.worktree.unwrap().path;
    fixture.land("task", "land-notes").await;
    let updating = fixture
        .ticked_until("land-notes", EntryState::Updating)
        .await;
    let git_dir = PathBuf::from(git(&worktree, &["rev-parse", "--absolute-git-dir"]));
    let base = git(&worktree, &["rev-parse", "HEAD^"]);
    fs::write(git_dir.join("MERGE_HEAD"), format!("{base}\n")).unwrap();

    let state = fixture.settle("land-notes").await;

    assert_eq!(state, EntryState::Failed);
    let failed = fixture.tasks.landing("land-notes").await.unwrap();
    assert!(
        failed
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("for a reason that is not the task's")),
        "{failed:?}"
    );
    assert!(!failed.returned && failed.repair.is_none(), "{failed:?}");
    assert_eq!(fixture.task().await.state, TaskState::Ready);
    assert_eq!(
        git(&worktree, &["rev-parse", "HEAD"]),
        updating.head.unwrap()
    );
    assert_eq!(fixture.gh_calls("merge"), 0);
}

async fn a_conflict_over_a_name_with_hidden_characters_reaches_every_reader_clean(
    fixture: Fixture,
) {
    let source = fixture.source.clone();
    fs::write(source.join("old.txt"), "one\ntwo\nthree\n").unwrap();
    git(&source, &["add", "old.txt"]);
    git(&source, &["commit", "--quiet", "-m", "Add the old file"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    let renamed = "new\u{e0041}\u{202e}name.txt";
    let task = fixture
        .ready_writing(
            "task",
            "source",
            &source,
            PLANNED,
            &[("old.txt", ""), ("notes.txt", "the line\n")],
        )
        .await;
    git(&source, &["mv", "old.txt", renamed]);
    git(&source, &["commit", "--quiet", "-m", "Rename the old file"]);
    git(&source, &["push", "--quiet", "origin", "main"]);
    fixture.land("task", "land-notes").await;

    let state = fixture.settle("land-notes").await;

    let failed = fixture.tasks.landing("land-notes").await.unwrap();
    assert_eq!(state, EntryState::Failed, "{failed:?}");
    let woken: String = fixture
        .database()
        .query_row(
            "SELECT reason FROM merge_train_ends_v1 WHERE entry_id='land-notes'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let feedback: String = fixture
        .database()
        .query_row(
            "SELECT json_extract(stored,'$.actions[#-1].turn.text') FROM autonomous_tasks_v1 WHERE id='task'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let is_hidden = |character: char| {
        character.is_control() && character != '\n'
            || ('\u{200b}'..='\u{200f}').contains(&character)
            || ('\u{202a}'..='\u{202e}').contains(&character)
            || ('\u{e0000}'..='\u{e007f}').contains(&character)
    };
    for text in [
        failed.reason.clone().unwrap_or_default(),
        woken,
        feedback.clone(),
    ] {
        assert!(!text.chars().any(is_hidden), "{text:?}");
    }
    assert!(feedback.contains("newname.txt"), "{feedback}");
    assert!(task.worktree.unwrap().path.join(renamed).exists());
}

async fn an_unreadable_away_switch_lands_nothing(fixture: Fixture) {
    fixture.ready(PLANNED).await;
    let land = |id: &str| LandRequest {
        id: id.into(),
        evidence: None,
    };
    fixture
        .tasks
        .land("task", land("land-notes"), Lander::Owner)
        .await
        .unwrap();
    fixture
        .database()
        .execute(
            "UPDATE away_switch_v1 SET stored='not a switch' WHERE singleton=1",
            [],
        )
        .unwrap();

    for _ in 0..4 {
        fixture.tick().await;
    }
    let refused = fixture
        .tasks
        .land("task", land("land-again"), Lander::Owner)
        .await;

    assert_eq!(
        fixture.tasks.landing("land-notes").await.unwrap().state,
        EntryState::Queued
    );
    assert!(fixture.tasks.landing("land-again").await.is_err());
    assert!(refused.is_err());
    assert_eq!(fixture.gh_calls("create"), 0);
    assert_eq!(fixture.gh_calls("merge"), 0);
}

#[test]
fn test_the_ceo_never_lands_again_while_a_push_or_merge_may_have_happened() {
    isolated_case("test_the_ceo_never_lands_again_while_a_push_or_merge_may_have_happened");
}

#[test]
fn test_the_ceo_never_lands_again_while_a_push_may_have_happened() {
    isolated_case("test_the_ceo_never_lands_again_while_a_push_may_have_happened");
}

#[test]
fn test_resume_is_refused_unless_the_worktree_holds_exactly_its_commit() {
    isolated_case("test_resume_is_refused_unless_the_worktree_holds_exactly_its_commit");
}

#[test]
fn test_a_failed_landing_resumes_from_its_committed_head() {
    isolated_case("test_a_failed_landing_resumes_from_its_committed_head");
}

#[test]
fn test_an_error_before_a_step_acts_is_retried_and_not_a_failure() {
    isolated_case("test_an_error_before_a_step_acts_is_retried_and_not_a_failure");
}

#[test]
fn test_one_projects_stuck_merge_queue_does_not_stop_another_projects_train() {
    isolated_case("test_one_projects_stuck_merge_queue_does_not_stop_another_projects_train");
}

#[test]
fn test_an_entry_past_its_deadline_becomes_uncertain_and_the_owner_can_remove_it() {
    isolated_case("test_an_entry_past_its_deadline_becomes_uncertain_and_the_owner_can_remove_it");
}

#[test]
fn test_the_squash_carries_only_the_engines_text_whatever_the_goblin_committed() {
    isolated_case("test_the_squash_carries_only_the_engines_text_whatever_the_goblin_committed");
}

#[test]
fn test_two_tasks_ride_one_train_and_the_failing_one_returns_to_its_worker() {
    isolated_case("test_two_tasks_ride_one_train_and_the_failing_one_returns_to_its_worker");
}

#[test]
fn test_a_check_that_fails_only_on_the_combined_tree_returns_the_task_before_any_merge() {
    isolated_case(
        "test_a_check_that_fails_only_on_the_combined_tree_returns_the_task_before_any_merge",
    );
}

#[test]
fn test_second_entry_is_verified_again_after_the_first_merges() {
    isolated_case("test_second_entry_is_verified_again_after_the_first_merges");
}

#[test]
fn test_the_train_update_runs_nothing_a_goblin_left_in_its_worktree() {
    isolated_case("test_the_train_update_runs_nothing_a_goblin_left_in_its_worktree");
}

#[test]
fn test_a_path_the_tip_adds_over_an_ignored_file_stops_the_update_and_keeps_the_file() {
    isolated_case(
        "test_a_path_the_tip_adds_over_an_ignored_file_stops_the_update_and_keeps_the_file",
    );
}

#[test]
fn test_hold_stops_merges_and_release_resumes_in_order() {
    isolated_case("test_hold_stops_merges_and_release_resumes_in_order");
}

#[test]
fn test_a_critical_head_waits_for_the_owner_and_a_train_update_asks_again() {
    isolated_case("test_a_critical_head_waits_for_the_owner_and_a_train_update_asks_again");
}

#[test]
fn test_the_ceo_never_lands_a_task_that_changed_an_input_of_its_gate() {
    isolated_case("test_the_ceo_never_lands_a_task_that_changed_an_input_of_its_gate");
}

#[test]
fn test_a_git_failure_that_is_not_a_conflict_is_the_owners_and_returns_nothing() {
    isolated_case("test_a_git_failure_that_is_not_a_conflict_is_the_owners_and_returns_nothing");
}

#[test]
fn test_a_conflict_over_a_name_with_hidden_characters_reaches_every_reader_clean() {
    isolated_case("test_a_conflict_over_a_name_with_hidden_characters_reaches_every_reader_clean");
}

#[test]
fn test_a_merge_onto_a_tip_that_moved_after_verification_is_reported() {
    isolated_case("test_a_merge_onto_a_tip_that_moved_after_verification_is_reported");
}

#[test]
fn test_a_tip_adding_thousands_of_files_and_paths_under_a_file_merges_or_stops_cleanly() {
    isolated_case(
        "test_a_tip_adding_thousands_of_files_and_paths_under_a_file_merges_or_stops_cleanly",
    );
}

#[test]
fn test_a_path_whose_parent_the_worktree_holds_as_a_file_stops_the_update() {
    isolated_case("test_a_path_whose_parent_the_worktree_holds_as_a_file_stops_the_update");
}

#[test]
fn test_a_tracked_file_the_tip_turns_into_a_folder_merges_without_returning_the_task() {
    isolated_case(
        "test_a_tracked_file_the_tip_turns_into_a_folder_merges_without_returning_the_task",
    );
}

#[test]
fn test_a_resumed_merge_with_conflict_markers_left_is_refused_naming_the_files() {
    isolated_case("test_a_resumed_merge_with_conflict_markers_left_is_refused_naming_the_files");
}

#[test]
fn test_markers_a_merge_of_the_tip_kept_are_refused_before_the_forge_merges() {
    isolated_case("test_markers_a_merge_of_the_tip_kept_are_refused_before_the_forge_merges");
}

#[test]
fn test_a_child_whose_parent_rose_is_verified_again_before_it_lands() {
    isolated_case("test_a_child_whose_parent_rose_is_verified_again_before_it_lands");
}

#[test]
fn test_reverification_blocks_shipping() {
    isolated_case("test_reverification_blocks_shipping");
}

#[test]
fn test_a_raised_parent_blocks_direct_merge() {
    isolated_case("test_a_raised_parent_blocks_direct_merge");
}

#[test]
fn test_the_update_waits_while_the_task_is_not_ready() {
    isolated_case("test_the_update_waits_while_the_task_is_not_ready");
}

#[test]
fn test_removing_a_landed_worktree_while_away_is_on_is_refused_and_changes_nothing() {
    isolated_case(
        "test_removing_a_landed_worktree_while_away_is_on_is_refused_and_changes_nothing",
    );
}

#[test]
fn test_an_unreadable_away_switch_lands_nothing() {
    isolated_case("test_an_unreadable_away_switch_lands_nothing");
}

#[test]
fn test_landing_keeps_the_worktree_and_removal_refuses_ignored_files_until_confirmed() {
    isolated_case(
        "test_landing_keeps_the_worktree_and_removal_refuses_ignored_files_until_confirmed",
    );
}

#[test]
fn test_ceo_lands_a_standard_task_without_owner_action() {
    isolated_case("test_ceo_lands_a_standard_task_without_owner_action");
}

#[test]
fn test_land_refuses_a_task_with_a_required_check_not_run() {
    isolated_case("test_land_refuses_a_task_with_a_required_check_not_run");
}

#[test]
fn test_land_while_away_records_the_decision() {
    isolated_case("test_land_while_away_records_the_decision");
}

#[test]
fn test_restart_mid_landing_never_repeats_a_merge() {
    isolated_case("test_restart_mid_landing_never_repeats_a_merge");
}
