#![cfg(unix)]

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
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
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

fn git(project: &Path, args: &[&str]) {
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
        let fixture = Self {
            root,
            service,
            application,
            app: router(control),
        };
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

    async fn verified_critical_head(&self) -> (String, Value, String) {
        self.ok(
            "POST",
            "/v2/tasks",
            json!({"id":"sign-in","project_id":"project","title":"Fix the sign-in","instruction":"Fix the sign-in check.",
                "worker":agent(),"reviewer":review_agent(),"gate":{"argv":["/bin/true"],"resources":small_resources()},
                "touches":["src/auth/login.rs"]}),
        )
        .await;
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
    f.pass_gate("deep").await;
    f.settle_stage("deep", TaskStepKind::Review, APPROVED_REVIEW)
        .await;
    f.settle_stage(
        "deep",
        TaskStepKind::ProductTest,
        r#"{"verdict":"approved","summary":"The notes read as asked.","findings":[],"attachments":[{"name":"notes","text":"TODO\n"}]}"#,
    )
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
    use goblins_core::{
        gates::RunGate,
        harness::{ChatCreateRequest, HarnessKind},
        resources::ResourceRequest,
        tasks::{CreateTask, RepairBudget},
    };
    let f = Fixture::new().await;
    f.create_task("routed", "Check the notes and change nothing.")
        .await;
    let project = f.root.path().join("project");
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
    f.application
        .tasks
        .create(CreateTask {
            id: "unrouted".into(),
            project_id: "project".into(),
            title: "Check the notes".into(),
            instruction: "Check the notes and change nothing.".into(),
            base: "HEAD".into(),
            worker: profile("unrouted-worker", "build"),
            reviewer: profile("unrouted-review", "review"),
            implementer: None,
            repairer: None,
            adversary: None,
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
        })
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
