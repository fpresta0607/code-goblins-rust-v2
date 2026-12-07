#![cfg(unix)]
use std::process::Command;

#[test]
fn probe_negotiates_v1_without_opening_a_session_or_prompting() {
    let agent = r#"import json,sys
q=json.loads(sys.stdin.readline())
assert q['method']=='initialize' and q['params']['protocolVersion']==1
print(json.dumps({'jsonrpc':'2.0','id':q['id'],'result':{'protocolVersion':1,'agentCapabilities':{'loadSession':True}}}),flush=True)
"#;
    let result = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .args(["acp-probe", "--", "/usr/bin/python3", "-c", agent])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let response: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(response["protocolVersion"], 1);
    assert_eq!(response["agentCapabilities"]["loadSession"], true);
}
