#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    bridge::BridgeScope, resources::ResourcePolicy, session::SessionService,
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
    path::PathBuf,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32131";
const OWNER: &str = "shows-instance-token";
const PEER: &str = r#"#!/usr/bin/python3
import json, sys
for line in sys.stdin:
    request = json.loads(line)
    if request['method'] == 'hello':
        result = {'generation': 1, 'version': '0.1.23', 'core': {'id': 'shows-core', 'name': 'fixture'}, 'framed': False, 'methods': ['hello', 'server.status'], 'features': []}
        print(json.dumps({'jsonrpc': '2.0', 'id': request['id'], 'result': result}), flush=True)
    else:
        print(json.dumps({'jsonrpc': '2.0', 'id': request['id'], 'result': {}}), flush=True)
"#;

const SHOWS_PAGE_SHAPE: &str = r#"{
  "mirrors": "apps/web/src/shows-api.ts recordSchema and pageSchema",
  "shape": {"object": {
    "quiet": "bool",
    "shows": {"array": {"object": {
      "seq": "positive",
      "chat_id": "id",
      "quest_id": {"nullable": "id"},
      "stage": {"nullable": {"line": 48}},
      "goblin": {"line": 48},
      "origin": {"enum": ["goblin", "picture", "plan", "progress"]},
      "kind": {"enum": ["picture", "pair", "diagram", "chart", "change", "route", "explain", "progress"]},
      "line": {"line": 240},
      "caption": {"nullable": {"line": 180}},
      "pictures": {"array": {"object": {"sha256": "sha256", "width": "side", "height": "side"}}, "max": 2},
      "widget": {"nullable": "object"},
      "change": {"nullable": {"object": {
        "path": "id",
        "added": "count",
        "removed": "count",
        "lines": {"array": {"object": {"tone": {"enum": ["context", "add", "remove"]}, "text": "string"}}, "min": 1, "max": 96}
      }}},
      "explain": {"nullable": {"object": {"title": {"line": 80}, "body": {"text": 600}}}},
      "progress": {"nullable": {"object": {
        "steps_done": {"nullable": "step"},
        "steps_total": {"nullable": "step"},
        "happened": {"line": 180},
        "next": {"nullable": {"line": 180}}
      }}},
      "in_chat": "bool",
      "created_at_ms": "count"
    }}}
  }}
}"#;

fn shape_problems(shape: &Value, value: &Value, at: &str, problems: &mut Vec<String>) {
    let mut refuse = |what: &str| problems.push(format!("{at} {what}: {value}"));
    let length = |text: &str| text.encode_utf16().count();
    let is_line = |text: &str, max: u64| {
        !text.is_empty()
            && length(text) as u64 <= max
            && !text.chars().any(|c| c.is_ascii_control())
    };
    match shape {
        Value::String(kind) => {
            let is_valid = match kind.as_str() {
                "id" => value.as_str().is_some_and(|text| !text.is_empty()),
                "string" => value.is_string(),
                "bool" => value.is_boolean(),
                "object" => value.is_object(),
                "count" => value.as_u64().is_some(),
                "positive" => value.as_u64().is_some_and(|number| number > 0),
                "step" => value.as_u64().is_some_and(|number| number <= 24),
                "side" => value
                    .as_u64()
                    .is_some_and(|number| (1..=8192).contains(&number)),
                "sha256" => value.as_str().is_some_and(|text| {
                    text.len() == 64
                        && text
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                }),
                other => panic!("unknown shape {other}"),
            };
            if !is_valid {
                refuse(&format!("is not a valid {kind}"));
            }
        }
        Value::Object(rule) if rule.contains_key("line") => {
            if !value
                .as_str()
                .is_some_and(|text| is_line(text, rule["line"].as_u64().unwrap()))
            {
                refuse("is not one line within its length");
            }
        }
        Value::Object(rule) if rule.contains_key("text") => {
            let max = rule["text"].as_u64().unwrap();
            if !value.as_str().is_some_and(|text| {
                !text.is_empty()
                    && length(text) as u64 <= max
                    && !text.chars().any(|c| c.is_ascii_control() && c != '\n')
            }) {
                refuse("is not plain text within its length");
            }
        }
        Value::Object(rule) if rule.contains_key("nullable") => {
            if !value.is_null() {
                shape_problems(&rule["nullable"], value, at, problems);
            }
        }
        Value::Object(rule) if rule.contains_key("enum") => {
            if !rule["enum"].as_array().unwrap().contains(value) {
                refuse("is not a known value");
            }
        }
        Value::Object(rule) if rule.contains_key("array") => {
            let Some(items) = value.as_array() else {
                return refuse("is not an array");
            };
            let min = rule.get("min").and_then(Value::as_u64).unwrap_or(0) as usize;
            let max = rule.get("max").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
            if !(min..=max).contains(&items.len()) {
                return refuse("has the wrong number of items");
            }
            for (index, item) in items.iter().enumerate() {
                shape_problems(&rule["array"], item, &format!("{at}[{index}]"), problems);
            }
        }
        Value::Object(rule) => {
            let Some(object) = value.as_object() else {
                return refuse("is not an object");
            };
            for (name, field) in rule["object"].as_object().unwrap() {
                match object.get(name) {
                    Some(entry) => shape_problems(field, entry, &format!("{at}.{name}"), problems),
                    None => problems.push(format!("{at}.{name} is missing")),
                }
            }
        }
        other => panic!("unknown shape {other}"),
    }
}

fn page_problems(value: &Value) -> Vec<String> {
    let contract: Value = serde_json::from_str(SHOWS_PAGE_SHAPE).unwrap();
    let mut problems = Vec::new();
    shape_problems(&contract["shape"], value, "$", &mut problems);
    problems
}

fn peer() -> PathBuf {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = DIRECTORY.get_or_init(|| {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("hc-shows");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    directory.path().join("hc-shows")
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    bytes
}

struct Fixture {
    root: TempDir,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let sessions = SessionService::open(
            &root.path().join("state"),
            &peer(),
            "goblins-shows-test",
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
            sessions.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{HOST}"),
        )
        .await
        .unwrap();
        let control = Control {
            app: application.clone(),
            sessions: sessions.clone(),
            workflows: WorkflowService::open(sessions).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: HOST.parse().unwrap(),
                instance: OWNER.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        };
        let fixture = Self {
            root,
            application,
            app: router(control),
        };
        fixture
            .owner(
                "POST",
                "/v2/projects",
                Some(json!({"id":"project","name":"Project","cwd":project})),
            )
            .await;
        let catalog = fixture.owner("GET", "/v2/catalog", None).await.1;
        let profile = json!({"id":"fixture","label":"Fixture","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","review","mcp_tools"]});
        fixture
            .owner(
                "POST",
                "/v2/catalog",
                Some(
                    json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
                ),
            )
            .await;
        fixture
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        credential: Option<(&str, String)>,
    ) -> (StatusCode, Value, axum::http::HeaderMap, Vec<u8>) {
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
        let (status, headers) = (response.status(), response.headers().clone());
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
            headers,
            bytes.to_vec(),
        )
    }

    async fn owner(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, value, _, _) = self
            .send(method, path, body, Some(("X-Goblins-Token", OWNER.into())))
            .await;
        assert!(
            status.is_success() || method == "GET",
            "{method} {path}: {status}: {value}"
        );
        (status, value)
    }

    async fn goblin_token(&self, chat_id: &str) -> String {
        self.owner(
            "POST",
            "/v2/chats",
            Some(json!({"id":chat_id,"project_id":"project",
                "selection":{"mode":"explicit","profile_id":"fixture"},
                "resources":{"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"}})),
        )
        .await;
        let descriptor = self
            .application
            .bridge
            .prepare(BridgeScope {
                chat_id: chat_id.into(),
                project_id: "project".into(),
                server_ids: Default::default(),
                browser_ids: Default::default(),
                read_only: false,
            })
            .await
            .unwrap();
        let descriptor: Value = serde_json::from_slice(&fs::read(descriptor).unwrap()).unwrap();
        descriptor["capability_token"].as_str().unwrap().to_owned()
    }

    async fn show(&self, token: &str, arguments: Value) -> (StatusCode, Value) {
        let (status, value, _, _) = self
            .send(
                "POST",
                "/v2/agent/tools/call",
                Some(json!({"name":"goblins_show","arguments":arguments})),
                Some(("Authorization", format!("Bearer {token}"))),
            )
            .await;
        (status, value)
    }
}

#[tokio::test]
async fn shows_are_served_in_the_shape_the_screen_reads_with_their_pictures() {
    let fixture = Fixture::new().await;
    let picture = png(640, 400);
    fs::write(fixture.root.path().join("project/login.png"), &picture).unwrap();
    let token = fixture.goblin_token("goblin-chat").await;

    let (status, receipt) = fixture
        .show(
            &token,
            json!({"id":"login","kind":"picture","caption":"The sign-in page after the fix","pictures":["login.png"]}),
        )
        .await;
    fixture
        .show(
            &token,
            json!({"id":"why","kind":"explain","caption":"So the login bug makes sense",
                "explain":{"title":"Why the token refreshes early","body":"A token is a pass that expires.\nRefreshing a minute early means no request meets an expired pass."}}),
        )
        .await;
    fixture
        .show(
            &token,
            json!({"id":"steps","kind":"progress","caption":"Halfway there",
                "progress":{"steps_done":2,"steps_total":4,"happened":"Unit tests passed","next":"Review"}}),
        )
        .await;
    let (_, page) = fixture.owner("GET", "/v2/shows?after_seq=0", None).await;
    let (_, later) = fixture.owner("GET", "/v2/shows?after_seq=2", None).await;
    let sha256 = page["shows"][0]["pictures"][0]["sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    let (picture_status, _, headers, bytes) = fixture
        .send(
            "GET",
            &format!("/v2/shows/pictures/{sha256}"),
            None,
            Some(("X-Goblins-Token", OWNER.into())),
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt, json!({"show_id":1,"placed":true}));
    assert_eq!(page_problems(&page), Vec::<String>::new());
    assert_eq!(page["shows"].as_array().unwrap().len(), 3);
    assert_eq!(
        page["shows"][0]["goblin"]
            .as_str()
            .map(str::len)
            .map(|length| length > 0),
        Some(true)
    );
    assert_eq!(page_problems(&later), Vec::<String>::new());
    assert_eq!(later["shows"].as_array().unwrap().len(), 1);
    assert_eq!(later["shows"][0]["seq"], 3);
    assert_eq!(picture_status, StatusCode::OK);
    assert_eq!(bytes, picture);
    for (name, expected) in [
        ("content-type", "image/png".to_owned()),
        ("x-goblins-sha256", sha256.clone()),
        ("x-goblins-image-width", "640".to_owned()),
        ("x-goblins-image-height", "400".to_owned()),
    ] {
        assert_eq!(headers[name].to_str().unwrap(), expected, "{name}");
    }
}

#[tokio::test]
async fn a_refused_show_reaches_the_goblin_with_its_reason() {
    let fixture = Fixture::new().await;
    fs::write(
        fixture.root.path().join("project/page.png"),
        b"<html><body>not a picture</body></html>",
    )
    .unwrap();
    let token = fixture.goblin_token("goblin-chat").await;

    let (status, refusal) = fixture
        .show(
            &token,
            json!({"id":"page","kind":"picture","caption":"A page","pictures":["page.png"]}),
        )
        .await;
    let (_, page) = fixture.owner("GET", "/v2/shows", None).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        refusal["error"]
            .as_str()
            .unwrap()
            .starts_with("the picture page.png cannot be shown"),
        "{refusal}"
    );
    assert_eq!(page, json!({"shows":[],"quiet":false}));
}

#[tokio::test]
async fn the_owner_routes_need_the_owner_token_and_name_pictures_by_digest() {
    let fixture = Fixture::new().await;

    let mut statuses = Vec::new();
    for (method, path, body) in [
        ("GET", "/v2/shows?after_seq=0".to_owned(), None),
        (
            "GET",
            format!("/v2/shows/pictures/{}", "a".repeat(64)),
            None,
        ),
        (
            "PUT",
            "/v2/shows/quiet".to_owned(),
            Some(json!({"quiet":true})),
        ),
    ] {
        statuses.push(fixture.send(method, &path, body, None).await.0);
    }
    let (missing, _, _, _) = fixture
        .send(
            "GET",
            &format!("/v2/shows/pictures/{}", "a".repeat(64)),
            None,
            Some(("X-Goblins-Token", OWNER.into())),
        )
        .await;
    let (malformed, _, _, _) = fixture
        .send(
            "GET",
            "/v2/shows/pictures/not-a-digest",
            None,
            Some(("X-Goblins-Token", OWNER.into())),
        )
        .await;

    assert!(
        statuses.iter().all(|status| status.is_client_error()),
        "{statuses:?}"
    );
    assert!(
        statuses
            .iter()
            .all(|status| *status != StatusCode::NOT_FOUND),
        "{statuses:?}"
    );
    assert_eq!(missing, StatusCode::NOT_FOUND);
    assert_eq!(malformed, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_picture_that_made_room_for_newer_ones_is_answered_as_no_longer_kept() {
    let fixture = Fixture::new().await;
    let token = fixture.goblin_token("goblin-chat").await;
    for number in 0..5u8 {
        let mut picture = png(20, 20);
        picture.resize(4 * 1024 * 1024, number);
        fs::write(
            fixture
                .root
                .path()
                .join(format!("project/shot-{number}.png")),
            &picture,
        )
        .unwrap();
        let (status, receipt) = fixture
            .show(
                &token,
                json!({"id":format!("shot-{number}"),"kind":"picture","caption":"A screenshot",
                    "pictures":[format!("shot-{number}.png")]}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{receipt}");
    }
    let (_, page) = fixture.owner("GET", "/v2/shows?after_seq=0", None).await;
    let digest_of = |index: usize| {
        page["shows"][index]["pictures"][0]["sha256"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    let mut answers = Vec::new();
    for index in [0, 1, 4] {
        let (status, value, _, _) = fixture
            .send(
                "GET",
                &format!("/v2/shows/pictures/{}", digest_of(index)),
                None,
                Some(("X-Goblins-Token", OWNER.into())),
            )
            .await;
        answers.push((status, value));
    }

    assert_eq!(page["shows"].as_array().unwrap().len(), 5);
    assert_eq!(answers[0].0, StatusCode::OK);
    assert_eq!(
        answers[1],
        (
            StatusCode::GONE,
            json!({"error":"this picture made room for newer ones and is no longer kept"})
        )
    );
    assert_eq!(answers[2].0, StatusCode::OK);
}

#[tokio::test]
async fn a_show_placed_before_away_is_answered_as_not_in_the_chat_while_away_is_on() {
    let fixture = Fixture::new().await;
    let token = fixture.goblin_token("goblin-chat").await;
    let route = |id: &str| json!({"id":id,"kind":"route","caption":"Kept the sessions table and added one column"});
    let in_chat = |page: &Value| -> Vec<Value> {
        page["shows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|show| show["in_chat"].clone())
            .collect()
    };

    let (_, placed) = fixture.show(&token, route("before-away")).await;
    fixture.owner("POST", "/v2/away/on", None).await;
    let (_, during) = fixture.owner("GET", "/v2/shows?after_seq=0", None).await;
    let (_, withheld) = fixture.show(&token, route("while-away")).await;
    let (_, later_during) = fixture.owner("GET", "/v2/shows?after_seq=0", None).await;
    fixture.owner("POST", "/v2/away/off", None).await;
    let (_, report) = fixture.owner("GET", "/v2/away/report", None).await;
    let (_, after) = fixture.owner("GET", "/v2/shows?after_seq=0", None).await;

    assert_eq!(
        (&placed["placed"], &withheld["placed"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(in_chat(&during), [json!(false)]);
    assert_eq!(in_chat(&later_during), [json!(false), json!(false)]);
    assert_eq!(page_problems(&later_during), Vec::<String>::new());
    assert_eq!(report["report"]["shows_withheld"], 1, "{report}");
    assert_eq!(in_chat(&after), [json!(true), json!(false)]);
}

#[tokio::test]
async fn the_quiet_switch_is_put_and_read_back() {
    let fixture = Fixture::new().await;

    let (_, switched) = fixture
        .owner("PUT", "/v2/shows/quiet", Some(json!({"quiet":true})))
        .await;
    let (refused, _, _, _) = fixture
        .send(
            "PUT",
            "/v2/shows/quiet",
            Some(json!({"quiet":false,"reason":"none"})),
            Some(("X-Goblins-Token", OWNER.into())),
        )
        .await;
    let (_, page) = fixture.owner("GET", "/v2/shows?after_seq=0", None).await;

    assert_eq!(switched, json!({"quiet":true}));
    assert!(refused.is_client_error());
    assert_eq!(page, json!({"shows":[],"quiet":true}));
}
