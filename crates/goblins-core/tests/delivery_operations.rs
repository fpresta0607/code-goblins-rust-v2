#![cfg(unix)]

//! Offline delivery integration tests. Git pushes to a temporary bare remote;
//! immutable protocol peers simulate Herdr and GitHub CLI. PATH is supplied to
//! an isolated copy of this test executable, never changed in the parent test
//! process, so these cases can run beside the rest of the workspace suite.

mod support;

use goblins_core::{
    away::{Away, DecisionRequest, Requester, Subject},
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    gates::{CommitRequest, GateService, MergeRequest, RunGate, ShipRequest},
    integrations::IntegrationService,
    mcp::McpService,
    projects::{ProjectService, RegisterProject},
    resources::{EnforcementMode, ResourcePolicy, ResourceRequest},
    rules::{RuleDecisions, critical_merge_digest},
    session::SessionService,
    workspace::{Repo, fingerprint},
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, OnceLock},
};
use tempfile::TempDir;

const BRANCH: &str = "goblins/delivery";
const URL: &str = "https://example.invalid/acme/project/pull/1";

const GIT: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['GOBLINS_DELIVERY_ROOT'])
with (root/'git-calls.jsonl').open('a') as f:
 f.write(json.dumps({'argv':sys.argv[1:],'cwd':os.getcwd()})+'\n')
os.execv('/usr/bin/git',['/usr/bin/git',*sys.argv[1:]])
"#;

const GH: &str = r#"#!/usr/bin/python3
import json,os,stat,subprocess,sys
from pathlib import Path
root=Path(os.environ['GOBLINS_DELIVERY_ROOT'])
state_file=root/'github.json'
state=json.loads(state_file.read_text())
args=sys.argv[1:]
entry={'argv':args,'cwd':os.getcwd()}
def option(name): return args[args.index(name)+1]
if args[:2]==['pr','create']:
 body=Path(option('--body-file'))
 entry.update(body=body.read_text(),body_mode=stat.S_IMODE(body.stat().st_mode))
with (root/'gh-calls.jsonl').open('a') as f: f.write(json.dumps(entry)+'\n')
def save(): state_file.write_text(json.dumps(state))
def fail(message):
 print(message,file=sys.stderr)
 sys.exit(1)
if args[:2]==['pr','view']:
 pr=state.get('pr')
 if pr is None: fail('fixture: no pull request')
 if args[2] not in [pr['branch'],pr['url']]: fail('fixture: unknown pull request')
 print(json.dumps({key:pr.get(key) for key in option('--json').split(',')}))
elif args[:2]==['pr','create']:
 if state.get('pr') is not None: fail('fixture: duplicate PR creation')
 branch=option('--head')
 remote=subprocess.check_output(['/usr/bin/git','ls-remote','--exit-code','origin','refs/heads/'+branch],text=True).split()[0]
 state['pr']={'url':'https://example.invalid/acme/project/pull/1','branch':branch,'headRefOid':remote,'state':'OPEN','isDraft':'--draft' in args,'autoMergeRequest':None}
 save()
 if state.get('lose_create_reply'): fail('fixture: reply lost after creation')
 print(state['pr']['url'])
elif args[:2]==['pr','ready']:
 if args[2]!=state['pr']['url']: fail('fixture: wrong ready target')
 state['pr']['isDraft']=False
 save()
elif args[:2]==['pr','merge']:
 if args[2]!=state['pr']['url']: fail('fixture: wrong merge target')
 if '--auto' in args or '--admin' in args: fail('fixture: unsafe merge flag')
 if option('--match-head-commit')!=state['pr']['headRefOid']: fail('fixture: changed HEAD')
 if '--squash' not in args: fail('fixture: expected squash policy')
 state['pr']['state']=state.get('merge_result','MERGED')
 save()
 if state.get('lose_merge_reply'): fail('fixture: reply lost after merge')
else: fail('fixture: unexpected gh command')
"#;

const HERDR: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['GOBLINS_DELIVERY_ROOT'])
path=root/'terminals.json'
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def terms(): return json.loads(path.read_text()) if path.exists() else {}
for line in sys.stdin:
 r=json.loads(line); m=r['method']; p=r.get('params',{})
 if m=='hello': result={'generation':1,'version':'0.1.23','core':{'id':'delivery-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
 elif m=='terminal.run':
  t=terms(); address='t'+str(len(t)+1)
  result={'address':address,'name':p['name'],'state':'live','labels':p['labels'],'argv':p['argv'],'cwd':p['cwd'],'pid':1234,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}
  t[address]=result; path.write_text(json.dumps(t))
 elif m=='terminal.get': result=terms()[p['terminal']]
 elif m=='terminal.list': result={'terminals':[t for t in terms().values() if all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
 elif m=='terminal.read': result={'text':'fixture check','complete':True,'how':'history'}
 else: result={}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;

fn executables() -> &'static Path {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    DIRECTORY
        .get_or_init(|| {
            let directory = tempfile::tempdir().unwrap();
            for (name, source) in [("gh", GH), ("git", GIT), ("hc", HERDR)] {
                let path = directory.path().join(name);
                support::write_executable(&path, source, "500");
            }
            directory
        })
        .path()
}

fn isolated_case(name: &str) {
    if std::env::var("GOBLINS_DELIVERY_CHILD").as_deref() == Ok(name) {
        let root = PathBuf::from(std::env::var_os("GOBLINS_DELIVERY_ROOT").unwrap());
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(run_case(name, root));
        return;
    }
    // These scripts are fully written and closed before the first child is
    // started. Later cases only read them; all mutable data is per child.
    let bin = executables();
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    fs::create_dir(&home).unwrap();
    let global = home.join(".gitconfig");
    let path = std::env::join_paths([bin, Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .current_dir(root.path())
        .env_clear()
        .env("PATH", path)
        .env("HOME", home)
        .env("GOBLINS_DELIVERY_CHILD", name)
        .env("GOBLINS_DELIVERY_ROOT", root.path())
        .env("GOBLINS_DELIVERY_BIN", bin)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", global)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "isolated delivery case {name} failed:\n{}\n{}",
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
        "local Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

struct Fixture {
    root: PathBuf,
    repo: PathBuf,
    remote: PathBuf,
    head: String,
    sessions: Arc<SessionService>,
    projects: Arc<ProjectService>,
    chats: Arc<goblins_core::harness::ChatService>,
    gates: Arc<GateService>,
}

impl Fixture {
    async fn new(root: PathBuf) -> Self {
        let repo = root.join("project with spaces");
        let remote = root.join("origin bare.git");
        fs::create_dir(&repo).unwrap();
        fs::create_dir(&remote).unwrap();
        git(&repo, &["init", "--quiet", "--initial-branch", BRANCH]);
        git(&remote, &["init", "--quiet", "--bare"]);
        git(&repo, &["config", "user.name", "Fixture"]);
        git(&repo, &["config", "user.email", "fixture@example.invalid"]);
        git(&repo, &["config", "commit.gpgsign", "false"]);
        fs::write(repo.join("README.md"), "verified fixture content\n").unwrap();
        git(&repo, &["add", "README.md"]);
        git(&repo, &["commit", "--quiet", "-m", "Initial fixture"]);
        git(
            &repo,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        let fixture = Self::open(root, repo, remote).await;
        assert_eq!(fixture.pass_gate("verified").await, fixture.head);
        fixture
    }

    async fn open(root: PathBuf, repo: PathBuf, remote: PathBuf) -> Self {
        let head = git(&repo, &["rev-parse", "HEAD"]);
        fs::write(root.join("github.json"), "{}").unwrap();
        let state_dir = root.join("state");
        let hc = PathBuf::from(std::env::var_os("GOBLINS_DELIVERY_BIN").unwrap()).join("hc");
        let sessions = SessionService::open(
            &state_dir,
            &hc,
            "delivery-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(32 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let projects = ProjectService::open(sessions.store.clone(), state_dir)
            .await
            .unwrap();
        projects
            .register(RegisterProject {
                id: "project".into(),
                name: "Delivery fixture".into(),
                cwd: repo.clone(),
            })
            .await
            .unwrap();
        let chats = goblins_core::harness::ChatService::open(
            sessions.clone(),
            "/bin/true".into(),
            goblins_core::harness::Sandbox::start(Path::new("bwrap"), root.join("owner-home"))
                .await,
        )
        .await
        .unwrap();
        let gates = GateService::open(sessions.clone(), projects.clone(), chats.clone())
            .await
            .unwrap();
        Self {
            root,
            repo,
            remote,
            head,
            sessions,
            projects,
            chats,
            gates,
        }
    }

    async fn pass_gate(&self, id: &str) -> String {
        let gate = self
            .gates
            .run(
                "project",
                RunGate {
                    id: id.into(),
                    argv: vec!["/bin/true".into()],
                    resources: ResourceRequest {
                        memory_bytes: 1024 * 1024,
                        cpu_slots: 1,
                        disk_bytes: 0,
                        max_processes: 8,
                        enforcement: EnforcementMode::AdmissionOnly,
                    },
                    priority: 0,
                    environment_digest: "offline-delivery-fixture-v1".into(),
                },
            )
            .await
            .unwrap();
        self.sessions.tick().await.unwrap();
        let session = self.sessions.status(&gate.session_id).await.unwrap();
        assert_eq!(session.launch_state, "running", "{session:?}");
        let path = self.root.join("terminals.json");
        let mut terminals: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let terminal = &mut terminals[session.address.as_deref().unwrap()];
        terminal["state"] = json!("finished");
        terminal["pid"] = Value::Null;
        terminal["exit_code"] = json!(0);
        terminal["reason"] = json!("exited");
        fs::write(path, serde_json::to_vec(&terminals).unwrap()).unwrap();
        self.sessions.tick().await.unwrap();
        self.gates.tick().await.unwrap();
        let gate = self.gates.assert_fresh("project", id).await.unwrap();
        assert!(gate.verified_fingerprint.is_some());
        gate.head.unwrap()
    }

    fn own_checkout(
        &self,
        task_id: &str,
        worktree_project_id: &str,
        path: Option<&Path>,
        checking: Value,
    ) {
        let steps = [
            "verify",
            "review",
            "product_test",
            "security_review",
            "adversarial_test",
        ]
        .map(|kind| json!({"id":kind, "kind":kind, "state":"completed"}));
        let stored = json!({"record":{"id":task_id,"project_id":"source","state":"ready","updated_at_ms":1,"steps":steps,"gate_id":"verified",
            "worktree_project_id":worktree_project_id,"worktree":path.map(|path| json!({"path":path})),"checking":checking}});
        Connection::open(self.root.join("state/state.sqlite3"))
            .unwrap()
            .execute(
                "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
                params![task_id, stored.to_string()],
            )
            .unwrap();
    }

    async fn owner_decisions(&self) -> RuleDecisions {
        RuleDecisions::open(self.sessions.store.clone())
            .await
            .unwrap()
    }

    async fn refused_merge(&self, request: MergeRequest) -> String {
        let before = self.calls("gh");
        let error = self
            .gates
            .merge("project", request.clone())
            .await
            .unwrap_err()
            .to_string();
        assert_eq!(self.calls("gh"), before, "{error}");
        assert!(
            self.gates
                .merge_status("project", &request.operation_id)
                .await
                .is_err()
        );
        error
    }

    fn ship_request(&self, id: &str) -> ShipRequest {
        ShipRequest {
            operation_id: id.into(),
            gate_id: "verified".into(),
            title: format!(
                "Literal $(touch {}) and $HOME",
                self.root.join("must-not-exist").display()
            ),
            body: "First paragraph.\n\nLiteral `code`, $(not-a-command), and $HOME.\n".into(),
            draft: true,
            branch: None,
        }
    }

    fn merge_request(&self, id: &str, ship: &str) -> MergeRequest {
        MergeRequest {
            operation_id: id.into(),
            ship_operation_id: ship.into(),
            gate_id: "verified".into(),
            expected_head: self.head.clone(),
            auto: false,
            ready: true,
            subject: None,
            body: None,
        }
    }

    fn calls(&self, program: &str) -> Vec<Value> {
        fs::read_to_string(self.root.join(format!("{program}-calls.jsonl")))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn gh_count(&self, action: &str) -> usize {
        self.calls("gh")
            .iter()
            .filter(|call| call["argv"][1] == action)
            .count()
    }

    fn effects(&self) -> (usize, usize) {
        (self.calls("git").len(), self.calls("gh").len())
    }

    fn configure(&self, update: impl FnOnce(&mut Value)) {
        let path = self.root.join("github.json");
        let mut state = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        update(&mut state);
        fs::write(path, serde_json::to_vec(&state).unwrap()).unwrap();
    }
}

async fn run_case(name: &str, root: PathBuf) {
    let fixture = Fixture::new(root).await;
    match name {
        "test_ship_pushes_the_branch_the_request_names" => {
            let mut named = fixture.ship_request("ship-named");
            named.branch = Some("goblins/named".into());
            let mut default = fixture.ship_request("ship-default");
            default.branch = Some("main".into());

            let ship = fixture.gates.ship("project", named).await.unwrap();
            let refused = fixture.gates.ship("project", default).await.unwrap_err();

            assert_eq!(ship.state, "created", "{ship:?}");
            assert_eq!(
                git(&fixture.remote, &["rev-parse", "refs/heads/goblins/named"]),
                fixture.head
            );
            assert_eq!(
                git(&fixture.remote, &["for-each-ref", "--format=%(refname)"]),
                "refs/heads/goblins/named"
            );
            let create = fixture
                .calls("gh")
                .into_iter()
                .find(|call| call["argv"][1] == "create")
                .unwrap();
            assert_eq!(create["argv"][3], "goblins/named");
            assert!(refused.to_string().contains("task branch"), "{refused:#}");
        }
        "exact_sha_push_pr_reuse_and_merge_are_idempotent" => {
            let request = fixture.ship_request("ship-first");
            let ship = fixture
                .gates
                .ship("project", request.clone())
                .await
                .unwrap();
            assert_eq!(ship.state, "created");
            assert_eq!(ship.url.as_deref(), Some(URL));
            assert_eq!(ship.head, fixture.head);
            assert_eq!(
                git(
                    &fixture.remote,
                    &["rev-parse", &format!("refs/heads/{BRANCH}")]
                ),
                fixture.head
            );
            let before = fixture.effects();
            let retry = fixture
                .gates
                .ship("project", request.clone())
                .await
                .unwrap();
            assert_eq!(retry.fence, ship.fence);
            assert_eq!(fixture.effects(), before);
            let mut changed = request.clone();
            changed.title.push_str(" changed");
            assert!(fixture.gates.ship("project", changed).await.is_err());
            assert_eq!(fixture.effects(), before);

            let reused = fixture
                .gates
                .ship("project", fixture.ship_request("ship-existing"))
                .await
                .unwrap();
            assert_eq!(reused.state, "created");
            assert_eq!(reused.url, ship.url);
            assert_eq!(fixture.gh_count("create"), 1);
            let pushes: Vec<_> = fixture
                .calls("git")
                .into_iter()
                .filter(|call| call["argv"].as_array().unwrap().contains(&json!("push")))
                .collect();
            assert_eq!(pushes.len(), 2);
            for push in pushes {
                let argv = push["argv"].as_array().unwrap();
                assert_eq!(
                    argv.last().unwrap(),
                    &json!(format!("{}:refs/heads/{BRANCH}", fixture.head))
                );
                assert!(!argv.contains(&json!("--force")));
            }
            let create = fixture
                .calls("gh")
                .into_iter()
                .find(|call| call["argv"][1] == "create")
                .unwrap();
            assert_eq!(create["body"], request.body);
            assert_eq!(create["cwd"], fixture.repo.to_str().unwrap());
            assert_eq!(create["body_mode"], 0o600);
            assert!(
                create["argv"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(request.title))
            );
            assert!(
                create["argv"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("--draft"))
            );
            assert!(!fixture.root.join("must-not-exist").exists());
            assert_eq!(
                fs::read_dir(fixture.sessions.state_dir.join("shipping"))
                    .unwrap()
                    .count(),
                0
            );

            let request = fixture.merge_request("merge-first", "ship-existing");
            let merged = fixture
                .gates
                .merge("project", request.clone())
                .await
                .unwrap();
            assert_eq!(merged.state, "merged");
            assert_eq!(fixture.gh_count("ready"), 1);
            assert_eq!(fixture.gh_count("merge"), 1);
            let command = fixture
                .calls("gh")
                .into_iter()
                .find(|call| call["argv"][1] == "merge")
                .unwrap();
            assert_eq!(
                command["argv"],
                json!([
                    "pr",
                    "merge",
                    URL,
                    "--squash",
                    "--match-head-commit",
                    fixture.head
                ])
            );
            let before = fixture.effects();
            let retry = fixture
                .gates
                .merge("project", request.clone())
                .await
                .unwrap();
            assert_eq!(retry.fence, merged.fence);
            assert_eq!(retry.state, "merged");
            assert_eq!(fixture.effects(), before);
            let mut changed = request;
            changed.ready = false;
            assert!(fixture.gates.merge("project", changed).await.is_err());
            assert_eq!(fixture.effects(), before);
        }
        "stale_pr_head_blocks_merge_and_existing_pr_reuse" => {
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();
            fixture.configure(|state| state["pr"]["headRefOid"] = json!("f".repeat(40)));
            let error = fixture
                .gates
                .merge("project", fixture.merge_request("merge", "ship"))
                .await
                .unwrap_err();
            assert!(error.to_string().contains("PR HEAD changed"), "{error:#}");
            assert_eq!(fixture.gh_count("ready"), 0);
            assert_eq!(fixture.gh_count("merge"), 0);
            assert!(
                fixture
                    .gates
                    .merge_status("project", "merge")
                    .await
                    .is_err()
            );
            let request = fixture.ship_request("stale-existing-pr");
            let stopped = fixture
                .gates
                .ship("project", request.clone())
                .await
                .unwrap();
            assert_eq!(stopped.state, "uncertain");
            assert!(stopped.url.is_none());
            assert_eq!(fixture.gh_count("create"), 1);
            let before = fixture.effects();
            assert_eq!(
                fixture.gates.ship("project", request).await.unwrap().state,
                "uncertain"
            );
            assert_eq!(fixture.effects(), before);
        }
        "auto_merge_is_rejected_before_any_external_effect" => {
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();
            let before = fixture.effects();
            let mut request = fixture.merge_request("merge", "ship");
            request.auto = true;
            let error = fixture.gates.merge("project", request).await.unwrap_err();
            assert!(
                error.to_string().contains("does not arm auto-merge"),
                "{error:#}"
            );
            assert_eq!(fixture.effects(), before);
            assert!(
                fixture
                    .gates
                    .merge_status("project", "merge")
                    .await
                    .is_err()
            );
            assert_eq!(fixture.effects(), before);
        }
        "lost_pr_creation_reply_is_not_replayed_after_reopening" => {
            fixture.configure(|state| state["lose_create_reply"] = json!(true));
            let request = fixture.ship_request("ship");
            let record = fixture
                .gates
                .ship("project", request.clone())
                .await
                .unwrap();
            assert_eq!(record.state, "uncertain");
            assert_eq!(fixture.gh_count("create"), 1);
            assert_eq!(
                git(
                    &fixture.remote,
                    &["rev-parse", &format!("refs/heads/{BRANCH}")]
                ),
                fixture.head
            );
            let before = fixture.effects();
            let reopened = GateService::open(
                fixture.sessions.clone(),
                fixture.projects.clone(),
                fixture.chats.clone(),
            )
            .await
            .unwrap();
            let retry = reopened.ship("project", request).await.unwrap();
            assert_eq!(retry.state, "uncertain");
            assert_eq!(retry.fence, record.fence);
            assert_eq!(fixture.effects(), before);
        }
        "queued_merge_head_change_is_observed_without_repeating_merge" => {
            fixture.configure(|state| state["merge_result"] = json!("OPEN"));
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();
            let request = fixture.merge_request("merge", "ship");
            assert_eq!(
                fixture
                    .gates
                    .merge("project", request.clone())
                    .await
                    .unwrap()
                    .state,
                "requested"
            );
            assert_eq!(
                fixture
                    .gates
                    .merge_status("project", "merge")
                    .await
                    .unwrap()
                    .state,
                "requested"
            );
            fixture.configure(|state| state["pr"]["headRefOid"] = json!("f".repeat(40)));
            assert_eq!(
                fixture
                    .gates
                    .merge_status("project", "merge")
                    .await
                    .unwrap()
                    .state,
                "head_changed"
            );
            let before = fixture.effects();
            assert_eq!(
                fixture.gates.merge("project", request).await.unwrap().state,
                "head_changed"
            );
            assert_eq!(fixture.effects(), before);
            assert_eq!(fixture.gh_count("merge"), 1);
            assert_eq!(fixture.gh_count("ready"), 1);
        }
        "lost_merge_reply_does_not_repeat_ready_or_merge" => {
            fixture.configure(|state| state["lose_merge_reply"] = json!(true));
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();
            let request = fixture.merge_request("merge", "ship");
            let record = fixture
                .gates
                .merge("project", request.clone())
                .await
                .unwrap();
            assert_eq!(record.state, "uncertain");
            assert_eq!(fixture.gh_count("ready"), 1);
            assert_eq!(fixture.gh_count("merge"), 1);
            let before = fixture.effects();
            let reopened = GateService::open(
                fixture.sessions.clone(),
                fixture.projects.clone(),
                fixture.chats.clone(),
            )
            .await
            .unwrap();
            let retry = reopened.merge("project", request).await.unwrap();
            assert_eq!(retry.state, "uncertain");
            assert_eq!(retry.fence, record.fence);
            assert_eq!(
                reopened
                    .merge_status("project", "merge")
                    .await
                    .unwrap()
                    .state,
                "uncertain"
            );
            assert_eq!(fixture.effects(), before);
        }
        "remote_default_branch_is_refused_by_commit_and_ship" => {
            git(&fixture.repo, &["branch", "--move", "trunk"]);
            git(
                &fixture.repo,
                &[
                    "symbolic-ref",
                    "refs/remotes/origin/HEAD",
                    "refs/remotes/origin/trunk",
                ],
            );
            let commit = fixture
                .gates
                .commit(
                    "project",
                    CommitRequest {
                        operation_id: "commit".into(),
                        branch: "trunk".into(),
                        message: "Direct to default".into(),
                        expected_fingerprint: "unused".into(),
                    },
                )
                .await
                .unwrap_err();
            assert!(commit.to_string().contains("task branch"), "{commit:#}");
            let ship = fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap_err();
            assert!(ship.to_string().contains("default branch"), "{ship:#}");
            let pushes = fixture
                .calls("git")
                .into_iter()
                .filter(|call| call["argv"].as_array().unwrap().contains(&json!("push")))
                .count();
            assert_eq!(pushes, 0);
        }
        "the_remote_default_branch_is_refused_and_a_branch_named_main_is_not" => {
            let remote = fixture.remote.to_str().unwrap();
            git(
                &fixture.repo,
                &["push", "--quiet", remote, "HEAD:refs/heads/trunk"],
            );
            git(
                &fixture.remote,
                &["symbolic-ref", "HEAD", "refs/heads/trunk"],
            );
            git(
                &fixture.repo,
                &[
                    "symbolic-ref",
                    "refs/remotes/origin/HEAD",
                    "refs/remotes/origin/main",
                ],
            );
            let mut trunk = fixture.ship_request("ship-trunk");
            trunk.branch = Some("trunk".into());
            let refused = fixture.gates.ship("project", trunk).await.unwrap_err();
            assert!(
                refused.to_string().contains("default branch"),
                "{refused:#}"
            );

            let mut main = fixture.ship_request("ship-main");
            main.branch = Some("main".into());
            let shipped = fixture.gates.ship("project", main).await.unwrap();
            assert_eq!(shipped.state, "created", "{shipped:?}");
            assert_eq!(
                git(&fixture.remote, &["rev-parse", "refs/heads/main"]),
                fixture.head
            );
            let pushes: Vec<Value> = fixture
                .calls("git")
                .into_iter()
                .filter(|call| call["argv"].as_array().unwrap().contains(&json!("push")))
                .filter(|call| call["argv"].as_array().unwrap().contains(&json!("origin")))
                .collect();
            assert_eq!(pushes.len(), 1, "{pushes:?}");
            assert!(
                pushes[0]["argv"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(format!("{}:refs/heads/main", fixture.head)))
            );
        }
        "an_unreachable_remote_still_guards_main_and_master" => {
            let missing = fixture.root.join("missing origin.git");
            git(
                &fixture.repo,
                &["remote", "set-url", "origin", missing.to_str().unwrap()],
            );
            for branch in ["main", "master"] {
                let commit = fixture
                    .gates
                    .commit(
                        "project",
                        CommitRequest {
                            operation_id: format!("commit-{branch}"),
                            branch: branch.into(),
                            message: "Unknown default".into(),
                            expected_fingerprint: "unused".into(),
                        },
                    )
                    .await
                    .unwrap_err();
                assert!(commit.to_string().contains("task branch"), "{commit:#}");
            }
            let pushes = fixture
                .calls("git")
                .into_iter()
                .filter(|call| call["argv"].as_array().unwrap().contains(&json!("push")))
                .count();
            assert_eq!(pushes, 0);
        }
        "a_collision_names_the_remote_installation_and_keeps_its_commit" => {
            git(&fixture.repo, &["push", "--quiet", "origin", "HEAD:main"]);
            git(
                &fixture.remote,
                &["symbolic-ref", "HEAD", "refs/heads/main"],
            );
            let root = fixture.root.join("second");
            fs::create_dir(&root).unwrap();
            git(
                &root,
                &[
                    "clone",
                    "--quiet",
                    fixture.remote.to_str().unwrap(),
                    "source",
                ],
            );
            let repo = root.join("source");
            git(&repo, &["config", "user.name", "Fixture"]);
            git(&repo, &["config", "user.email", "fixture@example.invalid"]);
            git(&repo, &["config", "commit.gpgsign", "false"]);
            let other = Fixture::open(root, repo, fixture.remote.clone()).await;
            let origin = other.sessions.installation_id();
            let branch = format!("goblins/{:08x}/task", origin.as_fields().0);
            fs::write(other.repo.join("other.md"), "other work\n").unwrap();
            let commit = other
                .gates
                .commit(
                    "project",
                    CommitRequest {
                        operation_id: "commit".into(),
                        branch: branch.clone(),
                        message: "Other work".into(),
                        expected_fingerprint: fingerprint(&Repo::checkout(&other.repo))
                            .unwrap()
                            .digest,
                    },
                )
                .await
                .unwrap();
            assert_eq!(commit.installation_id, Some(origin));
            assert_eq!(commit.state, "committed", "{commit:?}");
            git(&other.repo, &["push", "--quiet", "origin", &branch]);
            let mut request = fixture.ship_request("collision");
            request.branch = Some(branch.clone());

            let rejected = fixture.gates.ship("project", request).await.unwrap();

            let local = fixture.sessions.installation_id();
            assert_ne!(local, origin);
            assert_eq!(rejected.installation_id, Some(local));
            assert_eq!(rejected.branch.as_ref(), Some(&branch));
            assert_eq!(rejected.state, "failed", "{rejected:?}");
            let message = rejected.error.unwrap();
            assert!(
                message.contains(&format!("installation {origin}")),
                "{message}"
            );
            assert!(!message.contains(&local.to_string()));
            assert_eq!(
                git(&fixture.remote, &["rev-parse", &branch]),
                commit.head.unwrap()
            );
            assert_eq!(fixture.gh_count("create"), 0);
        }
        "rejected_push_is_a_definite_failure_naming_the_branch" => {
            let other = fixture.root.join("other clone");
            fs::create_dir(&other).unwrap();
            git(&other, &["init", "--quiet", "--initial-branch", BRANCH]);
            git(&other, &["config", "user.name", "Other"]);
            git(&other, &["config", "user.email", "other@example.invalid"]);
            git(&other, &["config", "commit.gpgsign", "false"]);
            fs::write(other.join("other.md"), "different history\n").unwrap();
            git(&other, &["add", "other.md"]);
            git(&other, &["commit", "--quiet", "-m", "Different commit"]);
            git(
                &other,
                &[
                    "push",
                    "--quiet",
                    fixture.remote.to_str().unwrap(),
                    &format!("HEAD:refs/heads/{BRANCH}"),
                ],
            );

            let request = fixture.ship_request("ship");
            let record = fixture
                .gates
                .ship("project", request.clone())
                .await
                .unwrap();
            assert_eq!(record.state, "failed", "{record:?}");
            let message = record.error.as_deref().unwrap();
            assert!(message.contains(BRANCH), "{message}");
            assert!(message.contains("installation is unknown"), "{message}");
            assert!(
                message.contains("already exists on the remote with different commits"),
                "{message}"
            );
            assert_eq!(fixture.gh_count("create"), 0);
            let before = fixture.effects();
            let retry = fixture.gates.ship("project", request).await.unwrap();
            assert_eq!(retry.state, "failed");
            assert_eq!(fixture.effects(), before);
        }
        "the_owners_global_git_filter_applies_in_a_managed_worktree" => {
            for (key, value) in [
                ("filter.upper.clean", "tr a-z A-Z"),
                ("filter.upper.smudge", "tr A-Z a-z"),
                ("filter.upper.required", "true"),
            ] {
                git(&fixture.repo, &["config", "--global", key, value]);
            }
            fs::write(
                fixture.repo.join(".gitattributes"),
                "notes.txt filter=upper\n",
            )
            .unwrap();
            fs::write(fixture.repo.join("notes.txt"), "hello\n").unwrap();
            git(&fixture.repo, &["add", ".gitattributes", "notes.txt"]);
            git(
                &fixture.repo,
                &["commit", "--quiet", "-m", "Filtered notes"],
            );
            assert_eq!(
                git(&fixture.repo, &["cat-file", "blob", "HEAD:notes.txt"]),
                "HELLO"
            );
            let worktree = fixture
                .projects
                .create_worktree("project", "task", "HEAD")
                .await
                .unwrap();
            fixture
                .projects
                .register(RegisterProject {
                    id: "task".into(),
                    name: "Task".into(),
                    cwd: worktree.path.clone(),
                })
                .await
                .unwrap();
            let notes = worktree.path.join("notes.txt");
            assert_eq!(fs::read_to_string(&notes).unwrap(), "hello\n");
            fs::write(&notes, "hello\n").unwrap();

            let untouched = fixture.projects.changes("task").await.unwrap();

            assert_eq!(untouched.summary, "", "{untouched:?}");
            fs::write(&notes, "changed\n").unwrap();
            let expected = fingerprint(&Repo::checkout(&worktree.path)).unwrap().digest;

            let committed = fixture
                .gates
                .commit(
                    "task",
                    CommitRequest {
                        operation_id: "commit".into(),
                        branch: "goblins/upper".into(),
                        message: "Change the notes".into(),
                        expected_fingerprint: expected,
                    },
                )
                .await
                .unwrap();

            assert_eq!(committed.state, "committed", "{committed:?}");
            assert_eq!(
                git(
                    &fixture.repo,
                    &["cat-file", "blob", "goblins/upper:notes.txt"]
                ),
                "CHANGED"
            );
        }
        "test_merge_refuses_critical_head_without_owner_decision" => {
            fixture.own_checkout("sign-in-fix", "project", None, critical());
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();

            let error = fixture
                .refused_merge(fixture.merge_request("merge", "ship"))
                .await;

            assert!(error.contains("sign-in-fix"), "{error}");
            assert!(error.contains(SIGN_IN_REASON), "{error}");
            assert!(error.contains(&fixture.head), "{error}");
            assert!(
                error.contains(&critical_merge_digest(
                    "source",
                    "sign-in-fix",
                    "verified",
                    &fixture.head
                )),
                "{error}"
            );
            assert_eq!(fixture.gh_count("merge"), 0);
        }
        "test_owner_decision_is_void_after_a_new_commit" => {
            fixture.own_checkout("sign-in-fix", "project", None, critical());
            fixture
                .owner_decisions()
                .await
                .record(
                    "source",
                    &critical_merge_digest("source", "sign-in-fix", "verified", &fixture.head),
                )
                .await
                .unwrap();
            fs::write(fixture.repo.join("notes.md"), "a later change\n").unwrap();
            git(&fixture.repo, &["add", "notes.md"]);
            git(&fixture.repo, &["commit", "--quiet", "-m", "Later change"]);
            let head = fixture.pass_gate("verified-again").await;
            Connection::open(fixture.root.join("state/state.sqlite3"))
                .unwrap()
                .execute("UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.gate_id','verified-again') WHERE id='sign-in-fix'", [])
                .unwrap();
            fixture
                .gates
                .ship(
                    "project",
                    ShipRequest {
                        gate_id: "verified-again".into(),
                        ..fixture.ship_request("ship")
                    },
                )
                .await
                .unwrap();

            let error = fixture
                .refused_merge(MergeRequest {
                    gate_id: "verified-again".into(),
                    expected_head: head.clone(),
                    ..fixture.merge_request("merge", "ship")
                })
                .await;

            assert_ne!(head, fixture.head);
            assert!(error.contains(&head), "{error}");
            assert_eq!(fixture.gh_count("merge"), 0);
        }
        "test_merge_refuses_critical_worktree_registered_under_another_project" => {
            let checkout = fixture.projects.get("project").await.unwrap().cwd;
            fixture.own_checkout("untiered", "task-elsewhere", Some(&checkout), Value::Null);
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();

            let error = fixture
                .refused_merge(fixture.merge_request("merge", "ship"))
                .await;

            assert!(error.contains("untiered"), "{error}");
            assert!(error.contains("no recorded tier"), "{error}");
            assert_eq!(fixture.gh_count("merge"), 0);
        }
        "test_no_bridge_tool_or_away_decision_records_a_merge_decision" => {
            fixture.own_checkout("sign-in-fix", "project", None, critical());
            let store = fixture.sessions.store.clone();
            let away = Away::open(store.clone()).await.unwrap();
            away.turn_on(Requester::OwnerApi).await.unwrap();
            let decision = DecisionRequest {
                id: "merge-sign-in-fix".into(),
                question: "Merge the sign-in fix now?".into(),
                options: vec!["merge".into(), "wait for the owner".into()],
                decided: "merge".into(),
                evidence: "Its checks passed on the verified head.".into(),
                deletes_data: false,
                subject: Subject::Choice,
            };
            away.decide(decision.clone()).await.unwrap();
            let mcp = McpService::open(
                store.clone(),
                IntegrationService::open(store.clone()).await.unwrap(),
                fixture.projects.clone(),
            )
            .await
            .unwrap();
            let bridge = BridgeService::open(
                store,
                fixture.projects.clone(),
                mcp,
                &fixture.sessions.state_dir,
                "http://127.0.0.1:43219".into(),
            )
            .await
            .unwrap();
            let goblin = BridgeScope {
                chat_id: "goblin".into(),
                project_id: "project".into(),
                server_ids: Default::default(),
                browser_ids: Default::default(),
                read_only: false,
            };
            let digest = critical_merge_digest("source", "sign-in-fix", "verified", &fixture.head);
            for (name, arguments) in [
                (
                    "goblins_away_decide",
                    serde_json::to_value(&decision).unwrap(),
                ),
                ("goblins_rules_decision", json!({"sha256":digest})),
                ("goblins_merge_decision", json!({"sha256":digest})),
                ("goblins_owner_decision", json!({"id":"merge-sign-in-fix"})),
            ] {
                let _ = bridge
                    .call(
                        &goblin,
                        AgentToolCall {
                            name: name.into(),
                            arguments: arguments.as_object().unwrap().clone(),
                        },
                    )
                    .await;
            }
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();

            let error = fixture
                .refused_merge(fixture.merge_request("merge", "ship"))
                .await;

            assert!(error.contains("sign-in-fix"), "{error}");
            assert!(
                fixture
                    .owner_decisions()
                    .await
                    .approved("source")
                    .await
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(fixture.gh_count("merge"), 0);
        }
        "test_delivery_needs_completed_stages_and_a_ready_task" => {
            fixture.own_checkout("notes", "project", None, critical());
            let db = Connection::open(fixture.root.join("state/state.sqlite3")).unwrap();
            db.execute("UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.steps[4].state','pending') WHERE id='notes'", []).unwrap();

            let incomplete = fixture
                .gates
                .ship("project", fixture.ship_request("incomplete"))
                .await
                .unwrap_err();
            db.execute("UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.steps[4].state','completed','$.record.checking.tier','standard') WHERE id='notes'", []).unwrap();
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();
            db.execute("UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','verifying') WHERE id='notes'", []).unwrap();
            let blocked = fixture
                .refused_merge(fixture.merge_request("merge", "ship"))
                .await;

            assert!(
                incomplete
                    .to_string()
                    .contains("every required checking stage")
            );
            assert!(blocked.contains("only a ready task"), "{blocked}");
            assert_eq!(fixture.gh_count("merge"), 0);
        }
        "test_delivery_needs_the_gate_the_task_itself_passed" => {
            fixture.own_checkout("notes", "project", None, critical());
            assert_eq!(fixture.pass_gate("other").await, fixture.head);
            let mut other = fixture.ship_request("ship-other");
            other.gate_id = "other".into();

            let before = fixture.calls("gh").len();
            let refused = fixture.gates.ship("project", other).await.unwrap_err();
            let untouched = fixture.calls("gh").len();
            let shipped = fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();

            assert!(
                refused
                    .to_string()
                    .contains("the task or its merge train entry passed"),
                "{refused:#}"
            );
            assert_eq!(untouched, before);
            assert_eq!(shipped.gate_id, "verified");
        }
        "test_a_deep_task_that_skipped_its_product_test_ships" => {
            fixture.own_checkout(
                "notes",
                "project",
                None,
                json!({"tier":"deep","reasons":[],"skipped":[{"stage":"product_test","reason":"no built product to test"}]}),
            );
            Connection::open(fixture.root.join("state/state.sqlite3"))
                .unwrap()
                .execute("UPDATE autonomous_tasks_v1 SET stored=json_remove(stored,'$.record.steps[2]') WHERE id='notes'", [])
                .unwrap();

            let shipped = fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();

            assert_eq!(shipped.gate_id, "verified");
        }
        "test_standard_task_merges_without_the_owner" => {
            fixture.own_checkout(
                "readme-fix",
                "project",
                None,
                json!({"tier":"standard","reasons":[]}),
            );
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();

            let merged = fixture
                .gates
                .merge("project", fixture.merge_request("merge", "ship"))
                .await
                .unwrap();

            assert_eq!(merged.state, "merged");
            assert_eq!(fixture.gh_count("merge"), 1);
        }
        "test_recorded_owner_decision_lets_the_critical_head_merge" => {
            fixture.own_checkout("sign-in-fix", "project", None, critical());
            fixture
                .gates
                .ship("project", fixture.ship_request("ship"))
                .await
                .unwrap();
            fixture
                .refused_merge(fixture.merge_request("refused", "ship"))
                .await;
            fixture
                .owner_decisions()
                .await
                .record(
                    "source",
                    &critical_merge_digest("source", "sign-in-fix", "verified", &fixture.head),
                )
                .await
                .unwrap();

            let merged = fixture
                .gates
                .merge("project", fixture.merge_request("merge", "ship"))
                .await
                .unwrap();

            assert_eq!(merged.state, "merged");
            assert_eq!(fixture.gh_count("merge"), 1);
        }
        _ => panic!("unknown isolated delivery case"),
    }
}

const SIGN_IN_REASON: &str = "risk path src/auth/login.rs: sign-in or authentication";

fn critical() -> Value {
    json!({"tier":"critical","reasons":[SIGN_IN_REASON]})
}

#[test]
fn the_owners_global_git_filter_applies_in_a_managed_worktree() {
    isolated_case("the_owners_global_git_filter_applies_in_a_managed_worktree");
}

#[test]
fn test_ship_pushes_the_branch_the_request_names() {
    isolated_case("test_ship_pushes_the_branch_the_request_names");
}

#[test]
fn exact_sha_push_pr_reuse_and_merge_are_idempotent() {
    isolated_case("exact_sha_push_pr_reuse_and_merge_are_idempotent");
}

#[test]
fn stale_pr_head_blocks_merge_and_existing_pr_reuse() {
    isolated_case("stale_pr_head_blocks_merge_and_existing_pr_reuse");
}

#[test]
fn auto_merge_is_rejected_before_any_external_effect() {
    isolated_case("auto_merge_is_rejected_before_any_external_effect");
}

#[test]
fn lost_pr_creation_reply_is_not_replayed_after_reopening() {
    isolated_case("lost_pr_creation_reply_is_not_replayed_after_reopening");
}

#[test]
fn queued_merge_head_change_is_observed_without_repeating_merge() {
    isolated_case("queued_merge_head_change_is_observed_without_repeating_merge");
}

#[test]
fn lost_merge_reply_does_not_repeat_ready_or_merge() {
    isolated_case("lost_merge_reply_does_not_repeat_ready_or_merge");
}

#[test]
fn a_collision_names_the_remote_installation_and_keeps_its_commit() {
    isolated_case("a_collision_names_the_remote_installation_and_keeps_its_commit");
}

#[test]
fn rejected_push_is_a_definite_failure_naming_the_branch() {
    isolated_case("rejected_push_is_a_definite_failure_naming_the_branch");
}

#[test]
fn remote_default_branch_is_refused_by_commit_and_ship() {
    isolated_case("remote_default_branch_is_refused_by_commit_and_ship");
}

#[test]
fn the_remote_default_branch_is_refused_and_a_branch_named_main_is_not() {
    isolated_case("the_remote_default_branch_is_refused_and_a_branch_named_main_is_not");
}

#[test]
fn an_unreachable_remote_still_guards_main_and_master() {
    isolated_case("an_unreachable_remote_still_guards_main_and_master");
}

#[test]
fn test_merge_refuses_critical_head_without_owner_decision() {
    isolated_case("test_merge_refuses_critical_head_without_owner_decision");
}

#[test]
fn test_owner_decision_is_void_after_a_new_commit() {
    isolated_case("test_owner_decision_is_void_after_a_new_commit");
}

#[test]
fn test_merge_refuses_critical_worktree_registered_under_another_project() {
    isolated_case("test_merge_refuses_critical_worktree_registered_under_another_project");
}

#[test]
fn test_no_bridge_tool_or_away_decision_records_a_merge_decision() {
    isolated_case("test_no_bridge_tool_or_away_decision_records_a_merge_decision");
}

#[test]
fn test_delivery_needs_completed_stages_and_a_ready_task() {
    isolated_case("test_delivery_needs_completed_stages_and_a_ready_task");
}

#[test]
fn test_delivery_needs_the_gate_the_task_itself_passed() {
    isolated_case("test_delivery_needs_the_gate_the_task_itself_passed");
}

#[test]
fn test_a_deep_task_that_skipped_its_product_test_ships() {
    isolated_case("test_a_deep_task_that_skipped_its_product_test_ships");
}

#[test]
fn test_standard_task_merges_without_the_owner() {
    isolated_case("test_standard_task_merges_without_the_owner");
}

#[test]
fn test_recorded_owner_decision_lets_the_critical_head_merge() {
    isolated_case("test_recorded_owner_decision_lets_the_critical_head_merge");
}
