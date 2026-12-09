#![cfg(unix)]
use std::process::Command;

#[test]
fn qualification_prompts_streams_and_cancels_permission() {
    let temp = tempfile::tempdir().unwrap();
    let prompt = temp.path().join("prompt.txt");
    std::fs::write(&prompt, "qualification fixture").unwrap();
    let agent = r#"import json,sys
read=lambda: json.loads(sys.stdin.readline())
send=lambda obj: print(json.dumps(dict(jsonrpc='2.0',**obj)),flush=True)
def reply(q,result): send({'id':q['id'],'result':result})
q=read(); assert q['method']=='initialize'; reply(q,{'protocolVersion':1})
q=read(); assert q['method']=='session/new'; reply(q,{'sessionId':'fixture'})
q=read(); assert q['method']=='session/prompt' and q['params']['sessionId']=='fixture'
assert q['params']['prompt'][0]['text']=='qualification fixture'
send({'method':'session/update','params':{'sessionId':'fixture','update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':'hello fixture'}}}})
send({'id':901,'method':'session/request_permission','params':{'sessionId':'fixture','toolCall':{'toolCallId':'tool','title':'fixture action'},'options':[{'optionId':'yes','name':'Allow','kind':'allow_once'}]}})
a=read(); assert a['id']==901 and a['result']['outcome']['outcome']=='cancelled',a
reply(q,{'stopReason':'end_turn'})
"#;
    let result = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .args(["acp-qualify", "--cwd"])
        .arg(temp.path())
        .arg("--prompt-file")
        .arg(&prompt)
        .args([
            "--allow-provider-call",
            "--",
            "/usr/bin/python3",
            "-c",
            agent,
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["stop_reason"], "end_turn");
    assert_eq!(report["events"]["assistant_text"], "hello fixture");
    assert_eq!(report["events"]["denied_permissions"], 1);
}

#[test]
fn qualification_requires_explicit_provider_call_authorization() {
    let temp = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .args(["acp-qualify", "--cwd"])
        .arg(temp.path())
        .args(["--prompt-file", "unused", "--", "/nonexistent"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--allow-provider-call"));
}

const PICTURE_AGENT: &str = r#"import json,subprocess,sys
read=lambda: json.loads(sys.stdin.readline())
send=lambda obj: print(json.dumps(dict(jsonrpc='2.0',**obj)),flush=True)
def reply(q,result): send({'id':q['id'],'result':result})
mode=sys.argv[1]
q=read(); assert q['method']=='initialize'; reply(q,{'protocolVersion':1})
q=read(); assert q['method']=='session/new'; server=q['params']['mcpServers'][0]; reply(q,{'sessionId':'fixture'})
q=read(); assert q['method']=='session/prompt'
assert server['args'][1] not in json.dumps(q['params'])
tool=subprocess.Popen([server['command'],*server['args']],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True)
def ask(ident,method,params):
    tool.stdin.write(json.dumps({'jsonrpc':'2.0','id':ident,'method':method,'params':params})+'\n'); tool.stdin.flush()
    while True:
        answer=json.loads(tool.stdout.readline())
        if answer.get('id')==ident: return answer
ask(1,'initialize',{'protocolVersion':'2025-03-26','capabilities':{},'clientInfo':{'name':'fixture','version':'1'}})
tool.stdin.write(json.dumps({'jsonrpc':'2.0','method':'notifications/initialized'})+'\n'); tool.stdin.flush()
send({'id':901,'method':'session/request_permission','params':{'sessionId':'fixture','toolCall':{'toolCallId':'other','title':'Run a shell command'},'options':[{'optionId':'yes','name':'Allow','kind':'allow_once'}]}})
a=read(); assert a['id']==901 and a['result']['outcome']['outcome']=='cancelled',a
send({'id':902,'method':'session/request_permission','params':{'sessionId':'fixture','toolCall':{'toolCallId':'tool','title':'mcp__goblins-qualification__show_picture'},'options':[{'optionId':'no','name':'Reject','kind':'reject_once'},{'optionId':'yes','name':'Allow','kind':'allow_once'}]}})
a=read(); assert a['id']==902 and a['result']['outcome']['optionId']=='yes',a
shown=ask(2,'tools/call',{'name':'show_picture','arguments':{}})['result']['content'][0]
assert shown['type']=='image' and shown['mimeType']=='image/png' and len(shown['data'])>100,shown
words=server['args'][1] if mode=='seeing' else 'unseen'
send({'method':'session/update','params':{'sessionId':'fixture','update':{'sessionUpdate':'agent_message_chunk','content':{'type':'text','text':words}}}})
tool.stdin.close(); tool.wait()
reply(q,{'stopReason':'end_turn'})
"#;

#[test]
fn a_qualification_records_whether_an_agent_reads_a_tool_picture() {
    for (mode, passes) in [("seeing", true), ("blind", false)] {
        let temp = tempfile::tempdir().unwrap();

        let result = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .args(["acp-qualify-pictures", "--cwd"])
            .arg(temp.path())
            .args([
                "--allow-provider-call",
                "--",
                "/usr/bin/python3",
                "-c",
                PICTURE_AGENT,
                mode,
            ])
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
            report["events"]["denied_permissions"], 1,
            "{mode}: {report}"
        );
    }
}
