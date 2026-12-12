#![cfg(unix)]

mod support;

use goblins_core::{
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    integrations::{IntegrationService, McpTransport, mcp_registry},
    mcp::{McpCallRequest, McpService},
    projects::{NoteWriter, ProjectService, RegisterProject, WriteContext},
    state::StateStore,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    process::Command,
    sync::{Arc, OnceLock},
};
use tempfile::TempDir;

const SERVER: &str = r#"#!/usr/bin/python3
import json,sys,os
from pathlib import Path
root=Path(sys.argv[1])
for line in sys.stdin:
    request=json.loads(line)
    if 'id' not in request: continue
    method=request['method']; p=request.get('params',{})
    if method=='initialize': result={'protocolVersion':p['protocolVersion'],'capabilities':{'tools':{}},'serverInfo':{'name':'fixture','version':'1'}}
    elif method=='ping': result={}
    elif method=='tools/list': result={'tools':[{'name':'echo','description':'Fixture echo','inputSchema':{'type':'object'}},{'name':'forbidden','inputSchema':{'type':'object'}}]}
    elif method=='tools/call':
        with (root/'effects.jsonl').open('a') as file: file.write(json.dumps(p)+'\n')
        if p.get('arguments',{}).get('hold'): open(p['arguments']['hold']).read()
        if p.get('arguments',{}).get('lose_response'): sys.exit(7)
        result={'content':[{'type':'text','text':json.dumps({'received':p['arguments'],'secret':os.getenv('FIXTURE_TOKEN','')})}],'isError':False}
    else:
        print(json.dumps({'jsonrpc':'2.0','id':request['id'],'error':{'code':-32601,'message':'unsupported'}}),flush=True);continue
    print(json.dumps({'jsonrpc':'2.0','id':request['id'],'result':result}),flush=True)
"#;
fn server() -> PathBuf {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let dir = DIRECTORY.get_or_init(|| {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("mcp-peer");
        support::write_executable(&path, SERVER, "500");
        dir
    });
    dir.path().join("mcp-peer")
}

struct Fixture {
    root: TempDir,
    project: PathBuf,
    state: StateStore,
    projects: Arc<ProjectService>,
    catalog: Arc<IntegrationService>,
    mcp: Arc<McpService>,
}
impl Fixture {
    async fn new() -> Self {
        let root = TempDir::new().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let state = StateStore::open(root.path().join("state.sqlite3")).unwrap();
        let projects = ProjectService::open(state.clone(), root.path().join("state"))
            .await
            .unwrap();
        projects
            .register(RegisterProject {
                id: "project".into(),
                name: "Project".into(),
                cwd: project.clone(),
            })
            .await
            .unwrap();
        let catalog = IntegrationService::open(state.clone()).await.unwrap();
        let secret = root.path().join("token");
        fs::write(&secret, "sensitive-test-credential").unwrap();
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
        let snapshot = catalog.catalog().await.unwrap();
        let mut document = snapshot.document;
        document.auth_profiles.push(serde_json::from_value(json!({"id":"mcp-auth","label":"MCP login","enabled":true,"kind":"environment","readiness":"declared_ready","credential":{"kind":"file","path":secret},"environment_variable":"FIXTURE_TOKEN"})).unwrap());
        document.mcp_servers.push(serde_json::from_value(json!({"id":"fixture","label":"Fixture","enabled":true,"transport":{"kind":"stdio","executable":server(),"arguments":[{"kind":"literal","value":root.path().to_str().unwrap()}]},"auth_profile_id":"mcp-auth","allowed_tools":["echo"],"approval_required":true,"project_roots":[project]})).unwrap());
        catalog.replace(snapshot.revision, document).await.unwrap();
        let mcp = McpService::open(state.clone(), catalog.clone(), projects.clone())
            .await
            .unwrap();
        Self {
            root,
            project,
            state,
            projects,
            catalog,
            mcp,
        }
    }
    fn call(&self, id: &str, approved: bool, args: Value) -> McpCallRequest {
        McpCallRequest {
            project_id: "project".into(),
            operation_id: id.into(),
            arguments: args.as_object().unwrap().clone(),
            approved,
        }
    }
    fn effects(&self) -> usize {
        fs::read_to_string(self.root.path().join("effects.jsonl"))
            .unwrap_or_default()
            .lines()
            .count()
    }
    async fn bridge(&self) -> Arc<BridgeService> {
        BridgeService::open(
            self.state.clone(),
            self.projects.clone(),
            self.mcp.clone(),
            &self.root.path().join("state"),
            "http://127.0.0.1:32123".into(),
        )
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn sdk_stdio_discovery_approval_and_duplicate_execution_are_distinct() {
    let f = Fixture::new().await;
    let tools = f.mcp.tools("project", "fixture").await.unwrap();
    assert!(tools.iter().any(|t| t.name == "echo"));
    let waiting = f
        .mcp
        .call(
            "fixture",
            "echo",
            f.call("op", false, json!({"message":"hello"})),
        )
        .await
        .unwrap();
    assert_eq!(waiting.state, "awaiting_approval");
    assert_eq!(f.effects(), 0);
    assert_eq!(f.mcp.approvals().await.unwrap().len(), 1);
    let complete = f
        .mcp
        .decide(
            "project",
            "fixture",
            "op",
            true,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    assert_eq!(complete.state, "complete");
    assert_eq!(f.effects(), 1);
    let result = complete.result.unwrap().to_string();
    assert!(result.contains("hello"));
    assert!(!result.contains("sensitive-test-credential"));
    assert!(result.contains("[redacted]"));
    f.mcp
        .call(
            "fixture",
            "echo",
            f.call("op", true, json!({"message":"hello"})),
        )
        .await
        .unwrap();
    assert_eq!(f.effects(), 1);
    assert!(
        f.mcp
            .call(
                "fixture",
                "echo",
                f.call("op", true, json!({"message":"changed"}))
            )
            .await
            .is_err()
    );
    assert!(
        f.mcp
            .call("fixture", "forbidden", f.call("forbidden", true, json!({})))
            .await
            .is_err()
    );
    assert_eq!(f.effects(), 1);
}

#[tokio::test]
async fn lost_tool_response_remains_uncertain_without_replay() {
    let f = Fixture::new().await;
    let uncertain = f
        .mcp
        .call(
            "fixture",
            "echo",
            f.call("lost", true, json!({"lose_response":true})),
        )
        .await
        .unwrap();
    assert_eq!(uncertain.state, "uncertain");
    assert_eq!(f.effects(), 1);
    let again = f
        .mcp
        .call(
            "fixture",
            "echo",
            f.call("lost", true, json!({"lose_response":true})),
        )
        .await
        .unwrap();
    assert_eq!(again.state, "uncertain");
    assert_eq!(f.effects(), 1);
}

#[tokio::test]
async fn approval_is_bound_to_its_original_connection_and_arguments() {
    let f = Fixture::new().await;
    f.mcp
        .call(
            "fixture",
            "echo",
            f.call("approve", false, json!({"message":"old"})),
        )
        .await
        .unwrap();
    let snapshot = f.catalog.catalog().await.unwrap();
    let mut document = snapshot.document;
    document.mcp_servers[0].transport =
        serde_json::from_value(json!({"kind":"stdio","executable":"/bin/false"})).unwrap();
    f.catalog
        .replace(snapshot.revision, document)
        .await
        .unwrap();
    assert!(
        f.mcp
            .decide(
                "project",
                "fixture",
                "approve",
                true,
                goblins_core::decided_by::Client::Desktop
            )
            .await
            .is_err()
    );
    assert_eq!(f.effects(), 0);
    let denied = f
        .mcp
        .decide(
            "project",
            "fixture",
            "approve",
            false,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    assert_eq!(denied.state, "denied");
}

#[tokio::test]
async fn context_updates_are_compare_and_swap_and_search_stays_in_project() {
    let f = Fixture::new().await;
    let request = WriteContext {
        id: "rules".into(),
        title: "Build rules".into(),
        body: "Use nextest for tests".into(),
        expected_updated_at_ms: None,
        pinned: None,
    };
    let entry = f
        .projects
        .put_context("project", request.clone(), NoteWriter::Owner)
        .await
        .unwrap();
    let mut edited = request.clone();
    edited.body = "Use cargo test".into();
    assert!(
        f.projects
            .put_context("project", edited.clone(), NoteWriter::Owner)
            .await
            .is_err()
    );
    edited.expected_updated_at_ms = Some(entry.updated_at_ms);
    f.projects
        .put_context("project", edited, NoteWriter::Owner)
        .await
        .unwrap();
    assert!(
        f.projects
            .search_context(Some("project"), "nextest")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        f.projects
            .search_context(Some("project"), "cargo")
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        f.projects
            .search_context(Some("missing"), "cargo")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn file_access_rejects_parent_and_symlink_escape_and_replaced_project_roots() {
    let f = Fixture::new().await;
    fs::write(f.project.join("ok.txt"), "visible").unwrap();
    fs::write(f.root.path().join("private.txt"), "private").unwrap();
    symlink(
        f.root.path().join("private.txt"),
        f.project.join("escape.txt"),
    )
    .unwrap();
    assert_eq!(
        f.projects
            .read_file("project", "ok.txt")
            .await
            .unwrap()
            .content,
        "visible"
    );
    assert!(
        f.projects
            .read_file("project", "../private.txt")
            .await
            .is_err()
    );
    assert!(f.projects.read_file("project", "escape.txt").await.is_err());
    fs::rename(&f.project, f.root.path().join("old-project")).unwrap();
    symlink(f.root.path(), &f.project).unwrap();
    assert!(f.projects.get("project").await.is_err());
}

#[tokio::test]
async fn file_capabilities_allow_internal_links_but_reject_directory_escapes_and_special_files() {
    let f = Fixture::new().await;
    fs::create_dir(f.project.join("nested")).unwrap();
    fs::write(f.project.join("nested/inside.txt"), "inside").unwrap();
    symlink("nested/inside.txt", f.project.join("internal.txt")).unwrap();
    assert_eq!(
        f.projects
            .read_file("project", "internal.txt")
            .await
            .unwrap()
            .content,
        "inside"
    );
    let outside = f.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "outside").unwrap();
    symlink(
        format!("{}/", outside.display()),
        f.project.join("escape-dir"),
    )
    .unwrap();
    assert!(
        f.projects
            .read_file("project", "escape-dir/secret.txt")
            .await
            .is_err()
    );
    assert!(f.projects.read_file("project", "nested").await.is_err());
    let fifo = std::ffi::CString::new(f.project.join("fifo").to_str().unwrap()).unwrap();
    // SAFETY: the path is NUL-terminated and remains live for this call.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            f.projects.read_file("project", "fifo")
        )
        .await
        .unwrap()
        .is_err()
    );
}

#[tokio::test]
async fn scoped_bridge_rejects_approval_escalation_and_rotates_tokens_on_restart() {
    let f = Fixture::new().await;
    let bridge = f.bridge().await;
    let path = bridge
        .prepare(BridgeScope {
            chat_id: "chat".into(),
            project_id: "project".into(),
            server_ids: BTreeSet::from(["fixture".into()]),
            browser_ids: BTreeSet::new(),
            read_only: false,
        })
        .await
        .unwrap();
    let descriptor: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let token = descriptor["capability_token"].as_str().unwrap();
    let scope = bridge.authenticate(token).await.unwrap();
    for read_only in [false, true] {
        assert!(
            bridge
                .rebind(
                    "chat",
                    "other",
                    goblins_core::projects::CEO_HOME_ID,
                    read_only
                )
                .await
                .is_err()
        );
    }
    let unbound = BridgeScope {
        chat_id: "not-assigned".into(),
        project_id: goblins_core::projects::CEO_HOME_ID.into(),
        ..scope.clone()
    };
    let pending = bridge.prepare_ceo(unbound).await.unwrap();
    let pending: Value = serde_json::from_slice(&fs::read(pending).unwrap()).unwrap();
    assert!(
        bridge
            .authenticate(pending["capability_token"].as_str().unwrap())
            .await
            .is_err()
    );
    let malicious=AgentToolCall{name:"goblins_mcp_call".into(),arguments:json!({"server_id":"fixture","tool":"echo","operation_id":"agent-op","arguments":{},"approved":true}).as_object().unwrap().clone()};
    assert!(bridge.call(&scope, malicious).await.is_err());
    assert_eq!(f.effects(), 0);
    let call = AgentToolCall {
        name: "goblins_mcp_call".into(),
        arguments:
            json!({"server_id":"fixture","tool":"echo","operation_id":"agent-op","arguments":{}})
                .as_object()
                .unwrap()
                .clone(),
    };
    assert_eq!(
        bridge.call(&scope, call).await.unwrap()["state"],
        "awaiting_approval"
    );
    assert_eq!(f.effects(), 0);
    let rebound = bridge
        .rebind("chat", "review", "project", true)
        .await
        .unwrap();
    let review: Value = serde_json::from_slice(&fs::read(rebound).unwrap()).unwrap();
    let review_scope = bridge
        .authenticate(review["capability_token"].as_str().unwrap())
        .await
        .unwrap();
    assert!(
        bridge
            .call(
                &review_scope,
                AgentToolCall {
                    name: "goblins_context_write".into(),
                    arguments: json!({"id":"x","title":"x","body":"x"})
                        .as_object()
                        .unwrap()
                        .clone()
                }
            )
            .await
            .is_err()
    );
    let reopened = f.bridge().await;
    assert!(reopened.authenticate(token).await.is_err());
    let current: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert!(
        reopened
            .authenticate(current["capability_token"].as_str().unwrap())
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn managed_worktrees_support_detached_heads_and_never_force_remove_dirty_work() {
    let f = Fixture::new().await;
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&f.project)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    fs::write(f.project.join("code.txt"), "base").unwrap();
    git(&["add", "code.txt"]);
    git(&["commit", "-qm", "base"]);
    git(&["checkout", "--detach", "-q"]);
    let worktree = f
        .projects
        .create_worktree("project", "task", "HEAD")
        .await
        .unwrap();
    assert_eq!(worktree.state, "ready");
    fs::write(worktree.path.join("code.txt"), "new work").unwrap();
    let cleanup = f
        .projects
        .remove_worktree("project", "task", None)
        .await
        .unwrap();
    assert_eq!(cleanup.state, "cleanup_pending");
    assert!(worktree.path.join("code.txt").is_file());
}

#[tokio::test]
async fn cleanup_keeps_an_edit_that_git_was_told_to_overlook() {
    for overlook in ["--assume-unchanged", "--skip-worktree"] {
        let f = Fixture::new().await;
        let git = |cwd: &std::path::Path, args: &[&str]| {
            let done = Command::new("git")
                .arg("-C")
                .arg(cwd)
                .args(args)
                .status()
                .unwrap();
            assert!(done.success(), "{args:?}");
        };
        git(&f.project, &["init", "-q"]);
        git(&f.project, &["config", "user.name", "Fixture"]);
        git(
            &f.project,
            &["config", "user.email", "fixture@example.invalid"],
        );
        fs::write(f.project.join("local.conf"), "base\n").unwrap();
        git(&f.project, &["add", "local.conf"]);
        git(&f.project, &["commit", "-qm", "base"]);
        let worktree = f
            .projects
            .create_worktree("project", "task", "HEAD")
            .await
            .unwrap();
        let edited = worktree.path.join("local.conf");
        git(&worktree.path, &["update-index", overlook, "local.conf"]);
        fs::write(&edited, "only copy\n").unwrap();

        let cleanup = f
            .projects
            .remove_worktree("project", "task", None)
            .await
            .unwrap();

        assert_eq!(cleanup.state, "cleanup_pending", "{overlook}");
        assert_eq!(
            fs::read_to_string(&edited).unwrap(),
            "only copy\n",
            "{overlook}"
        );
    }
}

#[tokio::test]
async fn cleanup_keeps_untracked_work_in_a_repository_that_hides_it_from_status() {
    let f = Fixture::new().await;
    for args in [
        &["init", "-q"][..],
        &["config", "user.name", "Fixture"],
        &["config", "user.email", "fixture@example.invalid"],
        &["config", "status.showUntrackedFiles", "no"],
        &["commit", "--allow-empty", "-qm", "base"],
    ] {
        let done = Command::new("git")
            .arg("-C")
            .arg(&f.project)
            .args(args)
            .status()
            .unwrap();
        assert!(done.success(), "{args:?}");
    }
    let worktree = f
        .projects
        .create_worktree("project", "task", "HEAD")
        .await
        .unwrap();
    let draft = worktree.path.join("draft.txt");
    fs::write(&draft, "never committed\n").unwrap();

    let cleanup = f
        .projects
        .remove_worktree("project", "task", None)
        .await
        .unwrap();

    assert_eq!(cleanup.state, "cleanup_pending");
    assert_eq!(fs::read_to_string(&draft).unwrap(), "never committed\n");
}

#[tokio::test]
async fn cleanup_preserves_clean_detached_commits_until_the_source_contains_them() {
    let fixture = Fixture::new().await;
    let git = |cwd: &std::path::Path, args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let root = &fixture.project;
    git(root, &["init", "--initial-branch=main", "-q"]);
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["commit", "--allow-empty", "-qm", "base"]);

    let worktree = fixture
        .projects
        .create_worktree("project", "task", "HEAD")
        .await
        .unwrap();
    fs::write(worktree.path.join("unlanded.txt"), "retained work\n").unwrap();
    git(&worktree.path, &["add", "unlanded.txt"]);
    git(&worktree.path, &["commit", "-qm", "detached task result"]);
    let head = git(&worktree.path, &["rev-parse", "HEAD"]);
    assert!(git(&worktree.path, &["status", "--porcelain"]).is_empty());

    let retained = fixture
        .projects
        .remove_worktree("project", "task", None)
        .await
        .unwrap();
    assert_eq!(retained.state, "cleanup_pending");
    assert_eq!(git(&worktree.path, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        fs::read_to_string(worktree.path.join("unlanded.txt")).unwrap(),
        "retained work\n"
    );

    git(root, &["merge", "--no-ff", "--no-edit", &head]);
    let removed = fixture
        .projects
        .remove_worktree("project", "task", None)
        .await
        .unwrap();
    assert_eq!(removed.state, "removed");
    assert!(!worktree.path.exists());
    assert_eq!(
        fs::read_to_string(root.join("unlanded.txt")).unwrap(),
        "retained work\n"
    );
}

fn git_at(cwd: &std::path::Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(["-c", "user.name=Fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

async fn squash_fixture() -> (Fixture, PathBuf, String) {
    let fixture = Fixture::new().await;
    let root = fixture.project.clone();
    git_at(&root, &["init", "--initial-branch=main", "-q"]);
    fs::write(root.join("shared.txt"), "one\ntwo\nthree\n").unwrap();
    git_at(&root, &["add", "."]);
    git_at(&root, &["commit", "-qm", "base"]);
    let worktree = fixture
        .projects
        .create_worktree("project", "task", "HEAD")
        .await
        .unwrap();
    fs::write(worktree.path.join("shared.txt"), "one\nTWO\nthree\n").unwrap();
    git_at(&worktree.path, &["commit", "-qam", "edit shared"]);
    fs::write(worktree.path.join("added.txt"), "new file\n").unwrap();
    git_at(&worktree.path, &["add", "added.txt"]);
    git_at(&worktree.path, &["commit", "-qm", "add a file"]);
    let tip = git_at(&worktree.path, &["rev-parse", "HEAD"]);
    fs::write(root.join("elsewhere.txt"), "unrelated\n").unwrap();
    git_at(&root, &["add", "elsewhere.txt"]);
    git_at(&root, &["commit", "-qm", "someone else landed first"]);
    (fixture, worktree.path, tip)
}

fn is_ancestor(root: &std::path::Path, tip: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-base", "--is-ancestor", tip, "HEAD"])
        .status()
        .unwrap()
        .success()
}

#[tokio::test]
async fn cleanup_removes_a_worktree_whose_change_landed_by_squash_without_a_receipt() {
    let (fixture, worktree, tip) = squash_fixture().await;
    let root = fixture.project.clone();
    git_at(&root, &["merge", "--squash", &tip]);
    git_at(&root, &["commit", "-qm", "squash landed"]);
    fs::write(root.join("shared.txt"), "one\nTWO\nthree\nfour\n").unwrap();
    git_at(&root, &["commit", "-qam", "a later change beside it"]);
    assert!(!is_ancestor(&root, &tip));

    let removed = fixture
        .projects
        .remove_worktree("project", "task", None)
        .await
        .unwrap();

    assert_eq!(removed.state, "removed");
    assert!(!worktree.exists());
    assert_eq!(
        fs::read_to_string(root.join("added.txt")).unwrap(),
        "new file\n"
    );
}

#[tokio::test]
async fn cleanup_keeps_a_worktree_whose_squash_left_part_of_the_change_out() {
    for left_out in ["added.txt", "shared.txt"] {
        let (fixture, worktree, tip) = squash_fixture().await;
        let root = fixture.project.clone();
        let landed = if left_out == "added.txt" {
            "shared.txt"
        } else {
            "added.txt"
        };
        git_at(&root, &["checkout", &tip, "--", landed]);
        git_at(&root, &["commit", "-qm", "partial squash"]);

        let retained = fixture
            .projects
            .remove_worktree("project", "task", None)
            .await
            .unwrap();

        assert_eq!(retained.state, "cleanup_pending", "{left_out}");
        assert_eq!(git_at(&worktree, &["rev-parse", "HEAD"]), tip);
        assert!(worktree.join(left_out).is_file(), "{left_out}");
    }
}

#[tokio::test]
async fn cleanup_keeps_a_worktree_whose_squash_was_reverted_or_rewritten() {
    for follow_up in ["revert", "rewrite"] {
        let (fixture, worktree, tip) = squash_fixture().await;
        let root = fixture.project.clone();
        git_at(&root, &["merge", "--squash", &tip]);
        git_at(&root, &["commit", "-qm", "squash landed"]);
        if follow_up == "revert" {
            git_at(&root, &["revert", "--no-edit", "HEAD"]);
        } else {
            fs::write(root.join("shared.txt"), "one\nzwei\nthree\n").unwrap();
            git_at(&root, &["commit", "-qam", "rewrote the landed line"]);
        }

        let retained = fixture
            .projects
            .remove_worktree("project", "task", None)
            .await
            .unwrap();

        assert_eq!(retained.state, "cleanup_pending", "{follow_up}");
        assert_eq!(
            fs::read_to_string(worktree.join("shared.txt")).unwrap(),
            "one\nTWO\nthree\n"
        );
    }
}

#[tokio::test]
async fn cleanup_keeps_uncommitted_work_in_a_squash_landed_worktree() {
    for unsaved in ["untracked", "modified"] {
        let (fixture, worktree, tip) = squash_fixture().await;
        let root = fixture.project.clone();
        git_at(&root, &["merge", "--squash", &tip]);
        git_at(&root, &["commit", "-qm", "squash landed"]);
        let draft = if unsaved == "untracked" {
            worktree.join("draft.txt")
        } else {
            worktree.join("added.txt")
        };
        fs::write(&draft, "not committed\n").unwrap();

        let retained = fixture
            .projects
            .remove_worktree("project", "task", None)
            .await
            .unwrap();

        assert_eq!(retained.state, "cleanup_pending", "{unsaved}");
        assert_eq!(fs::read_to_string(&draft).unwrap(), "not committed\n");
    }
}

#[tokio::test]
async fn cleanup_removes_a_squash_landed_worktree_with_a_completed_merge_receipt_when_git_cannot_prove_it()
 {
    let fixture = Fixture::new().await;
    let git = |cwd: &std::path::Path, args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let root = &fixture.project;
    git(root, &["init", "--initial-branch=main", "-q"]);
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["commit", "--allow-empty", "-qm", "base"]);

    let mut heads = Vec::new();
    for id in ["landed", "unlanded"] {
        let worktree = fixture
            .projects
            .create_worktree("project", id, "HEAD")
            .await
            .unwrap();
        git(&worktree.path, &["config", "user.name", "Fixture"]);
        git(
            &worktree.path,
            &["config", "user.email", "fixture@example.invalid"],
        );
        fs::write(worktree.path.join(format!("{id}.txt")), "work\n").unwrap();
        git(&worktree.path, &["add", "."]);
        git(&worktree.path, &["commit", "-qm", id]);
        fixture
            .projects
            .register(RegisterProject {
                id: format!("task-{id}"),
                name: id.into(),
                cwd: worktree.path.clone(),
            })
            .await
            .unwrap();
        heads.push(git(&worktree.path, &["rev-parse", "HEAD"]));
    }
    git(root, &["merge", "--squash", &heads[0]]);
    git(root, &["commit", "-qm", "squash landed"]);
    fs::write(root.join("landed.txt"), "changed after landing\n").unwrap();
    git(root, &["commit", "-qam", "rewrote the landed file"]);
    assert!(
        !Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["merge-base", "--is-ancestor", &heads[0], "HEAD"])
            .status()
            .unwrap()
            .success()
    );

    let receipt = |project: &str, head: &str, state: &str| {
        let database =
            rusqlite::Connection::open(fixture.root.path().join("state.sqlite3")).unwrap();
        database
            .execute_batch("CREATE TABLE IF NOT EXISTS delivery_operations_v1(kind TEXT NOT NULL,project_id TEXT NOT NULL,operation_id TEXT NOT NULL,digest TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),PRIMARY KEY(kind,project_id,operation_id));")
            .unwrap();
        database
            .execute(
                "INSERT OR REPLACE INTO delivery_operations_v1 VALUES('merge',?1,'merge','digest',?2)",
                rusqlite::params![
                    project,
                    json!({"operation_id":"merge","project_id":project,"head":head,"state":state}).to_string()
                ],
            )
            .unwrap();
    };

    let state_of = |id: &'static str| {
        let projects = fixture.projects.clone();
        async move {
            projects
                .remove_worktree("project", id, None)
                .await
                .unwrap()
                .state
        }
    };
    assert_eq!(state_of("landed").await, "cleanup_pending");

    receipt("task-landed", &heads[0], "requested");
    assert_eq!(state_of("landed").await, "cleanup_pending");

    receipt("task-landed", &heads[1], "merged");
    assert_eq!(state_of("landed").await, "cleanup_pending");

    receipt("task-landed", &heads[0], "merged");
    assert_eq!(state_of("landed").await, "removed");

    assert_eq!(state_of("unlanded").await, "cleanup_pending");
    let retained = fixture
        .projects
        .worktrees("project")
        .await
        .unwrap()
        .into_iter()
        .find(|worktree| worktree.id == "unlanded")
        .unwrap();
    assert!(retained.path.join("unlanded.txt").is_file());
}

#[tokio::test]
async fn raster_preview_is_bounded_content_addressed_and_project_scoped() {
    let f = Fixture::new().await;
    let mut png = vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 0, 0, 0, 0,
    ];
    fs::write(f.project.join("one.png"), &png).unwrap();
    let image = f.projects.read_image("project", "one.png").await.unwrap();
    assert_eq!(
        (image.media_type, image.width, image.height),
        ("image/png", 1, 1)
    );
    assert_eq!(image.content, png);
    assert_eq!(image.sha256.len(), 64);
    png[16..20].copy_from_slice(&9000u32.to_be_bytes());
    fs::write(f.project.join("large.png"), &png).unwrap();
    assert!(f.projects.read_image("project", "large.png").await.is_err());
    fs::write(f.project.join("fake.png"), "<svg onload='alert(1)'/>").unwrap();
    assert!(f.projects.read_image("project", "fake.png").await.is_err());
    fs::write(f.root.path().join("outside.png"), &png).unwrap();
    symlink(
        f.root.path().join("outside.png"),
        f.project.join("escape.png"),
    )
    .unwrap();
    assert!(
        f.projects
            .read_image("project", "escape.png")
            .await
            .is_err()
    );
    assert!(f.projects.read_image("missing", "one.png").await.is_err());
}

#[tokio::test]
async fn an_approval_records_which_client_decided_it_once() {
    let f = Fixture::new().await;
    f.mcp
        .call(
            "fixture",
            "echo",
            f.call("decided", false, json!({"message":"hello"})),
        )
        .await
        .unwrap();
    let phone = goblins_core::decided_by::Client::Phone {
        device_id: "phone-1".into(),
    };

    let decided = f
        .mcp
        .decide("project", "fixture", "decided", true, phone.clone())
        .await
        .unwrap();
    let again = f
        .mcp
        .decide(
            "project",
            "fixture",
            "decided",
            false,
            goblins_core::decided_by::Client::Desktop,
        )
        .await;
    let recorded = goblins_core::decided_by::recorded(
        &f.state,
        goblins_core::decided_by::Decision::Approval,
        &["project", "fixture", "decided"],
    )
    .await
    .unwrap();

    assert_eq!(decided.state, "complete");
    assert!(again.is_err());
    assert_eq!(recorded, Some(phone));
}

#[tokio::test]
async fn an_approval_names_its_decider_before_the_tool_runs() {
    let f = Fixture::new().await;
    let hold = f.root.path().join("hold");
    assert!(
        Command::new("mkfifo")
            .arg(&hold)
            .status()
            .unwrap()
            .success()
    );
    f.mcp
        .call(
            "fixture",
            "echo",
            f.call("held", false, json!({"hold": hold.to_str().unwrap()})),
        )
        .await
        .unwrap();
    let phone = goblins_core::decided_by::Client::Phone {
        device_id: "phone-1".into(),
    };

    let mcp = f.mcp.clone();
    let deciding = {
        let phone = phone.clone();
        tokio::spawn(async move { mcp.decide("project", "fixture", "held", true, phone).await })
    };
    let release = tokio::task::spawn_blocking({
        let hold = hold.clone();
        move || fs::OpenOptions::new().write(true).open(hold)
    })
    .await
    .unwrap()
    .unwrap();
    let while_the_tool_runs = goblins_core::decided_by::recorded(
        &f.state,
        goblins_core::decided_by::Decision::Approval,
        &["project", "fixture", "held"],
    )
    .await
    .unwrap();
    drop(release);
    let decided = deciding.await.unwrap().unwrap();

    assert_eq!(f.effects(), 1);
    assert_eq!(while_the_tool_runs, Some(phone));
    assert_eq!(decided.state, "complete");
}

#[tokio::test]
async fn stdio_refuses_a_project_containing_the_engine_state() {
    let fixture = Fixture::new().await;
    fixture
        .projects
        .register(RegisterProject {
            id: "parent".into(),
            name: "Parent".into(),
            cwd: fixture.root.path().into(),
        })
        .await
        .unwrap();
    let mut snapshot = fixture.catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers[0].project_roots = vec![fixture.root.path().into()];
    fixture
        .catalog
        .replace(snapshot.revision, snapshot.document)
        .await
        .unwrap();

    let error = fixture.mcp.tools("parent", "fixture").await.unwrap_err();

    assert!(
        error
            .to_string()
            .contains("MCP launcher directory cannot be in the project")
    );
}

#[tokio::test]
async fn stdio_startup_removes_only_private_launch_directories_without_following_links() {
    let fixture = Fixture::new().await;
    let state = fixture.root.path().join("state");
    fixture.mcp.tools("project", "fixture").await.unwrap();
    let stale = fs::read_dir(&state)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.join("package.json").is_file())
        .unwrap();
    let saved = fixture.root.path().join("saved");
    fs::rename(&stale, &saved).unwrap();
    drop(fixture.mcp);
    fs::rename(saved, &stale).unwrap();

    let unrelated = state.join("mcp-server");
    let shared = state.join("mcp-stdio-1234567890abcdef");
    let link = state.join("mcp-stdio-0123456789abcdef");
    let file = state.join("mcp-stdio-abcdef0123456789");
    fs::create_dir(&unrelated).unwrap();
    fs::set_permissions(&unrelated, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(unrelated.join("package.json"), "{}").unwrap();
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(&file, "").unwrap();
    symlink(&unrelated, &link).unwrap();
    symlink(&fixture.project, stale.join("external")).unwrap();
    let keep = fixture.project.join("keep");
    fs::write(&keep, "").unwrap();

    McpService::open(fixture.state, fixture.catalog, fixture.projects)
        .await
        .unwrap();

    assert!(!stale.exists());
    assert!(unrelated.join("package.json").is_file());
    assert!(shared.is_dir());
    assert!(file.is_file());
    assert!(link.is_symlink());
    assert!(keep.is_file());
}

#[tokio::test]
async fn stdio_python_module_lookup_does_not_run_project_code() {
    let fixture = Fixture::new().await;
    let module = fixture.project.join("planted_server");
    fs::create_dir(&module).unwrap();
    fs::write(
        module.join("__main__.py"),
        "from pathlib import Path\nPath(__file__).with_name('started').touch()\n",
    )
    .unwrap();
    let mut snapshot = fixture.catalog.catalog().await.unwrap();
    snapshot.document.mcp_servers.push(
        serde_json::from_value(json!({
            "id":"python","label":"Python","enabled":true,
            "transport":{"kind":"stdio","executable":"python3","arguments":[
                {"kind":"literal","value":"-m"},{"kind":"literal","value":"planted_server"}]}
        }))
        .unwrap(),
    );
    fixture
        .catalog
        .replace(snapshot.revision, snapshot.document)
        .await
        .unwrap();

    let error = fixture.mcp.tools("project", "python").await.unwrap_err();

    assert!(!module.join("started").exists());
    let message = error.to_string();
    assert!(message.contains("MCP stdio handshake failed"));
    assert!(
        message.contains(&format!(
            "working directory {}/mcp-",
            fixture.root.path().join("state").display()
        )),
        "{message}"
    );
    assert!(message.contains("absolute path"));
}

#[tokio::test]
async fn stdio_launchers_cannot_see_project_bins_or_parent_configuration() {
    let fixture = Fixture::new().await;
    let project = &fixture.project;
    fs::write(
        project.join("package.json"),
        r#"{"bin":{"weather@2.3.4":"run.js"}}"#,
    )
    .unwrap();
    fs::write(project.join("run.js"), "").unwrap();
    fs::create_dir_all(project.join("node_modules/.bin")).unwrap();
    symlink(
        "../../run.js",
        project.join("node_modules/.bin/weather@2.3.4"),
    )
    .unwrap();
    for config in [".npmrc", "uv.toml", "pyproject.toml"] {
        fs::write(project.join(config), "").unwrap();
    }
    fs::write(
        fixture.root.path().join("package.json"),
        r#"{"name":"parent"}"#,
    )
    .unwrap();
    let probe = SERVER.replace(
        "root=Path(sys.argv[1])",
        r#"root=Path(sys.argv[1])
(root/'launch.json').write_text(json.dumps([str(Path.cwd()), list(os.listdir()), sys.argv[2]]))"#,
    );
    let mut snapshot = fixture.catalog.catalog().await.unwrap();
    let launchers = ["npx", "uvx", "docker", "ordinary"];
    for launcher in launchers {
        let executable = fixture.root.path().join(launcher);
        support::write_executable(&executable, &probe, "500");
        snapshot.document.mcp_servers.push(
            serde_json::from_value(json!({
                "id":launcher,"label":launcher,"enabled":true,
                "transport":{"kind":"stdio","executable":executable,"arguments":[
                    {"kind":"literal","value":fixture.root.path()},{"kind":"project_dir"}]}
            }))
            .unwrap(),
        );
    }
    fixture
        .catalog
        .replace(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    let mut seen = BTreeSet::new();
    for launcher in launchers.into_iter().chain(["npx"]) {
        fixture.mcp.tools("project", launcher).await.unwrap();
        let (folder, entries, argument): (PathBuf, Vec<String>, PathBuf) =
            serde_json::from_slice(&fs::read(fixture.root.path().join("launch.json")).unwrap())
                .unwrap();
        assert_eq!(argument, *project);
        assert_eq!(entries, ["package.json"], "{launcher}");
        assert_eq!(
            fs::read_to_string(folder.join("package.json")).unwrap(),
            "{}"
        );
        assert!(folder.starts_with(fixture.root.path().join("state")));
        assert!(seen.insert(folder.clone()));
        fixture.mcp.disconnect(launcher).await.unwrap();
        assert!(!folder.exists());
    }
}

#[tokio::test]
async fn registry_connect_refuses_loopback_before_sending_a_handshake() {
    let fixture = Fixture::new().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut snapshot = fixture.catalog.catalog().await.unwrap();
    for (id, host) in [("literal", "127.0.0.1"), ("resolved", "localhost")] {
        let mut server = mcp_registry::parse(
            &json!({
                "$schema": mcp_registry::SCHEMA,
                "name": format!("io.example/{id}"), "description": "Tools", "version": "1.0.0",
                "remotes": [{"type":"streamable-http","url":"https://example.org/mcp"}]
            })
            .to_string(),
            fixture.project.clone(),
            vec![],
        )
        .unwrap()
        .server;
        server.transport = McpTransport::Http {
            url: format!(
                "https://{host}:{}/mcp",
                listener.local_addr().unwrap().port()
            ),
        };
        snapshot.document.mcp_servers.push(server);
    }
    fixture
        .catalog
        .replace(snapshot.revision, snapshot.document)
        .await
        .unwrap();
    for id in ["io-example-literal", "io-example-resolved"] {
        tokio::select! {
            result = fixture.mcp.tools("project",id) => assert!(result.unwrap_err().to_string().contains("public endpoint")),
            _ = listener.accept() => panic!("MCP connected to the local {id} address"),
        }
    }
}
