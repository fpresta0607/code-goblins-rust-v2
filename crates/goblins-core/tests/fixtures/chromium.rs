use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, OnceLock},
};

use goblins_core::{
    agents::{Fetch, FetchFuture},
    browser::ChromiumRelease,
};

const ARCHIVE: &str = r#"
import hashlib, pathlib, shutil, sys, sysconfig, zipfile

root = pathlib.Path(sys.argv[1])
tree = root / 'tree'
program = tree / 'chrome-headless-shell-linux64' / 'chrome-headless-shell'
program.parent.mkdir(parents=True)
program.write_bytes(sys.stdin.buffer.read())
program.chmod(0o755)
shutil.copy2('/usr/bin/dash', tree / 'dash')
if program.read_bytes().startswith(b'#!/chromium/python3'):
    shutil.copy2(sys.executable, tree / 'python3')
    library = pathlib.Path(sysconfig.get_path('stdlib'))
    shutil.copytree(library, tree / 'lib' / library.name,
                    ignore=shutil.ignore_patterns('__pycache__', 'dist-packages', 'site-packages', 'test'))

archive = root / 'fixture.zip'
digest = hashlib.sha256()
with zipfile.ZipFile(archive, 'w', zipfile.ZIP_DEFLATED) as package:
    def visit(folder):
        for path in sorted(folder.iterdir()):
            name = path.relative_to(tree).as_posix()
            if path.is_dir():
                digest.update(f'folder\0{name}\0'.encode())
                package.write(path, name)
                visit(path)
            else:
                bits = path.stat().st_mode & 0o111
                digest.update(f'file\0{name}\0{0o111 if bits else 0:o}\0{hashlib.sha256(path.read_bytes()).hexdigest()}\0'.encode())
                package.write(path, name)
    visit(tree)
    if sys.argv[2]:
        entry = zipfile.ZipInfo(sys.argv[2])
        entry.create_system = 3
        entry.external_attr = 0o100644 << 16
        package.writestr(entry, b'outside')
print(hashlib.sha256(archive.read_bytes()).hexdigest())
print(digest.hexdigest())
"#;

const STAND_IN: &str = r#"#!/chromium/python3 -S
import base64, json, os, sys
from pathlib import Path
profile = Path(os.environ['HOME'])
log = profile / 'calls.jsonl'
(profile / 'arguments.json').write_text(json.dumps(sys.argv[1:]))
incoming = os.fdopen(3, 'rb', buffering=0)
outgoing = os.fdopen(4, 'wb', buffering=0)
picture = bytes([0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08]) + (400).to_bytes(2, 'big') + (640).to_bytes(2, 'big') + bytes([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9])
frame = base64.b64encode(picture).decode()
history = {}
fetching = set()
paused = {}
count = 0
def send(message):
    outgoing.write(json.dumps(message).encode() + b'\0')
def event(session, method, params):
    send({'method': method, 'params': params, 'sessionId': session})
def arrive(session, url):
    history.setdefault(session, []).append(url)
    if url.endswith('/live'):
        event(session, 'Network.webSocketCreated', {'requestId': 'w1', 'url': 'ws' + url[4:]})
    event(session, 'Page.frameNavigated', {'frame': {'id': 'f', 'url': url}})
    event(session, 'Page.loadEventFired', {})
    if url.endswith('/wander'):
        request(session, 'http://127.0.0.1:9/')
    if url.endswith('/flood'):
        moved = url[:-len('flood')] + 'moved'
        history[session].append(moved)
        event(session, 'Page.frameNavigated', {'frame': {'id': 'f', 'url': moved}})
        for _ in range(2000):
            event(session, 'Network.dataReceived', {})
def request(session, url):
    if session not in fetching:
        arrive(session, url)
        return
    paused['r%d' % count] = (session, url)
    event(session, 'Fetch.requestPaused', {'requestId': 'r%d' % count, 'request': {'url': url}, 'resourceType': 'Document', 'frameId': 'f'})
def read():
    data = b''
    while True:
        byte = incoming.read(1)
        if not byte:
            sys.exit(0)
        if byte == b'\0':
            return json.loads(data)
        data += byte
while True:
    call = read()
    method, params, session = call['method'], call.get('params', {}), call.get('sessionId')
    with log.open('a') as calls:
        calls.write(json.dumps({'method': method, 'params': params, 'session': session}) + '\n')
    count += 1
    result = {}
    if method == 'Browser.getVersion':
        result = {'product': 'Stand-in/1'}
    elif method == 'Target.createBrowserContext':
        result = {'browserContextId': 'c%d' % count}
    elif method == 'Target.createTarget':
        result = {'targetId': 'T%d' % count}
    elif method == 'Target.attachToTarget':
        result = {'sessionId': 'S' + params['targetId'][1:]}
    elif method == 'Page.navigate':
        request(session, params['url'])
        result = {'frameId': 'f'}
    elif method == 'Fetch.enable':
        fetching.add(session)
    elif method == 'Fetch.continueRequest':
        arrive(*paused.pop(params['requestId']))
    elif method == 'Fetch.failRequest':
        paused.pop(params['requestId'])
    elif method == 'Page.getNavigationHistory':
        entries = history.get(session, [])
        result = {'currentIndex': len(entries) - 1, 'entries': [{'id': i, 'url': u} for i, u in enumerate(entries)]}
    elif method == 'Page.startScreencast' and params.get('everyNthFrame', 1) == 1:
        event(session, 'Page.screencastFrame', {'data': frame, 'sessionId': 1, 'metadata': {}})
    elif method == 'Page.captureScreenshot':
        result = {'data': frame}
    elif method == 'Runtime.evaluate':
        result = {'result': {'type': 'string', 'value': 'Maple Lane'}}
    send({'id': call['id'], 'result': result})
"#;

pub struct FixtureArchive {
    directory: tempfile::TempDir,
    pub release: ChromiumRelease,
}

impl FixtureArchive {
    pub fn stand_in() -> Arc<Self> {
        static ARCHIVE: OnceLock<Arc<FixtureArchive>> = OnceLock::new();
        ARCHIVE.get_or_init(|| Self::new(STAND_IN, "")).clone()
    }

    pub fn new(program: &str, extra: &str) -> Arc<Self> {
        let directory = tempfile::tempdir().unwrap();
        let mut python = Command::new("/usr/bin/python3")
            .arg("-c")
            .arg(ARCHIVE)
            .arg(directory.path())
            .arg(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        python
            .stdin
            .take()
            .unwrap()
            .write_all(program.as_bytes())
            .unwrap();
        let generated = python.wait_with_output().unwrap();
        assert!(generated.status.success(), "{generated:?}");
        let digests = String::from_utf8(generated.stdout).unwrap();
        let mut digests = digests.lines();
        Arc::new(Self {
            directory,
            release: ChromiumRelease {
                version: "fixture",
                url: "https://example.invalid/chromium.zip",
                archive_sha256: digests.next().unwrap().to_owned().leak(),
                install_sha256: digests.next().unwrap().to_owned().leak(),
            },
        })
    }
}

impl Fetch for FixtureArchive {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            assert_eq!(url, self.release.url);
            let archive = self.directory.path().join("fixture.zip");
            assert!(archive.metadata()?.len() <= limit);
            tokio::fs::copy(archive, destination).await?;
            Ok(())
        })
    }
}
