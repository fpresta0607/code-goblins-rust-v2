#![cfg(unix)]

use goblins_core::{
    bridge::{AgentToolCall, BridgeScope},
    projects::RegisterProject,
    resources::ResourcePolicy,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
};
use tempfile::TempDir;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const PICTURE_SERVER: &str = r#"#!/usr/bin/python3
import base64,json,struct,sys,zlib
from pathlib import Path
def chunk(kind,data): return struct.pack('>I',len(data))+kind+data+struct.pack('>I',zlib.crc32(kind+data)&0xffffffff)
rows=b''.join(b'\x00'+bytes([200,40,40])*4 for _ in range(3))
png=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',4,3,8,2,0,0,0))+chunk(b'IDAT',zlib.compress(rows))+chunk(b'IEND',b'')
Path(sys.argv[1]).write_bytes(png)
for line in sys.stdin:
    request=json.loads(line)
    if 'id' not in request: continue
    method=request['method']; p=request.get('params',{})
    if method=='initialize': result={'protocolVersion':p['protocolVersion'],'capabilities':{'tools':{}},'serverInfo':{'name':'pictures','version':'1'}}
    elif method=='tools/list': result={'tools':[{'name':'look','inputSchema':{'type':'object'}}]}
    elif method=='tools/call': result={'content':[{'type':'text','text':'looked'},{'type':'image','data':base64.b64encode(png).decode(),'mimeType':'image/png'}],'isError':False}
    else: result={}
    print(json.dumps({'jsonrpc':'2.0','id':request['id'],'result':result}),flush=True)
"#;

fn executable(path: &Path, source: &str) {
    fs::write(path, source.replace("\r\n", "\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn policy() -> ResourcePolicy {
    ResourcePolicy {
        host_memory_reserve_bytes: 0,
        host_memory_reserve_percent: 0,
        memory_budget_bytes: Some(64 * 1024 * 1024),
        cpu_slot_budget: Some(1),
        max_concurrent_jobs: 1,
        disk_floor_bytes: 0,
        max_snapshot_age_ms: 60_000,
    }
}

struct Fixture {
    root: TempDir,
    application: Arc<Application>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir_all(&tools).unwrap();
        executable(&tools.join("hc"), PEER);
        executable(&tools.join("picture-server"), PICTURE_SERVER);
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &tools.join("hc"),
            "goblins-picture-test",
            policy(),
        )
        .await
        .unwrap();
        let application = Application::open(
            service.clone(),
            PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
            format!("http://{address}"),
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address,
                instance: "picture-owner-token".into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        application
            .projects
            .register(RegisterProject {
                id: "project".into(),
                name: "Project".into(),
                cwd: project.clone(),
            })
            .await
            .unwrap();
        let snapshot = application.catalog.catalog().await.unwrap();
        let mut document = snapshot.document;
        document.mcp_servers.push(
            serde_json::from_value(json!({
                "id": "pictures",
                "label": "Pictures",
                "enabled": true,
                "transport": {"kind": "stdio", "executable": tools.join("picture-server"),
                    "arguments": [{"kind": "literal", "value": root.path().join("picture.png")}]},
                "allowed_tools": ["look"],
                "approval_required": false,
                "project_roots": [project.canonicalize().unwrap()]
            }))
            .unwrap(),
        );
        application
            .catalog
            .replace(snapshot.revision, document)
            .await
            .unwrap();
        Self { root, application }
    }

    fn scope(&self) -> BridgeScope {
        BridgeScope {
            chat_id: "chat".into(),
            project_id: "project".into(),
            server_ids: BTreeSet::from(["pictures".to_owned()]),
            browser_ids: BTreeSet::new(),
            read_only: false,
        }
    }

    fn picture(&self) -> Vec<u8> {
        fs::read(self.root.path().join("picture.png")).unwrap()
    }
}

fn look(operation_id: &str) -> Value {
    json!({"server_id": "pictures", "tool": "look", "operation_id": operation_id, "arguments": {}})
}

fn reply_to(lines: &mut impl Iterator<Item = std::io::Result<String>>, id: u64) -> Value {
    lines
        .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap())
        .find(|message| message["id"] == id)
        .expect("the bridge ended before it replied")
}

fn send(input: &mut impl Write, message: Value) {
    writeln!(input, "{message}").unwrap();
    input.flush().unwrap();
}

fn call_through_the_bridge(descriptor: &Path, name: &str, arguments: Value) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .args(["mcp", "--bridge"])
        .arg(descriptor)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    send(
        &mut input,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-03-26", "capabilities": {},
        "clientInfo": {"name": "picture-test", "version": "1"}}}),
    );
    reply_to(&mut lines, 1);
    send(
        &mut input,
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    );
    send(
        &mut input,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": name, "arguments": arguments}}),
    );
    let reply = reply_to(&mut lines, 2);
    drop(input);
    child.wait().unwrap();
    reply
}

#[tokio::test(flavor = "multi_thread")]
async fn test_bridge_returns_picture_as_image_block() {
    let f = Fixture::new().await;
    let descriptor = f.application.bridge.prepare(f.scope()).await.unwrap();

    let reply = tokio::task::spawn_blocking(move || {
        call_through_the_bridge(&descriptor, "goblins_mcp_call", look("look-1"))
    })
    .await
    .unwrap();

    let content = reply["result"]["content"].as_array().unwrap();
    let images: Vec<&Value> = content
        .iter()
        .filter(|block| block["type"] == "image")
        .collect();
    assert_eq!(images.len(), 1, "{reply}");
    assert_eq!(images[0]["mimeType"], "image/png");
    use base64::Engine;
    let returned = base64::engine::general_purpose::STANDARD
        .decode(images[0]["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(returned, f.picture());
    let text = content[0]["text"].as_str().unwrap();
    let record: Value = serde_json::from_str(text).unwrap();
    assert_eq!(record["state"], "complete", "{text}");
    assert!(
        !text.contains(images[0]["data"].as_str().unwrap()),
        "the picture also arrived as text"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_tool_picture_is_a_file_not_a_row() {
    let f = Fixture::new().await;
    let scope = f.scope();
    f.application.bridge.prepare(scope.clone()).await.unwrap();

    let reply = f
        .application
        .bridge
        .call(
            &scope,
            AgentToolCall {
                name: "goblins_mcp_call".into(),
                arguments: look("look-2").as_object().unwrap().clone(),
            },
        )
        .await
        .unwrap();

    use base64::Engine;
    let picture = f.picture();
    let encoded = base64::engine::general_purpose::STANDARD.encode(&picture);
    let sha256 = hex::encode(aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA256,
        &picture,
    ));
    let database = rusqlite::Connection::open(f.root.path().join("state/state.sqlite3")).unwrap();
    let row: String = database
        .query_row(
            "SELECT data FROM mcp_operations_v1 WHERE operation_id='look-2'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!row.contains(&encoded), "the row holds the picture: {row}");
    assert!(row.contains(&sha256), "{row}");
    let kept = f.root.path().join("state/computer/project").join(&sha256);
    assert_eq!(fs::read(&kept).unwrap(), picture);
    assert_eq!(fs::metadata(&kept).unwrap().permissions().mode() & 0o077, 0);
    let listed: i64 = database
        .query_row(
            "SELECT COUNT(*) FROM tool_pictures_v1 WHERE project_id='project' AND sha256=?1",
            [&sha256],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(listed, 1);
    assert_eq!(reply["goblins_pictures"][0]["data"], encoded);
    assert_eq!(reply["result"]["content"][1]["sha256"], sha256);
}
