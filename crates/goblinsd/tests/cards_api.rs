#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    bridge::{AgentToolCall, BridgeScope},
    owner_cards::{OwnerCards, RunLimits},
    projects::ProjectService,
    resources::{ResourcePolicy, ResourceRequest},
    session::{SessionService, SessionStartRequest},
    workflow::WorkflowService,
};
use goblinsd::control::{ConnectionInfo, Control, router};
use http_body_util::BodyExt;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
for line in sys.stdin:
    req=json.loads(line); p=req['params']; method=req['method']
    state=json.loads((root/'runtime.json').read_text())
    error=None
    if method=='hello':
        if (root/'while-starting.sql').exists():
            import sqlite3
            db=sqlite3.connect(root/'state'/'state.sqlite3', timeout=10)
            db.executescript((root/'while-starting.sql').read_text()); db.commit(); db.close()
            (root/'while-starting.sql').unlink()
        result={'generation':1,'version':'0.1.23','core':{'id':'cards-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
    elif method=='terminal.run':
        result={'address':'t'+str(len(state['terminals'])+1),'name':p['name'],'state':'live','argv':p['argv'],'cwd':p['cwd'],'labels':p['labels'],'pid':1000,'exit_code':None,'reason':None,'status':{'state':'idle'},'turn':0,'reported':True}
        state['terminals'].append(result)
        state.setdefault('environments', []).append(p['env'])
    elif method=='terminal.list':
        result={'terminals':[t for t in state['terminals'] if (p.get('all') or t['state']=='live') and all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
    elif method in ['terminal.get','terminal.kill']:
        result=next((t for t in state['terminals'] if t['address']==p['terminal']),None)
        if result is None:
            error={'code':-32000,'message':'no terminal','data':{'kind':'not_found'}}
        elif method=='terminal.kill':
            result.update(state='finished',pid=None,reason='killed',exit_code=None,status=None)
    elif method=='terminal.read':
        result={'text':'asked for a name\nfixture output\n','complete':True,'how':'history'}
    else:
        result=None; error={'code':-32601,'message':'fixture method unavailable','data':{'kind':'not_found'}}
    (root/'runtime.tmp').write_text(json.dumps(state)); os.replace(root/'runtime.tmp',root/'runtime.json')
    response={'jsonrpc':'2.0','id':req['id']}
    response['error' if error else 'result']=error or result
    print(json.dumps(response),flush=True)
"#;

const INSTANCE: &str = "cards-instance";

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-cards-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    directory.path().join("hc-fixture")
}

struct Fixture {
    root: TempDir,
    project: PathBuf,
    service: Arc<SessionService>,
    app: Router,
    application: Arc<goblinsd::application::Application>,
}

impl Fixture {
    async fn new() -> Self {
        let hc = peer_executable();
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("runtime.json"), br#"{"terminals":[]}"#).unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &hc,
            "goblins-cards-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(1024 * 1024 * 1024),
                cpu_slot_budget: Some(2),
                max_concurrent_jobs: 2,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 5_000,
            },
        )
        .await
        .unwrap();
        let workflows = WorkflowService::open(service.clone()).await.unwrap();
        let application = goblinsd::application::Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            "http://127.0.0.1:32124".into(),
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows,
            connection: ConnectionInfo {
                protocol_version: 1,
                address: "127.0.0.1:32124".parse().unwrap(),
                instance: INSTANCE.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        let fixture = Self {
            root,
            project,
            service,
            app,
            application,
        };
        let (status, value) = fixture
            .call(
                "POST",
                "/v2/projects",
                Some(json!({"id":"project","name":"Project","cwd":fixture.project})),
            )
            .await;
        assert!(status.is_success(), "{value}");
        let worktree = fixture.root.path().join("worktree");
        fs::create_dir(&worktree).unwrap();
        fixture.converse("goblin-chat", &worktree);
        fixture
    }

    fn converse(&self, chat_id: &str, cwd: &Path) {
        let stored = json!({"spec":{"executable":"/usr/bin/true","cwd":cwd,"options":{"sandbox":{"mode":"project_write"}}}});
        Connection::open(self.root.path().join("state/state.sqlite3"))
            .unwrap()
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
                params![chat_id, stored.to_string()],
            )
            .unwrap();
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: &str,
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", "127.0.0.1:32124")
            .header("Origin", "http://127.0.0.1:32124")
            .header("X-Goblins-Token", token)
            .header("Content-Type", "application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(&bytes)})),
        )
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(method, path, body, INSTANCE).await
    }

    fn scope(&self, chat_id: &str, read_only: bool) -> BridgeScope {
        BridgeScope {
            chat_id: chat_id.into(),
            project_id: "project".into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only,
        }
    }

    async fn ask(&self, scope: &BridgeScope, arguments: Value) -> anyhow::Result<Value> {
        self.application.bridge.prepare(scope.clone()).await?;
        self.application
            .bridge
            .call(
                scope,
                AgentToolCall {
                    name: "goblins_run_request".into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
    }

    fn tool(&self, name: &str, body: &str) -> String {
        let folder = self.root.path().join("tools");
        fs::create_dir_all(&folder).unwrap();
        let tool = folder.join(name);
        fs::write(&tool, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
        tool.to_string_lossy().into_owned()
    }

    fn request(&self, id: &str, argv: &[&str], needs_typing: bool) -> Value {
        json!({"id":id,"argv":argv,"folder":self.project,"needs_typing":needs_typing,"why":"Build the site","changes":"Writes the dist folder"})
    }

    async fn cards(&self) -> Vec<Value> {
        let (status, listed) = self.call("GET", "/v2/cards", None).await;
        assert_eq!(status, StatusCode::OK, "{listed}");
        listed["cards"].as_array().unwrap().clone()
    }

    async fn only_card(&self) -> Value {
        let cards = self.cards().await;
        assert_eq!(cards.len(), 1, "{cards:?}");
        cards[0].clone()
    }

    fn runtime(&self) -> Value {
        serde_json::from_slice(&fs::read(self.root.path().join("runtime.json")).unwrap()).unwrap()
    }

    async fn press(&self, card: &Value) -> (StatusCode, Value) {
        self.call(
            "POST",
            &format!("/v2/cards/{}/run", card["id"].as_str().unwrap()),
            Some(json!({"digest":card["digest"],"client":"window-a"})),
        )
        .await
    }

    async fn decline(&self, card: &Value) -> (StatusCode, Value) {
        self.call(
            "POST",
            &format!("/v2/cards/{}/decline", card["id"].as_str().unwrap()),
            Some(json!({"digest":card["digest"]})),
        )
        .await
    }

    async fn restart_cards(&self) {
        let state = self.root.path().join("state");
        let projects = ProjectService::open(self.service.store.clone(), state)
            .await
            .unwrap();
        OwnerCards::open(
            self.service.store.clone(),
            projects,
            self.service.clone(),
            RunLimits::default(),
        )
        .await
        .unwrap();
    }

    fn database(&self) -> Connection {
        Connection::open(self.root.path().join("state/state.sqlite3")).unwrap()
    }

    async fn finish_terminals(&self, code: i64) {
        let mut runtime = self.runtime();
        for terminal in runtime["terminals"].as_array_mut().unwrap() {
            terminal["state"] = json!("finished");
            terminal["exit_code"] = json!(code);
            terminal["pid"] = Value::Null;
        }
        fs::write(self.root.path().join("runtime.json"), runtime.to_string()).unwrap();
        self.service.tick().await.unwrap();
        self.application.cards.tick().await.unwrap();
    }
}

#[tokio::test]
async fn a_goblin_asks_and_the_owner_runs_that_exact_request_once() {
    let f = Fixture::new().await;
    let scope = f.scope("goblin-chat", false);
    let build = f.tool("build", "echo started; echo ran >> ran.txt; echo done");
    let request = f.request("build", &[&build], false);

    let asked = f.ask(&scope, request.clone()).await.unwrap();
    let card = f.only_card().await;

    assert_eq!(asked["state"], "waiting");
    assert_eq!(card["kind"], "run");
    assert_eq!(card["state"], "waiting");
    assert_eq!(card["argv"], json!([build]));
    assert_eq!(
        card["asked_by"],
        json!({"role":"goblin","chat_id":"goblin-chat"})
    );
    assert_eq!(card["project_id"], "project");
    assert_eq!(card["notice"], "Files this command reads are not checked");
    assert_eq!(
        card["limits"],
        json!({"seconds":600,"output_bytes":1048576})
    );
    let id = card["id"].as_str().unwrap().to_owned();
    let digest = card["digest"].as_str().unwrap().to_owned();
    assert_eq!(digest.len(), 64);
    assert!(fs::read_dir(&f.project).unwrap().next().is_none());

    let (first, pressed) = f
        .call(
            "POST",
            &format!("/v2/cards/{id}/run"),
            Some(json!({"digest":digest,"client":"window-a","send_output":true})),
        )
        .await;
    let (second, again) = f
        .call(
            "POST",
            &format!("/v2/cards/{id}/run"),
            Some(json!({"digest":digest,"client":"window-b"})),
        )
        .await;
    f.application.cards.finished(&id).await;
    let ended = f.only_card().await;
    let repeated = f.ask(&scope, request).await.unwrap();

    assert_eq!(first, StatusCode::OK, "{pressed}");
    assert_eq!(second, StatusCode::OK, "{again}");
    assert_eq!(again["card"]["pressed"]["client"], "window-a");
    assert_eq!(again["card"]["pressed"]["by"], "owner");
    assert_eq!(ended["state"], "ended");
    assert_eq!(ended["end"], json!({"how":"exited","code":0}));
    assert_eq!(ended["lines"], json!(["started", "done"]));
    assert_eq!(
        fs::read_to_string(f.project.join("ran.txt")).unwrap(),
        "ran\n"
    );
    assert_eq!(repeated["state"], "ended");
    assert_eq!(repeated["lines"], json!(["started", "done"]));
}

#[tokio::test]
async fn a_changed_request_or_a_stale_press_is_refused() {
    let f = Fixture::new().await;
    let scope = f.scope("goblin-chat", false);
    f.ask(&scope, f.request("build", &["/bin/true"], false))
        .await
        .unwrap();
    let card = f.only_card().await;
    let id = card["id"].as_str().unwrap();
    let digest = card["digest"].as_str().unwrap();
    let stale = "0".repeat(64);

    let replaced = f
        .ask(&scope, f.request("build", &["/bin/false"], false))
        .await;
    let cases = [
        (
            json!({"digest":stale,"client":"window-a"}),
            StatusCode::CONFLICT,
        ),
        (json!({"digest":digest}), StatusCode::BAD_REQUEST),
        (
            json!({"digest":digest,"client":"window a"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"digest":digest,"client":"window-a","approved":true}),
            StatusCode::BAD_REQUEST,
        ),
    ];
    let mut answers = Vec::new();
    for (body, _) in &cases {
        answers.push(
            f.call("POST", &format!("/v2/cards/{id}/run"), Some(body.clone()))
                .await,
        );
    }
    let unknown = f
        .call(
            "POST",
            "/v2/cards/run-unknown/run",
            Some(json!({"digest":digest,"client":"window-a"})),
        )
        .await;

    assert!(
        replaced
            .unwrap_err()
            .to_string()
            .contains("different request")
    );
    for ((_, expected), (status, body)) in cases.iter().zip(answers) {
        assert_eq!(status, *expected, "{body}");
    }
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{}", unknown.1);
    assert_eq!(f.only_card().await["state"], "waiting");
}

#[tokio::test]
async fn a_disguised_or_out_of_place_request_is_refused_at_the_tool() {
    let f = Fixture::new().await;
    let elsewhere = tempfile::tempdir().unwrap();
    let base = f.request("build", &["/bin/true"], false);
    let with = |field: &str, value: Value| {
        let mut request = base.clone();
        request[field] = value;
        request
    };
    let right_to_left = String::from_utf16(&[0x202e]).unwrap();
    let zero_width = String::from_utf16(&[0x200b]).unwrap();
    let no_break = String::from_utf16(&[0x00a0]).unwrap();
    let bell = String::from_utf16(&[0x0007]).unwrap();
    let project = f.project.to_string_lossy().into_owned();
    let cases = [
        with("argv", json!([format!("/bin/echo{bell}")])),
        with(
            "argv",
            json!(["/bin/echo", format!("gpj.{right_to_left}exe")]),
        ),
        with("argv", json!(["/bin/echo", " leading"])),
        with("argv", json!(["/bin/echo", ""])),
        with("argv", json!([])),
        with("folder", json!(format!("{project}{zero_width}"))),
        with("folder", json!("project")),
        with("folder", json!(elsewhere.path())),
        with("why", json!("Build\nthen deploy")),
        with("changes", json!(format!("Writes{no_break}dist"))),
        with("why", json!("x".repeat(241))),
        with("approved", json!(true)),
    ];

    let mut refusals = Vec::new();
    for request in cases {
        refusals.push(f.ask(&f.scope("goblin-chat", false), request).await);
    }
    let read_only = f.ask(&f.scope("review-chat", true), base.clone()).await;

    for refusal in refusals {
        assert!(refusal.is_err(), "{refusal:?}");
    }
    assert!(read_only.is_err());
    assert!(f.cards().await.is_empty());
}

#[tokio::test]
async fn a_declined_request_never_runs_and_keeps_the_owners_note() {
    let f = Fixture::new().await;
    let build = f.tool("build", "echo ran > ran.txt");
    f.ask(
        &f.scope("goblin-chat", false),
        f.request("build", &[&build], false),
    )
    .await
    .unwrap();
    let card = f.only_card().await;
    let id = card["id"].as_str().unwrap();
    let digest = card["digest"].as_str().unwrap();

    let (declined, body) = f
        .call(
            "POST",
            &format!("/v2/cards/{id}/decline"),
            Some(json!({"digest":digest,"note":"Use the staging folder"})),
        )
        .await;
    let (pressed, _) = f
        .call(
            "POST",
            &format!("/v2/cards/{id}/run"),
            Some(json!({"digest":digest,"client":"window-a"})),
        )
        .await;
    let (hidden_note, _) = f
        .call(
            "POST",
            &format!("/v2/cards/{id}/decline"),
            Some(json!({"digest":digest,"note":format!("no{}", String::from_utf16(&[0x202e]).unwrap())})),
        )
        .await;
    let (put_away, _) = f
        .call(
            "POST",
            &format!("/v2/cards/{id}/done"),
            Some(json!({"digest":digest})),
        )
        .await;

    assert_eq!(declined, StatusCode::OK, "{body}");
    assert_eq!(body["card"]["state"], "declined");
    assert_eq!(body["card"]["note"], "Use the staging folder");
    assert_eq!(pressed, StatusCode::CONFLICT);
    assert_eq!(hidden_note, StatusCode::BAD_REQUEST);
    assert_eq!(put_away, StatusCode::OK);
    assert!(f.cards().await.is_empty());
    assert!(!f.project.join("ran.txt").exists());
}

#[tokio::test]
async fn a_command_that_needs_typing_opens_a_terminal_and_keeps_how_it_ended() {
    let f = Fixture::new().await;
    let scope = f.scope("goblin-chat", false);
    let sign_in = f.tool("sign-in", "read name");
    let request = f.request("sign-in", &[&sign_in, "now"], true);
    f.ask(&scope, request.clone()).await.unwrap();
    let card = f.only_card().await;
    let id = card["id"].as_str().unwrap().to_owned();
    let digest = card["digest"].as_str().unwrap().to_owned();
    assert!(card.get("limits").is_none());

    let (status, pressed) = f
        .call(
            "POST",
            &format!("/v2/cards/{id}/run"),
            Some(json!({"digest":digest,"client":"window-a","send_output":true})),
        )
        .await;
    let session_id = pressed["card"]["session_id"].as_str().unwrap().to_owned();
    f.service.tick().await.unwrap();
    let running = f.only_card().await;
    let terminal = f.runtime()["terminals"][0].clone();
    f.finish_terminals(3).await;
    let ended = f.only_card().await;
    let answered = f.ask(&scope, request).await.unwrap();

    assert_eq!(status, StatusCode::OK, "{pressed}");
    assert_eq!(
        answered["lines"],
        json!([]),
        "a terminal screen never goes back"
    );
    assert_eq!(running["state"], "running");
    assert_eq!(running["session_id"], session_id);
    assert_eq!(
        terminal["argv"].as_array().unwrap()[6..],
        [
            json!("sign-in"),
            json!(fs::canonicalize(&sign_in).unwrap()),
            json!("now")
        ]
    );
    assert_eq!(terminal["cwd"], json!(f.project.canonicalize().unwrap()));
    assert_eq!(ended["state"], "ended");
    assert_eq!(ended["end"], json!({"how":"exited","code":3}));
    assert_eq!(
        ended["lines"],
        json!(["asked for a name", "fixture output"])
    );
}

#[tokio::test]
async fn only_the_owner_reads_and_presses_cards_and_never_while_away() {
    let f = Fixture::new().await;
    let scope = f.scope("goblin-chat", false);
    f.ask(&scope, f.request("build", &["/bin/true"], false))
        .await
        .unwrap();
    let card = f.only_card().await;
    let id = card["id"].as_str().unwrap();
    let digest = card["digest"].as_str().unwrap();

    let (without_token, _) = f.send("GET", "/v2/cards", None, "").await;
    let (stale_token, _) = f
        .send(
            "POST",
            &format!("/v2/cards/{id}/run"),
            Some(json!({"digest":digest,"client":"window-a"})),
            "not-the-instance",
        )
        .await;
    let by_tool = f
        .application
        .bridge
        .call(
            &scope,
            AgentToolCall {
                name: "goblins_run_press".into(),
                arguments: json!({"id":id,"digest":digest})
                    .as_object()
                    .unwrap()
                    .clone(),
            },
        )
        .await;
    let (away, _) = f.call("POST", "/v2/away/on", None).await;
    let (while_away, refusal) = f
        .call(
            "POST",
            &format!("/v2/cards/{id}/run"),
            Some(json!({"digest":digest,"client":"window-a"})),
        )
        .await;

    assert!(!without_token.is_success());
    assert!(!stale_token.is_success());
    assert!(by_tool.is_err());
    assert_eq!(away, StatusCode::OK);
    assert_eq!(while_away, StatusCode::CONFLICT, "{refusal}");
    assert_eq!(f.only_card().await["state"], "waiting");
}

fn variable_names(listing: &Path) -> BTreeSet<String> {
    fs::read_to_string(listing)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, _)| name.to_owned())
        .filter(|name| {
            !["_", "PWD", "OLDPWD", "SHLVL", "TERM", "COLORTERM"].contains(&name.as_str())
        })
        .collect()
}

#[tokio::test]
async fn a_typed_command_runs_with_the_same_environment_as_a_quiet_one() {
    let f = Fixture::new().await;
    let scope = f.scope("goblin-chat", false);
    let listing = f.tool("listing", "env > \"$1\"");
    for (id, needs_typing) in [("quiet", false), ("typed", true)] {
        let file = format!("{id}.txt");
        f.ask(&scope, f.request(id, &[&listing, &file], needs_typing))
            .await
            .unwrap();
    }
    for card in f.cards().await {
        let id = card["id"].as_str().unwrap();
        let (status, pressed) = f
            .call(
                "POST",
                &format!("/v2/cards/{id}/run"),
                Some(json!({"digest":card["digest"],"client":"window-a"})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{pressed}");
        f.application.cards.finished(id).await;
    }
    f.service.tick().await.unwrap();
    let runtime = f.runtime();
    let terminal = &runtime["terminals"][0];
    let argv: Vec<&str> = terminal["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|argument| argument.as_str().unwrap())
        .collect();

    let ran = std::process::Command::new(argv[0])
        .args(&argv[1..])
        .current_dir(&f.project)
        .env_clear()
        .env("PATH", "/nowhere")
        .env("ONLY_THE_TERMINAL_HAS_THIS", "1")
        .envs(
            runtime["environments"][0]
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, value)| (name, value.as_str().unwrap())),
        )
        .status()
        .unwrap();

    assert!(ran.success());
    assert_eq!(
        variable_names(&f.project.join("typed.txt")),
        variable_names(&f.project.join("quiet.txt"))
    );
    let path_of = |name: &str| {
        fs::read_to_string(f.project.join(name))
            .unwrap()
            .lines()
            .find(|line| line.starts_with("PATH="))
            .unwrap()
            .to_owned()
    };
    assert_eq!(path_of("typed.txt"), path_of("quiet.txt"));
}

#[tokio::test]
async fn the_environment_of_a_terminal_run_is_not_saved() {
    let f = Fixture::new().await;
    let sign_in = f.tool("sign-in", "read name");
    f.ask(
        &f.scope("goblin-chat", false),
        f.request("sign-in", &[&sign_in], true),
    )
    .await
    .unwrap();
    f.press(&f.only_card().await).await;
    f.service.tick().await.unwrap();

    let saved: Vec<String> = f
        .database()
        .prepare("SELECT data FROM sessions UNION ALL SELECT payload FROM session_events")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();

    assert!(f.runtime()["environments"][0]["PATH"].is_string());
    assert!(
        saved.iter().all(|record| !record.contains("\"PATH\"")),
        "{saved:?}"
    );
    assert_eq!(f.only_card().await["state"], "running");
}

#[tokio::test]
async fn a_typed_run_with_no_room_is_withdrawn_and_never_starts_later() {
    let f = Fixture::new().await;
    for id in ["first", "second"] {
        f.service
            .start(SessionStartRequest {
                id: id.into(),
                cwd: f.project.clone(),
                argv: vec!["/usr/bin/true".into()],
                resources: ResourceRequest {
                    memory_bytes: 1024 * 1024,
                    disk_bytes: 0,
                    ..ResourceRequest::default()
                },
                priority: 0,
            })
            .await
            .unwrap();
    }
    f.service.tick().await.unwrap();
    let sign_in = f.tool("sign-in", "read name");
    f.ask(
        &f.scope("goblin-chat", false),
        f.request("sign-in", &[&sign_in], true),
    )
    .await
    .unwrap();
    let (status, pressed) = f.press(&f.only_card().await).await;

    f.tool("sign-in", "echo changed");
    f.restart_cards().await;
    f.finish_terminals(0).await;
    f.service.tick().await.unwrap();
    let after = f.only_card().await;

    assert_eq!(status, StatusCode::OK, "{pressed}");
    assert_eq!(pressed["card"]["state"], "ended", "{pressed}");
    assert_eq!(pressed["card"]["end"]["how"], "not_started", "{pressed}");
    assert_eq!(after["end"]["how"], "not_started", "{after}");
    assert_eq!(f.runtime()["terminals"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_folder_that_gains_a_writer_while_the_terminal_starts_is_refused() {
    let f = Fixture::new().await;
    let sign_in = f.tool("sign-in", "read name");
    f.ask(
        &f.scope("goblin-chat", false),
        f.request("sign-in", &[&sign_in], true),
    )
    .await
    .unwrap();
    let card = f.only_card().await;
    let writer = json!({"spec":{"executable":"/usr/bin/true","cwd":f.project,"options":{"sandbox":{"mode":"project_write"}}}});
    fs::write(
        f.root.path().join("while-starting.sql"),
        format!("INSERT INTO harness_chats(id,stored) VALUES('late-writer','{writer}');"),
    )
    .unwrap();

    let (status, pressed) = f.press(&card).await;
    f.service.tick().await.unwrap();

    assert_eq!(status, StatusCode::OK, "{pressed}");
    assert_eq!(pressed["card"]["end"]["how"], "not_started", "{pressed}");
    assert!(
        pressed["card"]["end"]["reason"]
            .as_str()
            .unwrap()
            .contains("an agent can write"),
        "{pressed}"
    );
    assert_eq!(f.runtime()["terminals"], json!([]));
}

#[tokio::test]
async fn a_run_that_had_not_started_is_withdrawn_at_startup() {
    let f = Fixture::new().await;
    let tool = f.tool("job", "true");
    for (id, needs_typing) in [("quiet", false), ("typed", true)] {
        f.ask(
            &f.scope("goblin-chat", false),
            f.request(id, &[&tool], needs_typing),
        )
        .await
        .unwrap();
    }
    f.database()
        .execute(
            "UPDATE owner_run_requests_v1 SET state='starting',
             session_id=CASE WHEN json_extract(request,'$.needs_typing') THEN 'run-lost' END",
            [],
        )
        .unwrap();

    f.restart_cards().await;
    f.service.tick().await.unwrap();

    for card in f.cards().await {
        assert_eq!(card["state"], "ended", "{card}");
        assert_eq!(card["end"]["how"], "not_started", "{card}");
    }
    assert_eq!(f.runtime()["terminals"], json!([]));
}

#[tokio::test]
async fn the_owner_declines_a_run_that_waits_or_was_withdrawn() {
    let f = Fixture::new().await;
    let scope = f.scope("goblin-chat", false);
    let tool = f.tool("job", "true");
    for id in ["withdrawn", "stranded"] {
        f.ask(&scope, f.request(id, &[&tool], false)).await.unwrap();
    }
    let cards = f.cards().await;
    fs::remove_file(&tool).unwrap();
    let (_, pressed) = f.press(&cards[0]).await;
    assert_eq!(pressed["card"]["end"]["how"], "not_started", "{pressed}");
    f.database()
        .execute(
            "UPDATE owner_run_requests_v1 SET state='starting' WHERE id=?1",
            [cards[1]["id"].as_str().unwrap()],
        )
        .unwrap();

    for card in &cards {
        let (status, declined) = f.decline(card).await;

        assert_eq!(status, StatusCode::OK, "{declined}");
        assert_eq!(declined["card"]["state"], "declined", "{declined}");
        assert!(declined["card"].get("end").is_none(), "{declined}");
    }
}

#[tokio::test]
async fn the_owner_declines_a_key_card_and_the_asker_hears_it() {
    let f = Fixture::new().await;
    let scope = f.scope("goblin-chat", false);
    let arguments = json!({"id":"hero","provider":"openrouter","why":"Make an image"});
    let ask = async || {
        f.application.bridge.prepare(scope.clone()).await.unwrap();
        let call = AgentToolCall {
            name: "goblins_ask_for_key".into(),
            arguments: arguments.as_object().unwrap().clone(),
        };
        f.application.bridge.call(&scope, call).await.unwrap()
    };
    ask().await;
    let card = f.only_card().await;
    let path = format!("/v2/cards/{}/decline", card["id"].as_str().unwrap());

    let (status, declined) = f.call("POST", &path, Some(json!({}))).await;
    let (again, _) = f.call("POST", &path, Some(json!({}))).await;
    let (unknown, _) = f
        .call("POST", "/v2/cards/key-unknown/decline", Some(json!({})))
        .await;

    assert_eq!(status, StatusCode::OK, "{declined}");
    assert_eq!(again, StatusCode::OK);
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    assert_eq!(f.cards().await, Vec::<Value>::new());
    assert_eq!(ask().await["state"], "declined");
    assert!(f.cards().await.is_empty());
}

#[tokio::test]
async fn one_conversation_holds_only_a_few_of_the_key_cards() {
    let f = Fixture::new().await;
    let scope = f.scope("goblin-chat", false);
    f.application.bridge.prepare(scope.clone()).await.unwrap();
    let ask = async |id: &str| {
        let arguments = json!({"id":id,"provider":"openrouter","why":"Make an image"});
        let call = AgentToolCall {
            name: "goblins_ask_for_key".into(),
            arguments: arguments.as_object().unwrap().clone(),
        };
        f.application.bridge.call(&scope, call).await
    };
    for id in ["one", "two", "three"] {
        ask(id).await.unwrap();
    }

    let refused = ask("four").await;
    let card = f.cards().await.remove(0);
    let path = format!("/v2/cards/{}/decline", card["id"].as_str().unwrap());
    f.call("POST", &path, Some(json!({}))).await;
    let after_a_decline = ask("four").await;

    assert!(refused.unwrap_err().to_string().contains("already wait"));
    assert!(after_a_decline.is_ok(), "{after_a_decline:?}");
}

#[tokio::test]
async fn saving_a_project_secret_keeps_it_for_every_agent_that_had_it() {
    let f = Fixture::new().await;
    let program = f.root.path().join("state/agents/claude-code/1.0.0/claude");
    let stored = json!({"spec":{"executable":program,"cwd":f.root.path().join("worktree"),"options":{"sandbox":{"mode":"project_write"}}}});
    f.database()
        .execute(
            "UPDATE harness_chats SET stored=?1 WHERE id='goblin-chat'",
            [stored.to_string()],
        )
        .unwrap();
    for (path, agents) in [
        (
            "/v2/projects/project/environment/FOR_EVERY_AGENT",
            json!([]),
        ),
        ("/v2/environment/SHARED_WITH_ANOTHER", json!(["codex"])),
    ] {
        let (status, saved) = f
            .call(
                "POST",
                path,
                Some(json!({"is_secret":false,"value":"plain","agent_ids":agents})),
            )
            .await;
        assert!(status.is_success(), "{saved}");
    }
    let scope = f.scope("goblin-chat", false);
    f.application.bridge.prepare(scope.clone()).await.unwrap();
    for name in ["FOR_EVERY_AGENT", "SHARED_WITH_ANOTHER", "NOT_SAVED_YET"] {
        let arguments = json!({"id":name,"variable":name,"why":"Charge a test card"});
        let call = AgentToolCall {
            name: "goblins_ask_for_key".into(),
            arguments: arguments.as_object().unwrap().clone(),
        };
        f.application.bridge.call(&scope, call).await.unwrap();
    }

    let mut cards: Vec<(String, Value, String)> = f
        .cards()
        .await
        .iter()
        .map(|card| {
            (
                card["need"]["variable"].as_str().unwrap().to_owned(),
                card["need"]["agent_ids"].clone(),
                card["receives"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    cards.sort_by(|one, other| one.0.cmp(&other.0));

    assert_eq!(
        cards,
        [
            (
                "FOR_EVERY_AGENT".into(),
                json!([]),
                "Every conversation in Project receives it, in place of the value saved for this project".into()
            ),
            (
                "NOT_SAVED_YET".into(),
                json!(["claude-code"]),
                "Every claude-code conversation in Project receives it".into()
            ),
            (
                "SHARED_WITH_ANOTHER".into(),
                json!(["claude-code", "codex"]),
                "Every claude-code and codex conversation in Project receives it, in place of the value all projects share".into()
            ),
        ]
    );
}

#[tokio::test]
async fn the_list_stays_within_what_the_app_reads_however_many_conversations_ask() {
    let f = Fixture::new().await;
    let worktree = f.root.path().join("worktree");
    let chats: Vec<BridgeScope> = (0..12)
        .map(|number| {
            let chat_id = format!("goblin-{number}");
            f.converse(&chat_id, &worktree);
            f.scope(&chat_id, false)
        })
        .collect();
    let ask_eight = async |scope: &BridgeScope| {
        let mut taken = 0;
        for number in 0..8 {
            let request = f.request(&format!("run-{number}"), &["/bin/true"], false);
            taken += usize::from(f.ask(scope, request).await.is_ok());
        }
        taken
    };
    let decline_all = async || {
        for card in f.cards().await {
            if card["state"] == "waiting" && card["kind"] == "run" {
                let path = format!("/v2/cards/{}/decline", card["id"].as_str().unwrap());
                f.call("POST", &path, Some(json!({"digest":card["digest"]})))
                    .await;
            }
        }
    };

    let mut first_round = 0;
    for scope in &chats[..5] {
        first_round += ask_eight(scope).await;
    }
    decline_all().await;
    for scope in &chats[5..9] {
        ask_eight(scope).await;
    }
    decline_all().await;
    ask_eight(&chats[9]).await;
    let mut keys = 0;
    for scope in &chats {
        f.application.bridge.prepare(scope.clone()).await.unwrap();
        for number in 0..8 {
            let arguments =
                json!({"id":format!("key-{number}"),"provider":"openrouter","why":"Make an image"});
            let call = AgentToolCall {
                name: "goblins_ask_for_key".into(),
                arguments: arguments.as_object().unwrap().clone(),
            };
            keys += usize::from(f.application.bridge.call(scope, call).await.is_ok());
        }
    }
    let listed = f.cards().await;

    assert_eq!(
        first_round, 32,
        "requests that wait are capped for the whole engine"
    );
    assert_eq!(
        keys, 16,
        "open key requests are capped for the whole engine"
    );
    assert_eq!(listed.len(), 64);
    assert_eq!(
        listed.iter().filter(|card| card["kind"] == "key").count(),
        16
    );
    assert_eq!(
        listed
            .iter()
            .filter(|card| card["state"] == "waiting")
            .count(),
        8
    );
}
