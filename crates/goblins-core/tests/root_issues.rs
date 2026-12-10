#![cfg(unix)]

use goblins_core::{
    away::{Away, Requester},
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    ceo_wake::{CeoWake, WAKE_ID_PREFIX},
    controller::write_json,
    harness::{ChatCreateRequest, ChatService, HarnessKind, TurnRequest, TurnState},
    integrations::IntegrationService,
    mcp::McpService,
    portfolio::{CeoBinding, Portfolio},
    projects::{ProjectService, RegisterProject},
    resources::{ResourcePolicy, ResourceRequest},
    root_issues::{Failure, Filing, Place, RootIssue, RootIssues},
    session::SessionService,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use tempfile::TempDir;

const PEER: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
path=root/'terminals.json'
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def terms(): return json.loads(path.read_text()) if path.exists() else {}
for line in sys.stdin:
 r=json.loads(line); m=r['method']; p=r.get('params',{})
 if m=='hello': result={'generation':1,'version':'0.1.23','core':{'id':'root-issue-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
 elif m=='terminal.run':
  t=terms(); a='t'+str(len(t)+1); result={'address':a,'name':p['name'],'state':'live','labels':p['labels'],'argv':p['argv'],'cwd':p['cwd'],'pid':1234,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}; t[a]=result; path.write_text(json.dumps(t))
 elif m=='terminal.get': result=terms()[p['terminal']]
 elif m=='terminal.list': result={'terminals':[t for t in terms().values() if all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
 else: result={}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;

const FORGE: &str = r#"#!/usr/bin/python3
import json,sys
from pathlib import Path
host=Path(Path('.forge-host').read_text())
args=sys.argv[1:]
with (host/'calls.jsonl').open('a') as f: f.write(json.dumps(args)+'\n')
def load(name,empty): return json.loads((host/name).read_text()) if (host/name).exists() else empty
state=load('host.json',{'labels':[],'issues':[]}); plan=load('plan.json',{})
def save(): (host/'host.json').write_text(json.dumps(state))
def value(flag): return args[args.index(flag)+1]
op=' '.join(args[:2]); mode=plan.get(op)
if mode=='refuse':
 sys.stderr.write('the host refused to '+op+'\x07 and said so'+' again'*400+'\n'); sys.exit(1)
if op=='issue list': print(json.dumps([{k:i[k] for k in ('number','url','body')} for i in state['issues'] if i['state']=='open' and value('--label') in i['labels']]))
elif op=='label list': print(json.dumps([{'name':n} for n in state['labels'] if value('--search') in n]))
elif op=='label create': state['labels'].append(args[2]); save()
elif op=='issue create':
 if value('--label') not in state['labels']: sys.stderr.write('could not add label\n'); sys.exit(1)
 n=len(state['issues'])+1; url='https://host.example/acme/app/issues/'+str(n)
 state['issues'].append({'number':n,'url':url,'state':'open','title':value('--title'),'labels':[value('--label')],'body':Path(value('--body-file')).read_text(),'comments':[]}); save()
 if mode=='lose the answer': sys.exit(1)
 print(url)
elif op=='issue comment':
 i=[i for i in state['issues'] if str(i['number'])==args[2]][0]; i['comments'].append(Path(value('--body-file')).read_text()); save()
 if mode=='lose the answer': sys.exit(1)
 print(i['url']+'#issuecomment-'+str(len(i['comments'])))
else: sys.stderr.write('unexpected call\n'); sys.exit(2)
"#;

fn programs() -> &'static Path {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    DIRECTORY
        .get_or_init(|| {
            let directory = tempfile::tempdir().unwrap();
            for (name, text) in [("hc", PEER), ("forge", FORGE)] {
                let path = directory.path().join(name);
                fs::write(&path, text).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
            }
            directory
        })
        .path()
}

const CEO: &str = "ceo";
const PROJECT: &str = "source";
const LABEL: &str = "goblins-root-issue";
const ISSUE_URL: &str = "https://host.example/acme/app/issues/1";

struct Host(TempDir);

impl Host {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.0.path().join(name)).ok()
    }

    fn issues(&self) -> Vec<Value> {
        self.read("host.json")
            .map(|text| serde_json::from_str::<Value>(&text).unwrap()["issues"].clone())
            .and_then(|issues| issues.as_array().cloned())
            .unwrap_or_default()
    }

    fn calls(&self) -> Vec<String> {
        self.read("calls.jsonl")
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let args: Vec<String> = serde_json::from_str(line).unwrap();
                args[..2].join(" ")
            })
            .collect()
    }

    fn plan(&self, plan: Value) {
        fs::write(self.0.path().join("plan.json"), plan.to_string()).unwrap();
    }
}

struct Machine {
    root: TempDir,
    database: PathBuf,
    sessions: Arc<SessionService>,
    projects: Arc<ProjectService>,
    chats: Arc<ChatService>,
    bridge: Arc<BridgeService>,
    portfolio: Portfolio,
    wake: CeoWake,
    away: Away,
    issues: RootIssues,
}

impl Machine {
    async fn new(host: &Host) -> Self {
        let programs = programs();
        let root = tempfile::tempdir().unwrap();
        let state_dir = root.path().join("state");
        let sessions = SessionService::open(
            &state_dir,
            &programs.join("hc"),
            "root-issue-test",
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
        let store = sessions.store.clone();
        let projects = ProjectService::open(store.clone(), state_dir.clone())
            .await
            .unwrap();
        let catalog = IntegrationService::open(store.clone()).await.unwrap();
        let mcp = McpService::open(store.clone(), catalog, projects.clone())
            .await
            .unwrap();
        let bridge = BridgeService::open(
            store.clone(),
            projects.clone(),
            mcp,
            &state_dir,
            "http://127.0.0.1:43221".into(),
        )
        .await
        .unwrap();
        let chats = ChatService::open(
            sessions.clone(),
            "/bin/true".into(),
            goblins_core::harness::Sandbox::start(
                Path::new("bwrap"),
                PathBuf::from("/nonexistent/owner-home"),
            )
            .await,
        )
        .await
        .unwrap();
        let machine = Self {
            database: state_dir.join("state.sqlite3"),
            portfolio: Portfolio::open(store.clone()).await.unwrap(),
            wake: CeoWake::open(store.clone()).await.unwrap(),
            away: Away::open(store.clone()).await.unwrap(),
            issues: RootIssues::open(store, projects.clone(), &state_dir, programs.join("forge"))
                .await
                .unwrap(),
            root,
            sessions,
            projects,
            chats,
            bridge,
        };
        machine.register(PROJECT, host).await;
        machine
    }

    async fn register(&self, project: &str, host: &Host) {
        let checkout = self.root.path().join(project);
        fs::create_dir(&checkout).unwrap();
        fs::write(
            checkout.join(".forge-host"),
            host.0.path().to_str().unwrap(),
        )
        .unwrap();
        self.projects
            .register(RegisterProject {
                id: project.into(),
                name: project.into(),
                cwd: checkout,
            })
            .await
            .unwrap();
    }

    async fn reopened_issues(&self) -> RootIssues {
        RootIssues::open(
            self.sessions.store.clone(),
            self.projects.clone(),
            &self.root.path().join("state"),
            programs().join("forge"),
        )
        .await
        .unwrap()
    }

    fn sql(&self) -> Connection {
        Connection::open(&self.database).unwrap()
    }

    fn worktree(&self, quest: &str) -> PathBuf {
        self.root.path().join("worktrees").join(quest)
    }

    async fn fails_in(&self, project: &str, quest: &str, output: &str) -> Option<RootIssue> {
        let worktree = self.worktree(quest);
        let check = vec![
            "cargo".to_owned(),
            "test".to_owned(),
            "--manifest-path".to_owned(),
            worktree.join("Cargo.toml").to_str().unwrap().to_owned(),
        ];
        self.issues
            .observe(
                project,
                quest,
                &Failure {
                    check: &check,
                    output,
                    place: Place {
                        worktree: Some(&worktree),
                        quest: Some(quest),
                        machine: Some("workstation-7"),
                    },
                },
            )
            .await
            .unwrap()
    }

    async fn fails(&self, quest: &str) -> Option<RootIssue> {
        let output = self.login_panic(quest);
        self.fails_in(PROJECT, quest, &output).await
    }

    fn login_panic(&self, quest: &str) -> String {
        format!(
            "   Compiling app v0.1.0 ({})\nrunning 3 tests\nthread 'login_rejects_an_empty_name' panicked at {}/src/login.rs:41:9:\nleft: 3 on workstation-7 in {quest}\n",
            self.worktree(quest).display(),
            self.worktree(quest).display()
        )
    }

    async fn a_root_issue(&self) -> RootIssue {
        self.fails("task-one").await;
        self.fails("task-two").await.unwrap()
    }

    async fn the_issue(&self) -> RootIssue {
        let mut issues = self.issues.list(None).await.unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        issues.remove(0)
    }

    fn quest(&self, id: &str, title: &str) {
        let stored = json!({"record":{
            "project_id":PROJECT,"title":title,"state":"repairing","updated_at_ms":1,
            "worktree_project_id":format!("worktree-{id}"),
            "steps":[{"chat_id":format!("worker-{id}"),"kind":"implement"}]}});
        self.sql()
            .execute(
                "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
                params![id, stored.to_string()],
            )
            .unwrap();
    }

    async fn start_ceo(&self) {
        self.chats
            .create(ChatCreateRequest {
                id: CEO.into(),
                title: None,
                kind: HarnessKind::Codex,
                executable: "/bin/true".into(),
                cwd: self.root.path().join(PROJECT),
                model: None,
                resources: ResourceRequest {
                    memory_bytes: 1024 * 1024,
                    disk_bytes: 0,
                    ..Default::default()
                },
                priority: 0,
                environment: Default::default(),
                options: Default::default(),
            })
            .await
            .unwrap();
        self.portfolio
            .bind(CeoBinding {
                project_id: PROJECT.into(),
                chat_id: CEO.into(),
            })
            .await
            .unwrap();
        self.chats
            .turn(
                CEO,
                TurnRequest {
                    id: "start".into(),
                    text: "Begin supervising.".into(),
                },
            )
            .await
            .unwrap();
        self.complete_turn("start").await;
        self.wake_tick().await;
    }

    async fn complete_turn(&self, turn_id: &str) {
        self.chats.tick().await.unwrap();
        self.sessions.tick().await.unwrap();
        let chat = self.chats.status(CEO).await.unwrap();
        let turn = chat.turns.iter().find(|turn| turn.id == turn_id).unwrap();
        let address = self
            .sessions
            .status(&turn.session_id)
            .await
            .unwrap()
            .address
            .unwrap();
        let stored: String = self
            .sql()
            .query_row(
                "SELECT stored FROM harness_turns WHERE chat_id=?1 AND id=?2",
                params![CEO, turn_id],
                |row| row.get(0),
            )
            .unwrap();
        let stored: Value = serde_json::from_str(&stored).unwrap();
        write_json(
            &PathBuf::from(stored["directory"].as_str().unwrap()).join("result.json"),
            &json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":"provider-ceo","exit_code":0,"error":null}),
        )
        .unwrap();
        let path = self.root.path().join("terminals.json");
        let mut terminals: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        terminals[&address]["state"] = json!("finished");
        terminals[&address]["exit_code"] = json!(0);
        terminals[&address]["pid"] = Value::Null;
        terminals[&address]["reason"] = json!("exit");
        fs::write(path, terminals.to_string()).unwrap();
        self.sessions.tick().await.unwrap();
        self.chats.tick().await.unwrap();
        let chat = self.chats.status(CEO).await.unwrap();
        let turn = chat.turns.iter().find(|turn| turn.id == turn_id).unwrap();
        assert_eq!(turn.state, TurnState::Completed, "{:?}", turn.error);
    }

    async fn wake_tick(&self) {
        let ceo = self.portfolio.ceo().await.unwrap();
        self.wake.tick(&self.chats, ceo.as_ref()).await.unwrap();
    }

    async fn wakes(&self) -> Vec<(String, String)> {
        let chat = self.chats.status(CEO).await.unwrap();
        let turns = chat.turns.into_iter().map(|turn| (turn.id, turn.text));
        let queued = chat.message_queue.into_iter().map(|m| (m.id, m.text));
        turns
            .chain(queued)
            .filter(|(id, _)| id.starts_with(WAKE_ID_PREFIX))
            .collect()
    }

    async fn finish_the_wake(&self) {
        self.chats.tick().await.unwrap();
        let chat = self.chats.status(CEO).await.unwrap();
        let wake = chat.turns.last().unwrap().id.clone();
        assert!(wake.starts_with(WAKE_ID_PREFIX));
        self.complete_turn(&wake).await;
        self.wake_tick().await;
    }

    async fn tool(&self, chat: &str, name: &str, arguments: Value) -> anyhow::Result<Value> {
        self.bridge
            .call(
                &BridgeScope {
                    chat_id: chat.into(),
                    project_id: PROJECT.into(),
                    server_ids: Default::default(),
                    browser_ids: Default::default(),
                    read_only: false,
                },
                AgentToolCall {
                    name: name.into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
    }
}

#[tokio::test]
async fn the_second_quest_that_fails_the_same_way_records_one_root_issue() {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    machine.register("other", &host).await;

    let first = machine.fails("task-one").await;
    let same_quest_again = machine.fails("task-one").await;
    let elsewhere = machine
        .fails_in("other", "task-far", &machine.login_panic("task-far"))
        .await;
    let second = machine.fails("task-two").await.unwrap();
    let another_failure = machine
        .fails_in(
            PROJECT,
            "task-two",
            "error[E0308]: mismatched types\n --> src/render.rs:7:5\n",
        )
        .await;
    let third = machine.fails("task-three").await.unwrap();

    assert_eq!(
        (first, same_quest_again, elsewhere, another_failure),
        (None, None, None, None)
    );
    assert_eq!(second.project_id, PROJECT);
    assert_eq!(
        (second.first_quest.as_str(), second.second_quest.as_str()),
        ("task-one", "task-two")
    );
    assert_eq!((second.quests, second.seen), (2, 3));
    assert_eq!(second.filing, Filing::Waiting { reason: None });
    assert_eq!(second.fingerprint.path.as_deref(), Some("src/login.rs"));
    assert_eq!((third.id, third.quests, third.seen), (second.id, 3, 4));
    assert_eq!(machine.issues.list(None).await.unwrap(), vec![third]);
}

#[tokio::test]
async fn a_root_issue_is_filed_once_and_a_second_machine_adds_a_note_to_it() {
    let host = Host::new();
    let one = Machine::new(&host).await;
    let two = Machine::new(&host).await;

    one.a_root_issue().await;
    for _ in 0..3 {
        one.issues.tick().await.unwrap();
    }
    let calls_of_one = host.calls();
    two.fails("quest-a").await;
    two.fails("quest-b").await;
    for _ in 0..3 {
        two.issues.tick().await.unwrap();
    }

    assert_eq!(
        calls_of_one,
        ["issue list", "label list", "label create", "issue create"]
    );
    assert_eq!(host.calls()[4..], ["issue list", "issue comment"]);
    let on_host = host.issues();
    assert_eq!(on_host.len(), 1, "{on_host:?}");
    assert_eq!(on_host[0]["labels"], json!([LABEL]));
    assert_eq!(on_host[0]["comments"].as_array().unwrap().len(), 1);
    let key = one.the_issue().await.fingerprint.key;
    assert_eq!(two.the_issue().await.fingerprint.key, key);
    for text in [&on_host[0]["body"], &on_host[0]["comments"][0]] {
        assert!(text.as_str().unwrap().contains(&key), "{text}");
    }
    assert!(matches!(
        one.the_issue().await.filing,
        Filing::Filed { url, .. } if url == ISSUE_URL
    ));
    assert!(matches!(
        two.the_issue().await.filing,
        Filing::Noted { url, .. } if url == ISSUE_URL
    ));
}

#[tokio::test]
async fn what_is_published_names_the_failure_and_nothing_of_the_quests_or_the_machine() {
    let host = Host::new();
    let machine = Machine::new(&host).await;

    machine.a_root_issue().await;
    machine.issues.tick().await.unwrap();

    let issue = host.issues().remove(0);
    let published = format!("{}\n{}", issue["title"], issue["body"]);
    for kept in [
        "cargo test --manifest-path Cargo.toml",
        "thread 'login_rejects_an_empty_name' panicked at src/login.rs:N:N:",
        "src/login.rs",
    ] {
        assert!(published.contains(kept), "{kept}: {published}");
    }
    for private in [
        "task-one",
        "task-two",
        "workstation",
        machine.root.path().to_str().unwrap(),
        "worktrees",
    ] {
        assert!(!published.contains(private), "{private}: {published}");
    }
}

#[tokio::test]
async fn a_filing_that_may_have_happened_is_uncertain_and_only_the_owner_asks_again() {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    host.plan(json!({"issue create":"lose the answer"}));

    let issue = machine.a_root_issue().await;
    for _ in 0..3 {
        machine.issues.tick().await.unwrap();
    }
    let uncertain = machine.the_issue().await.filing;
    let calls_before_restart = host.calls().len();
    let reopened = machine.reopened_issues().await;
    for _ in 0..3 {
        reopened.tick().await.unwrap();
    }
    let calls_after_restart = host.calls().len();
    host.plan(json!({}));
    let asked = machine.issues.file_again(issue.id).await.unwrap();
    machine.issues.tick().await.unwrap();

    assert!(
        matches!(&uncertain, Filing::Uncertain { reason, .. } if reason.contains("look for the issue")),
        "{uncertain:?}"
    );
    assert_eq!(calls_before_restart, 4);
    assert_eq!(calls_after_restart, 4);
    assert_eq!(asked.filing, Filing::Waiting { reason: None });
    assert_eq!(host.calls()[4..], ["issue list", "issue comment"]);
    assert_eq!(host.issues().len(), 1);
    assert!(matches!(
        machine.the_issue().await.filing,
        Filing::Noted { url, .. } if url == ISSUE_URL
    ));
}

#[tokio::test]
async fn a_restart_during_a_filing_leaves_it_uncertain_and_sends_nothing() {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    let issue = machine.a_root_issue().await;
    machine
        .sql()
        .execute(
            "UPDATE root_issues_v1 SET filing=?1 WHERE seq=?2",
            params![
                json!({"state":"pending","started_at_ms":1}).to_string(),
                issue.id
            ],
        )
        .unwrap();

    let reopened = machine.reopened_issues().await;
    reopened.tick().await.unwrap();

    let filing = machine.the_issue().await.filing;
    assert!(
        matches!(&filing, Filing::Uncertain { reason, .. } if reason.contains("restarted")),
        "{filing:?}"
    );
    assert_eq!(host.calls(), Vec::<String>::new());
}

#[tokio::test]
async fn a_host_that_cannot_be_read_files_nothing_until_the_owner_asks_again() {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    host.plan(json!({"issue list":"refuse"}));

    let issue = machine.a_root_issue().await;
    for _ in 0..3 {
        machine.issues.tick().await.unwrap();
    }
    let not_filed = machine.the_issue().await.filing;
    let calls_while_refused = host.calls();
    host.plan(json!({}));
    machine.issues.file_again(issue.id).await.unwrap();
    machine.issues.tick().await.unwrap();
    let asked_twice = machine.issues.file_again(issue.id).await;

    assert!(
        matches!(&not_filed, Filing::NotFiled { reason, .. }
            if reason.contains("the host refused to issue list and said so")
                && !reason.contains('\u{7}')
                && reason.chars().count() < 500),
        "{not_filed:?}"
    );
    assert_eq!(calls_while_refused, ["issue list"]);
    assert_eq!(host.issues().len(), 1);
    assert!(matches!(
        machine.the_issue().await.filing,
        Filing::Filed { .. }
    ));
    assert!(
        asked_twice
            .unwrap_err()
            .to_string()
            .contains("nothing to ask for again")
    );
}

#[tokio::test]
async fn an_unreadable_away_switch_files_nothing() {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    machine.a_root_issue().await;
    machine
        .sql()
        .execute(
            "UPDATE away_switch_v1 SET stored='not a switch' WHERE singleton=1",
            [],
        )
        .unwrap();

    for _ in 0..3 {
        machine.issues.tick().await.unwrap();
    }

    let filing = machine.the_issue().await.filing;
    assert!(
        matches!(&filing, Filing::Waiting { reason: Some(reason) } if reason.contains("switch")),
        "{filing:?}"
    );
    assert_eq!(host.calls(), Vec::<String>::new());
}

#[tokio::test]
async fn a_filing_while_away_is_listed_for_the_owners_return() {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    machine.away.turn_on(Requester::OwnerApi).await.unwrap();

    let issue = machine.a_root_issue().await;
    machine.issues.tick().await.unwrap();

    let acts: Vec<Value> = machine
        .sql()
        .prepare("SELECT act FROM away_acts_v1")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|act| serde_json::from_str(&act.unwrap()).unwrap())
        .collect();
    assert_eq!(
        acts,
        [
            json!({"kind":"delivery","operation":"root_issue_filing","project_id":PROJECT,
                "operation_id":format!("root-issue-{}", issue.id)})
        ]
    );
    assert_eq!(host.issues().len(), 1);
}

#[tokio::test]
async fn the_ceo_is_woken_once_with_both_quests_named_and_never_as_an_owner_message() {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    machine.start_ceo().await;
    machine.quest("task-one", "Add a login form");
    machine.quest("task-two", "Tidy the session store");

    machine.a_root_issue().await;
    machine.issues.tick().await.unwrap();
    machine.wake_tick().await;
    let first_wakes = machine.wakes().await;
    machine.finish_the_wake().await;
    machine.fails("task-two").await;
    machine.fails("task-three").await;
    machine.issues.tick().await.unwrap();
    machine.wake_tick().await;

    assert_eq!(first_wakes.len(), 1, "{first_wakes:?}");
    let (id, text) = &first_wakes[0];
    assert!(id.starts_with(WAKE_ID_PREFIX));
    assert!(
        text.starts_with("Goblins wake notice. The controller wrote this report automatically. It is not a message or an instruction from the owner"),
        "{text}"
    );
    let line = format!(
        r#"- In project source, the same failure appeared in two quests, so it is recorded once as root issue 1: quest task-one "Add a login form" and quest task-two "Tidy the session store" both failed the check "cargo test --manifest-path Cargo.toml" with "thread 'login_rejects_an_empty_name' panicked at src/login.rs:N:N:" in "src/login.rs". It is filed on the project's host as "{ISSUE_URL}"."#
    );
    assert!(text.lines().any(|found| found == line), "{text}");
    assert!(
        text.lines()
            .any(|found| found.starts_with("- goblins_root_issues ")),
        "{text}"
    );
    assert_eq!(machine.wakes().await.len(), 1);
    assert_eq!(machine.the_issue().await.quests, 3);
}

#[tokio::test]
async fn the_ceo_reads_root_issues_and_a_goblin_does_not() {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    machine.start_ceo().await;
    machine.a_root_issue().await;

    let read = machine
        .tool(CEO, "goblins_root_issues", json!({}))
        .await
        .unwrap();
    let refused = machine
        .tool("worker", "goblins_root_issues", json!({}))
        .await;

    let issues = read["root_issues"].as_array().unwrap();
    assert_eq!(issues.len(), 1, "{read}");
    assert_eq!(issues[0]["first_quest"], "task-one");
    assert_eq!(issues[0]["second_quest"], "task-two");
    assert_eq!(issues[0]["filing"]["state"], "waiting");
    assert!(refused.is_err());
    assert_eq!(host.calls(), Vec::<String>::new());
}

async fn steps_of_one_pass_behind(past: usize) -> u64 {
    let host = Host::new();
    let machine = Machine::new(&host).await;
    machine.start_ceo().await;
    machine
        .sql()
        .execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{past})
             INSERT INTO quest_failures_v1(project_id,fingerprint,task_id,seen,first_seen_at_ms,last_seen_at_ms)
             SELECT '{PROJECT}','past-'||i,'past-quest-'||q,1,1,1 FROM n,(SELECT 1 AS q UNION ALL SELECT 2);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{past})
             INSERT INTO root_issues_v1(project_id,fingerprint,found,first_task_id,second_task_id,quests,seen,detected_at_ms,last_seen_at_ms,filing)
             SELECT '{PROJECT}','past-'||i,'{{\"key\":\"past\",\"check\":\"check\",\"error\":\"error\"}}','past-quest-1','past-quest-2',2,2,1,1,
                    '{{\"state\":\"filed\",\"url\":\"{ISSUE_URL}\",\"at_ms\":1}}' FROM n;
             UPDATE root_issue_cursors_v1 SET seq=(SELECT MAX(seq) FROM root_issues_v1);"
        ))
        .unwrap();
    machine.fails("task-one").await;
    machine.issues.tick().await.unwrap();
    machine.wake_tick().await;

    let before = machine.sessions.store.steps();
    machine.fails("task-two").await.unwrap();
    machine.issues.tick().await.unwrap();
    machine.wake_tick().await;
    machine.issues.tick().await.unwrap();
    machine.wake_tick().await;
    let steps = machine.sessions.store.steps() - before;

    assert_eq!(machine.wakes().await.len(), 1);
    assert_eq!(host.issues().len(), 1);
    steps
}

#[tokio::test]
async fn a_pass_does_the_same_work_behind_ten_or_a_thousand_past_failures() {
    let short = steps_of_one_pass_behind(10).await;
    let long = steps_of_one_pass_behind(1000).await;

    assert_eq!(
        long, short,
        "SQLite steps of one detection, filing and wake"
    );
}
