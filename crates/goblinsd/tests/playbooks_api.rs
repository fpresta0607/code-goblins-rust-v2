#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{resources::ResourcePolicy, session::SessionService, workflow::WorkflowService};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::Command,
    sync::{Arc, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32126";
const OWNER_TOKEN: &str = "playbooks-instance-token";
const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const CHANGED: &str = "the plan changed since it was shown; read it again";
const REVISING: &str = "the plan is being revised; edit the revision the CEO proposes next";
const BUILT_IN: &str = "a built-in playbook cannot be renamed, removed or overwritten";
const BUILT_IN_IDS: [&str; 4] = ["design-work", "bug-fix", "new-feature", "security-review"];

fn small_resources() -> Value {
    json!({"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"})
}

fn reason(body: &Value) -> &str {
    body["error"].as_str().unwrap_or_default()
}

fn ids(listed: &Value) -> Vec<&str> {
    listed["playbooks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|playbook| playbook["id"].as_str().unwrap())
        .collect()
}

fn stage_ids(graph: &Value) -> Vec<&str> {
    graph["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stage| stage["id"].as_str().unwrap())
        .collect()
}

fn rearranged(graph: &Value) -> Value {
    let stage = |id: &str| {
        graph["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|stage| stage["id"] == id)
            .unwrap()
            .clone()
    };
    let mut reproduce = stage("reproduce");
    reproduce["depends_on"] = json!(["scope"]);
    let mut test = stage("test");
    test["title"] = json!("Prove the fix");
    test["depends_on"] = json!(["fix"]);
    test["instruction"] = json!("Run the reproduction again and report what it shows.");
    json!({
        "rules": ["Keep the change small."],
        "stages": [
            {"id":"scope","title":"Agree the scope","role":"plan","depends_on":[],"project_id":"project","instruction":"Write down what is in and what is out."},
            reproduce,
            test,
            stage("fix"),
        ],
    })
}

struct Fixture {
    root: TempDir,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir(&tools).unwrap();
        fs::write(tools.join("hc"), PEER.replace("\r\n", "\n")).unwrap();
        fs::set_permissions(tools.join("hc"), fs::Permissions::from_mode(0o700)).unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        for args in [
            &["init", "-q"][..],
            &["config", "user.name", "Fixture"],
            &["config", "user.email", "fixture@example.invalid"],
            &["config", "commit.gpgsign", "false"],
            &["commit", "-q", "--allow-empty", "-m", "base"],
        ] {
            let output = Command::new("git")
                .arg("-C")
                .arg(&project)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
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
        fixture
            .ok(
                "POST",
                "/v2/catalog",
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            )
            .await;
        for chat in ["ceo", "goblin"] {
            fixture
                .ok(
                    "POST",
                    "/v2/chats",
                    json!({"id":chat,"project_id":"project","selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()}),
                )
                .await;
        }
        fixture
            .ok(
                "POST",
                "/v2/portfolio/ceo",
                json!({"project_id":"project","chat_id":"ceo"}),
            )
            .await;
        fixture
    }

    async fn open(root: TempDir) -> Self {
        let service = SessionService::open(
            &root.path().join("state"),
            &root.path().join("tools/hc"),
            "goblins-playbooks-test",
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
            workflows: WorkflowService::open(service).await.unwrap(),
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
            application,
            app: router(control),
        }
    }

    async fn restart(self) -> Self {
        let Self {
            root,
            application,
            app,
        } = self;
        drop((app, application));
        Self::open(root).await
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
        assert_eq!(status, StatusCode::OK, "{method} {path}: {value}");
        value
    }

    async fn read(&self, path: &str) -> Value {
        let (status, value) = self.call("GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {value}");
        value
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

    async fn ceo_tool(&self, name: &str, arguments: Value) -> (StatusCode, Value) {
        self.send(
            "POST",
            "/v2/agent/tools/call",
            Some(json!({"name":name,"arguments":arguments})),
            Some((
                "Authorization",
                format!("Bearer {}", self.capability("ceo")),
            )),
        )
        .await
    }

    async fn propose(&self, id: &str, playbook: &str) -> String {
        let (status, proposed) = self
            .ceo_tool(
                "goblins_propose_playbook",
                json!({"id":id,"playbook_id":playbook,"project_id":"project","objective":"The retry banner never shows"}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{proposed}");
        assert_eq!(proposed["status"], "owner_review_required");
        proposed["proposal_id"].as_str().unwrap().to_owned()
    }

    async fn shown(&self, proposal: &str) -> Value {
        self.read(&format!("/v2/portfolio/proposals/{proposal}"))
            .await
    }

    async fn edit(&self, proposal: &str, revision: u32, graph: &Value) -> (StatusCode, Value) {
        self.call(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/graph"),
            Some(json!({"revision":revision,"graph":graph})),
        )
        .await
    }

    async fn save(&self, name: &str, proposal: &str, revision: u32) -> (StatusCode, Value) {
        self.call(
            "POST",
            "/v2/playbooks",
            Some(json!({"name":name,"proposal_id":proposal,"revision":revision})),
        )
        .await
    }

    async fn saved(&self, name: &str, proposal: &str) -> String {
        let (status, saved) = self.save(name, proposal, 1).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        saved["playbook"]["id"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn the_owner_edits_a_proposed_graph_and_approves_exactly_the_graph_on_screen() {
    let f = Fixture::new().await;
    let proposal = f.propose("retry", "bug-fix").await;
    let shown = f.shown(&proposal).await;
    assert_eq!(shown["proposal"]["revision"], 1);
    assert_eq!(
        stage_ids(&shown["graph"]),
        ["reproduce", "fix", "review", "test"]
    );
    let wanted = rearranged(&shown["graph"]);

    let (status, edited) = f.edit(&proposal, 1, &wanted).await;

    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["proposal"]["revision"], 2);
    assert_eq!(edited["proposal"]["state"], "pending");
    assert_eq!(edited["graph"], wanted);
    assert_eq!(f.shown(&proposal).await, edited);
    let approved = f
        .ok(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/approve"),
            json!({"revision":2}),
        )
        .await;
    let nodes = approved["plan"]["runs"][0]["nodes"].as_array().unwrap();
    assert_eq!(
        nodes
            .iter()
            .map(|node| (
                node["id"].as_str().unwrap(),
                node["title"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("scope", "Agree the scope"),
            ("reproduce", "Reproduce with a failing test"),
            ("test", "Prove the fix"),
            ("fix", "Fix the root cause"),
        ]
    );
    assert_eq!(approved["proposal"]["spec"], edited["proposal"]["spec"]);
    let admitted = approved["proposal"]["spec"]["nodes"][2]["task"]["instruction"]
        .as_str()
        .unwrap();
    assert!(admitted.contains("Keep the change small."), "{admitted}");
    assert!(
        admitted.contains("Run the reproduction again and report what it shows."),
        "{admitted}"
    );
}

#[tokio::test]
async fn an_edit_that_is_stale_invalid_or_names_an_unregistered_project_is_refused_with_one_reason()
{
    let f = Fixture::new().await;
    let proposal = f.propose("retry", "bug-fix").await;
    let first = f.shown(&proposal).await;
    let graph = first["graph"].clone();
    let mut ring = graph.clone();
    ring["stages"][0]["depends_on"] = json!(["test"]);
    let mut elsewhere = graph.clone();
    elsewhere["stages"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"ship","title":"Ship it","role":"implement","depends_on":["test"],"project_id":"elsewhere","instruction":"Ship the fix."}));
    let mut blank = graph.clone();
    blank["stages"][1]["title"] = json!(" ");

    let cases = [
        (
            ring,
            "invalid state: the stages wait for each other in a ring",
        ),
        (
            blank,
            "invalid state: stage 2 needs a title and an instruction",
        ),
        (elsewhere, "project is not registered"),
    ];
    for (invalid, expected) in cases {
        let (status, refused) = f.edit(&proposal, 1, &invalid).await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(reason(&refused), expected);
        assert_eq!(f.shown(&proposal).await, first);
    }
    let (unknown, _) = f.edit("nothing", 1, &graph).await;
    assert_eq!(unknown, StatusCode::BAD_REQUEST);

    let (status, edited) = f.edit(&proposal, 1, &rearranged(&graph)).await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    let (stale_edit, stale) = f.edit(&proposal, 1, &graph).await;
    let (stale_approval, approval) = f
        .call(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/approve"),
            Some(json!({"revision":1})),
        )
        .await;
    let (stale_decline, decline) = f
        .call(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/decline"),
            Some(json!({"revision":1,"note":"Not this one."})),
        )
        .await;

    for (status, body) in [
        (stale_edit, stale),
        (stale_approval, approval),
        (stale_decline, decline),
    ] {
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(reason(&body), CHANGED);
    }
    assert_eq!(f.shown(&proposal).await, edited);
    assert!(
        f.read("/v2/portfolio/plans").await["plans"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_plan_being_revised_is_not_edited_and_the_next_edit_starts_from_the_ceos_revision() {
    let f = Fixture::new().await;
    let proposal = f.propose("request", "bug-fix").await;
    let first = f.shown(&proposal).await;
    let (status, edited) = f.edit(&proposal, 1, &rearranged(&first["graph"])).await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    f.ok(
        "POST",
        &format!("/v2/portfolio/proposals/{proposal}/revise"),
        json!({"operation_id":"notes-1","revision":2,"notes":[
            {"anchor":{"kind":"part","component_id":"stages","part_id":"fix"},"text":"Split this stage."}
        ]}),
    )
    .await;

    let (status, refused) = f.edit(&proposal, 2, &first["graph"]).await;

    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(reason(&refused), REVISING);
    let revising = f.shown(&proposal).await;
    assert_eq!(revising["proposal"]["state"], "revising");
    assert_eq!(revising["graph"], edited["graph"]);

    assert_eq!(f.propose("request", "new-feature").await, proposal);
    let revised = f.shown(&proposal).await;
    assert_eq!(revised["proposal"]["revision"], 3);
    assert_eq!(revised["proposal"]["state"], "pending");
    let mut wanted = revised["graph"].clone();
    wanted["rules"] = json!(["Keep the change small."]);
    let (status, fourth) = f.edit(&proposal, 3, &wanted).await;
    assert_eq!(status, StatusCode::OK, "{fourth}");
    assert_eq!(fourth["proposal"]["revision"], 4);
    assert_eq!(fourth["graph"]["rules"], wanted["rules"]);

    assert_eq!(f.propose("request", "new-feature").await, proposal);
    assert_eq!(f.shown(&proposal).await, fourth);
    let (status, first_again) = f
        .ceo_tool(
            "goblins_propose_playbook",
            json!({"id":"request","playbook_id":"bug-fix","project_id":"project","objective":"The retry banner never shows"}),
        )
        .await;
    assert!(!status.is_success(), "{first_again}");
    assert!(
        first_again
            .to_string()
            .contains("proposal ID already identifies another graph"),
        "{first_again}"
    );
    assert_eq!(f.shown(&proposal).await, fourth);
}

#[tokio::test]
async fn the_owner_saves_a_graph_as_a_playbook_listed_beside_the_built_ins_across_a_restart() {
    let f = Fixture::new().await;
    let proposal = f.propose("retry", "bug-fix").await;
    let before = f.read("/v2/playbooks").await;
    assert_eq!(ids(&before), BUILT_IN_IDS);

    let (status, saved) = f.save(" Retry fixes ", &proposal, 1).await;

    assert_eq!(status, StatusCode::OK, "{saved}");
    let playbook = &saved["playbook"];
    let id = playbook["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("saved-"), "{id}");
    assert_eq!(playbook["title"], "Retry fixes");
    assert_eq!(playbook["is_builtin"], false);
    assert_eq!(
        playbook["stages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|stage| (
                stage["id"].as_str().unwrap(),
                stage["role"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("reproduce", "implement"),
            ("fix", "implement"),
            ("review", "review"),
            ("test", "verify"),
        ]
    );
    let f = f.restart().await;
    let listed = f.read("/v2/playbooks").await;
    assert_eq!(ids(&listed)[..4], BUILT_IN_IDS);
    assert_eq!(ids(&listed)[4..], [id.as_str()]);
    assert_eq!(listed["playbooks"][4], *playbook);
    assert_eq!(
        listed["playbooks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|playbook| playbook["is_builtin"].as_bool().unwrap())
            .collect::<Vec<_>>(),
        [true, true, true, true, false]
    );
    let (read, offered) = f.ceo_tool("goblins_playbooks", json!({})).await;
    assert_eq!(read, StatusCode::OK, "{offered}");
    assert_eq!(offered, listed);
    let again = f.propose("retry-again", &id).await;
    assert_eq!(
        stage_ids(&f.shown(&again).await["graph"]),
        ["reproduce", "fix", "review", "test"]
    );
}

#[tokio::test]
async fn saving_refuses_a_bad_or_taken_name_a_stale_revision_and_an_unknown_plan() {
    let f = Fixture::new().await;
    let proposal = f.propose("retry", "bug-fix").await;
    let other = f.propose("feature", "new-feature").await;
    f.saved("Retry fixes", &proposal).await;
    let listed = f.read("/v2/playbooks").await;
    let name = "a playbook name is one line of 1 to 128 bytes with no hidden characters";
    let long = "n".repeat(129);

    let cases = [
        ("  ", proposal.as_str(), 1, StatusCode::BAD_REQUEST, name),
        ("Two\nlines", &proposal, 1, StatusCode::BAD_REQUEST, name),
        (&long, &proposal, 1, StatusCode::BAD_REQUEST, name),
        ("bug fix", &proposal, 1, StatusCode::BAD_REQUEST, BUILT_IN),
        (
            "new-feature",
            &proposal,
            1,
            StatusCode::BAD_REQUEST,
            BUILT_IN,
        ),
        (
            "retry FIXES",
            &other,
            1,
            StatusCode::BAD_REQUEST,
            "a playbook named \"Retry fixes\" already exists; rename or remove it first",
        ),
        ("Stale", &proposal, 2, StatusCode::CONFLICT, CHANGED),
        (
            "Nothing",
            "nothing",
            1,
            StatusCode::BAD_REQUEST,
            "unknown portfolio proposal",
        ),
    ];
    for (given, plan, revision, expected, why) in cases {
        let (status, refused) = f.save(given, plan, revision).await;

        assert_eq!(status, expected, "{given}: {refused}");
        assert_eq!(
            reason(&refused).trim_start_matches("invalid state: "),
            why,
            "{given}"
        );
    }
    assert_eq!(f.read("/v2/playbooks").await, listed);
}

#[tokio::test]
async fn the_owner_renames_and_removes_a_saved_playbook() {
    let f = Fixture::new().await;
    let proposal = f.propose("retry", "bug-fix").await;
    let id = f.saved("Retry fixes", &proposal).await;

    let renamed = f
        .ok(
            "POST",
            &format!("/v2/playbooks/{id}/rename"),
            json!({"name":"Banner fixes"}),
        )
        .await;
    let listed = f.read("/v2/playbooks").await;
    let removed = f
        .ok("POST", &format!("/v2/playbooks/{id}/remove"), json!({}))
        .await;

    assert_eq!(renamed["playbook"]["id"], id);
    assert_eq!(renamed["playbook"]["title"], "Banner fixes");
    assert_eq!(listed["playbooks"][4], renamed["playbook"]);
    assert_eq!(removed, json!({"removed": id}));
    assert_eq!(ids(&f.read("/v2/playbooks").await), BUILT_IN_IDS);
    let (status, refused) = f
        .ceo_tool(
            "goblins_propose_playbook",
            json!({"id":"gone","playbook_id":id,"project_id":"project","objective":"The retry banner never shows"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(reason(&refused), "unknown playbook");
}

#[tokio::test]
async fn renaming_or_removing_refuses_a_built_in_an_unknown_playbook_and_a_bad_or_taken_name() {
    let f = Fixture::new().await;
    let proposal = f.propose("retry", "bug-fix").await;
    let other = f.propose("feature", "new-feature").await;
    let id = f.saved("Retry fixes", &proposal).await;
    f.saved("Feature work", &other).await;
    let listed = f.read("/v2/playbooks").await;
    let rename = format!("/v2/playbooks/{id}/rename");

    let cases = [
        (
            "/v2/playbooks/bug-fix/rename",
            json!({"name":"Mine"}),
            BUILT_IN,
        ),
        ("/v2/playbooks/bug-fix/remove", json!({}), BUILT_IN),
        (
            "/v2/playbooks/saved-nothing/rename",
            json!({"name":"Mine"}),
            "unknown playbook",
        ),
        (
            "/v2/playbooks/saved-nothing/remove",
            json!({}),
            "unknown playbook",
        ),
        (
            rename.as_str(),
            json!({"name":""}),
            "a playbook name is one line of 1 to 128 bytes with no hidden characters",
        ),
        (rename.as_str(), json!({"name":"Security review"}), BUILT_IN),
        (
            rename.as_str(),
            json!({"name":"feature work"}),
            "a playbook named \"Feature work\" already exists; rename or remove it first",
        ),
    ];
    for (path, body, why) in cases {
        let (status, refused) = f.call("POST", path, Some(body)).await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {refused}");
        assert_eq!(
            reason(&refused).trim_start_matches("invalid state: "),
            why,
            "{path}"
        );
    }
    assert_eq!(f.read("/v2/playbooks").await, listed);
}

#[tokio::test]
async fn only_the_owner_edits_a_plan_or_saves_renames_and_removes_a_playbook() {
    let f = Fixture::new().await;
    let proposal = f.propose("retry", "bug-fix").await;
    let id = f.saved("Retry fixes", &proposal).await;
    let shown = f.shown(&proposal).await;
    let listed = f.read("/v2/playbooks").await;
    let routes = [
        (
            format!("/v2/portfolio/proposals/{proposal}/graph"),
            json!({"revision":1,"graph":rearranged(&shown["graph"])}),
        ),
        (
            "/v2/playbooks".to_owned(),
            json!({"name":"Mine","proposal_id":proposal,"revision":1}),
        ),
        (format!("/v2/playbooks/{id}/rename"), json!({"name":"Mine"})),
        (format!("/v2/playbooks/{id}/remove"), json!({})),
    ];

    for (path, body) in routes {
        for chat in ["ceo", "goblin"] {
            let credentials = [
                ("Authorization", format!("Bearer {}", f.capability(chat))),
                ("X-Goblins-Token", f.capability(chat)),
            ];
            for credential in credentials {
                let (status, refused) = f
                    .send("POST", &path, Some(body.clone()), Some(credential))
                    .await;

                assert_eq!(status, StatusCode::FORBIDDEN, "{chat} {path}: {refused}");
            }
        }
        let (status, refused) = f.send("POST", &path, Some(body), None).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {refused}");
    }
    assert_eq!(f.shown(&proposal).await, shown);
    assert_eq!(f.read("/v2/playbooks").await, listed);
    assert_eq!(
        f.application.portfolio_queue.proposals().await.unwrap()[0].revision,
        1
    );
}
