#![cfg(unix)]

use goblins_core::{
    herdr::{Herdr, TerminalIdentity},
    terminal::{self, TerminalInput, TerminalNotice, TerminalOutput},
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, sync::OnceLock, time::Duration};

const PEER: &str = r#"#!/usr/bin/python3
import json,os,struct,sys,time
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']); cfg=json.loads((root/'config.json').read_text())
def log(value):
 with (root/'calls.jsonl').open('a') as f: f.write(json.dumps(value)+'\n')
def exact(n):
 data=b''
 while len(data)<n:
  chunk=sys.stdin.buffer.read(n-len(data))
  if not chunk: return None
  data+=chunk
 return data
def readframe():
 h=exact(9)
 if h is None: return None
 ch,kind,size=struct.unpack('<IBI',h); payload=exact(size)
 return ch,kind,payload
def frame(ch,kind,payload): return struct.pack('<IBI',ch,kind,len(payload))+payload
def emit(data,split=0):
 if split:
  sys.stdout.buffer.write(data[:split]);sys.stdout.buffer.flush();time.sleep(.12);sys.stdout.buffer.write(data[split:]);sys.stdout.buffer.flush()
 else: sys.stdout.buffer.write(data);sys.stdout.buffer.flush()
hello=json.loads(sys.stdin.buffer.readline());log(hello)
features=cfg.get('features',['size_control','automatic_input'])
result={'generation':1,'version':'0.1.23','core':{'id':cfg.get('core','core-1')},'framed':True,'methods':['hello','terminal.attach'],'features':features}
reply={'jsonrpc':'2.0','id':1,'result':result}
if cfg.get('hello_error'):reply['error']={'code':-32000,'message':'refused'}
emit((json.dumps(reply)+'\n').encode(),cfg.get('split_hello',0))
request=readframe()
if request is None:sys.exit(0)
log(json.loads(request[2]))
result={'channel':7,'terminal':{'address':cfg.get('address','t3'),'cols':90,'rows':30},'size_control':cfg.get('size_control','size_control' in features),'automatic_input':cfg.get('automatic_input','automatic_input' in features),'resize_notifications':cfg.get('resize_notifications',False)}
emit(frame(0,0,json.dumps({'jsonrpc':'2.0','id':2,'result':result}).encode()))
if cfg.get('oversized'):emit(struct.pack('<IBI',7,0,16*1024*1024+1));time.sleep(20);sys.exit(0)
if cfg.get('truncated'):emit(b'\x07\x00\x00');sys.exit(0)
for f in cfg.get('frames',[]):
 payload=f.get('text','').encode() if 'text' in f else bytes(f.get('bytes',[]))
 emit(frame(f.get('channel',7),f['kind'],payload),f.get('split',0))
if cfg.get('ignore_input'):time.sleep(20);sys.exit(0)
while True:
 req=readframe()
 if req is None:break
 ch,kind,payload=req;log({'channel':ch,'kind':kind,'bytes':list(payload)})
 if kind==2:emit(frame(7,2,b''));break
"#;

fn executable() -> PathBuf {
    static DIRECTORY: OnceLock<tempfile::TempDir> = OnceLock::new();
    DIRECTORY
        .get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("hc-framed");
            fs::write(&path, PEER).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
            dir
        })
        .path()
        .join("hc-framed")
}
struct Fixture {
    root: tempfile::TempDir,
    herdr: Herdr,
}
impl Fixture {
    fn new(config: Value) -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("config.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
        let herdr = Herdr::new(executable(), "framed-test")
            .unwrap()
            .with_state_home(root.path())
            .unwrap();
        Self { root, herdr }
    }
    fn identity(&self) -> TerminalIdentity {
        TerminalIdentity {
            core_id: "core-1".into(),
            address: "t3".into(),
        }
    }
    fn calls(&self) -> Vec<Value> {
        fs::read_to_string(self.root.path().join("calls.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}
async fn close(reader: &mut terminal::TerminalReader, writer: &terminal::TerminalWriter) {
    writer.send(TerminalInput::Close).await.unwrap();
    loop {
        match reader.next().await.unwrap() {
            Some(TerminalOutput::Notice(TerminalNotice::Closed { .. })) | None => break,
            _ => {}
        }
    }
}

#[tokio::test]
async fn cancellation_preserves_partial_frame_and_credits_only_consumed_bytes() {
    let f = Fixture::new(json!({"split_hello":3,"frames":[{"kind":0,"text":"hello","split":4}]}));
    let (mut reader, writer) = terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(25), reader.next())
            .await
            .is_err()
    );
    writer
        .send(TerminalInput::Input {
            data: "typed".into(),
        })
        .await
        .unwrap();
    assert!(
        matches!(reader.next().await.unwrap(),Some(TerminalOutput::Data(bytes)) if bytes==b"hello")
    );
    assert!(
        writer
            .send(TerminalInput::Credit { bytes: 6 })
            .await
            .is_err()
    );
    writer
        .send(TerminalInput::Credit { bytes: 5 })
        .await
        .unwrap();
    assert!(
        writer
            .send(TerminalInput::Credit { bytes: 1 })
            .await
            .is_err()
    );
    close(&mut reader, &writer).await;
    let calls = f.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|v| v.get("kind") == Some(&json!(1)))
            .count(),
        1
    );
    assert_eq!(
        calls
            .iter()
            .find(|v| v.get("kind") == Some(&json!(0)))
            .unwrap()["bytes"],
        json!([116, 121, 112, 101, 100])
    );
    assert!(!calls.iter().any(|v| v["method"] == "terminal.kill"));
}

#[tokio::test]
async fn ordered_sizes_precede_paint_and_require_attach_confirmation() {
    let f = Fixture::new(
        json!({"frames":[{"kind":7,"bytes":[100,0,40,0,1]},{"kind":0,"text":"paint"}]}),
    );
    let (mut reader, writer) = terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
        .await
        .unwrap();
    assert!(matches!(
        reader.next().await.unwrap(),
        Some(TerminalOutput::Notice(TerminalNotice::Size {
            cols: 100,
            rows: 40,
            leader: true
        }))
    ));
    assert!(
        matches!(reader.next().await.unwrap(),Some(TerminalOutput::Data(bytes)) if bytes==b"paint")
    );
    writer
        .send(TerminalInput::Credit { bytes: 5 })
        .await
        .unwrap();
    close(&mut reader, &writer).await;
    let f =
        Fixture::new(json!({"size_control":false,"frames":[{"kind":7,"bytes":[100,0,40,0,1]}]}));
    let (mut reader, _) = terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
        .await
        .unwrap();
    assert!(matches!(
        reader.next().await.unwrap(),
        Some(TerminalOutput::Notice(TerminalNotice::Size {
            cols: 90,
            rows: 30,
            ..
        }))
    ));
    assert!(reader.next().await.is_err());
}

#[tokio::test]
async fn automatic_input_uses_both_negotiation_results() {
    for (advertised, confirmed, expected) in [(true, true, 6), (true, false, 0), (false, true, 0)] {
        let f = Fixture::new(
            json!({"features":if advertised {vec!["size_control","automatic_input"]}else{vec!["size_control"]},"automatic_input":confirmed}),
        );
        let (mut reader, writer) = terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
            .await
            .unwrap();
        writer
            .send(TerminalInput::AutomaticInput {
                data: "reply".into(),
            })
            .await
            .unwrap();
        close(&mut reader, &writer).await;
        let calls = f.calls();
        assert_eq!(
            calls.iter().find(|v| v.get("kind").is_some()).unwrap()["kind"],
            expected
        );
    }
}

#[tokio::test]
async fn observers_cannot_type_resize_or_claim_focus_but_can_credit_and_detach() {
    let f = Fixture::new(
        json!({"features":["resize_notifications"],"resize_notifications":true,"frames":[{"kind":3,"bytes":[90,0,30,0]},{"kind":0,"text":"seen"}]}),
    );
    let (mut reader, writer) = terminal::attach(&f.herdr, &f.identity(), 80, 24, true)
        .await
        .unwrap();
    for message in [
        TerminalInput::Input { data: "x".into() },
        TerminalInput::AutomaticInput { data: "x".into() },
        TerminalInput::Resize { cols: 70, rows: 20 },
        TerminalInput::Focus { focused: true },
    ] {
        assert!(writer.send(message).await.is_err());
    }
    assert!(matches!(
        reader.next().await.unwrap(),
        Some(TerminalOutput::Notice(TerminalNotice::Size {
            cols: 90,
            rows: 30,
            ..
        }))
    ));
    assert!(
        matches!(reader.next().await.unwrap(),Some(TerminalOutput::Data(bytes)) if bytes==b"seen")
    );
    writer
        .send(TerminalInput::Credit { bytes: 4 })
        .await
        .unwrap();
    close(&mut reader, &writer).await;
    assert!(
        f.calls()
            .iter()
            .filter_map(|v| v.get("kind"))
            .all(|kind| kind == 1 || kind == 2)
    );
}

#[tokio::test]
async fn core_identity_and_malformed_handshakes_refuse_before_attach() {
    for cfg in [json!({"core":"replaced-core"}), json!({"hello_error":true})] {
        let f = Fixture::new(cfg);
        assert!(
            terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
                .await
                .is_err()
        );
        assert_eq!(f.calls().len(), 1);
    }
    let f = Fixture::new(json!({"address":"t9"}));
    assert!(
        terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn oversized_truncated_and_wrong_channel_frames_fail_closed() {
    for cfg in [
        json!({"oversized":true}),
        json!({"truncated":true}),
        json!({"frames":[{"channel":8,"kind":0,"text":"wrong"}]}),
    ] {
        let f = Fixture::new(cfg);
        let (mut reader, writer) = terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
            .await
            .unwrap();
        assert!(reader.next().await.is_err());
        assert!(
            writer
                .send(TerminalInput::Input {
                    data: "must not send".into()
                })
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn cancelled_partial_write_poisons_connection_instead_of_replaying() {
    let f = Fixture::new(json!({"ignore_input":true}));
    let (mut reader, writer) = terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(
            Duration::from_millis(40),
            writer.send(TerminalInput::Input {
                data: "x".repeat(64 * 1024)
            })
        )
        .await
        .is_err()
    );
    assert!(
        writer
            .send(TerminalInput::Input {
                data: "do not replay".into()
            })
            .await
            .is_err()
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), reader.next())
            .await
            .unwrap()
            .is_err()
    );
}

#[tokio::test]
async fn empty_close_marks_viewer_closed_without_terminal_kill() {
    let f = Fixture::new(json!({}));
    let (mut reader, writer) = terminal::attach(&f.herdr, &f.identity(), 80, 24, false)
        .await
        .unwrap();
    close(&mut reader, &writer).await;
    assert!(reader.next().await.unwrap().is_none());
    assert!(
        writer
            .send(TerminalInput::Input {
                data: "closed".into()
            })
            .await
            .is_err()
    );
    assert!(!f.calls().iter().any(|v| v["method"] == "terminal.kill"));
}
