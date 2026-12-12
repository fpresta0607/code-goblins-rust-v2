#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    bridge::{AgentToolCall, BridgeScope},
    resources::ResourcePolicy,
    session::SessionService,
    state::StateStore,
    workflow::WorkflowService,
};
use goblinsd::control::{ConnectionInfo, Control, router};
use http_body_util::BodyExt;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = r#"#!/usr/bin/python3
import json, sys
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
for line in sys.stdin:
    req=json.loads(line)
    response={'jsonrpc':'2.0','id':req['id']}
    if req['method']=='hello':
        response['result']={'generation':1,'version':'0.1.23','core':{'id':'cards-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
    elif req['method']=='terminal.list':
        response['result']={'terminals':[],'hidden_finished':0,'machines':[]}
    else:
        response['error']={'code':-32601,'message':'fixture method unavailable','data':{'kind':'not_found'}}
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
    app: Router,
    application: Arc<goblinsd::application::Application>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &peer_executable(),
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
            sessions: service,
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
            app,
            application,
        };
        let (status, value) = fixture
            .call(
                "POST",
                "/v2/projects",
                Some(json!({"id":"project","name":"Project","cwd":project})),
            )
            .await;
        assert!(status.is_success(), "{value}");
        fixture.converse("goblin-chat", Path::new("/usr/bin/true"));
        fixture
    }

    fn converse(&self, chat_id: &str, executable: &Path) {
        let stored = json!({"spec":{"executable":executable,"cwd":self.root.path(),"options":{"sandbox":{"mode":"project_write"}}}});
        Connection::open(self.root.path().join("state/state.sqlite3"))
            .unwrap()
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)
                 ON CONFLICT(id) DO UPDATE SET stored=excluded.stored",
                params![chat_id, stored.to_string()],
            )
            .unwrap();
    }

    fn converse_with_an_installed_agent(&self) {
        self.converse(
            "goblin-chat",
            &self
                .root
                .path()
                .join("state/agents/claude-code/1.0.0/claude"),
        );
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

    async fn tool(&self, chat_id: &str, name: &str, arguments: Value) -> anyhow::Result<Value> {
        let scope = BridgeScope {
            chat_id: chat_id.into(),
            project_id: "project".into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only: false,
        };
        self.application.bridge.prepare(scope.clone()).await?;
        self.application
            .bridge
            .call(
                &scope,
                AgentToolCall {
                    name: name.into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
    }

    async fn ask(&self, arguments: Value) -> anyhow::Result<Value> {
        self.tool("goblin-chat", "goblins_ask_for_key", arguments)
            .await
    }

    async fn cards(&self) -> Vec<Value> {
        let (status, listed) = self.call("GET", "/v2/cards", None).await;
        assert_eq!(status, StatusCode::OK, "{listed}");
        listed["cards"].as_array().unwrap().clone()
    }

    async fn decline(&self, card: &Value) -> (StatusCode, Value) {
        let path = format!("/v2/cards/{}/decline", card["id"].as_str().unwrap());
        self.call("POST", &path, Some(json!({}))).await
    }
}

fn image_key(id: &str) -> Value {
    json!({"id":id,"provider":"openrouter","why":"Make an image"})
}

#[tokio::test]
async fn only_the_owner_reads_and_answers_cards_and_never_answers_while_away() {
    let f = Fixture::new().await;
    f.ask(image_key("hero")).await.unwrap();
    let id = f.cards().await[0]["id"].as_str().unwrap().to_owned();
    let decline = format!("/v2/cards/{id}/decline");

    let (without_token, _) = f.send("GET", "/v2/cards", None, "").await;
    let (stale_token, _) = f
        .send("POST", &decline, Some(json!({})), "not-the-instance")
        .await;
    let by_tool = f
        .tool("goblin-chat", "goblins_decline_card", json!({"id":id}))
        .await;
    let (away, _) = f.call("POST", "/v2/away/on", None).await;
    let (while_away, refusal) = f
        .call(
            "POST",
            "/v2/cards/ask-unknown/answer",
            Some(json!({"action":"decline"})),
        )
        .await;

    assert!(!without_token.is_success());
    assert!(!stale_token.is_success());
    assert!(by_tool.is_err());
    assert_eq!(away, StatusCode::OK);
    assert_eq!(while_away, StatusCode::CONFLICT, "{refusal}");
    assert_eq!(f.cards().await.len(), 1);
}

#[tokio::test]
async fn the_owner_declines_a_key_card_and_the_asker_hears_it() {
    let f = Fixture::new().await;
    f.ask(image_key("hero")).await.unwrap();
    let card = f.cards().await.remove(0);

    let (status, declined) = f.decline(&card).await;
    let (again, _) = f.decline(&card).await;
    let (unknown, _) = f.decline(&json!({"id":"key-unknown"})).await;
    let asked_again = f.ask(image_key("hero")).await.unwrap();

    assert_eq!(status, StatusCode::OK, "{declined}");
    assert_eq!(again, StatusCode::OK);
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    assert_eq!(asked_again["state"], "declined");
    assert_eq!(f.cards().await, Vec::<Value>::new());
}

#[tokio::test]
async fn the_owner_cannot_decline_a_key_card_while_away() {
    let f = Fixture::new().await;
    f.ask(image_key("hero")).await.unwrap();
    let card = f.cards().await.remove(0);
    let (away, _) = f.call("POST", "/v2/away/on", None).await;

    let (status, refusal) = f.decline(&card).await;

    assert_eq!(away, StatusCode::OK);
    assert_eq!(status, StatusCode::CONFLICT, "{refusal}");
    assert_eq!(f.cards().await, [card]);
}

#[tokio::test]
async fn a_key_request_already_saved_cannot_be_declined() {
    let f = Fixture::new().await;
    f.ask(image_key("hero")).await.unwrap();
    let card = f.cards().await.remove(0);
    let id = card["id"].as_str().unwrap();
    let state = Connection::open(f.root.path().join("state/state.sqlite3")).unwrap();
    state
        .execute(
            "UPDATE owner_key_requests_v1 SET saved_at_ms=1 WHERE id=?1",
            [id],
        )
        .unwrap();

    let (status, refusal) = f.decline(&card).await;
    let declined_at: Option<i64> = state
        .query_row(
            "SELECT declined_at_ms FROM owner_key_requests_v1 WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .unwrap();
    let asked_again = f.ask(image_key("hero")).await.unwrap();

    assert_eq!(status, StatusCode::CONFLICT, "{refusal}");
    assert_eq!(declined_at, None);
    assert_eq!(asked_again["state"], "saved");
}

#[tokio::test]
async fn one_conversation_holds_only_a_few_of_the_key_cards() {
    let f = Fixture::new().await;
    for id in ["one", "two", "three"] {
        f.ask(image_key(id)).await.unwrap();
    }

    let refused = f.ask(image_key("four")).await;
    let card = f.cards().await.remove(0);
    f.decline(&card).await;
    let after_a_decline = f.ask(image_key("four")).await;

    assert!(refused.unwrap_err().to_string().contains("already wait"));
    assert!(after_a_decline.is_ok(), "{after_a_decline:?}");
}

#[tokio::test]
async fn open_key_cards_are_capped_for_the_whole_engine() {
    let f = Fixture::new().await;
    let mut taken = 0;

    for chat in 0..8 {
        let chat_id = format!("goblin-{chat}");
        f.converse(&chat_id, Path::new("/usr/bin/true"));
        for number in 0..3 {
            let arguments = image_key(&format!("key-{number}"));
            taken += usize::from(
                f.tool(&chat_id, "goblins_ask_for_key", arguments)
                    .await
                    .is_ok(),
            );
        }
    }

    assert_eq!(taken, 16);
    assert_eq!(f.cards().await.len(), 16);
}

#[tokio::test]
async fn saving_a_project_secret_keeps_it_for_every_agent_that_had_it() {
    let f = Fixture::new().await;
    f.converse_with_an_installed_agent();
    for path in [
        "/v2/projects/project/environment/PROJECT_SIGNING_KEY",
        "/v2/environment/SHARED_SIGNING_KEY",
    ] {
        let (status, saved) = f
            .call(
                "POST",
                path,
                Some(json!({"is_secret":true,"value":"held-for-codex","agent_ids":["codex"]})),
            )
            .await;
        assert!(status.is_success(), "{saved}");
    }
    for name in [
        "PROJECT_SIGNING_KEY",
        "SHARED_SIGNING_KEY",
        "NEW_SIGNING_KEY",
    ] {
        f.ask(json!({"id":name,"variable":name,"why":"Charge a test card"}))
            .await
            .unwrap();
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
                "NEW_SIGNING_KEY".into(),
                json!(["claude-code"]),
                "Every claude-code conversation in Project receives it".into()
            ),
            (
                "PROJECT_SIGNING_KEY".into(),
                json!(["claude-code", "codex"]),
                "Every claude-code and codex conversation in Project receives it, in place of the value saved for this project".into()
            ),
            (
                "SHARED_SIGNING_KEY".into(),
                json!(["claude-code", "codex"]),
                "Every claude-code and codex conversation in Project receives it, in place of the value all projects share".into()
            ),
        ]
    );
}

#[tokio::test]
async fn a_name_that_can_never_be_saved_raises_no_card() {
    let f = Fixture::new().await;
    f.converse_with_an_installed_agent();

    for name in [
        "SSL_CERT_FILE",
        "ssl_cert_file",
        "GIT_CONFIG_KEY_0",
        "LD_PRELOAD_TOKEN",
        "PRIVATE_CA_BUNDLE",
    ] {
        let refused = f
            .ask(json!({"id":name,"variable":name,"why":"The build needs it"}))
            .await;

        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.to_string().contains("cannot be saved")),
            "{name}: {refused:?}"
        );
    }
    assert_eq!(f.cards().await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_reason_with_marks_stacked_over_one_letter_raises_no_card() {
    let f = Fixture::new().await;
    let asked = |id: &str, marks: usize| {
        let stacked = "\u{301}".repeat(marks);
        json!({"id":id,"provider":"openrouter","why":format!("Make e{stacked} image")})
    };

    let stacked = f.ask(asked("stacked", 4)).await;
    let accented = f.ask(asked("accented", 3)).await;

    assert!(
        stacked
            .as_ref()
            .is_err_and(|error| error.to_string().contains("stacked")),
        "{stacked:?}"
    );
    assert!(accented.is_ok(), "{accented:?}");
    assert_eq!(f.cards().await.len(), 1);
}

#[tokio::test]
async fn upgrading_skips_already_landed_quests_but_reports_new_landings() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.sqlite3");
    let store = StateStore::open(&path).unwrap();
    let closed = store.when_closed();
    drop(store);
    closed.await;
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "DROP TABLE dismissed_notices_v1;
         DROP TABLE ready_updates_v1;
         UPDATE owner_cards_schema SET version=1;",
    )
    .unwrap();
    for position in 1..=66 {
        let state = if position == 66 {
            "requested"
        } else {
            "landed"
        };
        db.execute(
            "INSERT INTO merge_train_v1 VALUES(?1,'project',?2,?1,?3,?4)",
            params![
                format!("quest-{position}"),
                position,
                state,
                json!({"title":"Search"}).to_string()
            ],
        )
        .unwrap();
    }

    let store = StateStore::open(&path).unwrap();
    assert!(
        goblins_core::owner_cards::decisions(&store)
            .await
            .unwrap()
            .is_empty()
    );
    db.execute(
        "UPDATE merge_train_v1 SET state='landed' WHERE position=66",
        [],
    )
    .unwrap();
    let cards = goblins_core::owner_cards::decisions(&store).await.unwrap();
    assert!(
        matches!(&cards[..], [goblins_core::owner_cards::Card::Shipped { task_id, .. }] if task_id == "quest-66")
    );
}

#[tokio::test]
async fn a_review_tracks_the_exact_waiting_head_and_only_a_landed_quest_is_shipped() {
    let f = Fixture::new().await;
    let db = Connection::open(f.root.path().join("state/state.sqlite3")).unwrap();
    let head = "a".repeat(40);
    let entry =
        json!({"title":"Login fix","head":head,"gate_id":"receipt","reason":"Critical change"});
    db.execute(
        "INSERT INTO merge_train_v1 VALUES('train','project',1,'login','awaiting_owner',?1)",
        [entry.to_string()],
    )
    .unwrap();
    let cards = f.cards().await;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["kind"], "review");
    assert_eq!(cards[0]["head"], head);
    assert_eq!(cards, f.cards().await);
    let digest = goblins_core::rules::critical_merge_digest("project", "login", "receipt", &head);
    assert_eq!(cards[0]["sha256"], digest);
    let (status, _) = f
        .call(
            "POST",
            "/v2/projects/project/rules/decisions",
            Some(json!({"sha256":digest})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(f.cards().await.is_empty());
    db.execute("UPDATE merge_train_v1 SET state='requested'", [])
        .unwrap();
    assert!(f.cards().await.is_empty());
    db.execute("UPDATE merge_train_v1 SET state='landed'", [])
        .unwrap();
    let shipped = f.cards().await;
    assert_eq!(shipped.len(), 1);
    assert_eq!(shipped[0]["kind"], "shipped");
    assert_eq!(shipped, f.cards().await);
    f.decline(&shipped[0]).await;
    assert!(f.cards().await.is_empty());
}

#[tokio::test]
async fn only_the_bound_ceos_latest_stopped_turn_raises_one_card() {
    let f = Fixture::new().await;
    let db = Connection::open(f.root.path().join("state/state.sqlite3")).unwrap();
    db.execute(
        "INSERT INTO portfolio_ceo_v1 VALUES(1,'project','goblin-chat')",
        [],
    )
    .unwrap();
    let turn = |ordinal, state| {
        let stored = json!({"record":{"state":state,"updated_at_ms":ordinal}});
        db.execute(
            "INSERT INTO harness_turns VALUES('goblin-chat',?1,?2,?3)",
            params![format!("turn-{ordinal}"), ordinal, stored.to_string()],
        )
        .unwrap();
    };
    turn(1, "failed");
    let stopped = f.cards().await;
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0]["kind"], "ceo_stopped");
    assert_eq!(stopped, f.cards().await);
    f.decline(&stopped[0]).await;
    assert!(f.cards().await.is_empty());
    turn(2, "cancelled");
    assert_ne!(f.cards().await[0]["id"], stopped[0]["id"]);
    turn(3, "completed");
    assert!(f.cards().await.is_empty());
}
