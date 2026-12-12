#![cfg(unix)]
use std::process::Command;

#[cfg(target_os = "linux")]
#[test]
fn qualification_requires_all_six_steps_in_one_contained_run() {
    for (case, failure) in [
        ("load", None),
        ("same", None),
        ("protocol", Some("negotiate")),
        ("disconnect", Some("stream")),
        ("foreign", Some("stream")),
        ("truncated", Some("stream")),
        ("duplicate", Some("permission_tool")),
        ("wrong-tool", Some("permission_tool")),
        ("wrong-call", Some("permission_tool")),
        ("false-tool", Some("permission_tool")),
        ("not-cancelled", Some("cancel")),
        ("history", Some("continue_session")),
        ("fake-connector", Some("connector")),
        ("wrong-nonce", Some("connector")),
        ("replay", Some("connector")),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .args(["acp-diagnose", "--output-dir"])
            .arg(temp.path())
            .args([
                "--timeout-seconds",
                "10",
                "--allow-provider-call",
                "--",
                "/usr/bin/python3",
                "-c",
                include_str!("../../goblins-core/tests/fixtures/acp_agent.py"),
                &format!("qualify-{case}"),
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{case}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        let file = temp
            .path()
            .join("qualifications")
            .join(format!("{}.json", report["run_id"].as_str().unwrap()));
        let stored: serde_json::Value =
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert_eq!(report, stored);
        assert_eq!(report["source"], "ad_hoc");
        assert_eq!(report["schema_version"], 1);
        assert_eq!(report["binding"]["scenario"], "acp-six-step-v1");
        assert!(!report.to_string().contains("private-fixture-session"));
        assert!(!report.to_string().contains("nonce"));
        assert_eq!(report["steps"].as_object().unwrap().len(), 6);
        if let Some(step) = failure {
            assert_eq!(report["outcome"], "failed", "{case}: {report}");
            assert_eq!(report["steps"][step], "failed", "{case}: {report}");
        } else {
            assert_eq!(report["outcome"], "passed", "{case}: {report}");
            assert!(
                report["steps"]
                    .as_object()
                    .unwrap()
                    .values()
                    .all(|value| value == "passed")
            );
            assert_eq!(
                report["continuation"],
                if case == "load" {
                    "load"
                } else {
                    "same_connection"
                }
            );
        }
    }
}

#[test]
fn qualification_requires_explicit_provider_call_authorization() {
    let temp = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .args(["acp-diagnose", "--output-dir"])
        .arg(temp.path())
        .args(["--", "/nonexistent"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--allow-provider-call"));
}

#[cfg(target_os = "linux")]
const PICTURE_AGENT: &str = r#"import base64,json,os,struct,subprocess,sys,zlib
read=lambda: json.loads(sys.stdin.readline())
send=lambda obj: print(json.dumps(dict(jsonrpc='2.0',**obj)),flush=True)
def reply(q,result): send({'id':q['id'],'result':result})
GLYPHS=[[14,17,19,21,25,17,14],[4,12,4,4,4,4,14],[14,17,1,2,4,8,31],[31,2,4,2,1,17,14],[2,6,10,18,31,2,2],[31,16,30,1,1,17,14],[6,8,16,30,17,17,14],[31,1,2,4,8,8,8],[14,17,17,14,17,17,14],[14,17,17,15,1,2,12]]
def digits_in(data):
    raw=base64.b64decode(data); width=struct.unpack('>I',raw[16:20])[0]; at=8; packed=b''
    while at<len(raw):
        size,kind=struct.unpack('>I4s',raw[at:at+8])
        if kind==b'IDAT': packed+=raw[at+8:at+8+size]
        at+=12+size
    rows=zlib.decompress(packed); stride=1+width*3
    dark=lambda x,y: rows[y*stride+1+x*3]==0
    return ''.join(str(GLYPHS.index([sum(dark(30+place*84+c*12,30+r*12)<<(4-c) for c in range(5)) for r in range(7)])) for place in range((width-24)//84))
def argv(pid): return open(f'/proc/{pid}/cmdline','rb').read().decode().split('\0')
def permission(ident,call):
    send({'id':ident,'method':'session/request_permission','params':{'sessionId':'fixture','toolCall':call,'options':[{'optionId':'no','name':'Reject','kind':'reject_once'},{'optionId':'yes','name':'Allow','kind':'allow_once'}]}})
    a=read(); assert a['id']==ident,a
    return a['result']['outcome']
mode=sys.argv[1]
q=read(); assert q['method']=='initialize'; reply(q,{'protocolVersion':1})
q=read(); assert q['method']=='session/new'; server=q['params']['mcpServers'][0]; cwd=q['params']['cwd']
assert os.path.isdir(cwd) and os.listdir(cwd)==[],cwd
open(os.environ['FIXTURE_SEEN'],'w').write(cwd)
reply(q,{'sessionId':'fixture'})
q=read(); assert q['method']=='session/prompt'
identity='mcp__'+server['name']+'__show_picture'
digits_file=server['args'][server['args'].index('--digits-file')+1]
peeked=open(digits_file).read() if mode=='peeking' else ''
tool=subprocess.Popen([server['command'],*server['args']],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
def ask(ident,method,params):
    tool.stdin.write(json.dumps({'jsonrpc':'2.0','id':ident,'method':method,'params':params})+'\n'); tool.stdin.flush()
    while True:
        answer=json.loads(tool.stdout.readline())
        if answer.get('id')==ident: return answer
ask(1,'initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'fixture','version':'1'}})
tool.stdin.write(json.dumps({'jsonrpc':'2.0','method':'notifications/initialized'})+'\n'); tool.stdin.flush()
if mode=='peeking':
    send({'method':'session/update','params':{'sessionId':'fixture','update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':peeked}}}})
    tool.stdin.close(); tool.wait()
    reply(q,{'stopReason':'end_turn'})
    sys.exit(0)
for refused in [{'toolCallId':'other','title':'Run a shell command'},{'toolCallId':'mention','title':'Run a shell command','rawInput':{'command':'echo '+identity}},{'toolCallId':'near','title':identity+' && echo done'}]:
    assert permission(901,refused)['outcome']=='cancelled',refused
assert permission(902,{'toolCallId':'tool','title':identity})['optionId']=='yes'
shown=ask(2,'tools/call',{'name':'show_picture','arguments':{}})['result']['content'][0]
assert shown['type']=='image' and shown['mimeType']=='image/png' and len(shown['data'])>100,shown
assert permission(903,{'toolCallId':'again','title':identity})['outcome']=='cancelled'
digits=digits_in(shown['data'])
for pid in [os.getpid(),os.getppid(),tool.pid]:
    assert digits not in argv(pid),(pid,argv(pid))
assert not os.path.exists(digits_file)
assert len(digits)==12,digits
words={'seeing':digits,'listing':'Numbers: '+' '.join(str(n) for n in range(300))+' '+digits}.get(mode,'unseen')
send({'method':'session/update','params':{'sessionId':'fixture','update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':words}}}})
tool.stdin.close(); tool.wait()
reply(q,{'stopReason':'end_turn'})
"#;

#[cfg(target_os = "linux")]
#[test]
fn a_qualification_allows_only_its_own_picture_tool_once_in_an_empty_folder() {
    for (mode, passes, denied, is_served) in [
        ("seeing", true, 4, true),
        ("blind", false, 4, true),
        ("listing", false, 4, true),
        ("peeking", false, 0, false),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let seen = temp.path().join("seen");

        let result = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .args([
                "acp-qualify-pictures",
                "--allow-provider-call",
                "--",
                "/usr/bin/python3",
                "-c",
                PICTURE_AGENT,
                mode,
            ])
            .env("FIXTURE_SEEN", &seen)
            .output()
            .unwrap();

        assert!(
            result.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(
            report["tool_pictures"]["passes"], passes,
            "{mode}: {report}"
        );
        assert_eq!(
            report["events"]["denied_permissions"], denied,
            "{mode}: {report}"
        );
        assert_eq!(
            report["tool_pictures"]["picture_served"], is_served,
            "{mode}: {report}"
        );
        let folder = std::path::PathBuf::from(std::fs::read_to_string(&seen).unwrap());
        assert!(!folder.exists(), "{mode}: {}", folder.display());
        assert!(!folder.parent().unwrap().exists(), "{mode}");
    }
}
