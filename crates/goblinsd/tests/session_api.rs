#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{resources::ResourcePolicy, session::SessionService, workflow::WorkflowService};
use goblinsd::control::{ConnectionInfo, Control, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

// An isolated protocol peer, not a coding agent. It records requested mutations
// so the API tests can distinguish enqueueing from actually starting a terminal.
const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys
from pathlib import Path
# SessionService passes <fixture root>/<state directory>/herdr explicitly.
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
for line in sys.stdin:
    req=json.loads(line); p=req['params']; method=req['method']
    state=json.loads((root/'runtime.json').read_text())
    error=None
    if method=='hello':
        result={'generation':1,'version':'0.1.23','core':{'id':'api-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
    elif (root/'unavailable').exists():
        sys.exit(7)
    elif method=='terminal.run':
        result={'address':'t'+str(len(state['terminals'])+1),'name':p['name'],'state':'live','argv':p['argv'],'cwd':p['cwd'],'labels':p['labels'],'pid':1000,'exit_code':None,'reason':None,'status':{'state':'idle'},'turn':0,'reported':True}
        state['terminals'].append(result)
    elif method=='terminal.list':
        result={'terminals':[t for t in state['terminals'] if (p.get('all') or t['state']=='live') and all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
    elif method in ['terminal.get','terminal.kill']:
        result=next((t for t in state['terminals'] if t['address']==p['terminal']),None)
        if result is None:
            error={'code':-32000,'message':'no terminal','data':{'kind':'not_found'}}
        elif method=='terminal.kill':
            result.update(state='finished',pid=None,reason='killed',exit_code=None,status=None)
    elif method=='terminal.send':
        state['sends'].append(p['text']); result={'status':'idle','turn':len(state['sends']),'started':True}
    elif method=='terminal.read':
        result={'text':'fixture output','complete':True,'how':'history'}
    elif method=='terminal.interrupt':
        result={'outcome':'stopped','key':'esc'}
    else:
        result=None; error={'code':-32601,'message':'fixture method unavailable','data':{'kind':'not_found'}}
    (root/'runtime.tmp').write_text(json.dumps(state)); os.replace(root/'runtime.tmp',root/'runtime.json')
    if method=='terminal.send' and (root/'lose-send-reply').exists():
        sys.exit(9)
    response={'jsonrpc':'2.0','id':req['id']}
    response['error' if error else 'result']=error or result
    print(json.dumps(response),flush=True)
"#;

struct Fixture {
    root: TempDir,
    project: PathBuf,
    service: Arc<SessionService>,
    workflows: Arc<WorkflowService>,
    app: Router,
    application: Arc<goblinsd::application::Application>,
    control: Control,
}

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-api-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    // All executable writes finish before any fixture can start a service
    // probe or peer. Configuration and runtime records remain per test.
    directory.path().join("hc-fixture")
}

impl Fixture {
    async fn new() -> Self {
        let hc = peer_executable();
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("runtime.json"),
            br#"{"terminals":[],"sends":[]}"#,
        )
        .unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let ui = root.path().join("web");
        fs::create_dir(&ui).unwrap();
        fs::write(
            ui.join("index.html"),
            "<!doctype html><html><head></head><body>Home</body></html>",
        )
        .unwrap();
        fs::write(root.path().join("secret.txt"), "not a web asset").unwrap();
        symlink(root.path().join("secret.txt"), ui.join("escape.txt")).unwrap();
        let assets = ui.join("assets");
        fs::create_dir(&assets).unwrap();
        fs::write(assets.join("app.js"), "/* built asset */").unwrap();
        fs::write(assets.join(".env"), "not a web asset").unwrap();
        fs::write(ui.join("notes.txt"), "not a build asset").unwrap();
        fs::File::create(assets.join("oversized.js"))
            .unwrap()
            .set_len(16 * 1024 * 1024 + 1)
            .unwrap();
        symlink(root.path().join("secret.txt"), assets.join("escape.js")).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &hc,
            "goblins-api-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(16 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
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
            "http://127.0.0.1:32123".into(),
        )
        .await
        .unwrap();
        let control = Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: workflows.clone(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: "127.0.0.1:32123".parse().unwrap(),
                instance: "test-instance-token".into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: Some(ui),
        };
        let app = router(control.clone());
        Self {
            root,
            project,
            service,
            workflows,
            app,
            application,
            control,
        }
    }
    fn start(&self, id: &str) -> Value {
        json!({"id":id,"cwd":self.project,"argv":["/bin/echo",id],"resources":{"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"},"priority":0})
    }
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", "127.0.0.1:32123")
            .header("Origin", "http://127.0.0.1:32123")
            .header("X-Goblins-Token", "test-instance-token")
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
    fn runtime(&self) -> Value {
        serde_json::from_slice(&fs::read(self.root.path().join("runtime.json")).unwrap()).unwrap()
    }

    async fn register(&self) {
        let (status, value) = self
            .call(
                "POST",
                "/v2/projects",
                Some(json!({"id":"project","name":"Project","cwd":self.project})),
            )
            .await;
        assert!(status.is_success(), "{value}");
    }
    fn git(&self, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.project)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().into()
    }
    fn repository(&self) {
        self.git(&["init", "-q"]);
        self.git(&["config", "user.name", "Fixture"]);
        self.git(&["config", "user.email", "fixture@example.invalid"]);
        fs::write(self.project.join("code.txt"), "first\n").unwrap();
        self.git(&["add", "code.txt"]);
        self.git(&["commit", "-qm", "base"]);
    }
    async fn finish_sessions(&self, code: i64) {
        let mut runtime = self.runtime();
        for terminal in runtime["terminals"].as_array_mut().unwrap() {
            terminal["state"] = json!("finished");
            terminal["exit_code"] = json!(code);
            terminal["pid"] = Value::Null;
        }
        fs::write(self.root.path().join("runtime.json"), runtime.to_string()).unwrap();
        self.service.tick().await.unwrap();
        self.application.gates.tick().await.unwrap();
    }
}

#[tokio::test]
async fn quick_connect_profiles_are_project_scoped_and_attempts_are_idempotent() {
    let f = Fixture::new().await;
    f.register().await;
    let base = "/v2/projects/project/quick-connect/ssh";
    let profile = json!({"id":"test-host","label":"Test host","hostname":"host.example","username":"worker","port":22});
    let (status, value) = f.call("POST", base, Some(profile.clone())).await;
    assert!(status.is_success(), "{value}");
    assert_eq!(value["hosts"][0]["profile"], profile);
    let (status, _) = f.call("POST", base, Some(json!({"id":"bad","label":"Bad","hostname":"-oProxyCommand=bad","username":"worker","port":22}))).await;
    assert!(!status.is_success());
    let (status, _) = f
        .call("GET", "/v2/projects/unregistered/quick-connect/ssh", None)
        .await;
    assert!(!status.is_success());
    if std::path::Path::new("/usr/bin/ssh").is_file() {
        let path = format!("{base}/test-host/open");
        let body = json!({"operation_id":"ssh-11111111-1111-4111-8111-111111111111"});
        let (status, first) = f.call("POST", &path, Some(body.clone())).await;
        assert!(status.is_success(), "{first}");
        let (status, second) = f.call("POST", &path, Some(body)).await;
        assert!(status.is_success(), "{second}");
        assert_eq!(first["session"]["id"], second["session"]["id"]);
        assert_eq!(f.service.list().await.unwrap().len(), 1);
        let reopened = goblins_core::integrations::ssh::SshConnections::open(
            f.application.projects.clone(),
            f.service.clone(),
        )
        .await
        .unwrap();
        let hosts = reopened.list("project").await.unwrap();
        assert_eq!(hosts[0].attempts.len(), 1);
        assert!(hosts[0].attempts[0].session_exists);
    }
    let (status, _) = f
        .call("POST", &format!("{base}/test-host/revoke"), Some(json!({})))
        .await;
    assert!(status.is_success());
    let (status, _) = f
        .call(
            "POST",
            &format!("{base}/test-host/open"),
            Some(json!({"operation_id":"ssh-22222222-2222-4222-8222-222222222222"})),
        )
        .await;
    assert!(!status.is_success());
}

#[tokio::test]
async fn native_chat_routes_all_three_vendors_through_server_owned_configuration() {
    let f = Fixture::new().await;
    f.register().await;
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    let profiles=[("claude","claude_code"),("codex","codex"),("pi","pi")].into_iter().map(|(id,vendor)|json!({"id":id,"label":id,"enabled":true,"vendor":vendor,"protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","mcp_tools"]})).collect::<Vec<_>>();
    let (status, updated) = f
        .call(
            "POST",
            "/v2/catalog",
            Some(
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":profiles}}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    for id in ["claude", "codex", "pi"] {
        let body = json!({"id":format!("chat-{id}"),"project_id":"project","selection":{"mode":"explicit","profile_id":id}});
        let (status, value) = f.call("POST", "/v2/chats", Some(body.clone())).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        let (status, repeated) = f.call("POST", "/v2/chats", Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{repeated}");
        assert_eq!(value["chat"]["id"], repeated["chat"]["id"]);
        let path = f
            .service
            .state_dir
            .join("bridges")
            .join(format!("chat-{id}"))
            .join("bridge.json");
        let descriptor: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_ne!(descriptor["capability_token"], "test-instance-token");
        assert!(
            !value
                .to_string()
                .contains(descriptor["capability_token"].as_str().unwrap())
        );
    }
    let binding = json!({"project_id":"project","chat_id":"chat-codex"});
    for _ in 0..2 {
        let (status, saved) = f
            .call("POST", "/v2/portfolio/ceo", Some(binding.clone()))
            .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["ceo"], binding);
    }
    let (status, _) = f
        .call(
            "POST",
            "/v2/portfolio/ceo",
            Some(json!({"project_id":"project","chat_id":"chat-claude"})),
        )
        .await;
    assert!(!status.is_success());
    assert_eq!(
        f.call("GET", "/v2/portfolio/ceo", None).await.1["ceo"],
        binding
    );
    let descriptor: Value = serde_json::from_slice(
        &fs::read(f.service.state_dir.join("bridges/chat-codex/bridge.json")).unwrap(),
    )
    .unwrap();
    let plan = json!({"id":"ceo-proposed","title":"Proposed work","max_active":1,"nodes":[{"id":"work","task":{"project_id":"project","title":"work","instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}}]});
    let body =
        json!({"name":"goblins_propose_graph","arguments":{"id":"plan-request","plan":plan}});
    let request = Request::builder()
        .method("POST")
        .uri("/v2/agent/tools/call")
        .header("Host", "127.0.0.1:32123")
        .header("Origin", "http://127.0.0.1:32123")
        .header(
            "Authorization",
            format!(
                "Bearer {}",
                descriptor["capability_token"].as_str().unwrap()
            ),
        )
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let proposals = f.call("GET", "/v2/portfolio/proposals", None).await.1;
    assert_eq!(proposals["proposals"][0]["plan_id"], "ceo-proposed");
    let id = proposals["proposals"][0]["id"].as_str().unwrap();
    let saved = f
        .call("GET", &format!("/v2/portfolio/proposals/{id}"), None)
        .await
        .1;
    assert_eq!(saved["proposal"]["spec"]["id"], "ceo-proposed");
    assert_eq!(
        f.call("GET", "/v2/portfolio/plans", None).await.1["plans"],
        json!([])
    );
    let (status, value) = f
        .call(
            "POST",
            "/v2/chats/chat-codex/turns",
            Some(json!({"id":"turn-1","text":"Implement a test"})),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{value}");
    assert_eq!(value["turn"]["state"], "queued");
    let (status, _) = f
        .call(
            "POST",
            "/v2/chats/chat-codex/turns",
            Some(json!({"id":"turn-1","text":"Different instruction"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = f
        .call(
            "POST",
            "/v2/catalog",
            Some(json!({"expected_revision":catalog["revision"],"document":{"harnesses":[]}})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

impl Fixture {
    async fn bridge_token(&self, chat: &str) -> String {
        let path = self
            .application
            .bridge
            .prepare(goblins_core::bridge::BridgeScope {
                chat_id: chat.into(),
                project_id: "project".into(),
                server_ids: Default::default(),
                browser_ids: Default::default(),
                read_only: false,
            })
            .await
            .unwrap();
        let descriptor: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        descriptor["capability_token"].as_str().unwrap().to_owned()
    }

    async fn as_agent(&self, token: &str, uri: &str, body: Value) -> StatusCode {
        let request = Request::builder()
            .method("POST")
            .uri(uri)
            .header("Host", "127.0.0.1:32123")
            .header("Origin", "http://127.0.0.1:32123")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.app.clone().oneshot(request).await.unwrap().status()
    }

    fn database(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.service.state_dir.join("state.sqlite3")).unwrap()
    }

    fn chats_bridge_token(&self, chat: &str) -> String {
        let path = self
            .service
            .state_dir
            .join("bridges")
            .join(chat)
            .join("bridge.json");
        let descriptor: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        descriptor["capability_token"].as_str().unwrap().to_owned()
    }

    async fn codex_chat(&self, id: &str) {
        self.codex_chat_in(id, json!({})).await;
    }

    async fn codex_chat_in(&self, id: &str, sandbox: Value) {
        let (_, catalog) = self.call("GET", "/v2/catalog", None).await;
        let profile = json!({"id":"codex","label":"codex","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","mcp_tools"]});
        let (status, updated) = self
            .call(
                "POST",
                "/v2/catalog",
                Some(json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{updated}");
        let mut body = json!({"id":id,"project_id":"project","selection":{"mode":"explicit","profile_id":"codex"}});
        if !sandbox.is_null() && sandbox != json!({}) {
            body["sandbox"] = sandbox;
        }
        let (status, created) = self.call("POST", "/v2/chats", Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{created}");
    }
}

#[tokio::test]
async fn a_plan_chats_bridge_only_reads_and_a_chat_made_plan_loses_its_writes() {
    let f = Fixture::new().await;
    f.register().await;
    f.codex_chat_in("chat-plan", json!({"mode": "project_readonly"}))
        .await;
    f.codex_chat("chat-work").await;
    let plan_token = f.chats_bridge_token("chat-plan");
    let work_token = f.chats_bridge_token("chat-work");
    let ask = |id: &str| {
        json!({"name": "goblins_ask_owner",
               "arguments": {"id": id, "prompt": "Ship it?", "choices": ["Yes", "No"], "recommended": 0}})
    };

    let plan = f
        .as_agent(&plan_token, "/v2/agent/tools/call", ask("plan-asks"))
        .await;
    let work = f
        .as_agent(&work_token, "/v2/agent/tools/call", ask("work-asks"))
        .await;
    f.database()
        .execute(
            "UPDATE harness_chats SET stored=json_set(stored,'$.spec.options.sandbox.mode','project_readonly') WHERE id='chat-work'",
            [],
        )
        .unwrap();
    let narrowed = f
        .as_agent(&work_token, "/v2/agent/tools/call", ask("work-asks-again"))
        .await;

    assert!(
        !plan.is_success(),
        "a Plan chat's bridge cannot ask the owner"
    );
    assert!(work.is_success(), "a standard chat's bridge still can");
    assert!(
        !narrowed.is_success(),
        "a live token narrows when its chat becomes Plan"
    );
}

#[tokio::test]
async fn the_owners_command_is_refused_when_it_holds_a_credential() {
    let f = Fixture::new().await;
    f.register().await;
    f.codex_chat("chat-secrets").await;
    let route = "/v2/chats/chat-secrets/commands";
    let token = ["gh", "p_"].concat() + &"a1".repeat(18);

    let (refused, reason) = f
        .call(
            "POST",
            route,
            Some(json!({"id": "with-token", "command": format!("curl -H 'X-Token: {token}' example.org")})),
        )
        .await;
    let (plain, _) = f
        .call(
            "POST",
            route,
            Some(json!({"id": "plain", "command": "curl -H \"Authorization: Bearer $TOKEN\" example.org"})),
        )
        .await;
    let stored: i64 = f
        .database()
        .query_row(
            "SELECT count(*) FROM chat_commands_v1 WHERE id='with-token'",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(refused, StatusCode::BAD_REQUEST, "{reason}");
    assert!(
        reason["error"]
            .as_str()
            .unwrap()
            .contains("Settings' environment variables"),
        "{reason}"
    );
    assert!(!reason.to_string().contains(&token));
    assert_eq!(stored, 0, "a refused command is not recorded");
    assert_eq!(
        plain,
        StatusCode::ACCEPTED,
        "a variable's name is not a credential"
    );
}

#[tokio::test]
async fn working_outside_the_sandbox_is_granted_only_on_the_owners_route_never_through_a_bridge() {
    let f = Fixture::new().await;
    f.register().await;
    let capability = f.bridge_token("goblin").await;

    let by_route = f
        .as_agent(
            &capability,
            "/v2/chats/chat-full/outside-sandbox",
            json!({"cwd": f.project}),
        )
        .await;
    let by_tool = f
        .as_agent(
            &capability,
            "/v2/agent/tools/call",
            json!({"name": "goblins_grant_outside_sandbox", "arguments": {"chat_id": "chat-full"}}),
        )
        .await;
    let before = goblins_core::state::now_ms();
    let (status, granted) = f
        .call(
            "POST",
            "/v2/chats/chat-full/outside-sandbox",
            Some(json!({"cwd": f.project})),
        )
        .await;

    assert_eq!(by_route, StatusCode::FORBIDDEN);
    assert!(!by_tool.is_success());
    assert_eq!(status, StatusCode::OK, "{granted}");
    assert_eq!(granted["grant"]["chat_id"], "chat-full");
    assert!(granted["grant"]["granted_at_ms"].as_i64().unwrap() >= before);
}

#[tokio::test]
async fn a_chat_asks_first_until_its_owner_chooses_and_full_access_is_never_an_agents_or_away() {
    let f = Fixture::new().await;
    f.register().await;
    f.codex_chat("chat-modes").await;
    let capability = f.bridge_token("chat-modes").await;
    let mode = "/v2/chats/chat-modes/permission-mode";

    let (_, created) = f.call("GET", "/v2/chats/chat-modes", None).await;
    let (missing, _) = f
        .call(
            "POST",
            "/v2/chats/nobody/permission-mode",
            Some(json!({"mode": "supervised"})),
        )
        .await;
    let (unnamed, _) = f.call("POST", mode, Some(json!({"mode": "never"}))).await;
    let (accepted, edits) = f
        .call("POST", mode, Some(json!({"mode": "auto_accept_edits"})))
        .await;
    let by_route = f
        .as_agent(&capability, mode, json!({"mode": "full_access"}))
        .await;
    let by_tool = f
        .as_agent(
            &capability,
            "/v2/agent/tools/call",
            json!({"name": "goblins_set_permission_mode", "arguments": {"chat_id": "chat-modes", "mode": "full_access"}}),
        )
        .await;
    let (away_on, _) = f.call("POST", "/v2/away/on", None).await;
    let (while_away, refused) = f
        .call("POST", mode, Some(json!({"mode": "full_access"})))
        .await;
    let (away_off, _) = f.call("POST", "/v2/away/off", None).await;
    let (chosen, full) = f
        .call("POST", mode, Some(json!({"mode": "full_access"})))
        .await;
    let (_, chat) = f.call("GET", "/v2/chats/chat-modes", None).await;

    assert_eq!(created["chat"]["permissions"]["mode"], "supervised");
    assert_eq!(created["chat"]["sandbox"], "project_write");
    assert_eq!(missing, StatusCode::NOT_FOUND);
    assert!(unnamed.is_client_error());
    assert_eq!(accepted, StatusCode::OK, "{edits}");
    assert_eq!(edits["permissions"]["mode"], "auto_accept_edits");
    assert_eq!(by_route, StatusCode::FORBIDDEN);
    assert!(!by_tool.is_success());
    assert!(away_on.is_success() && away_off.is_success());
    assert_eq!(while_away, StatusCode::CONFLICT, "{refused}");
    assert_eq!(chosen, StatusCode::OK, "{full}");
    assert_eq!(chat["chat"]["permissions"]["mode"], "full_access");
}

#[tokio::test]
async fn the_owners_command_runs_under_the_chats_sandbox_and_is_recorded_once() {
    let f = Fixture::new().await;
    f.register().await;
    f.codex_chat("chat-commands").await;
    let route = "/v2/chats/chat-commands/commands";
    let body = json!({"id": "command-1", "command": "echo hi"});

    let (started, first) = f.call("POST", route, Some(body.clone())).await;
    let (repeated, again) = f.call("POST", route, Some(body)).await;
    let (changed, _) = f
        .call(
            "POST",
            route,
            Some(json!({"id": "command-1", "command": "rm -rf build"})),
        )
        .await;
    let (empty, _) = f
        .call(
            "POST",
            route,
            Some(json!({"id": "command-2", "command": "  "})),
        )
        .await;
    let (missing, _) = f
        .call(
            "POST",
            "/v2/chats/nobody/commands",
            Some(json!({"id": "command-3", "command": "ls"})),
        )
        .await;
    let (session, _) = f.call("GET", "/v2/sessions/command-1", None).await;
    let stored: String = rusqlite::Connection::open(f.service.state_dir.join("state.sqlite3"))
        .unwrap()
        .query_row(
            "SELECT stored FROM chat_commands_v1 WHERE chat_id='chat-commands' AND id='command-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    let argv: Vec<&str> = stored["session"]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap())
        .collect();
    let cwd = f.project.canonicalize().unwrap();
    let cwd = cwd.to_str().unwrap();

    assert_eq!(started, StatusCode::ACCEPTED, "{first}");
    assert_eq!(first["command"]["session_id"], "command-1");
    assert_eq!(first["command"]["sandbox"], "project_write");
    assert_eq!(repeated, StatusCode::ACCEPTED);
    assert_eq!(first, again);
    assert_eq!(changed, StatusCode::CONFLICT);
    assert_eq!(empty, StatusCode::BAD_REQUEST);
    assert_eq!(missing, StatusCode::NOT_FOUND);
    assert_eq!(session, StatusCode::OK);
    assert!(argv[0].ends_with("bwrap"), "{argv:?}");
    assert!(argv.windows(3).any(|part| part == ["--bind", cwd, cwd]));
    assert_eq!(argv[argv.len() - 3..], ["bash", "-lc", "echo hi"]);
}

#[tokio::test]
async fn tool_stores_change_only_on_the_owners_route_and_never_hold_the_home_or_the_state() {
    let f = Fixture::new().await;
    f.register().await;
    let path = f
        .application
        .bridge
        .prepare(goblins_core::bridge::BridgeScope {
            chat_id: "goblin".into(),
            project_id: "project".into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only: false,
        })
        .await
        .unwrap();
    let descriptor: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let capability = descriptor["capability_token"].as_str().unwrap();
    let by_capability = Request::builder()
        .method("POST")
        .uri("/v2/tool-stores")
        .header("Host", "127.0.0.1:32123")
        .header("Origin", "http://127.0.0.1:32123")
        .header("Authorization", format!("Bearer {capability}"))
        .header("Content-Type", "application/json")
        .body(Body::from(json!({"path": f.project}).to_string()))
        .unwrap();
    let state = f.root.path().join("state").canonicalize().unwrap();
    let home = std::env::var("HOME").unwrap();
    let tools = tempfile::Builder::new()
        .prefix(".goblins-test-tools-")
        .tempdir_in(&home)
        .unwrap();
    let tools = tools.path().canonicalize().unwrap();

    let by_bridge = f.app.clone().oneshot(by_capability).await.unwrap();
    let mut refused = Vec::new();
    for folder in [
        json!(state.join("agents")),
        json!(state),
        json!(home),
        json!("/"),
        json!("/proc"),
        json!(f.project),
    ] {
        refused.push(
            f.call("POST", "/v2/tool-stores", Some(json!({"path": folder})))
                .await,
        );
    }
    let (added_status, added) = f
        .call("POST", "/v2/tool-stores", Some(json!({"path": tools})))
        .await;
    let (removed_status, removed) = f
        .call(
            "POST",
            "/v2/tool-stores/remove",
            Some(json!({"path": tools})),
        )
        .await;

    assert_eq!(by_bridge.status(), StatusCode::FORBIDDEN);
    for (status, answer) in &refused {
        assert_eq!(*status, StatusCode::BAD_REQUEST, "{answer}");
    }
    assert_eq!(added_status, StatusCode::OK, "{added}");
    let owner_stores = |list: &Value| -> Vec<Value> {
        list["tool_stores"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|store| store["source"] == "owner")
            .map(|store| store["path"].clone())
            .collect()
    };
    assert_eq!(owner_stores(&added), [json!(tools)]);
    assert_eq!(removed_status, StatusCode::OK, "{removed}");
    assert!(owner_stores(&removed).is_empty());
}
#[tokio::test]
async fn scoped_agent_endpoint_cannot_use_the_full_controller_token_or_mutate_other_projects() {
    let f = Fixture::new().await;
    f.register().await;
    let path = f
        .application
        .bridge
        .prepare(goblins_core::bridge::BridgeScope {
            chat_id: "scoped".into(),
            project_id: "project".into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only: false,
        })
        .await
        .unwrap();
    let descriptor: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let call = |token: &str, args: Value| {
        Request::builder()
            .method("POST")
            .uri("/v2/agent/tools/call")
            .header("Host", "127.0.0.1:32123")
            .header("Origin", "http://127.0.0.1:32123")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(Body::from(args.to_string()))
            .unwrap()
    };
    let body = json!({"name":"goblins_context_list","arguments":{}});
    let response = f
        .app
        .clone()
        .oneshot(call("test-instance-token", body.clone()))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let token = descriptor["capability_token"].as_str().unwrap();
    let response = f.app.clone().oneshot(call(token, body)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = f
        .app
        .clone()
        .oneshot(call(
            token,
            json!({"name":"goblins_context_list","arguments":{"project_id":"other"}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let proposal = json!({"name":"goblins_propose_graph","arguments":{"id":"unassigned","plan":{"id":"proposal","title":"Unassigned","max_active":1,"nodes":[{"id":"work","task":{"project_id":"project","title":"work","instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}}]}}});
    let response = f.app.clone().oneshot(call(token, proposal)).await.unwrap();
    assert!(!response.status().is_success());
    assert_eq!(
        f.call("GET", "/v2/portfolio/proposals", None).await.1["proposals"],
        json!([])
    );
    let question = json!({"name":"goblins_ask_owner","arguments":{"id":"build","prompt":"Which build?","choices":["Release"],"recommended":0}});
    let response = f.app.clone().oneshot(call(token, question)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let cards = f.call("GET", "/v2/questions", None).await.1;
    let id = cards["questions"][0]["id"].as_str().unwrap();
    let (status, _) = f
        .call(
            "POST",
            &format!("/v2/projects/project/questions/{id}/answer"),
            Some(json!({"kind":"choice","index":0})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let reply = f
        .app
        .clone()
        .oneshot(call(
            token,
            json!({"name":"goblins_owner_decision","arguments":{"id":"build"}}),
        ))
        .await
        .unwrap();
    let body = axum::body::to_bytes(reply.into_body(), 8192).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["answer"]["index"],
        0
    );
    let response=f.app.clone().oneshot(call(token,json!({"name":"goblins_mcp_call","arguments":{"server_id":"outside","tool":"send","operation_id":"send","approved":true}}))).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn verification_rejects_changed_files_and_commit_invalidates_the_previous_head_receipt() {
    let f = Fixture::new().await;
    f.repository();
    f.register().await;
    let gate = |id| json!({"id":id,"argv":["/bin/true"],"resources":{"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"}});
    let (status, value) = f
        .call("POST", "/v2/projects/project/gates", Some(gate("changed")))
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    f.service.tick().await.unwrap();
    fs::write(f.project.join("code.txt"), "changed\n").unwrap();
    f.finish_sessions(0).await;
    let (_, value) = f
        .call("GET", "/v2/projects/project/gates/changed", None)
        .await;
    assert_eq!(value["gate"]["status"], "stale");
    f.call("POST", "/v2/projects/project/gates", Some(gate("fresh")))
        .await;
    f.service.tick().await.unwrap();
    f.finish_sessions(0).await;
    let (_, value) = f
        .call("GET", "/v2/projects/project/gates/fresh", None)
        .await;
    assert_eq!(value["gate"]["status"], "passed");
    let body = json!({"operation_id":"commit-1","branch":"goblins/task","message":"feat: implement task\n\nDetailed message.","expected_fingerprint":value["gate"]["verified_fingerprint"]});
    let (status, value) = f
        .call("POST", "/v2/projects/project/commit", Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["commit"]["state"], "committed", "{value}");
    assert_eq!(f.git(&["log", "-1", "--format=%s"]), "feat: implement task");
    assert_eq!(f.git(&["symbolic-ref", "--short", "HEAD"]), "goblins/task");
    let (_, repeat) = f
        .call("POST", "/v2/projects/project/commit", Some(body))
        .await;
    assert_eq!(value, repeat);
    assert!(
        f.application
            .gates
            .assert_fresh("project", "fresh")
            .await
            .is_err()
    );
    let (status,_)=f.call("POST","/v2/projects/project/ship",Some(json!({"operation_id":"ship-old","gate_id":"fresh","title":"Task","body":"Body","draft":true}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn gate_cancellation_prevents_a_queued_command_from_later_launching() {
    let f = Fixture::new().await;
    f.repository();
    f.register().await;
    let (status, value) = f
        .call(
            "POST",
            "/v2/projects/project/gates",
            Some(json!({"id":"cancel","argv":["/bin/true"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let (status, value) = f
        .call(
            "POST",
            "/v2/projects/project/gates/cancel/cancel",
            Some(json!({"operation_id":"cancel-op"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["gate"]["status"], "cancelled");
    f.service.tick().await.unwrap();
    f.application.gates.tick().await.unwrap();
    assert!(f.runtime()["terminals"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn preview_policy_is_limited_to_registered_origins_and_diagnostics_report_acp_driver() {
    let f = Fixture::new().await;
    f.register().await;
    let (_, snapshot) = f.call("GET", "/v2/catalog", None).await;
    let mut document = snapshot["document"].clone();
    document["browsers"] = json!([{"id":"preview","label":"Preview","enabled":true,"kind":"preview","url":"http://127.0.0.1:5173/"}]);
    let (status, value) = f
        .call(
            "POST",
            "/v2/catalog",
            Some(json!({"expected_revision":snapshot["revision"],"document":document})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let response = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/")
                .header("Host", "127.0.0.1:32123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let policy = response
        .headers()
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(policy.contains("frame-src http://127.0.0.1:5173;"));
    assert!(!policy.contains("frame-src *"));
    let (_, doctor) = f.call("GET", "/v2/doctor", None).await;
    assert_eq!(doctor["features"]["acp_driver"], true);
    assert_eq!(doctor["features"]["remote_execution_nodes"], false);
}

#[tokio::test]
async fn authentication_covers_bootstrap_mutations_and_read_only_data() {
    let f = Fixture::new().await;
    let cases = [
        ("GET", "/v2/sessions", "127.0.0.1:32123", None, None, None),
        (
            "GET",
            "/v2/resources",
            "attacker.example:32123",
            None,
            Some("test-instance-token"),
            None,
        ),
        (
            "GET",
            "/",
            "127.0.0.1:32123",
            Some("https://attacker.example"),
            None,
            None,
        ),
        (
            "GET",
            "/",
            "127.0.0.1:32123",
            None,
            None,
            Some("cross-site"),
        ),
        (
            "POST",
            "/v2/sessions",
            "127.0.0.1:32123",
            None,
            Some("test-instance-token"),
            None,
        ),
        (
            "GET",
            "/v2/sessions",
            "127.0.0.1:32123",
            None,
            Some("old-token"),
            None,
        ),
    ];
    for (method, path, host, origin, token, fetch_site) in cases {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", host);
        if let Some(value) = origin {
            request = request.header("Origin", value);
        }
        if let Some(value) = token {
            request = request.header("X-Goblins-Token", value);
        }
        if let Some(value) = fetch_site {
            request = request.header("Sec-Fetch-Site", value);
        }
        let response = f
            .app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(!String::from_utf8_lossy(&body).contains("test-instance-token"));
    }
    let home = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/")
                .header("Host", "127.0.0.1:32123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(home.status(), StatusCode::OK);
    assert_eq!(home.headers()["cache-control"], "no-store");
    assert!(
        home.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    let html = String::from_utf8(
        home.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(!html.contains("test-instance-token"));
    assert_eq!(
        f.call("GET", "/escape.txt", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.call("GET", "/assets/app.js", None).await.0,
        StatusCode::OK
    );
    for path in [
        "/notes.txt",
        "/assets/.env",
        "/assets/escape.js",
        "/assets/oversized.js",
    ] {
        assert_eq!(
            f.call("GET", path, None).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(
        f.call("GET", "/../secret.txt", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.call("GET", "/v2/not-a-route", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn queue_is_durable_and_http_reports_conflicts_without_claiming_verified_work() {
    let f = Fixture::new().await;
    let (status, first) = f.call("POST", "/v2/sessions", Some(f.start("first"))).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(first["session"]["launch_state"], "queued");
    assert_eq!(first["session"]["verification"], "not_run");
    assert_eq!(f.runtime()["terminals"].as_array().unwrap().len(), 0);
    assert_eq!(
        f.call("POST", "/v2/sessions", Some(f.start("second")))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    f.service.tick().await.unwrap();
    let (_, one) = f.call("GET", "/v2/sessions/first", None).await;
    assert_eq!(one["session"]["launch_state"], "running", "{one}");
    let (_, two) = f.call("GET", "/v2/sessions/second", None).await;
    assert_eq!(two["session"]["launch_state"], "queued");
    assert!(
        two["session"]["queue_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["code"] == "concurrency")
    );
    assert_eq!(
        f.call("POST", "/v2/sessions", Some(f.start("first")))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    let mut different = f.start("first");
    different["argv"] = json!(["/bin/echo", "different"]);
    assert_eq!(
        f.call("POST", "/v2/sessions", Some(different)).await.0,
        StatusCode::CONFLICT
    );
    let send = json!({"operation_id":"send-once","text":"hello"});
    assert_eq!(
        f.call("POST", "/v2/sessions/first/send", Some(send.clone()))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        f.call("POST", "/v2/sessions/first/send", Some(send))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        f.call(
            "POST",
            "/v2/sessions/first/send",
            Some(json!({"operation_id":"send-once","text":"changed"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(f.runtime()["sends"], json!(["hello"]));
    let (_, cancelled) = f
        .call(
            "POST",
            "/v2/sessions/second/kill",
            Some(json!({"operation_id":"cancel-second"})),
        )
        .await;
    assert_eq!(cancelled["session"]["launch_state"], "cancelled");
    let mut runtime = f.runtime();
    runtime["terminals"][0]["state"] = json!("finished");
    runtime["terminals"][0]["exit_code"] = json!(0);
    runtime["terminals"][0]["reason"] = json!("exited");
    runtime["terminals"][0]["status"] = Value::Null;
    fs::write(f.root.path().join("runtime.json"), runtime.to_string()).unwrap();
    f.service.tick().await.unwrap();
    let (_, finished) = f.call("GET", "/v2/sessions/first", None).await;
    assert_eq!(finished["session"]["launch_state"], "finished");
    assert_eq!(finished["session"]["verification"], "not_run");
    assert_eq!(
        f.call("GET", "/v2/sessions/unknown", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn unsupported_replay_and_unavailable_runtime_are_explicit() {
    let f = Fixture::new().await;
    f.call("POST", "/v2/sessions", Some(f.start("one"))).await;
    f.service.tick().await.unwrap();
    let replay = Request::builder()
        .uri("/v2/sessions/one/events/stream")
        .header("Host", "127.0.0.1:32123")
        .header("X-Goblins-Token", "test-instance-token")
        .header("Last-Event-ID", "old-core:99")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        f.app.clone().oneshot(replay).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.call("GET", "/v2/sessions/one/events/stream?after=99", None)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.call("GET", "/v2/sessions/one/read?lines=10001", None)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (status, read) = f.call("GET", "/v2/sessions/one/read", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read["text"], "fixture output");
    fs::write(f.root.path().join("unavailable"), "").unwrap();
    assert_eq!(
        f.call("GET", "/v2/sessions/one/read", None).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[tokio::test]
async fn workflow_approval_is_explicit_and_invalid_graphs_never_queue_sessions() {
    let f = Fixture::new().await;
    let request = json!({"id":"reviewed-work","spec":{"title":"Reviewed work","nodes":[
        {"id":"approval","action":{"type":"approval","message":"Allow this project command?"}},
        {"id":"implementation","depends_on":["approval"],"action":{"type":"session","cwd":f.project,"argv":["/bin/echo","approved work"],"resources":{"memory_bytes":1024*1024,"disk_bytes":0}}}
    ]}});
    assert_eq!(
        f.call("POST", "/v2/workflows", Some(request.clone()))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        f.call("POST", "/v2/workflows", Some(request.clone()))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        f.call(
            "POST",
            "/v2/workflows/reviewed-work/nodes/approval/approve",
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    f.workflows.tick().await.unwrap();
    let (_, waiting) = f.call("GET", "/v2/workflows/reviewed-work", None).await;
    assert_eq!(waiting["workflow"]["state"], "waiting_approval");
    assert_eq!(f.service.list().await.unwrap().len(), 0);
    assert_eq!(
        f.call(
            "POST",
            "/v2/workflows/reviewed-work/nodes/approval/approve",
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    f.workflows.tick().await.unwrap();
    assert_eq!(f.service.list().await.unwrap().len(), 1);
    let (_, state) = f.call("GET", "/v2/workflows/reviewed-work", None).await;
    assert_eq!(state["workflow"]["verification"], "not_run");
    let mut changed = request.clone();
    changed["spec"]["title"] = json!("Changed intent");
    assert_eq!(
        f.call("POST", "/v2/workflows", Some(changed)).await.0,
        StatusCode::CONFLICT
    );
    let mut cycle = request;
    cycle["id"] = json!("cycle");
    cycle["spec"]["nodes"][0]["depends_on"] = json!(["implementation"]);
    assert_eq!(
        f.call("POST", "/v2/workflows", Some(cycle)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.call("GET", "/v2/workflows/cycle", None).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, cancelled) = f
        .call("POST", "/v2/workflows/reviewed-work/cancel", None)
        .await;
    assert_eq!(cancelled["workflow"]["state"], "cancelled");
    assert_eq!(f.runtime()["terminals"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn acknowledging_an_uncertain_action_never_replays_it_or_releases_capacity() {
    let f = Fixture::new().await;
    f.call("POST", "/v2/sessions", Some(f.start("one"))).await;
    f.service.tick().await.unwrap();
    fs::write(f.root.path().join("lose-send-reply"), "").unwrap();
    let send = json!({"operation_id":"uncertain-send","text":"act once"});
    assert_eq!(
        f.call("POST", "/v2/sessions/one/send", Some(send.clone()))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (_, before) = f.call("GET", "/v2/sessions/one", None).await;
    assert_eq!(
        before["session"]["unresolved_operations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let path = "/v2/sessions/one/operations/uncertain-send/acknowledge";
    assert_eq!(
        f.call("POST", path, Some(json!({"note":" "}))).await.0,
        StatusCode::BAD_REQUEST
    );
    let note = json!({"note":"Inspected the session; accepted unknown outcome"});
    let (status, ack) = f.call("POST", path, Some(note.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        ack["session"]["unresolved_operations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(ack["session"]["reservation_held"], true);
    assert_eq!(ack["session"]["verification"], "not_run");
    assert_eq!(f.call("POST", path, Some(note)).await.0, StatusCode::OK);
    assert_eq!(
        f.call(
            "POST",
            path,
            Some(json!({"note":"different acknowledgment"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    fs::remove_file(f.root.path().join("lose-send-reply")).unwrap();
    assert_eq!(
        f.call("POST", "/v2/sessions/one/send", Some(send)).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(f.runtime()["sends"], json!(["act once"]));
}

#[tokio::test]
async fn repository_index_owner_routes_refresh_search_and_clear() {
    let f = Fixture::new().await;
    f.repository();
    f.register().await;
    let base = "/v2/projects/project/repository-index";
    let search = format!("{base}?q=first");
    let (status, absent) = f.call("GET", &search, None).await;
    assert!(status.is_success(), "{absent}");
    assert!(absent["snapshot"].is_null());
    let (status, snapshot) = f.call("POST", base, Some(json!({}))).await;
    assert!(status.is_success(), "{snapshot}");
    assert_eq!(snapshot["indexed_files"], 1);
    let (status, result) = f.call("GET", &search, None).await;
    assert!(status.is_success(), "{result}");
    assert_eq!(result["hits"][0]["path"], "code.txt");
    assert_eq!(result["stale"], false);
    let response = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("{base}/clear"))
                .header("Host", "127.0.0.1:32123")
                .header("Origin", "http://127.0.0.1:32123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let (status, cleared) = f
        .call("POST", &format!("{base}/clear"), Some(json!({})))
        .await;
    assert!(status.is_success(), "{cleared}");
    let (_, result) = f.call("GET", &search, None).await;
    assert!(result["snapshot"].is_null());
}

#[tokio::test]
async fn mobile_gateway_is_separate_scoped_and_revocable() {
    use axum::http::{HeaderMap, header};
    let f = Fixture::new().await;
    f.register().await;
    let other = f.root.path().join("other");
    fs::create_dir(&other).unwrap();
    assert!(
        f.call(
            "POST",
            "/v2/projects",
            Some(json!({"id":"other","name":"Other","cwd":other}))
        )
        .await
        .0
        .is_success()
    );
    for project in ["project", "other"] {
        assert!(f.call("POST","/v2/questions",Some(json!({"project_id":project,"id":"confirm","prompt":"Proceed?","choices":["Yes"],"recommended":0}))).await.0.is_success());
    }
    assert!(
        goblins_core::phone::PhoneSettings::at(
            "0.0.0.0:8443".parse().unwrap(),
            "https://mobile.example"
        )
        .is_err()
    );
    assert!(
        goblins_core::phone::PhoneSettings::at(
            "127.0.0.1:8443".parse().unwrap(),
            "http://mobile.example"
        )
        .is_err()
    );
    let reserved = tokio::net::TcpSocket::new_v4().unwrap();
    reserved.set_reuseaddr(true).unwrap();
    reserved.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = reserved.local_addr().unwrap().port();
    let (status, listener) = f
        .call(
            "POST",
            "/v2/phone/setup",
            Some(json!({"origin":"https://mobile.example","port":port})),
        )
        .await;
    assert!(status.is_success(), "{listener}");
    let (status, ticket) = f
        .call(
            "POST",
            "/v2/mobile/pairing",
            Some(json!({"label":"Phone","project_ids":["project"]})),
        )
        .await;
    assert!(status.is_success(), "{ticket}");
    let code = ticket["ticket"]["code"].as_str().unwrap().to_owned();
    let id = ticket["ticket"]["device"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let gateway = goblinsd::phone::router(f.control.clone(), CancellationToken::new());
    async fn call(
        router: &Router,
        method: &str,
        path: &str,
        host: &str,
        origin: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, HeaderMap, Value) {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("host", host)
            .header("origin", origin)
            .header("content-type", "application/json");
        if let Some(cookie) = cookie {
            builder = builder.header("cookie", cookie);
        }
        let response = router
            .clone()
            .oneshot(
                builder
                    .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            headers,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    let profile = json!({"id":"ceo","label":"CEO","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","mcp_tools"]});
    let (status, updated) = f
        .call(
            "POST",
            "/v2/catalog",
            Some(
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert!(
        f.call("POST", "/v2/chats", Some(json!({"id":"ceo","project_id":"project","selection":{"mode":"explicit","profile_id":"ceo"}})))
            .await
            .0
            .is_success()
    );
    assert!(
        f.call(
            "POST",
            "/v2/portfolio/ceo",
            Some(json!({"project_id":"project","chat_id":"ceo"})),
        )
        .await
        .0
        .is_success()
    );
    let bridge = f.bridge_token("ceo").await;
    let (asked, _) = agent_tool(
        &f,
        &bridge,
        "goblins_ask_owner",
        json!({"id":"confirm","prompt":"Review?","choices":["Yes"]}),
    )
    .await;
    assert_eq!(asked, StatusCode::OK);
    let host = "mobile.example";
    let origin = "https://mobile.example";
    assert_eq!(
        call(&gateway, "GET", "/api/status", host, origin, None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &gateway,
            "POST",
            "/api/pair",
            host,
            "https://attacker.example",
            None,
            Some(json!({"code":code}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, headers, _) = call(
        &gateway,
        "POST",
        "/api/pair",
        host,
        origin,
        None,
        Some(json!({"code":code})),
    )
    .await;
    assert!(status.is_success());
    let set_cookie = headers[header::SET_COOKIE].to_str().unwrap();
    assert!(
        set_cookie.contains("Secure")
            && set_cookie.contains("HttpOnly")
            && set_cookie.contains("SameSite=Strict")
    );
    let cookie = set_cookie.split(';').next().unwrap();
    assert_eq!(
        call(
            &gateway,
            "POST",
            "/api/pair",
            host,
            origin,
            None,
            Some(json!({"code":code}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, _, body) = call(
        &gateway,
        "GET",
        "/api/status",
        host,
        origin,
        Some(cookie),
        None,
    )
    .await;
    assert!(status.is_success());
    assert_eq!(body["projects"].as_array().unwrap().len(), 1);
    assert_eq!(body["questions"].as_array().unwrap().len(), 1);
    let question_id = body["questions"][0]["id"].as_str().unwrap();
    assert_eq!(body["questions"][0]["prompt"], "Review?");
    assert!(body["projects"][0].get("cwd").is_none());
    assert_eq!(
        call(
            &gateway,
            "GET",
            "/v2/catalog",
            host,
            origin,
            Some(cookie),
            None
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    for answer in [
        json!({"kind":"choice","index":0}),
        json!({"expected_revision":1,"correction":"Wait"}),
    ] {
        assert_eq!(
            call(
                &gateway,
                "POST",
                "/api/projects/other/questions/confirm/answer",
                host,
                origin,
                Some(cookie),
                Some(answer)
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        call(
            &gateway,
            "GET",
            "/api/ceo",
            host,
            origin,
            Some(cookie),
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, elevated) = f
        .call(
            "POST",
            "/v2/mobile/pairing/ceo",
            Some(json!({"label":"Owner phone","project_ids":["project"]})),
        )
        .await;
    assert!(status.is_success(), "{elevated}");
    assert_eq!(elevated["ticket"]["device"]["portfolio_ceo"], true);
    let (status, headers, _) = call(
        &gateway,
        "POST",
        "/api/pair",
        host,
        origin,
        None,
        Some(json!({"code":elevated["ticket"]["code"]})),
    )
    .await;
    assert!(status.is_success());
    let elevated_cookie = headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let (status, _, chat) = call(
        &gateway,
        "GET",
        "/api/ceo",
        host,
        origin,
        Some(elevated_cookie),
        None,
    )
    .await;
    assert!(status.is_success(), "{chat}");
    assert_eq!(chat["chat_id"], "ceo");
    for _ in 0..2 {
        let (status, _, body) = call(
            &gateway,
            "POST",
            "/api/ceo/turns",
            host,
            origin,
            Some(elevated_cookie),
            Some(json!({"id":"mobile-fixture","text":"Review priorities"})),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    }
    let (_, _, chat) = call(
        &gateway,
        "GET",
        "/api/ceo",
        host,
        origin,
        Some(elevated_cookie),
        None,
    )
    .await;
    assert_eq!(chat["turns"].as_array().unwrap().len(), 1);
    let steer = json!({"id":"mobile-steer","text":"Prioritize tests"});
    for (credential, expected) in [
        (cookie, StatusCode::FORBIDDEN),
        (elevated_cookie, StatusCode::BAD_REQUEST),
    ] {
        let (status, _, _) = call(
            &gateway,
            "POST",
            "/api/ceo/turns/mobile-fixture/steer",
            host,
            origin,
            Some(credential),
            Some(steer.clone()),
        )
        .await;
        assert_eq!(status, expected);
    }
    let queued = json!({"id":"mobile-next","text":"Continue the backlog"});
    assert_eq!(
        call(
            &gateway,
            "POST",
            "/api/ceo/queue",
            host,
            origin,
            Some(cookie),
            Some(queued.clone())
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    for _ in 0..2 {
        let (status, _, reply) = call(
            &gateway,
            "POST",
            "/api/ceo/queue",
            host,
            origin,
            Some(elevated_cookie),
            Some(queued.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{reply}");
        assert_eq!(reply["revision"], 1);
    }
    let (_, desktop) = f.call("GET", "/v2/chats/ceo", None).await;
    assert_eq!(
        desktop["chat"]["message_queue"].as_array().unwrap().len(),
        1
    );
    assert_eq!(desktop["chat"]["message_queue"][0]["id"], "mobile-next");
    assert!(
        f.call(
            "POST",
            "/v2/chats/ceo/queue/mobile-next",
            Some(json!({"action":"edit","expected_revision":1,"text":"Edited on desktop"}))
        )
        .await
        .0
        .is_success()
    );
    let path = "/api/ceo/queue/mobile-next";
    let (status, _, _) = call(
        &gateway,
        "POST",
        path,
        host,
        origin,
        Some(elevated_cookie),
        Some(json!({"action":"send_next","expected_revision":1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, _, mobile) = call(
        &gateway,
        "GET",
        "/api/ceo",
        host,
        origin,
        Some(elevated_cookie),
        None,
    )
    .await;
    assert_eq!(mobile["queue"][0]["text"], "Edited on desktop");
    assert_eq!(mobile["queue"][0]["revision"], 2);
    let (status, _, promoted) = call(
        &gateway,
        "POST",
        path,
        host,
        origin,
        Some(elevated_cookie),
        Some(json!({"action":"send_next","expected_revision":2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{promoted}");
    assert_eq!(promoted["revision"], 3);
    let (status, _, cancelled) = call(
        &gateway,
        "POST",
        path,
        host,
        origin,
        Some(elevated_cookie),
        Some(json!({"action":"cancel","expected_revision":3})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{cancelled}");
    assert_eq!(cancelled["state"], "cancelled");
    assert!(
        f.call(
            "POST",
            &format!(
                "/v2/mobile/devices/{}/revoke",
                elevated["ticket"]["device"]["id"].as_str().unwrap()
            ),
            None,
        )
        .await
        .0
        .is_success()
    );
    assert_eq!(
        call(
            &gateway,
            "GET",
            "/api/ceo",
            host,
            origin,
            Some(elevated_cookie),
            None
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let unknown = call(
        &gateway,
        "POST",
        "/api/projects/project/questions/confirm/answer",
        host,
        origin,
        Some(cookie),
        Some(json!({"kind":"skip"})),
    )
    .await;
    assert_eq!(unknown.0, StatusCode::FORBIDDEN);
    let path = &format!("/api/projects/project/questions/{question_id}/answer");
    assert!(
        call(
            &gateway,
            "POST",
            path,
            host,
            origin,
            Some(cookie),
            Some(json!({"kind":"choice","index":0}))
        )
        .await
        .0
        .is_success()
    );
    assert_eq!(
        call(
            &gateway,
            "POST",
            path,
            host,
            origin,
            Some(cookie),
            Some(json!({"kind":"skip"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        call(
            &gateway,
            "POST",
            path,
            host,
            origin,
            Some(cookie),
            Some(json!({"expected_revision":1,"correction":"Change it"})),
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (_, history) = f.call("GET", "/v2/questions", None).await;
    assert!(
        history["questions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|card| card.get("corrections").is_none())
    );
    assert!(
        f.call("POST", &format!("/v2/mobile/devices/{id}/revoke"), None)
            .await
            .0
            .is_success()
    );
    assert_eq!(
        call(
            &gateway,
            "GET",
            "/api/status",
            host,
            origin,
            Some(cookie),
            None
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn orchestration_observations_are_scoped_and_replayable() {
    let f = Fixture::new().await;
    f.register().await;
    let other = f.root.path().join("other");
    fs::create_dir(&other).unwrap();
    assert!(
        f.call(
            "POST",
            "/v2/projects",
            Some(json!({"id":"other","name":"Other","cwd":other})),
        )
        .await
        .0
        .is_success()
    );
    let (status, _) = f.call("POST", "/v2/sessions", Some(f.start("first"))).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let mut second = f.start("second");
    second["cwd"] = json!(other);
    assert_eq!(
        f.call("POST", "/v2/sessions", Some(second)).await.0,
        StatusCode::ACCEPTED
    );
    let (status, current) = f
        .call("GET", "/v2/orchestration/current?project_id=project", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{current}");
    assert_eq!(current["observations"].as_array().unwrap().len(), 1);
    assert_eq!(current["observations"][0]["entity_id"], "first");
    let (_, all) = f.call("GET", "/v2/orchestration/current", None).await;
    assert_eq!(all["observations"].as_array().unwrap().len(), 2);
    let (_, history) = f
        .call(
            "GET",
            "/v2/orchestration/history?project_id=project&after=0",
            None,
        )
        .await;
    assert_eq!(history["next"], current["cursor"]);
    assert_eq!(history["observations"][0]["entity_id"], "first");
    let cursor = current["cursor"].as_i64().unwrap();
    let (_, history) = f
        .call(
            "GET",
            &format!("/v2/orchestration/history?project_id=project&after={cursor}"),
            None,
        )
        .await;
    assert_eq!(history["observations"], json!([]));
    let request = Request::builder()
        .uri("/v2/orchestration/stream?project_id=project&after=0")
        .header("Host", "127.0.0.1:32123")
        .header("X-Goblins-Token", "test-instance-token")
        .body(Body::empty())
        .unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let frame = tokio::time::timeout(std::time::Duration::from_secs(2), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .into_data()
        .unwrap();
    let frame = String::from_utf8_lossy(&frame);
    assert!(frame.contains("event: observations"), "{frame}");
    assert!(frame.contains("first"), "{frame}");
    assert!(!frame.contains("second"), "{frame}");
    assert!(frame.contains(&format!("id: {cursor}")), "{frame}");

    let descriptor = f
        .application
        .bridge
        .prepare(goblins_core::bridge::BridgeScope {
            chat_id: "observer".into(),
            project_id: "project".into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only: true,
        })
        .await
        .unwrap();
    let descriptor: Value = serde_json::from_slice(&fs::read(descriptor).unwrap()).unwrap();
    let token = descriptor["capability_token"].as_str().unwrap();
    for (arguments, allowed) in [
        (json!({}), true),
        (json!({"portfolio":true}), false),
        (json!({"project_id":"other"}), false),
    ] {
        let request = Request::builder()
            .method("POST")
            .uri("/v2/agent/tools/call")
            .header("Host", "127.0.0.1:32123")
            .header("Origin", "http://127.0.0.1:32123")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(Body::from(
                json!({"name":"goblins_orchestration_current","arguments":arguments}).to_string(),
            ))
            .unwrap();
        let response = f.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status().is_success(), allowed);
        if allowed {
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value["observations"].as_array().unwrap().len(), 1);
            assert_eq!(value["observations"][0]["entity_id"], "first");
        }
    }
}

#[tokio::test]
async fn ceo_setup_and_start_are_idempotent() {
    let f = Fixture::new().await;
    f.register().await;
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    let profile = json!({"id":"ceo-fixture","label":"CEO","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","mcp_tools"]});
    let (status, updated) = f
        .call(
            "POST",
            "/v2/catalog",
            Some(
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    let request = json!({"project_id":"project","profile_id":"ceo-fixture"});
    let (status, first) = f
        .call("POST", "/v2/portfolio/ceo/setup", Some(request.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let binding = first["ceo"].clone();
    let (status, repeated) = f
        .call("POST", "/v2/portfolio/ceo/setup", Some(request))
        .await;
    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert_eq!(repeated["ceo"], binding);
    let (_, chats) = f.call("GET", "/v2/chats", None).await;
    assert_eq!(chats["chats"].as_array().unwrap().len(), 1);
    assert_eq!(chats["chats"][0]["turns"], json!([]));

    // The playbook is read-only guidance, available only to the assigned CEO.
    // It must neither start a new turn nor expose the CEO's procedures to
    // ordinary workers or a read-only bridge.
    for (chat_id, read_only, allowed) in [
        (binding["chat_id"].as_str().unwrap(), false, true),
        ("ordinary-worker", false, false),
        ("read-only-reviewer", true, false),
    ] {
        let descriptor = f
            .application
            .bridge
            .prepare(goblins_core::bridge::BridgeScope {
                chat_id: chat_id.into(),
                project_id: "project".into(),
                server_ids: Default::default(),
                browser_ids: Default::default(),
                read_only,
            })
            .await
            .unwrap();
        let descriptor: Value = serde_json::from_slice(&fs::read(descriptor).unwrap()).unwrap();
        let token = descriptor["capability_token"].as_str().unwrap();
        for (args, valid) in [
            (json!({}), true),
            (json!({"topic":"ceo-dispatch"}), true),
            (json!({"topic":"missing"}), false),
            (json!({"topic":"ceo-dispatch","project_id":"other"}), false),
        ] {
            let request = Request::builder()
                .method("POST")
                .uri("/v2/agent/tools/call")
                .header("Host", "127.0.0.1:32123")
                .header("Origin", "http://127.0.0.1:32123")
                .header("Authorization", format!("Bearer {token}"))
                .header("Content-Type", "application/json")
                .body(Body::from(
                    json!({"name":"goblins_ceo_playbook","arguments":args}).to_string(),
                ))
                .unwrap();
            let response = f.app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status().is_success(), allowed && valid);
            if allowed && valid {
                let bytes = response.into_body().collect().await.unwrap().to_bytes();
                let result: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(result["authority"], "guidance_only");
            }
        }
    }
    let (_, chats) = f.call("GET", "/v2/chats", None).await;
    assert_eq!(chats["chats"][0]["turns"], json!([]));

    let (status, started) = f
        .call("POST", "/v2/portfolio/ceo/start", Some(binding.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    let (status, again) = f
        .call("POST", "/v2/portfolio/ceo/start", Some(binding.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(started["turn"], again["turn"]);
    assert_eq!(started["turn"]["id"], "ceo-startup-v1");
    let (_, chats) = f.call("GET", "/v2/chats", None).await;
    assert_eq!(chats["chats"].as_array().unwrap().len(), 1);
    assert_eq!(chats["chats"][0]["turns"].as_array().unwrap().len(), 1);
    let (_, observed) = f.call("GET", "/v2/portfolio/ceo", None).await;
    assert_eq!(observed["ceo"], binding);
    let (status, _) = f
        .call(
            "POST",
            "/v2/portfolio/ceo/start",
            Some(json!({"project_id":"project","chat_id":"wrong"})),
        )
        .await;
    assert!(!status.is_success());
    assert_eq!(f.runtime()["terminals"], json!([]));
}

#[tokio::test]
async fn message_queue_persists_edits_and_dispatches_once() {
    let f = Fixture::new().await;
    f.register().await;
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    let profile = json!({"id":"queue-agent","label":"Queue agent","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","mcp_tools"]});
    let (status, updated) = f
        .call(
            "POST",
            "/v2/catalog",
            Some(
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    let (status, chat) = f
        .call(
            "POST",
            "/v2/chats",
            Some(json!({"id":"queue-chat","project_id":"project","selection":{"mode":"explicit","profile_id":"queue-agent"}})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{chat}");
    let path = "/v2/chats/queue-chat/queue";
    let first = json!({"id":"one","text":"First"});
    let second = json!({"id":"two","text":"Second"});
    for request in [&first, &first, &second] {
        let (status, _) = f.call("POST", path, Some(request.clone())).await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }
    let (_, snapshot) = f.call("GET", "/v2/chats/queue-chat", None).await;
    assert_eq!(
        snapshot["chat"]["message_queue"].as_array().unwrap().len(),
        2
    );
    assert_eq!(snapshot["chat"]["turns"], json!([]));
    let (status, _) = f
        .call(
            "POST",
            "/v2/chats/queue-chat/turns",
            Some(json!({"id":"bypass","text":"Do not bypass"})),
        )
        .await;
    assert!(!status.is_success());
    let (status, edited) = f
        .call(
            "POST",
            "/v2/chats/queue-chat/queue/two",
            Some(json!({"action":"edit","expected_revision":1,"text":"Updated second"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["message"]["revision"], 2);
    let (status, _) = f
        .call(
            "POST",
            "/v2/chats/queue-chat/queue/two",
            Some(json!({"action":"edit","expected_revision":1,"text":"Stale edit"})),
        )
        .await;
    assert!(!status.is_success());
    let (status, _) = f
        .call(
            "POST",
            "/v2/chats/queue-chat/queue/two",
            Some(json!({"action":"send_next","expected_revision":2})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let reopened = goblins_core::harness::ChatService::open(
        f.service.clone(),
        std::env::current_exe().unwrap(),
        goblins_core::harness::Sandbox::start(
            std::path::Path::new("bwrap"),
            std::path::PathBuf::from("/nonexistent/owner-home"),
        )
        .await,
    )
    .await
    .unwrap();
    let snapshot = reopened.status("queue-chat").await.unwrap();
    assert_eq!(snapshot.message_queue[0].id, "two");
    assert_eq!(snapshot.message_queue[0].text, "Updated second");
    assert!(snapshot.turns.is_empty());
    reopened.tick().await.unwrap();
    let snapshot = reopened.status("queue-chat").await.unwrap();
    assert_eq!(snapshot.turns.len(), 1);
    assert_eq!(snapshot.turns[0].id, "two");
    assert_eq!(snapshot.turns[0].text, "Updated second");
    assert_eq!(snapshot.message_queue.len(), 1);
    // An exact submission retry after dispatch returns the durable receipt.
    let (status, receipt) = f.call("POST", path, Some(second)).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(receipt["message"]["state"], "dispatched");
    let (status, _) = f
        .call(
            "POST",
            "/v2/chats/queue-chat/queue/one",
            Some(json!({"action":"cancel","expected_revision":1})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let snapshot = reopened.status("queue-chat").await.unwrap();
    assert!(snapshot.message_queue.is_empty());
    assert_eq!(snapshot.turns.len(), 1);
}

#[tokio::test]
async fn agui_run_admits_one_durable_turn_and_reconciles_the_same_run_id() {
    let f = Fixture::new().await;
    f.register().await;
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    let profile = json!({"id":"codex","label":"Codex","vendor":"codex","enabled":true,
        "protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat"]});
    assert!(
        f.call(
            "POST",
            "/v2/catalog",
            Some(
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}})
            )
        )
        .await
        .0
        .is_success()
    );
    assert!(
        f.call(
            "POST",
            "/v2/chats",
            Some(json!({"id":"agent","project_id":"project",
            "selection":{"mode":"explicit","profile_id":"codex"}}))
        )
        .await
        .0
        .is_success()
    );
    let request = |body: &Value, token| {
        Request::builder()
            .method("POST")
            .uri("/v2/agui")
            .header("Host", "127.0.0.1:32123")
            .header("Origin", "http://127.0.0.1:32123")
            .header("X-Goblins-Token", token)
            .header("Content-Type", "application/json")
            .header("Accept", "text/event-stream")
            .body(Body::from(body.to_string()))
            .unwrap()
    };

    let mut body = json!({"threadId":"agent","runId":"fixture-run","messages":[
        {"id":"past","role":"assistant","content":"Earlier conversation"},
        {"id":"this","role":"user","content":"Current prompt"}
    ],"tools":[],"state":{},"context":[],"forwardedProps":{}});
    assert_eq!(
        f.app
            .clone()
            .oneshot(request(&body, "bad-token"))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    for _ in 0..2 {
        let response = f
            .app
            .clone()
            .oneshot(request(&body, "test-instance-token"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[axum::http::header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/event-stream")
        );
        let frame = response
            .into_body()
            .frame()
            .await
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        let line = std::str::from_utf8(&frame)
            .unwrap()
            .trim()
            .strip_prefix("data: ")
            .unwrap();
        let started: Value = serde_json::from_str(line).unwrap();
        assert_eq!(
            started,
            json!({"type":"RUN_STARTED","threadId":"agent","runId":"fixture-run"})
        );
    }
    let (_, chat) = f.call("GET", "/v2/chats/agent", None).await;
    assert_eq!(chat["chat"]["turns"].as_array().unwrap().len(), 1);
    assert_eq!(chat["chat"]["turns"][0]["text"], "Current prompt");

    body["messages"][1]["content"] = json!("Conflicting retry");
    assert_eq!(
        f.call("POST", "/v2/agui", Some(body.clone())).await.0,
        StatusCode::CONFLICT
    );
    body["tools"] = json!([{"name":"unapproved","description":"unapproved","parameters":{}}]);
    assert_eq!(
        f.call("POST", "/v2/agui", Some(body)).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn acp_chat_requires_explicit_profile_and_freezes_its_adapter_command() {
    let f = Fixture::new().await;
    f.register().await;
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    let profile = json!({"id":"acp-local","label":"Pinned ACP","vendor":"custom","enabled":true,
        "protocol":"acp","executable":"/bin/echo",
        "arguments":[{"kind":"literal","value":"--acp"}],
        "capabilities":["structured_chat","streaming","resume"]});
    let (status, updated) = f
        .call(
            "POST",
            "/v2/catalog",
            Some(
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    let (status, _) = f
        .call(
            "POST",
            "/v2/chats",
            Some(json!({"id":"agent","project_id":"project"})),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let request = json!({"id":"agent","project_id":"project",
        "selection":{"mode":"explicit","profile_id":"acp-local"}});
    let request = serde_json::from_value(request).unwrap();
    let resolved = f.application.resolve_chat(request).await.unwrap();
    assert_eq!(resolved.kind, goblins_core::harness::HarnessKind::Acp);
    assert_eq!(resolved.options.acp_arguments, ["--acp"]);
    assert_eq!(resolved.cwd, f.project);
    let chat = f.application.chats.create(resolved).await.unwrap();
    assert_eq!(chat.kind, goblins_core::harness::HarnessKind::Acp);
}

#[tokio::test]
async fn worker_gateway_authenticates_pins_and_exposes_no_owner_routes() {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use goblins_core::{
        state::now_ms,
        worker_ledger::{HostSample, WorkerMessage, WorkerUpdate, enrollment_challenge},
    };

    let fixture = Fixture::new().await;
    fixture.register().await;
    let gateway = goblinsd::worker::router(fixture.service.workers.clone());
    let clock = gateway
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/clock")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(clock.status(), StatusCode::OK);
    let clock: i64 =
        serde_json::from_slice(&clock.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!((clock..=clock + 5000).contains(&now_ms()));
    let key = Ed25519KeyPair::from_seed_unchecked(&[52; 32]).unwrap();
    let invitation = json!({
        "worker_id":"worker-a", "public_key":hex::encode(key.public_key().as_ref()),
        "project_ids":["project"], "max_jobs":1,
    });
    let request = |path: &str, body: &Value| {
        Request::builder()
            .method("POST")
            .uri(path)
            .header("Host", "127.0.0.1:32123")
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let owner_path = "/v2/workers/enrollments";
    let response = fixture
        .app
        .clone()
        .oneshot(request(owner_path, &invitation))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = gateway
        .clone()
        .oneshot(request(owner_path, &invitation))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let (status, ticket) = fixture.call("POST", owner_path, Some(invitation)).await;
    assert_eq!(status, StatusCode::OK);
    let id = ticket["enrollment_id"].as_str().unwrap();
    let code = ticket["code"].as_str().unwrap();
    let proof = json!({"enrollment_id":id,"code":code,"signature":hex::encode(key.sign(&enrollment_challenge(id, code)).as_ref())});
    let mut browser = request("/v1/pair", &proof);
    browser
        .headers_mut()
        .insert("Origin", "https://example.invalid".parse().unwrap());
    assert_eq!(
        gateway.clone().oneshot(browser).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    let mut invalid = proof.clone();
    invalid["signature"] = json!("ff".repeat(64));
    assert_eq!(
        gateway
            .clone()
            .oneshot(request("/v1/pair", &invalid))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        gateway
            .clone()
            .oneshot(request("/v1/pair", &proof))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        gateway
            .clone()
            .oneshot(request("/v1/pair", &proof))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let mut message = WorkerMessage {
        enrollment_id: id.into(),
        sequence: 1,
        update: WorkerUpdate::Heartbeat(HostSample {
            observed_at_ms: now_ms(),
            free_memory_mib: 2048,
            free_disk_mib: 4096,
            free_cpu_slots: 1,
        }),
    };
    let signed = json!({"message":message,"signature":hex::encode(key.sign(&message.signing_bytes().unwrap()).as_ref())});
    let response = gateway
        .clone()
        .oneshot(request("/v1/update", &signed))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(
        gateway
            .clone()
            .oneshot(request("/v1/update", &signed))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let (status, _) = fixture
        .call("POST", "/v2/workers/worker-a/revoke", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    message.sequence = 2;
    let signed = json!({"message":message,"signature":hex::encode(key.sign(&message.signing_bytes().unwrap()).as_ref())});
    assert_eq!(
        gateway
            .oneshot(request("/v1/update", &signed))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

async fn agent_tool(f: &Fixture, token: &str, name: &str, arguments: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri("/v2/agent/tools/call")
        .header("Host", "127.0.0.1:32123")
        .header("Origin", "http://127.0.0.1:32123")
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body(Body::from(
            json!({"name":name,"arguments":arguments}).to_string(),
        ))
        .unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
    )
}

#[tokio::test]
async fn playbooks_are_listed_with_stages_and_connectors_to_authenticated_clients_only() {
    let f = Fixture::new().await;

    let (status, listing) = f.call("GET", "/v2/playbooks", None).await;

    assert_eq!(status, StatusCode::OK, "{listing}");
    let playbooks = listing["playbooks"].as_array().unwrap();
    let mut ids: Vec<_> = playbooks
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    ids.sort();
    assert_eq!(
        ids,
        ["bug-fix", "design-work", "new-feature", "security-review"]
    );
    let design = playbooks.iter().find(|p| p["id"] == "design-work").unwrap();
    assert_eq!(design["default_tier"], "deep");
    assert_eq!(design["stages"][0]["role"], "plan");
    assert_eq!(design["stages"][0]["connectors"][0]["id"], "mobbin");
    assert_eq!(design["stages"][0]["connectors"][0]["is_optional"], true);

    let unauthenticated = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/v2/playbooks")
                .header("Host", "127.0.0.1:32123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauthenticated.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_ceo_proposes_a_playbook_through_the_same_owner_review_path_as_a_graph() {
    let f = Fixture::new().await;
    f.register().await;
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    let profile = json!({"id":"ceo-fixture","label":"CEO","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","mcp_tools"]});
    let (status, updated) = f
        .call(
            "POST",
            "/v2/catalog",
            Some(
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    let (status, setup) = f
        .call(
            "POST",
            "/v2/portfolio/ceo/setup",
            Some(json!({"project_id":"project","profile_id":"ceo-fixture"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{setup}");
    let mut tokens = Vec::new();
    for (chat_id, read_only) in [
        (setup["ceo"]["chat_id"].as_str().unwrap(), false),
        ("ordinary-worker", false),
        ("read-only-reviewer", true),
    ] {
        let path = f
            .application
            .bridge
            .prepare(goblins_core::bridge::BridgeScope {
                chat_id: chat_id.into(),
                project_id: "project".into(),
                server_ids: Default::default(),
                browser_ids: Default::default(),
                read_only,
            })
            .await
            .unwrap();
        let descriptor: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        tokens.push(descriptor["capability_token"].as_str().unwrap().to_owned());
    }
    let (ceo, worker, reviewer) = (&tokens[0], &tokens[1], &tokens[2]);
    let request = json!({"id":"design-request","playbook_id":"design-work","project_id":"project","objective":"Rework the pricing page"});

    let (_, listing) = f.call("GET", "/v2/playbooks", None).await;
    let (status, tool_listing) = agent_tool(&f, ceo, "goblins_playbooks", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{tool_listing}");
    assert_eq!(tool_listing, listing);
    for token in [worker, reviewer] {
        let (status, _) = agent_tool(&f, token, "goblins_playbooks", json!({})).await;
        assert!(!status.is_success());
        let (status, _) = agent_tool(&f, token, "goblins_propose_playbook", request.clone()).await;
        assert!(!status.is_success());
    }
    for bad in [
        json!({"id":"a","playbook_id":"missing","project_id":"project","objective":"x"}),
        json!({"id":"a","playbook_id":"bug-fix","project_id":"project","objective":" "}),
        json!({"id":"a","playbook_id":"bug-fix","project_id":"project","objective":"x","approved":true}),
    ] {
        let (status, _) = agent_tool(&f, ceo, "goblins_propose_playbook", bad).await;
        assert!(!status.is_success());
    }
    assert_eq!(
        f.call("GET", "/v2/portfolio/proposals", None).await.1["proposals"],
        json!([])
    );

    let (status, proposed) = agent_tool(&f, ceo, "goblins_propose_playbook", request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{proposed}");
    assert_eq!(proposed["status"], "owner_review_required");
    assert_eq!(proposed["dispatched"], false);
    let (_, repeated) = agent_tool(&f, ceo, "goblins_propose_playbook", request).await;
    assert_eq!(repeated["proposal_id"], proposed["proposal_id"]);

    let proposals = f.call("GET", "/v2/portfolio/proposals", None).await.1;
    assert_eq!(proposals["proposals"].as_array().unwrap().len(), 1);
    assert_eq!(proposals["proposals"][0]["node_count"], 5);
    let id = proposed["proposal_id"].as_str().unwrap();
    let saved = f
        .call("GET", &format!("/v2/portfolio/proposals/{id}"), None)
        .await
        .1;
    let spec = saved["proposal"]["spec"].clone();
    assert_eq!(spec["id"], "design-request");
    for node in spec["nodes"].as_array().unwrap() {
        let mut task = node["task"].clone();
        task["id"] = json!("playbook-validation");
        serde_json::from_value::<goblinsd::application::TaskRequest>(task).unwrap();
    }
    assert_eq!(
        f.call("GET", "/v2/portfolio/plans", None).await.1["plans"],
        json!([])
    );
    let (status, submitted) = f.call("POST", "/v2/portfolio/plans", Some(spec)).await;
    assert_eq!(status, StatusCode::OK, "{submitted}");
    assert_eq!(
        submitted["plan"]["runs"][0]["nodes"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
}

const AGUI_TURN: &str = "fixture-run";

async fn admit_agui_turn(f: &Fixture) -> PathBuf {
    f.register().await;
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    let profile = json!({"id":"codex","label":"Codex","vendor":"codex","enabled":true,
        "protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat"]});
    let document =
        json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}});
    assert!(
        f.call("POST", "/v2/catalog", Some(document))
            .await
            .0
            .is_success()
    );
    let chat = json!({"id":"agent","project_id":"project","selection":{"mode":"explicit","profile_id":"codex"},
        "resources":{"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"}});
    assert!(f.call("POST", "/v2/chats", Some(chat)).await.0.is_success());
    let input = json!({"threadId":"agent","runId":AGUI_TURN,
        "messages":[{"id":"this","role":"user","content":"Current prompt"}]});
    let request = Request::builder()
        .method("POST")
        .uri("/v2/agui")
        .header("Host", "127.0.0.1:32123")
        .header("Origin", "http://127.0.0.1:32123")
        .header("X-Goblins-Token", "test-instance-token")
        .header("Content-Type", "application/json")
        .body(Body::from(input.to_string()))
        .unwrap();
    assert_eq!(
        f.app.clone().oneshot(request).await.unwrap().status(),
        StatusCode::OK
    );
    f.application.chats.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let session = f.application.chats.status("agent").await.unwrap().turns[0]
        .session_id
        .clone();
    let name = session.strip_prefix("chat-").unwrap();
    fs::read_dir(f.root.path().join("state/chats"))
        .unwrap()
        .map(|chat| chat.unwrap().path().join(name))
        .find(|turn| turn.is_dir())
        .unwrap()
}

fn private_file(path: PathBuf, text: String) {
    fs::write(&path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn write_journal(directory: &std::path::Path, rows: &[Value]) {
    let text = rows.iter().map(|row| format!("{row}\n")).collect();
    private_file(directory.join("events.jsonl"), text);
}

fn journal_row(seq: u64, kind: &str, text: Option<&str>, data: Value) -> Value {
    json!({"seq":seq,"turn_id":AGUI_TURN,"kind":kind,"text":text,"data":data,"created_at_ms":seq})
}

async fn complete_agui_turn(f: &Fixture, directory: &std::path::Path) {
    let receipt = json!({"version":1,"turn_id":AGUI_TURN,"state":"completed",
        "provider_session_id":null,"exit_code":0,"error":null});
    private_file(directory.join("result.json"), receipt.to_string());
    f.finish_sessions(0).await;
    f.application.chats.tick().await.unwrap();
    let chat = f.application.chats.status("agent").await.unwrap();
    assert_eq!(json!(chat.turns[0].state), "completed");
}

fn observe_agui(last_event: Option<&str>) -> Request<Body> {
    let mut request = Request::builder()
        .uri(format!("/v2/chats/agent/turns/{AGUI_TURN}/agui"))
        .header("Host", "127.0.0.1:32123")
        .header("Origin", "http://127.0.0.1:32123")
        .header("X-Goblins-Token", "test-instance-token")
        .header("Accept", "text/event-stream");
    if let Some(last_event) = last_event {
        request = request.header("Last-Event-ID", last_event);
    }
    request.body(Body::empty()).unwrap()
}

struct SseFrames {
    body: Body,
    buffer: String,
}

impl SseFrames {
    async fn open(f: &Fixture, last_event: Option<&str>) -> Self {
        let response = f
            .app
            .clone()
            .oneshot(observe_agui(last_event))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        Self {
            body: response.into_body(),
            buffer: String::new(),
        }
    }

    async fn next(&mut self) -> Option<(Option<u64>, Value)> {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let frame = self.buffer.drain(..end + 2).collect::<String>();
                let mut id = None;
                let mut data = None;
                for line in frame.lines() {
                    if let Some(value) = line.strip_prefix("id: ") {
                        id = Some(value.parse().unwrap());
                    } else if let Some(value) = line.strip_prefix("data: ") {
                        data = Some(serde_json::from_str(value).unwrap());
                    }
                }
                match data {
                    Some(data) => return Some((id, data)),
                    None => continue,
                }
            }
            let frame = tokio::time::timeout(std::time::Duration::from_secs(20), self.body.frame())
                .await
                .expect("the stream stalled")?
                .unwrap();
            if let Ok(data) = frame.into_data() {
                self.buffer.push_str(std::str::from_utf8(&data).unwrap());
            }
        }
    }

    async fn rest(mut self) -> Vec<(Option<u64>, Value)> {
        let mut frames = Vec::new();
        while let Some(frame) = self.next().await {
            frames.push(frame);
        }
        frames
    }
}

fn carried_row(event: &Value) -> Option<u64> {
    if event["type"] == "RAW" {
        return event["event"]["seq"].as_u64();
    }
    event["rawEvent"]["seq"].as_u64()
}

#[tokio::test]
async fn agui_reconnect_resumes_after_last_event_id_and_replays_no_row() {
    let f = Fixture::new().await;
    let directory = admit_agui_turn(&f).await;
    let rows = vec![
        journal_row(1, "text_delta", Some("Reading "), json!({})),
        journal_row(2, "text_delta", Some("the notes."), json!({})),
        journal_row(
            3,
            "tool_start",
            None,
            json!({"id":"t1","name":"Read notes","kind":"read","status":"in_progress"}),
        ),
        journal_row(
            4,
            "tool_end",
            None,
            json!({"id":"t1","status":"completed","content":[{"type":"text","text":"3 notes"}]}),
        ),
        journal_row(
            5,
            "subagent",
            None,
            json!({"session_id":"child","title":"Helper","state":"running"}),
        ),
        journal_row(
            6,
            "permission_requested",
            None,
            json!({"id":"p1","title":"Run tests"}),
        ),
        journal_row(
            7,
            "permission_response",
            None,
            json!({"id":"p1","option_index":0,"disposition":"selection_prepared"}),
        ),
        journal_row(
            8,
            "agent_plan",
            None,
            json!({"entries":[{"content":"Read","status":"completed"}]}),
        ),
        journal_row(9, "text_delta", Some("All "), json!({})),
        journal_row(10, "text_delta", Some("done."), json!({})),
        journal_row(11, "message", Some("All done."), json!({})),
        journal_row(12, "usage", None, json!({"input_tokens":3})),
    ];
    write_journal(&directory, &rows);
    complete_agui_turn(&f, &directory).await;

    let whole = SseFrames::open(&f, None).await.rest().await;
    assert_eq!(
        whole[0].1,
        json!({"type":"RUN_STARTED","threadId":"agent","runId":AGUI_TURN})
    );
    assert_eq!(whole[1].1["type"], "STATE_SNAPSHOT");
    assert_eq!(
        whole.last().unwrap().1,
        json!({"type":"RUN_FINISHED","threadId":"agent","runId":AGUI_TURN,"outcome":{"type":"success"}})
    );
    for (id, event) in &whole {
        assert_eq!(
            *id,
            carried_row(event),
            "only the event that carries a row names it"
        );
    }
    let carried = whole.iter().filter_map(|(id, _)| *id).collect::<Vec<_>>();
    assert_eq!(carried, (1..=12).collect::<Vec<_>>());
    let types = whole
        .iter()
        .map(|(_, event)| event["type"].as_str().unwrap())
        .collect::<Vec<_>>();
    for kind in [
        "TEXT_MESSAGE_START",
        "TEXT_MESSAGE_CONTENT",
        "TEXT_MESSAGE_END",
        "TOOL_CALL_START",
        "TOOL_CALL_ARGS",
        "TOOL_CALL_END",
        "TOOL_CALL_RESULT",
        "ACTIVITY_SNAPSHOT",
        "STATE_DELTA",
        "RAW",
    ] {
        assert!(types.contains(&kind), "{kind} is streamed");
    }
    let messages = whole
        .iter()
        .filter(|(_, event)| event["type"] == "TEXT_MESSAGE_START")
        .map(|(_, event)| event["messageId"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        messages,
        ["agent:fixture-run:text:1", "agent:fixture-run:text:9"]
    );
    let subagent = whole
        .iter()
        .find(|(_, event)| event["activityType"] == "subagent")
        .unwrap();
    assert_eq!(subagent.1["subagentRunId"], "child");

    for after in [1_u64, 2, 3, 6, 10, 11] {
        let resumed = SseFrames::open(&f, Some(&after.to_string()))
            .await
            .rest()
            .await;
        let opening = if matches!(after, 1 | 2 | 10) { 3 } else { 2 };
        assert_eq!(resumed[0].1["type"], "RUN_STARTED");
        assert_eq!(resumed[1].1["type"], "STATE_SNAPSHOT");
        let next = whole.iter().position(|(id, _)| *id == Some(after)).unwrap() + 1;
        assert_eq!(
            resumed[opening..],
            whole[next..],
            "a reconnect after row {after} continues with the same events and repeats none"
        );
    }

    for invalid in ["13", "seven", "-1"] {
        let response = f
            .app
            .clone()
            .oneshot(observe_agui(Some(invalid)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{invalid}");
    }
    let mut unsigned = observe_agui(None);
    unsigned.headers_mut().remove("X-Goblins-Token");
    assert_eq!(
        f.app.clone().oneshot(unsigned).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn agui_permission_interrupt_ends_the_run_and_a_reconnect_waits_for_the_answer() {
    let f = Fixture::new().await;
    let directory = admit_agui_turn(&f).await;
    let mut rows = vec![
        journal_row(1, "text_delta", Some("Checking"), json!({})),
        journal_row(
            2,
            "permission_requested",
            None,
            json!({"id":"p1","title":"Run tests"}),
        ),
    ];
    write_journal(&directory, &rows);

    let interrupted = SseFrames::open(&f, None).await.rest().await;
    let (finish, before) = interrupted.split_last().unwrap();
    assert_eq!(
        finish.1["outcome"],
        json!({"type":"interrupt","interrupts":[{"id":"p1","reason":"tool_approval","message":"Run tests"}]})
    );
    assert_eq!(
        before.last().unwrap().1,
        json!({"type":"TEXT_MESSAGE_END","messageId":"agent:fixture-run:text:1"}),
        "the run closes its message before it stops to ask"
    );

    let mut resumed = SseFrames::open(&f, Some("2")).await;
    let mut opening = Vec::new();
    for _ in 0..3 {
        opening.push(resumed.next().await.unwrap().1["type"].clone());
    }
    assert_eq!(
        opening,
        ["RUN_STARTED", "STATE_SNAPSHOT", "TEXT_MESSAGE_START"]
    );
    rows.push(journal_row(
        3,
        "permission_response",
        None,
        json!({"id":"p1","option_index":0,"disposition":"selection_prepared"}),
    ));
    rows.push(journal_row(4, "text_delta", Some(" again"), json!({})));
    write_journal(&directory, &rows);
    complete_agui_turn(&f, &directory).await;
    let rest = resumed.rest().await;
    let carried = rest.iter().filter_map(|(id, _)| *id).collect::<Vec<_>>();
    assert_eq!(
        carried,
        [3, 4],
        "the reconnect waited instead of asking again"
    );
    assert!(
        rest.iter()
            .all(|(_, event)| event["outcome"]["type"] != "interrupt")
    );
    let answered = rest.iter().find(|(id, _)| *id == Some(3)).unwrap();
    assert_eq!(answered.1["content"]["state"], "answered");
    let appended = rest.iter().find(|(id, _)| *id == Some(4)).unwrap();
    assert_eq!(appended.1["messageId"], "agent:fixture-run:text:1");
    assert_eq!(rest.last().unwrap().1["outcome"]["type"], "success");
}
