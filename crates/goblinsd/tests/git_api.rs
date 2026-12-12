#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json,
    decision_model::{GhFuture, GhReader},
    projects::RegisterProject,
    resources::ResourcePolicy,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs,
    net::SocketAddr,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");

fn owner_token() -> String {
    ["git", "owner", "token"].join("-")
}

struct FakeGh {
    calls: Mutex<Vec<Vec<String>>>,
    replies: Mutex<VecDeque<Result<String, String>>>,
}

impl FakeGh {
    fn answering(replies: Vec<Result<String, String>>) -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            replies: Mutex::new(replies.into()),
        })
    }

    fn calls(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl GhReader for FakeGh {
    fn read<'a>(&'a self, _cwd: &'a Path, args: Vec<String>) -> GhFuture<'a> {
        self.calls.lock().unwrap().push(args);
        let reply = self.replies.lock().unwrap().pop_front();
        Box::pin(async move {
            match reply {
                Some(Ok(text)) => Ok(text.into_bytes()),
                Some(Err(stderr)) => anyhow::bail!("command failed: {stderr}"),
                None => anyhow::bail!("the test gave gh no more answers"),
            }
        })
    }
}

struct Fixture {
    _root: TempDir,
    app: Router,
    address: SocketAddr,
}

impl Fixture {
    async fn new(gh: Arc<FakeGh>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir(&tools).unwrap();
        fs::write(tools.join("hc"), PEER.replace("\r\n", "\n")).unwrap();
        fs::set_permissions(tools.join("hc"), fs::Permissions::from_mode(0o700)).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &tools.join("hc"),
            "goblins-git-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(64 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let application = Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{address}"),
        )
        .await
        .unwrap();
        application.github.read_through(gh);
        let repository = root.path().join("atlas");
        fs::create_dir(&repository).unwrap();
        for args in [
            &["init", "--quiet"][..],
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/atlas.git",
            ],
        ] {
            let status = std::process::Command::new("git")
                .current_dir(&repository)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        }
        application
            .projects
            .register(RegisterProject {
                id: "atlas".into(),
                name: "Atlas".into(),
                cwd: repository,
            })
            .await
            .unwrap();
        let connection = ConnectionInfo {
            protocol_version: 1,
            address,
            instance: owner_token(),
            pid: std::process::id(),
        };
        write_json(&root.path().join("state/connection.json"), &connection).unwrap();
        let app = router(Control {
            app: application,
            sessions: service.clone(),
            workflows: WorkflowService::open(service).await.unwrap(),
            connection,
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self {
            _root: root,
            app,
            address,
        }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        origin: bool,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", self.address.to_string());
        if origin {
            request = request.header("Origin", format!("http://{}", self.address));
        }
        if let Some(token) = token {
            request = request.header("X-Goblins-Token", token);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
        )
    }

    async fn call(&self, method: &str, path: &str) -> (StatusCode, Value) {
        self.send(method, path, Some(&owner_token()), true).await
    }
}

fn search_reply() -> String {
    json!({ "data": {
        "viewer": { "login": "owner" },
        "pr0": { "nodes": [{
            "number": 7, "title": "Stream the export", "state": "OPEN", "isDraft": false,
            "url": "https://github.com/acme/atlas/pull/7", "updatedAt": "2026-12-09T10:00:00Z",
            "additions": 12, "deletions": 3, "headRefName": "goblins/export",
            "author": { "login": "owner" }, "repository": { "nameWithOwner": "acme/atlas" },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "state": "SUCCESS" } } }] }
        }] },
        "issue0": { "nodes": [{
            "number": 5, "title": "Export stalls", "state": "OPEN",
            "url": "https://github.com/acme/atlas/issues/5", "updatedAt": "2026-12-08T10:00:00Z",
            "author": { "login": "someone" }, "repository": { "nameWithOwner": "acme/atlas" },
            "labels": { "nodes": [{ "name": "bug" }] }, "comments": { "totalCount": 2 }
        }] }
    } })
    .to_string()
}

fn page_reply() -> String {
    json!({ "data": { "viewer": { "login": "owner" }, "repository": { "pullRequest": {
        "number": 7, "title": "Stream the export", "body": "Streams it.", "state": "OPEN", "isDraft": false,
        "url": "https://github.com/acme/atlas/pull/7", "updatedAt": "2026-12-09T10:00:00Z",
        "additions": 12, "deletions": 3, "headRefName": "goblins/export", "headRefOid": "a".repeat(40),
        "author": { "login": "owner" }, "repository": { "nameWithOwner": "acme/atlas" },
        "commits": { "nodes": [] }, "comments": { "nodes": [] }
    } } } })
    .to_string()
}

#[tokio::test]
async fn the_pull_request_and_issue_lists_share_one_read_of_github() {
    let gh = FakeGh::answering(vec![Ok(search_reply())]);
    let fixture = Fixture::new(gh.clone()).await;

    let (status, pulls) = fixture.call("GET", "/v2/git/pull-requests").await;
    let (issues_status, issues) = fixture.call("GET", "/v2/git/issues").await;

    assert_eq!(status, StatusCode::OK, "{pulls}");
    assert_eq!(pulls["pull_requests"][0]["number"], 7);
    assert_eq!(pulls["pull_requests"][0]["whose"], "goblins");
    assert_eq!(pulls["pull_requests"][0]["quest"], "export");
    assert_eq!(pulls["pull_requests"][0]["checks"], "passed");
    assert_eq!(pulls["pull_requests"][0]["project_id"], "atlas");
    assert!(pulls["fetched_at_ms"].is_i64());
    assert_eq!(pulls["error"], Value::Null);
    assert_eq!(issues_status, StatusCode::OK, "{issues}");
    assert_eq!(issues["issues"][0]["labels"], json!(["bug"]));
    assert_eq!(issues["issues"][0]["comments"], 2);
    assert_eq!(gh.calls(), 1);
}

#[tokio::test]
async fn a_failed_read_answers_with_a_plain_line_and_no_rows() {
    let fixture = Fixture::new(FakeGh::answering(vec![Err(
        "API rate limit exceeded".into()
    )]))
    .await;

    let (status, pulls) = fixture.call("GET", "/v2/git/pull-requests").await;
    let (_, issues) = fixture.call("GET", "/v2/git/issues").await;

    assert_eq!(status, StatusCode::OK, "{pulls}");
    assert_eq!(pulls["pull_requests"], json!([]));
    assert_eq!(pulls["error"], "GitHub's rate limit was reached");
    assert_eq!(issues["error"], "GitHub's rate limit was reached");
}

#[tokio::test]
async fn a_pull_request_page_opens_by_project_and_number() {
    let gh = FakeGh::answering(vec![Ok(page_reply()), Ok("diff --git a/x b/x\n".into())]);
    let fixture = Fixture::new(gh).await;

    let (status, read) = fixture.call("GET", "/v2/git/pull-requests/atlas/7").await;

    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["page"]["body"], "Streams it.");
    assert_eq!(read["page"]["deploy_url"], Value::Null);
    assert_eq!(read["page"]["row"]["quest"], "export");
    assert_eq!(read["page"]["diff"], "diff --git a/x b/x\n");
    assert_eq!(read["error"], Value::Null);
}

#[tokio::test]
async fn a_pull_request_file_must_match_the_reviewed_head() {
    let reply = json!({"data":{"repository":{"pullRequest":{"commits":{"nodes":[{"commit":{
        "oid":"a".repeat(40), "file":{"object":{"isBinary":false,"isTruncated":false,"text":"source"}}
    }}]}}}}}).to_string();
    let gh = FakeGh::answering(vec![Ok(reply.clone()), Ok(reply)]);
    let fixture = Fixture::new(gh.clone()).await;
    let route = "/v2/git/pull-requests/atlas/7/file?path=src/export.rs&head=";

    let (status, file) = fixture
        .call("GET", &format!("{route}{}", "a".repeat(40)))
        .await;
    let (stale, _) = fixture
        .call("GET", &format!("{route}{}", "b".repeat(40)))
        .await;
    let (outside, _) = fixture
        .call("GET", "/v2/git/pull-requests/atlas/7/file?path=../x&head=x")
        .await;

    assert_eq!(status, StatusCode::OK, "{file}");
    assert_eq!(file["content"], "source");
    assert_eq!(stale, StatusCode::BAD_REQUEST);
    assert_eq!(outside, StatusCode::BAD_REQUEST);
    assert_eq!(gh.calls(), 2);
}

#[tokio::test]
async fn a_pull_request_page_refuses_an_unknown_project_or_number() {
    let gh = FakeGh::answering(Vec::new());
    let fixture = Fixture::new(gh.clone()).await;

    for path in [
        "/v2/git/pull-requests/nowhere/7",
        "/v2/git/pull-requests/atlas/0",
        "/v2/git/pull-requests/atlas/seven",
    ] {
        let (status, body) = fixture.call("GET", path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path} {body}");
    }
    assert_eq!(gh.calls(), 0);
}

#[tokio::test]
async fn a_refresh_reads_github_once_within_the_minute() {
    let gh = FakeGh::answering(vec![Ok(search_reply()), Ok(search_reply())]);
    let fixture = Fixture::new(gh.clone()).await;

    let (status, first) = fixture.call("POST", "/v2/git/refresh").await;
    let (again, second) = fixture.call("POST", "/v2/git/refresh").await;

    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["pull_requests"][0]["number"], 7);
    assert_eq!(first["issues"][0]["number"], 5);
    assert_eq!(again, StatusCode::OK);
    assert_eq!(first, second);
    assert_eq!(gh.calls(), 1);
}

#[tokio::test]
async fn the_git_routes_refuse_a_caller_without_the_owner_token_or_origin() {
    let gh = FakeGh::answering(Vec::new());
    let fixture = Fixture::new(gh.clone()).await;

    for (method, path) in [
        ("GET", "/v2/git/pull-requests"),
        ("GET", "/v2/git/issues"),
        ("GET", "/v2/git/pull-requests/atlas/7"),
        ("POST", "/v2/git/refresh"),
    ] {
        let (status, _) = fixture.send(method, path, None, true).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    let (status, _) = fixture
        .send("POST", "/v2/git/refresh", Some(&owner_token()), false)
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a refresh needs the local Origin"
    );
    assert_eq!(gh.calls(), 0);
}
