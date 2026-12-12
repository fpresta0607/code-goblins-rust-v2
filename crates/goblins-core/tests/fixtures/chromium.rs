use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, OnceLock},
};

use goblins_core::{
    agents::{Fetch, FetchFuture},
    browser::{Chromium, ChromiumRelease, INTERNAL_COMMAND, Relay},
};
use serde_json::Value;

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
import base64, json, os, socket, sys
calls = []
contexts = {}
hold_picture = False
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
def through(proxy, host, port):
    try:
        return negotiate(proxy, host, port)
    except OSError:
        return {'reply': -1, 'response': ''}
def negotiate(proxy, host, port, hold=False):
    address, number = proxy.rsplit(':', 1)
    connection = socket.create_connection((address, int(number)), timeout=5)
    connection.settimeout(5)
    connection.sendall(b'\x05\x01\x00')
    if connection.recv(2) != b'\x05\x00':
        return {'reply': -1, 'response': ''}
    name = host.encode()
    connection.sendall(b'\x05\x01\x00\x03' + bytes([len(name)]) + name + int(port).to_bytes(2, 'big'))
    answer = connection.recv(10)
    code = answer[1] if len(answer) > 1 else -1
    response = b''
    if code == 0 and hold:
        return connection
    if code == 0:
        connection.sendall(('GET / HTTP/1.0\r\nHost: %s:%s\r\n\r\n' % (host, port)).encode())
        while True:
            chunk = connection.recv(65536)
            if not chunk:
                break
            response += chunk
    connection.close()
    return {'reply': code, 'response': response.decode('latin-1')}
def attempt(host, port):
    try:
        socket.create_connection((host, int(port)), timeout=3).close()
        return 'connected'
    except socket.timeout:
        return 'timeout'
    except OSError as error:
        return os.strerror(error.errno)
def sandbox(paths):
    import ctypes
    status = dict(line.split(':\t') for line in open('/proc/self/status').read().splitlines() if ':\t' in line)
    limits = {}
    for line in open('/proc/self/limits').read().splitlines()[1:]:
        name = line[:25].strip()
        soft, hard = line[25:].split()[:2]
        limits[name] = [soft, hard]
    size = lambda path: os.statvfs(path).f_blocks * os.statvfs(path).f_frsize
    libc = ctypes.CDLL(None, use_errno=True)
    denied = {}
    for name, number in (('unshare', 272), ('keyctl', 250), ('ptrace', 101), ('mount', 165), ('io_uring_setup', 425), ('io_uring_enter', 426), ('io_uring_register', 427), ('userfaultfd', 323), ('clone3', 435)):
        denied[name] = [libc.syscall(number, 0, 0, 0, 0), ctypes.get_errno()]
    for family in (1, 2, 10, 16, 17, 31, 40):
        for number in (41, 53):
            pair = (ctypes.c_int * 2)()
            result = libc.syscall(number, family, 1, 0, pair)
            denied[f'{number}/{family}'] = ctypes.get_errno() if result < 0 else 0
            if result >= 0:
                for descriptor in ([result] if number == 41 else pair):
                    os.close(descriptor)
    for flag in (0x80, 0x20000, 0x2000000, 0x4000000, 0x8000000, 0x10000000, 0x20000000, 0x40000000):
        result = libc.syscall(56, flag | 0x800, 0, 0, 0, 0)
        denied[f'clone/{flag}'] = [result, ctypes.get_errno()]
    denied['getpid'] = [libc.syscall(39), 0]
    return {
        'no_new_privs': status['NoNewPrivs'].strip(),
        'seccomp': status['Seccomp'].strip(),
        'limits': limits,
        'tmp_bytes': size('/tmp'),
        'profile_bytes': size('/profile'),
        'syscalls': denied,
        'visible': [path for path in paths if os.path.exists(path)],
        'environment': sorted(os.environ),
        'home': os.environ.get('HOME'),
    }
def write_outside():
    results = {}
    for path in ('/chromium/new-file', '/proxy.sock', '/profile/new-file', '/tmp/new-file'):
        try:
            open(path, 'w').write('x')
            results[path] = 'written'
        except OSError as error:
            results[path] = os.strerror(error.errno)
    return results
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
    if not method.startswith('Probe.'):
        calls.append({'method': method, 'params': params, 'session': session})
    count += 1
    result = {}
    if method == 'Browser.getVersion':
        result = {'product': 'Stand-in/1'}
    elif method in ('Probe.garbage', 'Probe.lock'):
        import fcntl
        locked = open('/chromium/dash', 'rb')
        fcntl.flock(locked, fcntl.LOCK_EX)
        if method == 'Probe.garbage':
            outgoing.write(b'invalid\0')
            continue
    elif method == 'Probe.restrictions':
        import ctypes
        libc = ctypes.CDLL(None, use_errno=True)
        for number in params['numbers']:
            code = libc.syscall(number, -1, -1, -1, -1, -1, -1)
            result[str(number)] = ctypes.get_errno() if code < 0 else 0
        for family, kind, protocol in params['sockets']:
            descriptor = libc.socket(family, kind, protocol)
            result[f'{family}/{kind}/{protocol}'] = ctypes.get_errno() if descriptor < 0 else 0
            if descriptor >= 0:
                os.close(descriptor)
    elif method == 'Probe.calls':
        result = {'calls': calls}
    elif method == 'Probe.arguments':
        result = {'arguments': sys.argv[1:]}
    elif method == 'Probe.contexts':
        result = {'contexts': contexts}
    elif method == 'Probe.pause':
        paused['p%d' % count] = (params['session'], params['url'])
        event(params['session'], 'Fetch.requestPaused', {'requestId': 'p%d' % count, 'request': {'url': params['url']}, 'resourceType': params['type'], 'frameId': 'f'})
        result = {'requestId': 'p%d' % count}
    elif method == 'Probe.holdPicture':
        hold_picture = True
    elif method == 'Probe.hold':
        held = negotiate('127.0.0.1:1080', '127.0.0.1', params['port'], True)
        result = {'connected': isinstance(held, socket.socket)}
    elif method == 'Probe.closed':
        try:
            result = {'closed': held.recv(1) == b''}
        except socket.timeout:
            result = {'closed': False}
    elif method == 'Probe.sockets':
        other = socket.socket(socket.AF_UNIX)
        other.settimeout(3)
        result = {'other': other.connect_ex('/proxy/2.sock'), 'sockets': [name for name in os.listdir('/') if name.endswith('.sock')]}
    elif method == 'Probe.through':
        proxy = contexts[params['context']]['proxyServer'] if params.get('context') else params['proxy']
        result = through(proxy.split('://', 1)[1], params['host'], params['port'])
    elif method == 'Probe.connect':
        result = {'result': attempt(params['host'], params['port'])}
    elif method == 'Probe.sandbox':
        result = sandbox(params.get('paths', []))
    elif method == 'Probe.write':
        result = write_outside()
    elif method == 'Target.createBrowserContext':
        result = {'browserContextId': 'c%d' % count}
        contexts[result['browserContextId']] = params
    elif method == 'Target.disposeBrowserContext':
        contexts.pop(params['browserContextId'], None)
    elif method == 'Target.createTarget':
        result = {'targetId': 'T%d' % count}
    elif method == 'Target.attachToTarget':
        result = {'sessionId': 'S' + params['targetId'][1:]}
    elif method == 'Page.navigate':
        request(session, params['url'])
        result = {'frameId': 'f'}
    elif method == 'Page.reload':
        host, port = history[session][-1].split('/')[2].rsplit(':', 1)
        response = through('127.0.0.1:1080', host, int(port))['response']
        title = response.partition('<title>')[2].partition('</title>')[0]
        event(None, 'Target.targetInfoChanged', {'targetInfo': {'targetId': 'T' + session[1:], 'title': title}})
    elif method == 'Fetch.enable':
        fetching.add(session)
    elif method == 'Fetch.continueRequest':
        pending = paused.pop(params['requestId'], None)
        if pending and not params['requestId'].startswith('p'):
            arrive(*pending)
    elif method == 'Fetch.failRequest':
        paused.pop(params['requestId'])
    elif method == 'Page.getNavigationHistory':
        entries = history.get(session, [])
        result = {'currentIndex': len(entries) - 1, 'entries': [{'id': i, 'url': u} for i, u in enumerate(entries)]}
    elif method == 'Page.startScreencast' and params.get('everyNthFrame', 1) == 1:
        event(session, 'Page.screencastFrame', {'data': frame, 'sessionId': 1, 'metadata': {}})
    elif method == 'Page.captureScreenshot':
        if hold_picture:
            event(session, 'Probe.capturing', {})
            continue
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

pub fn file_browser(state_dir: &Path, fetch: Arc<dyn Fetch>) -> Chromium {
    let archive = FixtureArchive::new("#!/chromium/dash\nexit 0\n", "");
    let source = state_dir.join("fixture.zip");
    std::fs::copy(archive.directory.path().join("fixture.zip"), &source).unwrap();
    let release = ChromiumRelease {
        url: format!("file://{}", source.display()).leak(),
        ..archive.release
    };
    chromium(state_dir, release, fetch)
}

pub fn relay() -> Relay {
    match option_env!("CARGO_BIN_EXE_goblinsd") {
        Some(engine) => Relay::new(engine, vec![INTERNAL_COMMAND.into()]),
        None => Relay::new(
            std::env::current_exe().unwrap(),
            ["--exact", "chromium::browser_relay", "--nocapture"]
                .map(str::to_owned)
                .to_vec(),
        ),
    }
}

pub fn chromium(state_dir: &Path, release: ChromiumRelease, fetch: Arc<dyn Fetch>) -> Chromium {
    Chromium::with_source(state_dir, release, fetch, relay())
}

#[test]
fn browser_relay() {
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(goblins_core::browser::run_relay());
    if std::env::args_os().next().unwrap() == "/goblins-relay" {
        std::process::exit(result.unwrap());
    }
    assert_eq!(
        result.unwrap_err().to_string(),
        "the browser relay requires its sandbox"
    );
}

pub async fn probe(chromium: &Chromium, method: &str, parameters: Value) -> Value {
    let (cdp, _lease) = chromium.lease("atlas").await.unwrap();
    cdp.call(method, parameters, None).await.unwrap()
}
