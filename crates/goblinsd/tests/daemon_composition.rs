//! Full local composition with the compiled daemon and wrapper. Herdr and the
//! model provider are explicitly isolated protocol fixtures, not live services.
#![cfg(unix)]

mod support;

use goblins_core::resources::ResourcePolicy;
use goblinsd::control::ConnectionInfo;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::OnceLock,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const HERDR_FIXTURE: &str = r#"#!/usr/bin/python3
import fcntl,json,os,pty,select,signal,subprocess,sys,termios,time,uuid
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
runtime=root/'runtime.json'
lock=root/'runtime.lock'
def load(): return json.loads(runtime.read_text()) if runtime.exists() else {'terminals':{},'runs':0}
def save(value):
    temp=root/('runtime-'+uuid.uuid4().hex+'.tmp')
    temp.write_text(json.dumps(value)); os.replace(temp,runtime)
def locked():
    handle=lock.open('a'); fcntl.flock(handle,fcntl.LOCK_EX); return handle
if len(sys.argv)>1 and sys.argv[1]=='--fixture-worker':
    address=sys.argv[2]
    with locked(): entry=load()['terminals'][address]
    with (root/'wrapper.log').open('ab') as log:
        if entry['argv'][1]=='internal-harness-interactive':
            # The fixture supplies the PTY that the real Herdr holder owns.
            # Goblins and its native wrapper create no PTY themselves.
            signal.signal(signal.SIGINT,signal.SIG_IGN)
            master,slave=pty.openpty()
            fcntl.ioctl(slave,termios.TIOCSCTTY,0)
            os.tcsetpgrp(slave,os.getpgrp())
            child=subprocess.Popen(entry['argv'],cwd=entry['cwd'],stdin=slave,stdout=slave,stderr=slave)
            os.close(slave); os.write(master,b'Human takeover input\n')
            deadline=time.monotonic()+45; interrupted=False
            while child.poll() is None and time.monotonic()<deadline:
                if not interrupted and (Path(entry['cwd'])/'send-pty-interrupt').exists():
                    os.write(master,b'\x03'); interrupted=True
                ready,_,_=select.select([master],[],[],.025)
                if ready:
                    try: log.write(os.read(master,65536)); log.flush()
                    except OSError: break
            if child.poll() is None: child.kill()
            code=child.wait(timeout=3)
            # This fixture is also its terminal session leader; closing the
            # master must not kill the fixture before it records child exit.
            signal.signal(signal.SIGHUP,signal.SIG_IGN); os.close(master)
        else:
            child=subprocess.Popen(entry['argv'],cwd=entry['cwd'],stdin=subprocess.DEVNULL,stdout=log,stderr=log)
            code=child.wait(timeout=45)
    with locked():
        state=load(); state['terminals'][address].update(state='finished',pid=None,exit_code=code,reason='exited',status=None); save(state)
    sys.exit(0)
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
for line in sys.stdin:
    request=json.loads(line); method=request['method']; p=request.get('params',{}); error=None
    with locked():
        state=load()
        if method=='hello':
            result={'generation':1,'version':'0.1.23','core':{'id':'composition-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
        elif method=='server.status':
            result={'core':{'id':'composition-core','name':'fixture'},'version':'0.1.23','pid':1,'uptime_ms':1}
        elif method=='terminal.run':
            address='t'+str(len(state['terminals'])+1)
            result={'address':address,'name':p['name'],'state':'live','argv':p['argv'],'cwd':p['cwd'],'labels':p['labels'],'pid':1,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}
            state['terminals'][address]=result; state['runs']+=1; save(state)
            worker=subprocess.Popen([sys.executable,__file__,'--fixture-worker',address],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,start_new_session=True,close_fds=True)
            result['pid']=worker.pid; save(state)
        elif method=='terminal.list':
            result={'terminals':[t for t in state['terminals'].values() if (p.get('all') or t['state']=='live') and all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
        elif method=='terminal.get': result=state['terminals'].get(p['terminal'])
        elif method=='terminal.read': result={'text':'fixture wrapper uses structured JSONL','complete':True,'how':'history'}
        elif method=='terminal.kill':
            result=state['terminals'][p['terminal']]
            if result.get('pid'):
                try: os.killpg(result['pid'],signal.SIGTERM)
                except ProcessLookupError: pass
            result.update(state='finished',pid=None,exit_code=None,reason='killed',status=None); save(state)
        else: result=None; error={'code':-32601,'message':'fixture method unavailable','data':{'kind':'not_found'}}
    print(json.dumps({'jsonrpc':'2.0','id':request['id'],'error' if error else 'result':error or result}),flush=True)
"#;

const PROVIDER_FIXTURE: &str = r#"#!/usr/bin/python3
import json,os,select,signal,subprocess,sys,time,traceback
from pathlib import Path
root=Path.cwd()
bridge=None
try:
    interactive=len(sys.argv)>1 and sys.argv[1]=='resume'
    prompt=sys.stdin.readline() if interactive else sys.stdin.read()
    with (root/'provider-invocations.jsonl').open('a') as log: log.write(json.dumps({'prompt':prompt,'pid':os.getpid(),'interactive':interactive,'argv':sys.argv[1:]})+'\n')
    overrides=[sys.argv[i+1] for i,v in enumerate(sys.argv[:-1]) if v=='-c']
    command=next(json.loads(v.split('=',1)[1]) for v in overrides if v.startswith('mcp_servers.') and '.command=' in v)
    args=next(json.loads(v.split('=',1)[1]) for v in overrides if v.startswith('mcp_servers.') and '.args=' in v)
    assert args[0:2]==['mcp','--bridge'] and '--state-dir' not in args
    bridge=subprocess.Popen([command,*args],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,bufsize=1)
    def send(value): bridge.stdin.write(json.dumps(value)+'\n'); bridge.stdin.flush()
    def reply(ident):
        deadline=time.monotonic()+15
        while time.monotonic()<deadline:
            ready,_,_=select.select([bridge.stdout],[],[],max(0,deadline-time.monotonic()))
            if not ready: break
            line=bridge.stdout.readline()
            if not line: raise RuntimeError('MCP bridge exited')
            result=json.loads(line)
            if result.get('id')==ident: return result
        raise RuntimeError('MCP bridge did not reply')
    send({'jsonrpc':'2.0','id':1,'method':'initialize','params':{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'goblins-composition-fixture','version':'1'}}})
    assert 'result' in reply(1)
    send({'jsonrpc':'2.0','method':'notifications/initialized'})
    send({'jsonrpc':'2.0','id':2,'method':'tools/list','params':{}})
    assert any(t['name']=='goblins_context_list' for t in reply(2)['result']['tools'])
    if not interactive: print(json.dumps({'type':'thread.started','thread_id':'fixture-thread'}),flush=True)
    def context(ident):
        send({'jsonrpc':'2.0','id':ident,'method':'tools/call','params':{'name':'goblins_context_list','arguments':{}}})
        result=reply(ident)['result']
        assert not result.get('isError',False),result
        return json.loads(next(c['text'] for c in result['content'] if c['type']=='text'))
    before=context(3)
    if interactive:
        assert sys.stdin.isatty() and sys.stdout.isatty() and sys.stderr.isatty()
        assert sys.argv[-1]=='fixture-thread' and '--json' not in sys.argv and '--last' not in sys.argv
        signal.signal(signal.SIGINT,lambda *_: (root/'pty-interrupted.json').write_text(json.dumps({'observed':True})))
        (root/'takeover-started.json').write_text(json.dumps({'context':before,'bridge_pid':bridge.pid,'provider_pid':os.getpid(),'prompt':prompt,'tty':True}))
    else:
        (root/'before-restart.json').write_text(json.dumps({'context':before,'bridge_pid':bridge.pid,'provider_pid':os.getpid()}))
    deadline=time.monotonic()+30
    milestone='continue-takeover' if interactive else 'continue-after-restart'
    while not (root/milestone).exists():
        if time.monotonic()>deadline: raise RuntimeError('restart fixture did not resume')
        time.sleep(.025)
    after=context(4)
    if interactive:
        (root/'takeover-finished.json').write_text(json.dumps({'context':after,'bridge_pid':bridge.pid,'provider_pid':os.getpid(),'prompt':prompt,'tty':True}))
        print('Interactive fixture finished.',flush=True)
    else:
        (root/'after-restart.json').write_text(json.dumps({'context':after,'bridge_pid':bridge.pid,'provider_pid':os.getpid()}))
        print(json.dumps({'type':'item.completed','item':{'type':'agent_message','text':'Fixture protocol completed across controller restart.'}}),flush=True)
        print(json.dumps({'type':'turn.completed','usage':{'input_tokens':1,'output_tokens':1}}),flush=True)
except Exception:
    (root/'provider-error.txt').write_text(traceback.format_exc())
    sys.exit(1)
finally:
    if bridge is not None:
        try: bridge.stdin.close(); bridge.wait(timeout=3)
        except Exception: bridge.kill(); bridge.wait(timeout=3)
"#;

fn executables() -> &'static (TempDir, PathBuf, PathBuf) {
    static BINARIES: OnceLock<(TempDir, PathBuf, PathBuf)> = OnceLock::new();
    BINARIES.get_or_init(|| {
        let root = tempfile::tempdir().unwrap();
        let hc = root.path().join("herdr-protocol-fixture");
        let provider = root.path().join("codex-protocol-fixture");
        for (path, source) in [(&hc, HERDR_FIXTURE), (&provider, PROVIDER_FIXTURE)] {
            support::write_executable(path, source, "500");
        }
        (root, hc, provider)
    })
}

struct Daemon {
    root: TempDir,
    project: PathBuf,
    child: Option<Child>,
    client: Client,
    connection: Option<ConnectionInfo>,
}

impl Daemon {
    async fn start() -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let policy = ResourcePolicy {
            host_memory_reserve_bytes: 0,
            host_memory_reserve_percent: 0,
            disk_floor_bytes: 0,
            ..ResourcePolicy::default()
        };
        fs::write(
            root.path().join("policy.json"),
            serde_json::to_vec(&policy).unwrap(),
        )
        .unwrap();
        let mut value = Self {
            root,
            project,
            child: None,
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap(),
            connection: None,
        };
        value.spawn().await;
        value
    }
    async fn spawn(&mut self) {
        let log = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.root.path().join("daemon.log"))
            .unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .arg("--state-dir")
            .arg(self.root.path().join("state"))
            .args(["serve", "--hc"])
            .arg(&executables().1)
            .arg("--policy")
            .arg(self.root.path().join("policy.json"))
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let pid = child.id();
        self.child = Some(child);
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(bytes) = fs::read(self.root.path().join("state/connection.json"))
                && let Ok(info) = serde_json::from_slice::<ConnectionInfo>(&bytes)
                && info.pid == pid
                && let Ok(reply) = self
                    .client
                    .get(format!("http://{}/v2/health", info.address))
                    .send()
                    .await
                && reply.status().is_success()
            {
                self.connection = Some(info);
                return;
            }
            if self.child.as_mut().unwrap().try_wait().unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("compiled fixture daemon failed to start: {}", self.log());
    }
    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.connection = None;
    }
    fn log(&self) -> String {
        fs::read_to_string(self.root.path().join("daemon.log")).unwrap_or_default()
    }
    fn info(&self) -> &ConnectionInfo {
        self.connection.as_ref().unwrap()
    }
    fn origin(&self) -> String {
        format!("http://{}", self.info().address)
    }
    async fn request(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.origin()))
            .header("Origin", self.origin())
            .header("X-Goblins-Token", &self.info().instance);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let reply = request.send().await.unwrap();
        let status = reply.status();
        let value: Value = reply.json().await.unwrap();
        assert!(status.is_success(), "HTTP {path} failed: {status}: {value}");
        value
    }
    async fn wait_file(&self, name: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Ok(bytes) = fs::read(self.project.join(name))
                && let Ok(value) = serde_json::from_slice(&bytes)
            {
                return value;
            }
            if let Ok(error) = fs::read_to_string(self.project.join("provider-error.txt")) {
                panic!("provider fixture: {error}");
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!(
            "missing fixture milestone {name}; wrapper: {}; daemon: {}",
            fs::read_to_string(self.root.path().join("wrapper.log")).unwrap_or_default(),
            self.log()
        );
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        // Release a surviving fixture on assertion failure; its own time budget
        // is bounded as well. These are isolated protocol-fixture processes.
        let _ = fs::write(self.project.join("continue-after-restart"), b"continue");
        let _ = fs::write(self.project.join("continue-takeover"), b"continue");
        self.stop();
    }
}

#[tokio::test]
async fn compiled_daemon_native_and_interactive_mcp_sessions_survive_restart_without_replay() {
    let mut daemon = Daemon::start().await;
    daemon
        .request(
            Method::POST,
            "/v2/projects",
            Some(json!({"id":"app","name":"Fixture project","cwd":daemon.project})),
        )
        .await;
    daemon.request(Method::POST,"/v2/projects/app/context",Some(json!({"id":"guide","title":"Fixture context","body":"A context entry available only to this registered project."}))).await;
    let mut catalog = daemon.request(Method::GET, "/v2/catalog", None).await;
    let profile = catalog["document"]["harnesses"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|profile| profile["id"] == "codex")
        .unwrap();
    profile["executable"] = json!(executables().2);
    profile["project_roots"] = json!([daemon.project]);
    let auth = catalog["document"]["auth_profiles"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|auth| auth["id"] == "codex-login")
        .unwrap();
    // This is an explicit fixture declaration, not a real account login.
    auth["readiness"] = json!("declared_ready");
    daemon
        .request(
            Method::POST,
            "/v2/catalog",
            Some(json!({"expected_revision":catalog["revision"],"document":catalog["document"]})),
        )
        .await;
    daemon.request(Method::POST,"/v2/chats",Some(json!({"id":"composition-chat","project_id":"app","selection":{"mode":"explicit","profile_id":"codex"},"resources":{"memory_bytes":16*1024*1024,"disk_bytes":1024*1024},"timeout_seconds":45}))).await;
    let message = json!({"id":"turn-1","text":"This is an isolated native-protocol fixture.\nPreserve this newline.\n"});
    daemon
        .request(
            Method::POST,
            "/v2/chats/composition-chat/turns",
            Some(message.clone()),
        )
        .await;
    let before = daemon.wait_file("before-restart.json").await;
    assert_eq!(before["context"]["entries"][0]["id"], "guide");
    let descriptor = daemon
        .root
        .path()
        .join("state/bridges/composition-chat/bridge.json");
    let old: Value = serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();
    assert!(old["capability_token"].as_str().unwrap() != daemon.info().instance);
    assert_eq!(
        fs::metadata(&descriptor).unwrap().permissions().mode() & 0o077,
        0
    );
    for (method, path) in [
        (Method::GET, "/v2/projects"),
        (Method::GET, "/v2/ui-state"),
        (Method::GET, "/v2/engine/work"),
        (Method::PUT, "/v2/ui-state"),
        (Method::POST, "/v2/engine/stop-if-quiet"),
        (Method::POST, "/v2/engine/stop-when-quiet"),
    ] {
        let wrong_authority = daemon
            .client
            .request(method.clone(), format!("{}{path}", daemon.origin()))
            .header("Origin", daemon.origin())
            .header("X-Goblins-Token", old["capability_token"].as_str().unwrap())
            .json(&json!({"key": "goblins-drafts", "value": "[]"}))
            .send()
            .await
            .unwrap();
        assert!(
            !wrong_authority.status().is_success(),
            "a scoped bridge capability must not authorize {method} {path}"
        );
    }

    daemon.stop();
    daemon.spawn().await;
    let rotated: Value = serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();
    assert!(
        rotated["capability_token"] != old["capability_token"],
        "restart must rotate the scoped capability"
    );
    assert_eq!(rotated["origin"], daemon.origin());
    let expired = daemon
        .client
        .post(format!("{}/v2/agent/tools/call", daemon.origin()))
        .header("Origin", daemon.origin())
        .bearer_auth(old["capability_token"].as_str().unwrap())
        .json(&json!({"name":"goblins_context_list","arguments":{}}))
        .send()
        .await
        .unwrap();
    assert!(
        !expired.status().is_success(),
        "previous controller capability must expire"
    );
    fs::write(daemon.project.join("continue-after-restart"), b"continue").unwrap();
    let after = daemon.wait_file("after-restart.json").await;
    assert_eq!(
        before, after,
        "the same provider and MCP bridge processes must read the same scoped context after restart"
    );

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = daemon
            .request(Method::GET, "/v2/chats/composition-chat", None)
            .await;
        if status["chat"]["turns"][0]["state"] == "completed" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "turn failed to reconcile: {status}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let duplicate = daemon
        .request(
            Method::POST,
            "/v2/chats/composition-chat/turns",
            Some(message),
        )
        .await;
    assert_eq!(duplicate["turn"]["state"], "completed");
    let events = daemon
        .request(
            Method::GET,
            "/v2/chats/composition-chat/turns/turn-1/events?after_seq=0&limit=200",
            None,
        )
        .await;
    let events = events["events"].as_array().unwrap();
    assert!(events.iter().any(|event| event["kind"] == "message"
        && event["text"] == "Fixture protocol completed across controller restart."));
    assert!(
        events
            .windows(2)
            .all(|pair| pair[0]["seq"].as_u64().unwrap() < pair[1]["seq"].as_u64().unwrap())
    );
    assert_eq!(
        fs::read_to_string(daemon.project.join("provider-invocations.jsonl"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    let runtime: Value =
        serde_json::from_slice(&fs::read(daemon.root.path().join("runtime.json")).unwrap())
            .unwrap();
    assert_eq!(runtime["runs"], 1);
    let argv = runtime["terminals"]["t1"]["argv"].as_array().unwrap();
    assert_eq!(argv[0], env!("CARGO_BIN_EXE_goblinsd"));
    assert_eq!(argv[1], "internal-harness-run");
    assert!(!argv.iter().any(|value| {
        value
            .as_str()
            .is_some_and(|value| value.contains("Preserve this newline"))
    }));

    let takeover_request = json!({"operation_id":"takeover-1"});
    let takeover = daemon
        .request(
            Method::POST,
            "/v2/chats/composition-chat/takeover",
            Some(takeover_request.clone()),
        )
        .await;
    let takeover_session = takeover["takeover"]["session_id"].clone();
    assert_eq!(
        takeover["takeover"]["provider_session_id"],
        "fixture-thread"
    );
    let interactive_before = daemon.wait_file("takeover-started.json").await;
    assert_eq!(interactive_before["prompt"], "Human takeover input\n");
    assert_eq!(interactive_before["context"]["entries"][0]["id"], "guide");
    assert_eq!(interactive_before["tty"], true);
    fs::write(daemon.project.join("send-pty-interrupt"), b"interrupt").unwrap();
    assert_eq!(
        daemon.wait_file("pty-interrupted.json").await["observed"],
        true
    );
    let blocked = daemon
        .client
        .post(format!(
            "{}/v2/chats/composition-chat/turns",
            daemon.origin()
        ))
        .header("Origin", daemon.origin())
        .header("X-Goblins-Token", &daemon.info().instance)
        .json(&json!({"id":"too-early","text":"Must not race the interactive session"}))
        .send()
        .await
        .unwrap();
    assert!(!blocked.status().is_success());
    daemon.stop();
    daemon.spawn().await;
    let duplicate = daemon
        .request(
            Method::POST,
            "/v2/chats/composition-chat/takeover",
            Some(takeover_request),
        )
        .await;
    assert_eq!(duplicate["takeover"]["session_id"], takeover_session);
    fs::write(daemon.project.join("continue-takeover"), b"continue").unwrap();
    let interactive_after = daemon.wait_file("takeover-finished.json").await;
    assert_eq!(
        interactive_before, interactive_after,
        "the same interactive provider and scoped MCP bridge must survive restart"
    );
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = daemon
            .request(Method::GET, "/v2/chats/composition-chat/takeovers", None)
            .await;
        if status["takeovers"][0]["state"] == "completed" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "interactive session failed to reconcile: {status}; {}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    daemon.request(Method::POST,"/v2/chats/composition-chat/turns",Some(json!({"id":"turn-2","text":"Continue the same conversation after human takeover."}))).await;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = daemon
            .request(Method::GET, "/v2/chats/composition-chat", None)
            .await;
        if status["chat"]["turns"][1]["state"] == "completed" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "structured continuation failed: {status}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let invocations = fs::read_to_string(daemon.project.join("provider-invocations.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        invocations.len(),
        3,
        "one initial turn, one takeover, one explicit continuation"
    );
    assert_eq!(invocations[1]["interactive"], true);
    let continuation_args = invocations[2]["argv"].as_array().unwrap();
    assert_eq!(
        &continuation_args[continuation_args.len() - 3..],
        &[json!("resume"), json!("fixture-thread"), json!("-")]
    );
    let runtime: Value =
        serde_json::from_slice(&fs::read(daemon.root.path().join("runtime.json")).unwrap())
            .unwrap();
    assert_eq!(runtime["runs"], 3);
    assert_eq!(
        runtime["terminals"]["t2"]["argv"][1],
        "internal-harness-interactive"
    );
}

#[tokio::test]
async fn the_compiled_daemon_stops_when_quiet_and_its_next_start_keeps_home_state() {
    let mut daemon = Daemon::start().await;
    daemon
        .client
        .put(format!("{}/v2/ui-state", daemon.origin()))
        .header("Origin", daemon.origin())
        .header("X-Goblins-Token", &daemon.info().instance)
        .json(&json!({"key": "goblins-drafts", "value": "[[\"ceo\",\"kept\"]]", "writer":"home", "sequence":1, "base":""}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    let stopped = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .arg("--state-dir")
        .arg(daemon.root.path().join("state"))
        .args(["stop", "--if-quiet"])
        .output()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let exited = loop {
        if let Some(status) = daemon.child.as_mut().unwrap().try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < deadline, "{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    daemon.child = None;
    daemon.connection = None;
    daemon.spawn().await;
    let kept = daemon.request(Method::GET, "/v2/ui-state", None).await;

    assert!(
        stopped.status.success(),
        "{}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&stopped.stdout).unwrap(),
        json!({"stopped": true})
    );
    assert!(exited.success(), "{}", daemon.log());
    assert_eq!(
        kept,
        json!({"entries": {"goblins-drafts": "[[\"ceo\",\"kept\"]]"},"revisions":{"goblins-drafts":"home:1"}})
    );
}

#[tokio::test]
async fn desktop_shutdown_finishes_an_in_flight_write_and_bounds_a_stalled_one() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::time::timeout;

    let mut daemon = Daemon::start().await;
    let address = daemon.info().address;
    let body = json!({"key":"draft.ceo","value":"last","writer":"home","sequence":1,"base":""})
        .to_string();
    let request = format!(
        "PUT /v2/ui-state HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nX-Goblins-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n",
        daemon.info().instance,
        body.len()
    );
    let mut writing = TcpStream::connect(address).await.unwrap();
    let mut stalled = TcpStream::connect(address).await.unwrap();
    for stream in [&mut writing, &mut stalled] {
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut head = [0; 25];
        timeout(Duration::from_secs(5), stream.read_exact(&mut head))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&head, b"HTTP/1.1 100 Continue\r\n\r\n");
    }

    let stopped = daemon
        .request(Method::POST, "/v2/engine/stop-if-quiet", None)
        .await;
    writing.write_all(body.as_bytes()).await.unwrap();
    let mut reply = String::new();
    timeout(Duration::from_secs(5), writing.read_to_string(&mut reply))
        .await
        .unwrap()
        .unwrap();
    let mut unfinished = Vec::new();
    timeout(
        Duration::from_secs(13),
        stalled.read_to_end(&mut unfinished),
    )
    .await
    .expect("the engine must drop stalled requests at the shutdown deadline")
    .unwrap();

    assert!(stopped["stopping"].is_string());
    assert!(reply.starts_with("HTTP/1.1 204"));
    assert!(unfinished.is_empty());
    assert!(TcpStream::connect(address).await.is_err());
    let mut child = daemon.child.take().unwrap();
    let exited = timeout(
        Duration::from_secs(5),
        tokio::task::spawn_blocking(move || child.wait()),
    )
    .await
    .unwrap()
    .unwrap()
    .unwrap();
    assert!(!exited.success());
    assert!(daemon.log().contains("incomplete stop"), "{}", daemon.log());
    daemon.connection = None;
    daemon.spawn().await;
    let kept = daemon.request(Method::GET, "/v2/ui-state", None).await;
    assert_eq!(kept["entries"]["draft.ceo"], "last");
}

#[tokio::test]
async fn confirmed_uninstall_waits_for_shutdown_and_uses_only_the_current_profile() {
    for remove_data in [false, true] {
        let mut daemon = Daemon::start().await;
        let root = daemon.root.path().canonicalize().unwrap();
        let state = root.join("state");
        let other = root.join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("state.sqlite3"), b"kept").unwrap();
        let backup = root.join("external");
        let plan = daemon
            .request(
                Method::GET,
                &format!("/v2/storage/uninstall-plan?remove_data={remove_data}"),
                None,
            )
            .await;
        let receipt = daemon
            .request(
                Method::POST,
                "/v2/storage/uninstall",
                Some(json!({"path":backup,"remove_data":remove_data,"confirmation":plan["confirmation"]})),
            )
            .await;
        let status = daemon.child.as_mut().unwrap().wait().unwrap();
        daemon.child = None;
        assert!(status.success(), "{}", daemon.log());
        let result = root.join("external.uninstall.txt");
        assert_eq!(
            receipt,
            json!({"backup":backup,"remove_data":remove_data,"receipt":result})
        );
        let text = fs::read_to_string(result).unwrap();
        assert!(text.contains("Uninstall complete"));
        assert!(text.contains("Keep the first backup"));
        goblins_core::backup::verify(&backup).unwrap();
        assert_eq!(state.join("state.sqlite3").exists(), !remove_data);
        assert_eq!(fs::read(other.join("state.sqlite3")).unwrap(), b"kept");
        assert!(!state.join("connection.json").exists());
        goblins_core::backup::restore(&backup, &state).unwrap();
        let original = daemon.info().instance.clone();
        daemon.spawn().await;
        assert!(daemon.info().instance != original);
    }
}

#[tokio::test]
async fn uninstall_records_a_failed_copy_after_acceptance_and_keeps_the_original() {
    let mut daemon = Daemon::start().await;
    let root = daemon.root.path().canonicalize().unwrap();
    let database = root.join("state/state.sqlite3");
    rusqlite::Connection::open(&database).unwrap().execute_batch(
        "INSERT INTO archive_index_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts)
         VALUES('task','quest-old','one',0,'2025-01',1,'digest','archived',0,0)"
    ).unwrap();
    let backup = root.join("external");
    let plan = daemon
        .request(
            Method::GET,
            "/v2/storage/uninstall-plan?remove_data=true",
            None,
        )
        .await;
    let accepted = daemon
        .request(
            Method::POST,
            "/v2/storage/uninstall",
            Some(json!({"path":backup,"remove_data":true,"confirmation":plan["confirmation"]})),
        )
        .await;
    let status = daemon.child.as_mut().unwrap().wait().unwrap();
    daemon.child = None;
    assert!(!status.success());
    let result = fs::read_to_string(accepted["receipt"].as_str().unwrap()).unwrap();
    assert!(result.contains("Uninstall failed"), "{result}");
    assert!(result.contains("2025-01"), "{result}");
    assert!(database.exists());
    assert!(!backup.exists());
}
