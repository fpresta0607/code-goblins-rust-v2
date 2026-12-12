#![cfg(unix)]

mod support;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json,
    resources::ResourcePolicy,
    rules::critical_merge_digest,
    session::SessionService,
    tasks::{TaskState, TaskStepKind, TaskStepRecord, Train},
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32125";
const OWNER_TOKEN: &str = "checks-instance-token";
const APPROVED_REVIEW: &str = r#"{"verdict":"approved","summary":"The change does what was asked.","findings":[],"acceptance":[{"check":"the notes are read","met":true,"evidence":"the plan reads them"},{"check":"nothing changes","met":true,"evidence":"the diff is empty"},{"check":"the checks pass","met":true,"evidence":"the gate receipt passed"}]}"#;
const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
for line in sys.stdin:
    req=json.loads(line); p=req.get('params',{}); method=req['method']
    state=json.loads((root/'runtime.json').read_text())
    error=None
    if method=='hello':
        result={'generation':1,'version':'0.1.23','core':{'id':'checks-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
    elif method=='terminal.run':
        result={'address':'t'+str(len(state['terminals'])+1),'name':p['name'],'state':'live','argv':p['argv'],'cwd':p['cwd'],'labels':p['labels'],'pid':1000,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}
        state['terminals'].append(result)
    elif method=='terminal.list':
        result={'terminals':[t for t in state['terminals'] if (p.get('all') or t['state']=='live') and all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
    elif method in ['terminal.get','terminal.kill']:
        result=next((t for t in state['terminals'] if t['address']==p['terminal']),None)
        if result is None:
            error={'code':-32000,'message':'no terminal','data':{'kind':'not_found'}}
        elif method=='terminal.kill':
            result.update(state='finished',pid=None,reason='killed',exit_code=None,status=None)
    elif method=='terminal.read':
        result={'text':'fixture output','complete':True,'how':'history'}
    else:
        result=None; error={'code':-32601,'message':'fixture method unavailable','data':{'kind':'not_found'}}
    (root/'runtime.tmp').write_text(json.dumps(state)); os.replace(root/'runtime.tmp',root/'runtime.json')
    response={'jsonrpc':'2.0','id':req['id']}
    response['error' if error else 'result']=error or result
    print(json.dumps(response),flush=True)
"#;

const QUEST_CHECKS_SHAPE: &str = r#"{
  "mirrors": "apps/web/src/settings-api.ts:323-367 questChecksSchema, read at line 623",
  "refine": "settings-api.ts:360-366: step ids are unique and depends_on names only earlier stages",
  "shape": {"object": {
    "tier": {"enum": ["mechanical", "standard", "deep", "critical"]},
    "stages": {"array": {"object": {
      "step_id": "id",
      "kind": {"enum": ["plan", "implement", "verify", "repair", "review", "product_test", "security_review", "adversarial_test"]},
      "depends_on": {"array": "id"},
      "checks": {"array": {"union": "result", "variants": {
        "passed|failed": {"object": {
          "id": "id",
          "name": "text",
          "summary": "text",
          "ran_by": {"union": "kind", "variants": {"engine": {"object": {}}, "goblin": {"object": {"step_id": "id"}}}},
          "commit": "commit",
          "evidence": {"object": {
            "receipt_id": "id",
            "command": {"nonempty_array": "string"},
            "output": "string",
            "findings": {"array": "text"},
            "attachments": {"array": {"object": {"name": "text", "sha256": "sha256"}}}
          }, "optional": ["command", "output", "attachments"]}
        }, "optional": ["summary"]},
        "not_run": {"object": {
          "id": "id",
          "name": "text",
          "summary": "text",
          "ran_by": {"union": "kind", "variants": {"engine": {"object": {}}, "goblin": {"object": {"step_id": "id"}}}}
        }, "optional": ["summary"]}
      }}}
    }}}
  }}
}"#;

const PROJECT_RULES_SHAPE: &str = r#"{
  "mirrors": "apps/web/src/settings-api.ts:369-374 projectRuleSchema, read as {rules: [...]} at lines 624-625",
  "pending": "previous_count is null for an unknown previous count; the web schema is to accept null there",
  "shape": {"object": {"rules": {"array": {"object": {
    "id": "id",
    "name": "text",
    "count": "count",
    "previous_count": "count_or_null"
  }}}}}
}"#;

fn shape_problems(shape: &Value, value: &Value, at: &str, problems: &mut Vec<String>) {
    let mut refuse = |what: &str| problems.push(format!("{at} {what}"));
    match shape {
        Value::String(kind) => {
            let is_valid = match kind.as_str() {
                "id" | "text" => value.as_str().is_some_and(|text| !text.is_empty()),
                "string" => value.is_string(),
                "count" => value.as_u64().is_some(),
                "count_or_null" => value.is_null() || value.as_u64().is_some(),
                "sha256" => value.as_str().is_some_and(|text| {
                    text.len() == 64
                        && text
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                }),
                "commit" => value.as_str().is_some_and(|text| {
                    (7..=64).contains(&text.len())
                        && text
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                }),
                other => panic!("unknown shape {other}"),
            };
            if !is_valid {
                refuse(&format!("is not a valid {kind}: {value}"));
            }
        }
        Value::Object(rule) if rule.contains_key("enum") => {
            if !rule["enum"].as_array().unwrap().contains(value) {
                refuse(&format!("is not one of {}: {value}", rule["enum"]));
            }
        }
        Value::Object(rule)
            if rule.contains_key("array") || rule.contains_key("nonempty_array") =>
        {
            let Some(items) = value.as_array() else {
                return refuse("is not an array");
            };
            if rule.contains_key("nonempty_array") && items.is_empty() {
                return refuse("is empty");
            }
            let item = rule.get("array").or(rule.get("nonempty_array")).unwrap();
            for (index, entry) in items.iter().enumerate() {
                shape_problems(item, entry, &format!("{at}[{index}]"), problems);
            }
        }
        Value::Object(rule) if rule.contains_key("union") => {
            let tag = rule["union"].as_str().unwrap();
            let Some(chosen) = value[tag].as_str() else {
                return refuse(&format!("has no {tag}"));
            };
            let Some((_, variant)) = rule["variants"]
                .as_object()
                .unwrap()
                .iter()
                .find(|(names, _)| names.split('|').any(|name| name == chosen))
            else {
                return refuse(&format!("has an unknown {tag} {chosen}"));
            };
            shape_problems(variant, value, at, problems);
        }
        Value::Object(rule) => {
            let Some(object) = value.as_object() else {
                return refuse("is not an object");
            };
            let optional: Vec<&str> = rule
                .get("optional")
                .and_then(Value::as_array)
                .map(|names| names.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            for (name, field) in rule["object"].as_object().unwrap() {
                match object.get(name) {
                    Some(entry) => shape_problems(field, entry, &format!("{at}.{name}"), problems),
                    None if optional.contains(&name.as_str()) => {}
                    None => problems.push(format!("{at}.{name} is missing")),
                }
            }
        }
        other => panic!("unknown shape {other}"),
    }
}

fn problems_against(contract: &str, value: &Value) -> Vec<String> {
    let contract: Value = serde_json::from_str(contract).unwrap();
    let mut problems = Vec::new();
    shape_problems(&contract["shape"], value, "$", &mut problems);
    if let Some(stages) = value["stages"].as_array() {
        for (index, stage) in stages.iter().enumerate() {
            let earlier = &stages[..index];
            if earlier
                .iter()
                .any(|other| other["step_id"] == stage["step_id"])
            {
                problems.push(format!("$.stages[{index}] repeats its step id"));
            }
            for dependency in stage["depends_on"].as_array().into_iter().flatten() {
                if !earlier.iter().any(|other| &other["step_id"] == dependency) {
                    problems.push(format!("$.stages[{index}] depends on a later stage"));
                }
            }
        }
    }
    problems
}

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-checks-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        support::write_executable(&executable, PEER, "500");
        directory
    });
    directory.path().join("hc-fixture")
}

fn small_resources() -> Value {
    json!({"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"})
}

fn agent() -> Value {
    json!({"selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()})
}

fn review_agent() -> Value {
    json!({"selection":{"mode":"explicit","profile_id":"fixture-review"},"resources":small_resources()})
}

fn git(project: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(project)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn commit_rules(project: &Path, rules: &str, message: &str) {
    fs::create_dir_all(project.join(".goblins")).unwrap();
    fs::write(project.join(".goblins/rules.json"), rules).unwrap();
    git(project, &["add", ".goblins/rules.json"]);
    git(project, &["commit", "-q", "-m", message]);
}

struct Fixture {
    root: TempDir,
    service: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("runtime.json"),
            br#"{"terminals":[],"sends":[]}"#,
        )
        .unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        for args in [
            &["init", "-q"][..],
            &["config", "user.name", "Fixture"],
            &["config", "user.email", "fixture@example.invalid"],
            &["config", "commit.gpgsign", "false"],
            &["commit", "-q", "--allow-empty", "-m", "base"],
        ] {
            git(&project, args);
        }
        commit_rules(
            &project,
            r#"{"rules":[{"id":"todo","name":"TODO lines","kind":"count_down","text":"TODO","counts":{"notes.txt":3}},{"id":"no-banned","name":"No banned text","kind":"forbidden_text","text":"BANNED"}]}"#,
            "rules",
        );
        commit_rules(
            &project,
            r#"{"rules":[{"id":"todo","name":"TODO lines","kind":"count_down","text":"TODO","counts":{"notes.txt":2}},{"id":"no-banned","name":"No banned text","kind":"forbidden_text","text":"BANNED"}]}"#,
            "lower the TODO count",
        );
        let fixture = Self::open(root).await;
        fixture
            .ok(
                "POST",
                "/v2/projects",
                json!({"id":"project","name":"Project","cwd":project}),
            )
            .await;
        let catalog = fixture.call("GET", "/v2/catalog", None).await.1;
        let profile = json!({"id":"fixture","label":"Fixture","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","review","mcp_tools"]});
        let review_profile = json!({"id":"fixture-review","label":"Fixture review","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/cat","capabilities":["structured_chat","streaming","resume","review","mcp_tools"]});
        fixture
            .ok(
                "POST",
                "/v2/catalog",
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile,review_profile]}}),
            )
            .await;
        fixture
    }

    async fn open(root: TempDir) -> Self {
        let service = SessionService::open(
            &root.path().join("state"),
            &peer_executable(),
            "goblins-checks-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(64 * 1024 * 1024),
                cpu_slot_budget: Some(4),
                max_concurrent_jobs: 4,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let application = Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{HOST}"),
        )
        .await
        .unwrap();
        let control = Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service.clone()).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: HOST.parse().unwrap(),
                instance: OWNER_TOKEN.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        };
        Self {
            root,
            service,
            application,
            app: router(control),
        }
    }

    async fn restart(self) -> Self {
        let Self {
            root,
            service,
            application,
            app,
        } = self;
        drop((app, application, service));
        Self::open(root).await
    }

    async fn tick(&self) {
        self.service.tick().await.unwrap();
        self.application.tick().await.unwrap();
        self.application
            .tasks
            .finish_context_builds()
            .await
            .unwrap();
    }

    fn exit_terminal(&self, address: &str) {
        let path = self.root.path().join("runtime.json");
        let mut runtime: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let terminal = runtime["terminals"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|terminal| terminal["address"] == address)
            .unwrap();
        terminal["state"] = json!("finished");
        terminal["exit_code"] = json!(0);
        terminal["pid"] = Value::Null;
        terminal["reason"] = json!("exit");
        fs::write(path, runtime.to_string()).unwrap();
    }

    async fn stage(&self, task_id: &str, kind: TaskStepKind) -> TaskStepRecord {
        for _ in 0..20 {
            self.tick().await;
            let task = self.application.tasks.get(task_id).await.unwrap();
            assert!(
                !matches!(task.state, TaskState::NeedsAttention | TaskState::Uncertain),
                "{:?}: {:?}",
                task.state,
                task.last_error
            );
            if let Some(step) = task.steps.last()
                && step.kind == kind
            {
                return step.clone();
            }
        }
        panic!("the task never reached its {kind:?} stage");
    }

    async fn stage_running(&self, task_id: &str, kind: TaskStepKind) -> TaskStepRecord {
        for _ in 0..20 {
            let step = self.stage(task_id, kind).await;
            if step.state == goblins_core::tasks::TaskStepState::Running {
                return step;
            }
        }
        panic!("the {kind:?} stage did not start");
    }

    async fn settle_stage(&self, task_id: &str, kind: TaskStepKind, message: &str) {
        let step = self.stage(task_id, kind).await;
        let (chat_id, turn_id) = (step.chat_id.unwrap(), step.turn_id.unwrap());
        let mut launched = None;
        for _ in 0..20 {
            self.tick().await;
            let chat = self.application.chats.status(&chat_id).await.unwrap();
            let turn = chat.turns.iter().find(|turn| turn.id == turn_id).unwrap();
            if let Ok(session) = self.service.status(&turn.session_id).await
                && let Some(address) = session.address
            {
                launched = Some((turn.session_id.clone(), address));
                break;
            }
        }
        let (session_id, address) = launched.expect("the turn never reached a fixture terminal");
        let directory = fs::read_dir(self.root.path().join("state/chats"))
            .unwrap()
            .map(|chat| {
                chat.unwrap()
                    .path()
                    .join(session_id.strip_prefix("chat-").unwrap())
            })
            .find(|turn| turn.is_dir())
            .unwrap();
        write_json(
            &directory.join("result.json"),
            &json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":format!("provider-{chat_id}"),"exit_code":0,"error":null}),
        )
        .unwrap();
        let journal = directory.join("events.jsonl");
        let event = json!({"seq":1,"turn_id":turn_id,"kind":"message","text":message,"data":{},"created_at_ms":0});
        fs::write(&journal, format!("{event}\n")).unwrap();
        fs::set_permissions(journal, fs::Permissions::from_mode(0o600)).unwrap();
        self.exit_terminal(&address);
    }

    async fn pass_gate(&self, task_id: &str) {
        let step = self.stage(task_id, TaskStepKind::Verify).await;
        let project = self
            .application
            .tasks
            .get(task_id)
            .await
            .unwrap()
            .worktree_project_id;
        let mut address = None;
        for _ in 0..20 {
            self.tick().await;
            if let Ok(gate) = self
                .application
                .gates
                .get(&project, step.gate_id.as_deref().unwrap())
                .await
                && let Ok(session) = self.service.status(&gate.session_id).await
                && session.address.is_some()
            {
                address = session.address;
                break;
            }
        }
        self.exit_terminal(&address.expect("the gate never reached a fixture terminal"));
        self.tick().await;
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        credential: Option<(&str, String)>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", HOST)
            .header("Origin", format!("http://{HOST}"))
            .header("Content-Type", "application/json");
        if let Some((name, value)) = credential {
            request = request.header(name, value);
        }
        let request = request
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
        )
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(
            method,
            path,
            body,
            Some(("X-Goblins-Token", OWNER_TOKEN.into())),
        )
        .await
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, Some(body)).await;
        assert!(status.is_success(), "{method} {path}: {status}: {value}");
        value
    }

    async fn create_task(&self, id: &str, instruction: &str) -> Value {
        self.ok(
            "POST",
            "/v2/tasks",
            json!({"id":id,"project_id":"project","title":"Check the notes","instruction":instruction,
                "worker":agent(),"reviewer":review_agent(),"gate":{"argv":["/bin/true"],"resources":small_resources()}}),
        )
        .await["task"]
            .clone()
    }

    async fn worktree(&self, task_id: &str) -> PathBuf {
        self.application
            .tasks
            .get(task_id)
            .await
            .unwrap()
            .worktree
            .unwrap()
            .path
    }

    fn unrouted_task(&self, id: &str) -> goblins_core::tasks::CreateTask {
        use goblins_core::{
            gates::RunGate,
            harness::{ChatCreateRequest, HarnessKind},
            resources::ResourceRequest,
            tasks::{CreateTask, RepairBudget},
        };
        let project = self.root.path().join("project");
        let resources = || ResourceRequest {
            memory_bytes: 1024 * 1024,
            disk_bytes: 0,
            ..Default::default()
        };
        let profile = |id: &str, model: &str| ChatCreateRequest {
            id: id.into(),
            title: None,
            kind: HarnessKind::Codex,
            executable: "/bin/true".into(),
            cwd: project.clone(),
            model: Some(model.into()),
            resources: resources(),
            priority: 0,
            environment: Default::default(),
            options: Default::default(),
        };
        CreateTask {
            id: id.into(),
            project_id: "project".into(),
            title: "Check the notes".into(),
            instruction: "Check the notes and change nothing.".into(),
            base: "HEAD".into(),
            worker: profile(&format!("{id}-worker"), "build"),
            reviewer: profile(&format!("{id}-review"), "review"),
            implementer: None,
            repairer: None,
            adversary: Some(profile(&format!("{id}-adversary"), "adversary")),
            adversary_unresolved: None,
            skills: Vec::new(),
            routing: Default::default(),
            gate: RunGate {
                id: "verify-template".into(),
                argv: vec!["/bin/true".into()],
                resources: resources(),
                priority: 0,
                environment_digest: "route-v1".into(),
            },
            repair_budget: RepairBudget::default(),
            tiering: Default::default(),
        }
    }

    async fn verified_critical_head(&self) -> (String, Value, String) {
        let mut request = self.unrouted_task("sign-in");
        request.tiering.touches = vec!["src/auth/login.rs".into()];
        self.application.tasks.create(request).await.unwrap();
        self.settle_stage("sign-in", TaskStepKind::Plan, "Change the sign-in check.")
            .await;
        self.settle_stage("sign-in", TaskStepKind::Implement, "Changed it.")
            .await;
        self.pass_gate("sign-in").await;
        self.stage("sign-in", TaskStepKind::Review).await;
        let task = self.application.tasks.get("sign-in").await.unwrap();
        let gate_id = task.gate_id.unwrap();
        let head = self
            .application
            .gates
            .get(&task.worktree_project_id, &gate_id)
            .await
            .unwrap()
            .head
            .unwrap();
        let sha256 = critical_merge_digest("project", "sign-in", &gate_id, &head);
        (
            format!("/v2/projects/{}/merge", task.worktree_project_id),
            json!({"operation_id":"merge","ship_operation_id":"ship","gate_id":gate_id,"expected_head":head,"ready":true}),
            sha256,
        )
    }

    fn capability(&self, chat_id: &str) -> String {
        let descriptor: Value = serde_json::from_slice(
            &fs::read(
                self.root
                    .path()
                    .join("state/bridges")
                    .join(chat_id)
                    .join("bridge.json"),
            )
            .unwrap(),
        )
        .unwrap();
        descriptor["capability_token"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn a_quests_checks_parse_against_the_web_contract_and_name_the_commit_only_when_one_was_checked()
 {
    let f = Fixture::new().await;
    let created = f
        .create_task("clean", "Check the notes and change nothing.")
        .await;
    assert_eq!(created["next_stage"], "plan");
    assert_eq!(created["checking"]["tier"], "standard");
    assert!(created["steps"].as_array().unwrap().is_empty());

    f.settle_stage("clean", TaskStepKind::Plan, "Read the notes.")
        .await;
    let planning = f.call("GET", "/v2/tasks/clean", None).await.1["task"].clone();
    assert!(planning.get("next_stage").is_none(), "{planning}");
    f.settle_stage("clean", TaskStepKind::Implement, "Nothing to change.")
        .await;
    f.pass_gate("clean").await;
    f.settle_stage("clean", TaskStepKind::Review, APPROVED_REVIEW)
        .await;
    f.tick().await;
    assert_eq!(
        f.application.tasks.get("clean").await.unwrap().state,
        TaskState::Ready
    );

    let (status, clean) = f.call("GET", "/v2/tasks/clean/checks", None).await;

    assert_eq!(status, StatusCode::OK, "{clean}");
    assert_eq!(
        problems_against(QUEST_CHECKS_SHAPE, &clean),
        Vec::<String>::new(),
        "{clean}"
    );
    let base = String::from_utf8(
        Command::new("git")
            .arg("-C")
            .arg(f.root.path().join("project"))
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    let verify = &clean["stages"][2];
    assert_eq!(verify["kind"], "verify");
    for check in verify["checks"].as_array().unwrap() {
        if check["result"] != "not_run" {
            assert_eq!(check["commit"], base.as_str(), "{check}");
        }
    }
    assert_eq!(clean["stages"][3]["checks"][0]["commit"], base.as_str());
    assert_eq!(clean["stages"][3]["checks"][0]["result"], "passed");

    f.create_task("dirty", "Add a banned word to the notes.")
        .await;
    f.settle_stage("dirty", TaskStepKind::Plan, "Write the notes.")
        .await;
    f.stage("dirty", TaskStepKind::Implement).await;
    fs::write(
        f.worktree("dirty").await.join("notes.txt"),
        "a BANNED word\n",
    )
    .unwrap();
    f.settle_stage("dirty", TaskStepKind::Implement, "Wrote the notes.")
        .await;
    f.pass_gate("dirty").await;
    assert_eq!(
        f.application.tasks.get("dirty").await.unwrap().state,
        TaskState::Repairing
    );

    let dirty = f.call("GET", "/v2/tasks/dirty/checks", None).await.1;

    let problems = problems_against(QUEST_CHECKS_SHAPE, &dirty);
    assert!(!problems.is_empty(), "{dirty}");
    assert!(
        problems
            .iter()
            .all(|problem| problem.starts_with("$.stages[2].checks[")
                && problem.ends_with("].commit is missing")),
        "{problems:?}"
    );
    let rule = dirty["stages"][2]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "rule:no-banned")
        .unwrap()
        .clone();
    assert_eq!(rule["result"], "failed");
    assert_eq!(
        rule["evidence"]["findings"],
        json!(["\"notes.txt\": 1 found where 0 are allowed, matching \"BANNED\" byte for byte"])
    );
}

#[tokio::test]
async fn a_deep_quests_product_test_parses_against_the_web_contract() {
    let f = Fixture::new().await;
    commit_rules(
        &f.project(),
        r#"{"product":["dist"]}"#,
        "Declare the built product",
    );
    f.ok(
        "POST",
        "/v2/tasks",
        json!({"id":"deep","project_id":"project","title":"Check the notes","instruction":"Check the notes and change nothing.",
            "worker":agent(),"reviewer":review_agent(),"gate":{"argv":["/bin/true"],"resources":small_resources()},"tier_floor":"deep"}),
    )
    .await;
    f.settle_stage("deep", TaskStepKind::Plan, "Read the notes.")
        .await;
    f.settle_stage("deep", TaskStepKind::Implement, "Nothing to change.")
        .await;
    let verify = f.stage_running("deep", TaskStepKind::Verify).await;
    let project = f
        .application
        .tasks
        .get("deep")
        .await
        .unwrap()
        .worktree_project_id;
    let gate = f
        .application
        .gates
        .get(&project, verify.gate_id.as_deref().unwrap())
        .await
        .unwrap();
    let command = f
        .root
        .path()
        .join("state/gates")
        .join(&project)
        .join("product-builds")
        .join(&gate.session_id)
        .join("dist/check");
    support::write_executable(&command, "#!/bin/sh\nprintf 'TODO\\n'\n", "755");
    f.pass_gate("deep").await;
    f.settle_stage("deep", TaskStepKind::Review, APPROVED_REVIEW)
        .await;
    let step = f.stage_running("deep", TaskStepKind::ProductTest).await;
    let tester = goblins_core::bridge::BridgeScope {
        chat_id: step.chat_id.unwrap(),
        project_id: project,
        server_ids: Default::default(),
        browser_ids: Default::default(),
        read_only: true,
    };
    let run = f
        .application
        .bridge
        .call(
            &tester,
            goblins_core::bridge::AgentToolCall {
                name: "goblins_product".into(),
                arguments: json!({"path":"dist/check","args":[]})
                    .as_object()
                    .unwrap()
                    .clone(),
            },
        )
        .await
        .unwrap();
    let verdict = json!({"verdict":"approved","summary":"The notes read as asked.","findings":[],"attachments":[{"name":"notes","text":run["output"], "receipt_id":run["receipt_id"]}]});
    f.settle_stage("deep", TaskStepKind::ProductTest, &verdict.to_string())
        .await;
    f.tick().await;

    let (status, report) = f.call("GET", "/v2/tasks/deep/checks", None).await;

    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(
        f.application.tasks.get("deep").await.unwrap().state,
        TaskState::Ready
    );
    assert_eq!(
        problems_against(QUEST_CHECKS_SHAPE, &report),
        Vec::<String>::new(),
        "{report}"
    );
    assert_eq!(report["stages"][4]["kind"], "product_test");
    assert_eq!(report["stages"][4]["checks"][0]["result"], "passed");
    assert_eq!(
        report["stages"][4]["checks"][0]["evidence"]["attachments"][0]["name"],
        "notes"
    );
    let (land_status, refused) = f
        .call(
            "POST",
            "/v2/tasks/deep/land",
            Some(json!({"id":"land-deep"})),
        )
        .await;
    assert_eq!(land_status, StatusCode::CONFLICT, "{refused}");
    let reason = refused["error"].as_str().unwrap();
    assert!(
        reason.contains("tier:acceptance-first") && !reason.contains("deep tier"),
        "{refused}"
    );
}

impl Fixture {
    async fn reviewed(&self, id: &str, plan: &str) {
        self.create_task(id, "Check the notes and change nothing.")
            .await;
        self.settle_stage(id, TaskStepKind::Plan, plan).await;
        self.settle_stage(id, TaskStepKind::Implement, "Nothing to change.")
            .await;
        self.pass_gate(id).await;
        self.settle_stage(id, TaskStepKind::Review, APPROVED_REVIEW)
            .await;
        self.tick().await;
        assert_eq!(
            self.application.tasks.get(id).await.unwrap().state,
            TaskState::Ready
        );
    }
}

#[tokio::test]
async fn test_a_spent_repair_budget_raises_one_card_for_the_owner_until_the_quest_resumes() {
    let f = Fixture::new().await;
    let created = f
        .create_task("spent", "Add a banned word to the notes.")
        .await;
    assert_eq!(created["checking"]["tier"], "standard");
    f.settle_stage("spent", TaskStepKind::Plan, "Write the notes.")
        .await;
    f.stage("spent", TaskStepKind::Implement).await;
    fs::write(
        f.worktree("spent").await.join("notes.txt"),
        "a BANNED word\n",
    )
    .unwrap();
    f.settle_stage("spent", TaskStepKind::Implement, "Wrote the notes.")
        .await;
    let before = f.call("GET", "/v2/cards", None).await.1;

    f.pass_gate("spent").await;
    f.settle_stage("spent", TaskStepKind::Repair, "Tried again.")
        .await;
    f.pass_gate("spent").await;
    let midway = f.call("GET", "/v2/cards", None).await.1;
    f.settle_stage("spent", TaskStepKind::Repair, "Tried again.")
        .await;
    f.pass_gate("spent").await;

    let stopped = f.application.tasks.get("spent").await.unwrap();
    let (status, listed) = f.call("GET", "/v2/cards", None).await;
    assert_eq!(stopped.state, TaskState::NeedsAttention);
    assert_eq!(before["cards"], json!([]));
    assert_eq!(midway["cards"], json!([]));
    assert_eq!(status, StatusCode::OK, "{listed}");
    let [card] = listed["cards"].as_array().unwrap().as_slice() else {
        panic!("{listed}");
    };
    assert_eq!(card["kind"], "budget_spent");
    assert_eq!(
        (&card["task_id"], &card["project_id"], &card["title"]),
        (
            &json!("spent"),
            &json!("project"),
            &json!("Check the notes")
        )
    );
    assert_eq!(
        (&card["tier"], &card["repairs"]),
        (&json!("standard"), &json!(2))
    );
    assert_eq!(
        card["why"],
        "Its standard checking allows 2 automatic repairs and all of them are used, yet the last check still failed. Nothing more changes until you look at it."
    );

    f.ok(
        "POST",
        "/v2/tasks/spent/resume",
        json!({"reset_repair_budget": false}),
    )
    .await;

    assert_eq!(f.call("GET", "/v2/cards", None).await.1["cards"], json!([]));
}

#[tokio::test]
async fn owner_pause_and_transfer_require_the_current_stage_and_frozen_worktree() {
    let f = Fixture::new().await;
    f.application
        .tasks
        .create(f.unrouted_task("move"))
        .await
        .unwrap();
    f.settle_stage("move", TaskStepKind::Plan, "Check the notes.")
        .await;
    let step = f.stage_running("move", TaskStepKind::Implement).await;
    let pause = "/v2/tasks/move/pause";
    let transfer = "/v2/tasks/move/transfer";
    assert!(
        !f.call("POST", pause, Some(json!({"step_id":"old"})))
            .await
            .0
            .is_success()
    );
    let answer = f.ok("POST", pause, json!({"step_id":step.id})).await;
    assert_eq!(answer["task"]["pause"]["step_id"], step.id);
    let f = f.restart().await;
    for _ in 0..5 {
        f.tick().await;
        if f.application.tasks.get("move").await.unwrap().state == TaskState::NeedsAttention {
            break;
        }
    }
    let task = f.application.tasks.get("move").await.unwrap();
    let mut request =
        json!({"operation_id":"replace","step_id":step.id,"fingerprint":"stale","agent":agent()});
    assert!(
        !f.call("POST", transfer, Some(request.clone()))
            .await
            .0
            .is_success()
    );
    request["fingerprint"] = json!(task.pause.unwrap().fingerprint.unwrap());
    let moved = f.ok("POST", transfer, request.clone()).await;
    assert_eq!(
        moved["task"]["steps"].as_array().unwrap().len(),
        task.steps.len() + 1
    );
    assert_eq!(
        f.ok("POST", transfer, request).await["task"]["steps"],
        moved["task"]["steps"]
    );
}

#[tokio::test]
async fn test_owner_lands_a_ready_task_through_the_route_and_a_refusal_names_its_reason() {
    let f = Fixture::new().await;
    f.reviewed(
        "planned",
        "Read the notes.\nAcceptance checks:\n- the notes are read\n- nothing changes\n- the checks pass",
    )
    .await;
    f.reviewed("prose", "Read the notes.").await;

    let (status, queued) = f
        .call(
            "POST",
            "/v2/tasks/planned/land",
            Some(json!({"id":"land-planned"})),
        )
        .await;
    let (_, repeated) = f
        .call(
            "POST",
            "/v2/tasks/planned/land",
            Some(json!({"id":"land-planned"})),
        )
        .await;
    let (read_status, read) = f.call("GET", "/v2/merge-train/land-planned", None).await;
    let (list_status, list) = f.call("GET", "/v2/merge-train?project=project", None).await;
    let (unknown_status, _) = f.call("GET", "/v2/merge-train?project=nowhere", None).await;
    let (refused_status, refused) = f
        .call(
            "POST",
            "/v2/tasks/prose/land",
            Some(json!({"id":"land-prose"})),
        )
        .await;
    let (other_status, _) = f
        .call(
            "POST",
            "/v2/tasks/prose/land",
            Some(json!({"id":"land-planned"})),
        )
        .await;
    let (removed_status, removed) = f
        .call(
            "POST",
            "/v2/merge-train/land-planned/remove",
            Some(json!({})),
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{queued}");
    assert_eq!(queued["entry"]["state"], "queued");
    assert_eq!(queued["entry"]["lander"], "owner");
    assert_eq!(queued["entry"]["position"], 1);
    assert_eq!(repeated, queued);
    assert_eq!(read_status, StatusCode::OK);
    assert_eq!(read["entry"], queued["entry"]);
    assert_eq!(list_status, StatusCode::OK, "{list}");
    let train: Train = serde_json::from_value(list.clone()).unwrap();
    assert_eq!(train.project_id, "project");
    assert_eq!(
        train
            .entries
            .iter()
            .map(|entry| (entry.id.as_str(), entry.position))
            .collect::<Vec<_>>(),
        [("land-planned", 1)]
    );
    assert_ne!(unknown_status, StatusCode::OK);
    assert_eq!(refused_status, StatusCode::CONFLICT, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("tier:acceptance-first"),
        "{refused}"
    );
    assert_eq!(other_status, StatusCode::BAD_REQUEST);
    assert_eq!(removed_status, StatusCode::OK, "{removed}");
    assert_eq!(removed["entry"]["state"], "removed");
}

#[tokio::test]
async fn test_owner_holds_a_train_with_a_plain_reason_and_releases_it_through_the_routes() {
    let f = Fixture::new().await;
    let reason = format!("the default branch is broken {}", "x".repeat(995));

    let (held_status, held) = f
        .call(
            "POST",
            "/v2/projects/project/merge-train/hold",
            Some(json!({"reason": reason})),
        )
        .await;
    let listed = f
        .call("GET", "/v2/merge-train?project=project", None)
        .await
        .1;
    let (released_status, released) = f
        .call(
            "POST",
            "/v2/projects/project/merge-train/release",
            Some(json!({})),
        )
        .await;
    let after = f
        .call("GET", "/v2/merge-train?project=project", None)
        .await
        .1;

    assert_eq!(reason.len(), 1024);
    assert_eq!(held_status, StatusCode::OK, "{held}");
    assert_eq!(held["hold"]["reason"], reason);
    assert!(held["hold"]["held_at_ms"].is_i64(), "{held}");
    assert_eq!(listed["hold"], held["hold"]);
    assert_eq!(released_status, StatusCode::OK, "{released}");
    assert_eq!(released, json!({"hold": null}));
    assert_eq!(after["hold"], Value::Null);
}

#[tokio::test]
async fn test_hold_refuses_a_reason_that_is_not_one_plain_line() {
    let f = Fixture::new().await;
    let refused = [
        "the branch\nis broken".to_owned(),
        "the branch\ris broken".to_owned(),
        "the branch\tis broken".to_owned(),
        "the branch \u{1b}[31mis broken".to_owned(),
        "the branch \u{85}is broken".to_owned(),
        "the branch \u{202e}nekorb si".to_owned(),
        "the branch \u{2066}is broken".to_owned(),
        "the branch \u{200e}is broken".to_owned(),
        "the branch \u{200b}is broken".to_owned(),
        "the branch \u{2028}is broken".to_owned(),
        "the branch\u{0}".to_owned(),
        String::new(),
        "   ".to_owned(),
        "x".repeat(1025),
    ];

    for reason in refused {
        let (status, body) = f
            .call(
                "POST",
                "/v2/projects/project/merge-train/hold",
                Some(json!({"reason": reason})),
            )
            .await;
        let listed = f
            .call("GET", "/v2/merge-train?project=project", None)
            .await
            .1;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{reason:?}: {body}");
        assert!(
            body["error"].as_str().unwrap().contains("one line"),
            "{reason:?}: {body}"
        );
        assert_eq!(listed["hold"], Value::Null, "{reason:?}");
    }
}

#[tokio::test]
async fn test_land_refuses_a_task_that_is_not_ready() {
    let f = Fixture::new().await;
    f.create_task("early", "Check the notes and change nothing.")
        .await;

    let (status, refused) = f
        .call(
            "POST",
            "/v2/tasks/early/land",
            Some(json!({"id":"land-early"})),
        )
        .await;

    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("only a ready task lands"),
        "{refused}"
    );
    assert_eq!(
        f.call("GET", "/v2/merge-train/land-early", None).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn the_project_rules_parse_against_the_web_contract_with_their_count_now_and_before() {
    let f = Fixture::new().await;
    let project = f.root.path().join("project");
    let current = r#"{"rules":[{"id":"todo","name":"TODO lines","kind":"count_down","text":"TODO","counts":{"notes.txt":2}},{"id":"new","name":"New rule","kind":"forbidden_text","text":"NEW"}]}"#;
    let cases: [(&[&str], Value); 3] = [
        (
            &[],
            json!([
                {"id":"todo","name":"TODO lines","count":2,"previous_count":3},
                {"id":"no-banned","name":"No banned text","count":0,"previous_count":0}
            ]),
        ),
        (
            &[current],
            json!([
                {"id":"todo","name":"TODO lines","count":2,"previous_count":2},
                {"id":"new","name":"New rule","count":0,"previous_count":null}
            ]),
        ),
        (
            &["{not json", current],
            json!([
                {"id":"todo","name":"TODO lines","count":2,"previous_count":null},
                {"id":"new","name":"New rule","count":0,"previous_count":null}
            ]),
        ),
    ];

    for (commits, expected) in cases {
        for rules in commits {
            commit_rules(&project, rules, "change the rules");
        }

        let (status, rules) = f.call("GET", "/v2/projects/project/rules", None).await;

        assert_eq!(status, StatusCode::OK, "{rules}");
        assert_eq!(
            problems_against(PROJECT_RULES_SHAPE, &rules),
            Vec::<String>::new()
        );
        assert_eq!(rules, json!({ "rules": expected }));
    }
}

#[tokio::test]
async fn the_check_routes_refuse_unknown_ids_bad_digests_and_any_caller_but_the_owner() {
    let f = Fixture::new().await;
    let digest = "a".repeat(64);
    f.ok(
        "POST",
        "/v2/chats",
        json!({"id":"goblin","project_id":"project","selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()}),
    )
    .await;
    let owner = Some(("X-Goblins-Token", OWNER_TOKEN.to_owned()));
    let bridge = Some((
        "Authorization",
        format!("Bearer {}", f.capability("goblin")),
    ));
    let decisions = "/v2/projects/project/rules/decisions";
    let decision = Some(json!({"sha256":digest}));
    let cases = [
        (
            "GET",
            "/v2/tasks/nothing/checks",
            None,
            owner.clone(),
            StatusCode::BAD_REQUEST,
        ),
        (
            "GET",
            "/v2/projects/elsewhere/rules",
            None,
            owner.clone(),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/projects/elsewhere/rules/decisions",
            decision.clone(),
            owner.clone(),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            decisions,
            Some(json!({"sha256":"main"})),
            owner,
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            decisions,
            decision.clone(),
            bridge.clone(),
            StatusCode::FORBIDDEN,
        ),
        ("POST", decisions, decision, None, StatusCode::FORBIDDEN),
        (
            "POST",
            "/v2/agent/tools/call",
            Some(json!({"name":"goblins_rules_decision","arguments":{"sha256":digest}})),
            bridge,
            StatusCode::BAD_REQUEST,
        ),
    ];

    for (method, path, body, credential, expected) in cases {
        let (status, answer) = f.send(method, path, body, credential).await;

        assert_eq!(status, expected, "{method} {path}: {answer}");
    }
    assert!(
        f.application
            .tasks
            .rule_decisions()
            .approved("project")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn the_owner_records_a_rule_decision_once_however_often_it_is_sent() {
    let f = Fixture::new().await;
    let digest = "a".repeat(64);
    let path = "/v2/projects/project/rules/decisions";

    let recorded = f.ok("POST", path, json!({"sha256":digest})).await["decision"].clone();
    let again = f.ok("POST", path, json!({"sha256":digest})).await["decision"].clone();

    assert_eq!(recorded["project_id"], "project");
    assert_eq!(recorded["sha256"], digest.as_str());
    assert!(recorded["recorded_at_ms"].is_i64());
    assert_eq!(recorded, again);
}

#[tokio::test]
async fn the_owners_decision_through_the_rules_route_lets_the_critical_head_past_the_stop() {
    let f = Fixture::new().await;
    let (merge, request, sha256) = f.verified_critical_head().await;
    let (status, refused) = f.call("POST", &merge, Some(request.clone())).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");

    let recorded = f
        .ok(
            "POST",
            "/v2/projects/project/rules/decisions",
            json!({ "sha256": sha256 }),
        )
        .await;
    let (status, answer) = f.call("POST", &merge, Some(request)).await;

    assert_eq!(recorded["decision"]["project_id"], "project");
    assert_eq!(recorded["decision"]["sha256"], sha256.as_str());
    assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
    assert_eq!(answer["error"], "delivery operation not found");
}

#[tokio::test]
async fn a_critical_merge_decision_is_refused_to_anyone_but_the_owner() {
    let f = Fixture::new().await;
    let (merge, request, sha256) = f.verified_critical_head().await;
    f.ok(
        "POST",
        "/v2/chats",
        json!({"id":"goblin","project_id":"project","selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()}),
    )
    .await;
    let bridge = Some((
        "Authorization",
        format!("Bearer {}", f.capability("goblin")),
    ));
    let decisions = "/v2/projects/project/rules/decisions";
    let cases = [
        (
            decisions,
            json!({ "sha256": sha256 }),
            bridge.clone(),
            StatusCode::FORBIDDEN,
        ),
        (
            decisions,
            json!({ "sha256": sha256 }),
            None,
            StatusCode::FORBIDDEN,
        ),
        (
            "/v2/agent/tools/call",
            json!({"name":"goblins_rules_decision","arguments":{"sha256":sha256}}),
            bridge,
            StatusCode::BAD_REQUEST,
        ),
    ];

    for (path, body, credential, expected) in cases {
        let (status, answer) = f.send("POST", path, Some(body), credential).await;
        assert_eq!(status, expected, "{path}: {answer}");
    }
    let (status, refused) = f.call("POST", &merge, Some(request)).await;

    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    let error = refused["error"].as_str().unwrap();
    assert!(error.contains("task sign-in is Critical"), "{error}");
    assert!(error.contains(&sha256), "{error}");
    assert!(
        f.application
            .tasks
            .rule_decisions()
            .approved("project")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_planned_node_names_the_kind_of_its_first_stage() {
    let f = Fixture::new().await;
    let template = json!({"project_id":"project","title":"Check the notes","instruction":"Check the notes.",
        "worker":agent(),"reviewer":review_agent(),"gate":{"argv":["/bin/true"],"resources":small_resources()}});
    f.ok(
        "POST",
        "/v2/portfolio/plans",
        json!({"id":"plan","title":"Planned work","max_active":1,"nodes":[{"id":"work","task":template}]}),
    )
    .await;
    f.create_task("held", "Check the notes and change nothing.")
        .await;
    f.ok(
        "POST",
        "/v2/portfolio/plans",
        json!({"id":"more","title":"More work","max_active":1,"nodes":[{"id":"follow-up","follows":"held",
            "task":{"project_id":"project","title":"More notes","instruction":"Also check the old notes."}}]}),
    )
    .await;

    let plans = f.call("GET", "/v2/portfolio/plans", None).await.1["plans"].clone();

    let first_stage = |plan: &str| {
        plans
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == plan)
            .unwrap()["runs"][0]["nodes"][0]["first_stage"]
            .clone()
    };
    assert_eq!(first_stage("plan"), "plan");
    assert_eq!(first_stage("more"), "implement");
}

#[tokio::test]
async fn the_owner_removes_a_project_note_and_an_unknown_note_is_refused() {
    let f = Fixture::new().await;
    f.ok(
        "POST",
        "/v2/projects/project/context",
        json!({"id":"rules","title":"Rules","body":"Run make check."}),
    )
    .await;

    let (removed, reply) = f
        .call("DELETE", "/v2/projects/project/context/rules", None)
        .await;
    let (unknown, refusal) = f
        .call("DELETE", "/v2/projects/project/context/never-written", None)
        .await;
    let (_, left) = f.call("GET", "/v2/projects/project/context", None).await;

    assert!(removed.is_success(), "{reply}");
    assert_eq!(reply["removed"]["id"], "rules");
    assert!(!unknown.is_success());
    assert!(
        refusal
            .to_string()
            .contains("there is no note never-written"),
        "{refusal}"
    );
    assert_eq!(left["entries"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn test_both_removal_routes_discard_ignored_files_only_when_that_worktree_is_named() {
    let f = Fixture::new().await;
    fs::write(
        f.root.path().join("project/.git/info/exclude"),
        "local.env\n",
    )
    .unwrap();
    let mut worktrees = Vec::new();
    for id in ["by-task", "by-worktree"] {
        f.create_task(id, "Check the notes and change nothing.")
            .await;
        f.stage(id, TaskStepKind::Plan).await;
        f.ok("POST", &format!("/v2/tasks/{id}/cancel"), json!({}))
            .await;
        let worktree = f.application.tasks.get(id).await.unwrap().worktree.unwrap();
        fs::write(worktree.path.join("local.env"), "only copy\n").unwrap();
        worktrees.push(worktree);
    }
    f.tick().await;
    f.tick().await;
    let task_route = "/v2/tasks/by-task/cleanup".to_owned();
    let worktree_route = format!("/v2/projects/project/worktrees/{}/remove", worktrees[1].id);

    for (route, worktree) in [
        (&task_route, &worktrees[0]),
        (&worktree_route, &worktrees[1]),
    ] {
        let (unconfirmed, refused) = f.call("POST", route, None).await;
        let (elsewhere, other) = f
            .call("POST", &format!("{route}?discard_ignored=another"), None)
            .await;
        let (confirmed, removed) = f
            .call(
                "POST",
                &format!("{route}?discard_ignored={}", worktree.id),
                None,
            )
            .await;

        assert_eq!(unconfirmed, StatusCode::CONFLICT, "{refused}");
        assert!(
            refused["error"]
                .as_str()
                .unwrap()
                .contains(&format!("discard_ignored={}", worktree.id)),
            "{refused}"
        );
        assert_eq!(elsewhere, StatusCode::CONFLICT, "{other}");
        assert!(confirmed.is_success(), "{removed}");
        assert!(!worktree.path.exists(), "{removed}");
    }
}

#[tokio::test]
async fn a_route_answers_404_only_when_none_is_stored_and_500_for_a_broken_policy() {
    let f = Fixture::new().await;
    f.create_task("routed", "Check the notes and change nothing.")
        .await;
    f.application
        .tasks
        .create(f.unrouted_task("unrouted"))
        .await
        .unwrap();

    let (routed, route) = f.call("GET", "/v2/tasks/routed/route", None).await;
    let (unrouted, _) = f.call("GET", "/v2/tasks/unrouted/route", None).await;
    fs::write(f.root.path().join("state/dispatch-policy.json"), "{").unwrap();
    let (broken, refusal) = f.call("GET", "/v2/tasks/routed/route", None).await;

    assert_eq!(routed, StatusCode::OK, "{route}");
    assert_eq!(unrouted, StatusCode::NOT_FOUND);
    assert_eq!(broken, StatusCode::INTERNAL_SERVER_ERROR, "{refusal}");
    assert_eq!(
        refusal,
        json!({"error": "the dispatch policy cannot be read; the detail is in the engine's log"})
    );
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes))
}

impl Fixture {
    fn project(&self) -> PathBuf {
        self.root.path().join("project")
    }

    async fn save(
        &self,
        operation_id: &str,
        path: &str,
        expected: &str,
        content: &str,
    ) -> (StatusCode, Value) {
        self.call(
            "POST",
            "/v2/projects/project/file",
            Some(json!({"operation_id":operation_id,"path":path,"expected_sha256":expected,"content":content})),
        )
        .await
    }

    async fn passed_gate(&self, id: &str) -> Value {
        let gate = self
            .ok(
                "POST",
                "/v2/projects/project/gates",
                json!({"id":id,"argv":["/bin/true"],"resources":small_resources()}),
            )
            .await["gate"]
            .clone();
        let session_id = gate["session_id"].as_str().unwrap().to_owned();
        let mut address = None;
        for _ in 0..20 {
            self.tick().await;
            if let Ok(session) = self.service.status(&session_id).await
                && session.address.is_some()
            {
                address = session.address;
                break;
            }
        }
        self.exit_terminal(&address.expect("the gate never reached a fixture terminal"));
        self.tick().await;
        self.gate(id).await
    }

    async fn gate(&self, id: &str) -> Value {
        self.call("GET", &format!("/v2/projects/project/gates/{id}"), None)
            .await
            .1["gate"]
            .clone()
    }

    fn staged_saves(&self) -> Vec<String> {
        fs::read_dir(self.project())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".goblins-save-"))
            .collect()
    }
}

#[tokio::test]
async fn test_file_save_writes_and_makes_gate_stale() {
    let f = Fixture::new().await;
    let file = f.project().join("notes.txt");
    fs::write(&file, "TODO first\n").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(f.passed_gate("before-save").await["status"], "passed");

    let (status, saved) = f
        .save(
            "save-1",
            "notes.txt",
            &sha256_hex(b"TODO first\n"),
            "TODO second\n",
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        saved,
        json!({"file":{"path":"notes.txt","content":"TODO second\n","sha256":sha256_hex(b"TODO second\n")}})
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "TODO second\n");
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert_eq!(f.gate("before-save").await["status"], "stale");
    assert!(f.staged_saves().is_empty());
}

#[tokio::test]
async fn test_file_save_that_stops_part_way_makes_gate_stale() {
    let f = Fixture::new().await;
    let folder = f.project().join("locked");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("notes.txt"), "TODO first\n").unwrap();
    assert_eq!(f.passed_gate("before-save").await["status"], "passed");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();

    let (status, stopped) = f
        .save(
            "save-1",
            "locked/notes.txt",
            &sha256_hex(b"TODO first\n"),
            "TODO second\n",
        )
        .await;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();

    assert!(!status.is_success(), "{stopped}");
    assert_ne!(status, StatusCode::CONFLICT, "{stopped}");
    assert_eq!(
        fs::read_to_string(folder.join("notes.txt")).unwrap(),
        "TODO first\n"
    );
    assert_eq!(f.gate("before-save").await["status"], "stale");
}

#[tokio::test]
async fn test_engine_start_removes_the_staged_copy_a_stopped_save_left() {
    let f = Fixture::new().await;
    let staged = format!(".goblins-save-{}", "a".repeat(32));
    let folder = f.project().join("src");
    let elsewhere = f.root.path().join("elsewhere");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    fs::write(folder.join(&staged), "half a save\n").unwrap();
    fs::write(elsewhere.join(&staged), "not a save\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, f.project().join("linked")).unwrap();
    let db = rusqlite::Connection::open(f.root.path().join("state/state.sqlite3")).unwrap();
    for (operation, path) in [("save-1", "src/notes.txt"), ("save-2", "linked/notes.txt")] {
        db.execute(
            "INSERT INTO delivery_operations_v1(kind,project_id,operation_id,digest,data) VALUES('file','project',?1,'digest',?2)",
            rusqlite::params![
                operation,
                json!({"path":path,"sha256":"0".repeat(64),"state":"pending","error":null,"staged":staged}).to_string()
            ],
        )
        .unwrap();
    }

    let _restarted = f.restart().await;

    assert!(!folder.join(&staged).exists());
    assert_eq!(
        fs::read_to_string(elsewhere.join(&staged)).unwrap(),
        "not a save\n"
    );
    let states: Vec<String> = db
        .prepare("SELECT json_extract(data,'$.state') FROM delivery_operations_v1 WHERE kind='file' ORDER BY operation_id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(states, ["uncertain", "uncertain"]);
}

#[tokio::test]
async fn test_file_save_refuses_path_outside_worktree() {
    let f = Fixture::new().await;
    let outside = f.root.path().join("outside.txt");
    fs::write(&outside, "keep\n").unwrap();
    let expected = sha256_hex(b"keep\n");

    for path in [
        "../outside.txt",
        outside.to_str().unwrap(),
        "./outside.txt",
        "notes/../../outside.txt",
        "",
    ] {
        let (status, refused) = f.save("save-1", path, &expected, "changed\n").await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {refused}");
    }
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep\n");
}

#[tokio::test]
async fn test_file_save_refuses_symlink_component() {
    let f = Fixture::new().await;
    let elsewhere = f.root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("secret.txt"), "keep\n").unwrap();
    fs::write(f.project().join("notes.txt"), "keep\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, f.project().join("linked")).unwrap();
    std::os::unix::fs::symlink(elsewhere.join("secret.txt"), f.project().join("secret.txt"))
        .unwrap();
    std::os::unix::fs::symlink("notes.txt", f.project().join("alias.txt")).unwrap();

    for path in ["linked/secret.txt", "secret.txt", "alias.txt"] {
        let (status, refused) = f
            .save("save-1", path, &sha256_hex(b"keep\n"), "changed\n")
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {refused}");
    }
    assert_eq!(
        fs::read_to_string(elsewhere.join("secret.txt")).unwrap(),
        "keep\n"
    );
    assert_eq!(
        fs::read_to_string(f.project().join("notes.txt")).unwrap(),
        "keep\n"
    );
    assert!(
        fs::symlink_metadata(f.project().join("alias.txt"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[tokio::test]
async fn test_file_save_refuses_git_directory() {
    let f = Fixture::new().await;
    let config = fs::read(f.project().join(".git/config")).unwrap();
    fs::create_dir_all(f.project().join("src/.GIT")).unwrap();
    fs::write(f.project().join("src/.GIT/notes"), "keep\n").unwrap();

    for (path, before) in [
        (".git/config", config.as_slice()),
        ("src/.GIT/notes", &b"keep\n"[..]),
    ] {
        let (status, refused) = f
            .save("save-1", path, &sha256_hex(before), "[core]\n")
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {refused}");
        assert_eq!(fs::read(f.project().join(path)).unwrap(), before);
    }
}

#[tokio::test]
async fn test_file_save_refuses_every_other_name_of_the_git_folder() {
    let f = Fixture::new().await;

    for path in [
        "GIT~1/config",
        "git~12/config",
        "src/Git~3/config",
        ".git./config",
        ".git /config",
        ".git::$INDEX_ALLOCATION/config",
        "notes.txt::$DATA",
        "src./notes.txt",
        "notes.txt ",
    ] {
        let file = f.project().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "keep\n").unwrap();

        let (status, refused) = f
            .save("save-1", path, &sha256_hex(b"keep\n"), "[core]\n")
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {refused}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "keep\n", "{path}");
    }
}

#[tokio::test]
async fn test_file_save_refuses_the_git_folders_of_a_linked_worktree_by_identity() {
    let f = Fixture::new().await;
    let linked = f.root.path().join("linked");
    git(
        &f.project(),
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            linked.to_str().unwrap(),
        ],
    );
    let common = linked.join("meta");
    fs::rename(f.project().join(".git"), &common).unwrap();
    fs::write(
        linked.join(".git"),
        format!("gitdir: {}\n", common.join("worktrees/linked").display()),
    )
    .unwrap();
    fs::hard_link(linked.join(".git"), linked.join("pointer")).unwrap();
    fs::write(linked.join("notes.txt"), "TODO first\n").unwrap();
    f.ok(
        "POST",
        "/v2/projects",
        json!({"id":"linked","name":"Linked","cwd":linked}),
    )
    .await;

    for path in ["meta/config", "meta/worktrees/linked/HEAD", "pointer"] {
        let before = fs::read(linked.join(path)).unwrap();
        let (status, refused) = f
            .call(
                "POST",
                "/v2/projects/linked/file",
                Some(json!({"operation_id":"save-1","path":path,"expected_sha256":sha256_hex(&before),"content":"[core]\n"})),
            )
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {refused}");
        assert_eq!(fs::read(linked.join(path)).unwrap(), before, "{path}");
    }
    let (status, saved) = f
        .call(
            "POST",
            "/v2/projects/linked/file",
            Some(json!({"operation_id":"save-2","path":"notes.txt","expected_sha256":sha256_hex(b"TODO first\n"),"content":"TODO second\n"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        fs::read_to_string(linked.join("notes.txt")).unwrap(),
        "TODO second\n"
    );
}

#[tokio::test]
async fn test_file_save_refuses_file_changed_since_read() {
    let f = Fixture::new().await;
    fs::write(f.project().join("notes.txt"), "TODO first\n").unwrap();
    let shown = sha256_hex(b"TODO first\n");
    fs::write(f.project().join("notes.txt"), "TODO changed elsewhere\n").unwrap();

    let (status, refused) = f.save("save-1", "notes.txt", &shown, "TODO mine\n").await;

    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(
        fs::read_to_string(f.project().join("notes.txt")).unwrap(),
        "TODO changed elsewhere\n"
    );
    let (missing, refused) = f.save("save-2", "absent.txt", &shown, "TODO mine\n").await;
    assert_eq!(missing, StatusCode::BAD_REQUEST, "{refused}");
    assert!(!f.project().join("absent.txt").exists());
}

#[tokio::test]
async fn test_file_save_refuses_binary_content() {
    let f = Fixture::new().await;
    fs::write(f.project().join("notes.txt"), "TODO first\n").unwrap();
    fs::write(f.project().join("image.bin"), b"\x89PNG\0\0").unwrap();

    let (with_nul, refused) = f
        .save(
            "save-1",
            "notes.txt",
            &sha256_hex(b"TODO first\n"),
            "TODO\u{0}\n",
        )
        .await;
    let (binary_on_disk, kept) = f
        .save(
            "save-2",
            "image.bin",
            &sha256_hex(b"\x89PNG\0\0"),
            "text now\n",
        )
        .await;
    let (too_large, large) = f
        .save(
            "save-3",
            "notes.txt",
            &sha256_hex(b"TODO first\n"),
            &"x".repeat(512 * 1024 + 1),
        )
        .await;

    assert_eq!(with_nul, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(binary_on_disk, StatusCode::BAD_REQUEST, "{kept}");
    assert_eq!(too_large, StatusCode::BAD_REQUEST, "{large}");
    assert_eq!(
        fs::read_to_string(f.project().join("notes.txt")).unwrap(),
        "TODO first\n"
    );
    assert_eq!(
        fs::read(f.project().join("image.bin")).unwrap(),
        b"\x89PNG\0\0"
    );
}

#[tokio::test]
async fn test_file_save_repeat_writes_once() {
    let f = Fixture::new().await;
    let file = f.project().join("notes.txt");
    fs::write(&file, "TODO first\n").unwrap();
    let shown = sha256_hex(b"TODO first\n");
    let (_, first) = f.save("save-1", "notes.txt", &shown, "TODO second\n").await;

    let (status, repeated) = f.save("save-1", "notes.txt", &shown, "TODO second\n").await;
    let (other, refused) = f.save("save-1", "notes.txt", &shown, "TODO third\n").await;
    fs::write(&file, "TODO changed elsewhere\n").unwrap();
    let (changed, stale) = f.save("save-1", "notes.txt", &shown, "TODO second\n").await;

    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert_eq!(repeated, first);
    assert_eq!(other, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(changed, StatusCode::CONFLICT, "{stale}");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "TODO changed elsewhere\n"
    );
}

#[tokio::test]
async fn test_permissions_true_for_idle_project() {
    let f = Fixture::new().await;

    let (status, permissions) = f
        .call("GET", "/v2/projects/project/permissions", None)
        .await;
    let (unknown, refused) = f
        .call("GET", "/v2/projects/missing/permissions", None)
        .await;

    assert_eq!(status, StatusCode::OK, "{permissions}");
    assert_eq!(permissions, json!({"can_edit_files":true}));
    assert_eq!(unknown, StatusCode::BAD_REQUEST, "{refused}");
}

#[tokio::test]
async fn test_permissions_false_while_session_runs() {
    let f = Fixture::new().await;
    fs::write(f.project().join("notes.txt"), "TODO first\n").unwrap();
    f.ok(
        "POST",
        "/v2/sessions",
        json!({"id":"busy","cwd":f.project(),"argv":["/bin/echo","busy"],"resources":small_resources(),"priority":0}),
    )
    .await;

    let permissions = f
        .call("GET", "/v2/projects/project/permissions", None)
        .await
        .1;
    let (status, refused) = f
        .save(
            "save-1",
            "notes.txt",
            &sha256_hex(b"TODO first\n"),
            "TODO second\n",
        )
        .await;

    assert_eq!(permissions, json!({"can_edit_files":false}));
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(
        fs::read_to_string(f.project().join("notes.txt")).unwrap(),
        "TODO first\n"
    );
}

fn session_in(id: &str, folder: &Path) -> Value {
    json!({"id":id,"cwd":folder,"argv":["/bin/echo","busy"],"resources":small_resources(),"priority":0})
}

#[tokio::test]
async fn test_file_save_refuses_while_a_session_works_in_a_subfolder() {
    let f = Fixture::new().await;
    let folder = f.project().join("src");
    fs::create_dir(&folder).unwrap();
    fs::write(f.project().join("notes.txt"), "TODO first\n").unwrap();
    f.ok("POST", "/v2/sessions", session_in("busy", &folder))
        .await;

    let permissions = f
        .call("GET", "/v2/projects/project/permissions", None)
        .await
        .1;
    let (status, refused) = f
        .save(
            "save-1",
            "notes.txt",
            &sha256_hex(b"TODO first\n"),
            "TODO second\n",
        )
        .await;

    assert_eq!(permissions, json!({"can_edit_files":false}));
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(
        fs::read_to_string(f.project().join("notes.txt")).unwrap(),
        "TODO first\n"
    );
}

#[tokio::test]
async fn test_session_start_is_refused_while_a_save_holds_its_folder() {
    let f = Fixture::new().await;
    let folder = f.project().join("src");
    fs::create_dir(&folder).unwrap();

    let saving = f
        .service
        .mark_saving(&f.project().canonicalize().unwrap())
        .await;
    let (during, refused) = f
        .call("POST", "/v2/sessions", Some(session_in("busy", &folder)))
        .await;
    drop(saving);
    let (after, started) = f
        .call("POST", "/v2/sessions", Some(session_in("busy", &folder)))
        .await;

    assert_eq!(during, StatusCode::CONFLICT, "{refused}");
    assert!(after.is_success(), "{started}");
}

#[tokio::test]
async fn test_history_lists_commits() {
    let f = Fixture::new().await;
    let fresh = f.root.path().join("fresh");
    fs::create_dir(&fresh).unwrap();
    git(&fresh, &["init", "-q"]);
    f.ok(
        "POST",
        "/v2/projects",
        json!({"id":"fresh","name":"Fresh","cwd":fresh}),
    )
    .await;

    let (status, history) = f.call("GET", "/v2/projects/project/history", None).await;
    let unborn = f.call("GET", "/v2/projects/fresh/history", None).await.1;

    assert_eq!(status, StatusCode::OK, "{history}");
    assert_eq!(history["truncated"], false);
    let commits = history["commits"].as_array().unwrap();
    let subjects: Vec<&str> = commits
        .iter()
        .map(|commit| commit["subject"].as_str().unwrap())
        .collect();
    assert_eq!(subjects, ["lower the TODO count", "rules", "base"]);
    for commit in commits {
        let mut keys: Vec<&str> = commit
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["author", "committed_at_ms", "id", "subject"],
            "{commit}"
        );
        assert_eq!(commit["author"], "Fixture");
        assert!(commit["committed_at_ms"].as_u64().unwrap() > 0);
        assert_eq!(commit["id"].as_str().unwrap().len(), 40);
    }
    assert_eq!(unborn, json!({"commits":[],"truncated":false}));
}

#[tokio::test]
async fn test_history_reads_commits_whose_text_holds_separators_bad_bytes_or_a_huge_subject() {
    let f = Fixture::new().await;
    let project = f.project();
    let forged = format!(
        "real\u{1e}{}\u{1f}Forged\u{1f}0\u{1f}forged row",
        "f".repeat(40)
    );
    let signer = "Mal\u{1f}lo\u{1e}ry";
    git(
        &project,
        &[
            "-c",
            &format!("user.name={signer}"),
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            &forged,
        ],
    );
    let mut raw = format!(
        "tree {}\nparent {}\nauthor Fixture <fixture@example.invalid> 1700000000 +0000\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\n\nbad ",
        git(&project, &["rev-parse", "HEAD^{tree}"]),
        git(&project, &["rev-parse", "HEAD"])
    )
    .into_bytes();
    raw.extend(b"\xff subject\n");
    let object = f.root.path().join("commit");
    fs::write(&object, raw).unwrap();
    let crafted = git(
        &project,
        &[
            "hash-object",
            "-w",
            "-t",
            "commit",
            object.to_str().unwrap(),
        ],
    );
    git(&project, &["update-ref", "HEAD", &crafted]);
    let message = f.root.path().join("message");
    let huge = "x".repeat(2 * 1024 * 1024 - 64);
    fs::write(&message, format!("{huge}\n")).unwrap();
    git(
        &project,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-F",
            message.to_str().unwrap(),
        ],
    );

    let (status, history) = f.call("GET", "/v2/projects/project/history", None).await;

    assert_eq!(status, StatusCode::OK, "{history}");
    let commits = history["commits"].as_array().unwrap();
    let subjects: Vec<&str> = commits
        .iter()
        .map(|commit| commit["subject"].as_str().unwrap())
        .collect();
    assert_eq!(subjects.len(), 6, "{subjects:?}");
    assert!(
        subjects[0].len() < huge.len() && huge.starts_with(subjects[0]),
        "{}",
        subjects[0].len()
    );
    assert_eq!(
        subjects[1..],
        [
            "bad \u{fffd} subject",
            forged.as_str(),
            "lower the TODO count",
            "rules",
            "base"
        ]
    );
    assert_eq!(commits[2]["author"], signer);
    for commit in &commits[..3] {
        let id = commit["id"].as_str().unwrap();
        let (shown, described) = f
            .call("GET", &format!("/v2/projects/project/history/{id}"), None)
            .await;

        assert_eq!(shown, StatusCode::OK, "{described}");
        assert_eq!(described["commit"], *commit);
    }
}

#[tokio::test]
async fn test_history_refuses_unknown_project() {
    let f = Fixture::new().await;

    let (status, refused) = f.call("GET", "/v2/projects/missing/history", None).await;
    let (unauthenticated, _) = f
        .send("GET", "/v2/projects/project/history", None, None)
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(unauthenticated, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn test_commit_diff_returns_diff() {
    let f = Fixture::new().await;
    let history = f.call("GET", "/v2/projects/project/history", None).await.1;
    let rules = history["commits"][1].clone();
    let short = &rules["id"].as_str().unwrap()[..12];

    let (status, shown) = f
        .call(
            "GET",
            &format!("/v2/projects/project/history/{short}"),
            None,
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["commit"], rules);
    assert_eq!(shown["truncated"], false);
    let diff = shown["diff"].as_str().unwrap();
    assert!(
        diff.contains("diff --git a/.goblins/rules.json b/.goblins/rules.json"),
        "{diff}"
    );
    assert!(diff.contains("+{\"rules\""), "{diff}");
}

#[tokio::test]
async fn test_history_file_is_read_from_the_commit_and_rejects_parent_paths() {
    let f = Fixture::new().await;
    let history = f.call("GET", "/v2/projects/project/history", None).await.1;
    let commit = history["commits"][1]["id"].as_str().unwrap();
    let route = format!("/v2/projects/project/history/{commit}/file?path=");

    let (status, file) = f
        .call("GET", &format!("{route}.goblins/rules.json"), None)
        .await;
    let (invalid, _) = f.call("GET", &format!("{route}../outside"), None).await;

    assert_eq!(status, StatusCode::OK, "{file}");
    assert!(file["content"].as_str().unwrap().contains("rules"));
    assert_eq!(invalid, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_commit_diff_refuses_option_shaped_id() {
    let f = Fixture::new().await;
    let too_long = "a".repeat(65);

    for commit in [
        "--output=stolen",
        "HEAD",
        "abc",
        "ABCDEF1234",
        too_long.as_str(),
    ] {
        let (status, refused) = f
            .call(
                "GET",
                &format!("/v2/projects/project/history/{commit}"),
                None,
            )
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{commit}: {refused}");
    }
    assert!(!f.project().join("stolen").exists());
}

#[tokio::test]
async fn test_commit_diff_refuses_commit_outside_history() {
    let f = Fixture::new().await;
    let project = f.project();
    git(&project, &["switch", "-q", "-c", "elsewhere"]);
    fs::write(project.join("aside.txt"), "aside\n").unwrap();
    git(&project, &["add", "aside.txt"]);
    git(&project, &["commit", "-q", "-m", "aside"]);
    let aside = String::from_utf8(
        Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    git(&project, &["switch", "-q", "-"]);

    let (status, refused) = f
        .call(
            "GET",
            &format!("/v2/projects/project/history/{aside}"),
            None,
        )
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
}
