#![cfg(target_os = "linux")]

use goblins_core::secrets::{
    EncryptedFile, Host, Keyring, KeyringState, REDACTED, Scrubber, SecretAddress, SecretError,
    SecretStore, SecretValue, StoreChoice, StoreKind, StoreLocation, Switched,
};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

const PRIVATE_BUS: &str = "GOBLINS_TEST_PRIVATE_BUS";
const OWNER_KEY: &str = "or-owner-recognisable-3301";
const NEW_KEY: &str = "or-new-recognisable-3302";
const TOKEN: &str = "token-recognisable-3303";
const TOOLS: [&str; 4] = [
    "/usr/bin/dbus-daemon",
    "/usr/bin/gnome-keyring-daemon",
    "/usr/bin/secret-tool",
    "/usr/bin/gdbus",
];
const BUS_CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=SOCKET</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

struct PrivateBus {
    daemon: Child,
    address: String,
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

fn private_directory(path: &Path) {
    fs::create_dir_all(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn reported(what: &str, status: std::process::ExitStatus, errors: &[u8]) {
    assert!(
        status.success(),
        "{what} exited with {status}: {}",
        String::from_utf8_lossy(errors).trim()
    );
}

fn private_bus(root: &Path) -> PrivateBus {
    let config = root.join("bus.conf");
    fs::write(
        &config,
        BUS_CONFIG.replace("SOCKET", root.join("bus").to_str().unwrap()),
    )
    .unwrap();
    let errors = root.join("bus.err");
    let mut daemon = Command::new(TOOLS[0])
        .arg(format!("--config-file={}", config.display()))
        .args(["--nofork", "--nopidfile", "--print-address=1"])
        .env_clear()
        .stdout(Stdio::piped())
        .stderr(fs::File::create(&errors).unwrap())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(daemon.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    if address.trim().is_empty() {
        let status = daemon.wait().unwrap();
        reported("dbus-daemon", status, &fs::read(&errors).unwrap());
        panic!("dbus-daemon printed no address");
    }
    PrivateBus {
        daemon,
        address: address.trim().to_owned(),
    }
}

fn on_bus(program: &str, arguments: &[&str], address: &str) -> String {
    let output = Command::new(program)
        .args(arguments)
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    reported(
        &format!("{program} {arguments:?}"),
        output.status,
        &output.stderr,
    );
    String::from_utf8(output.stdout).unwrap()
}

fn isolated_keyring(root: &Path, address: &str) {
    let keyrings = root.join("data/keyrings");
    private_directory(&keyrings);
    fs::write(keyrings.join("default"), "login").unwrap();
    fs::set_permissions(keyrings.join("default"), fs::Permissions::from_mode(0o600)).unwrap();
    let errors = root.join("keyring.err");
    let mut keyring = Command::new(TOOLS[1])
        .args(["--unlock", "--components=secrets"])
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .env("HOME", root.join("home"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(fs::File::create(&errors).unwrap())
        .spawn()
        .unwrap();
    let mut password = keyring.stdin.take().unwrap();
    password.write_all(b"isolated-test-password").unwrap();
    drop(password);
    let status = keyring.wait().unwrap();
    reported(
        "gnome-keyring-daemon --unlock",
        status,
        &fs::read(&errors).unwrap(),
    );
    on_bus(
        TOOLS[3],
        &[
            "wait",
            "--session",
            "--timeout",
            "30",
            "org.freedesktop.secrets",
        ],
        address,
    );
    let default = on_bus(
        TOOLS[3],
        &[
            "call",
            "--session",
            "--dest",
            "org.freedesktop.secrets",
            "--object-path",
            "/org/freedesktop/secrets",
            "--method",
            "org.freedesktop.Secret.Service.ReadAlias",
            "default",
        ],
        address,
    );
    assert!(
        !default.contains("'/'"),
        "the isolated keyring has no default collection: {default}"
    );
}
fn run_inside(test: &str, address: &str) {
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            test,
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .env(PRIVATE_BUS, address)
        .status()
        .unwrap();
    assert!(status.success(), "{test} failed on the private bus");
}

fn on_private_bus() {
    let address = std::env::var(PRIVATE_BUS)
        .expect("this test runs only inside its outer test, on a private bus");
    assert_eq!(std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap(), address);
}

fn secret_tool(arguments: &[&str], input: Option<&str>) -> String {
    let mut child = Command::new(TOOLS[2])
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    if let Some(input) = input {
        stdin.write_all(input.as_bytes()).unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    reported(
        &format!("secret-tool {arguments:?}"),
        output.status,
        &output.stderr,
    );
    String::from_utf8(output.stdout).unwrap()
}

fn secret(value: &str) -> SecretValue {
    SecretValue::new(value.into()).unwrap()
}

fn same(value: &SecretValue, expected: &str) -> bool {
    Scrubber::new([value]).scrub(expected) == REDACTED
}

fn recorded_on(root: &Path, host: Host) -> SecretStore {
    SecretStore::new(StoreChoice::Recorded {
        fallback: root.join("fallback"),
        record: root.join("secret-store.json"),
        host,
    })
}

fn recorded(root: &Path) -> SecretStore {
    recorded_on(root, Host::Other)
}

async fn keyring_items(attributes: &[(&str, &str)]) -> usize {
    let service = secret_service::SecretService::connect(secret_service::EncryptionType::Dh)
        .await
        .unwrap();
    let found = service
        .search_items(attributes.iter().copied().collect())
        .await
        .unwrap();
    found.unlocked.len() + found.locked.len()
}

#[test]
fn the_secret_service_backend_works_against_an_isolated_keyring() {
    if let Some(missing) = TOOLS.iter().find(|tool| !Path::new(tool).exists()) {
        panic!(
            "{missing} is not installed; this test needs the dbus-daemon, gnome-keyring, libsecret-tools and libglib2.0-bin packages"
        );
    }
    let root = tempfile::tempdir().unwrap();
    for folder in ["home", "data", "runtime"] {
        private_directory(&root.path().join(folder));
    }
    let bus = private_bus(root.path());
    isolated_keyring(root.path(), &bus.address);

    run_inside("a_switch_that_fails_partway", &bus.address);
    run_inside("inside_an_isolated_keyring", &bus.address);
}

fn moved_cleanly(moved: usize) -> Switched {
    Switched {
        moved,
        left_in_previous_store: Vec::new(),
    }
}

fn corrupt_entry(directory: &Path, name: &str) {
    let path = directory.join("secrets.json");
    let mut document: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let entry = document["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["address"]["variable"] == name)
        .unwrap();
    entry["sealed"] = serde_json::Value::from("00".repeat(32));
    fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
}

#[tokio::test]
#[ignore = "runs inside its outer test, on a private bus"]
async fn a_switch_that_fails_partway() {
    on_private_bus();
    let root = tempfile::tempdir().unwrap();
    let fallback = root.path().join("fallback");
    let store = recorded(root.path());
    let provider = SecretAddress::provider("openrouter");
    let variable = SecretAddress::variable("all_projects", "REGISTRY_TOKEN");
    let goblins_items = [("service", "goblins-v2")];
    assert_eq!(
        store.switch(StoreKind::File).await.unwrap(),
        moved_cleanly(0)
    );
    store.write(&provider, &secret(NEW_KEY)).await.unwrap();
    store.write(&variable, &secret(TOKEN)).await.unwrap();
    corrupt_entry(&fallback, "REGISTRY_TOKEN");

    let failed = store.switch(StoreKind::System).await;

    assert!(matches!(failed, Err(SecretError::Corrupt(_))), "{failed:?}");
    assert_eq!(store.kind().await.unwrap(), Some(StoreKind::File));
    assert_eq!(keyring_items(&goblins_items).await, 0);
    assert!(same(
        &store.read(&provider).await.unwrap().unwrap(),
        NEW_KEY
    ));

    assert!(store.delete(&variable).await.unwrap());
    fs::set_permissions(&fallback, fs::Permissions::from_mode(0o500)).unwrap();
    let switched = store.switch(StoreKind::System).await;
    fs::set_permissions(&fallback, fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(
        switched.unwrap(),
        Switched {
            moved: 1,
            left_in_previous_store: vec![provider.clone()],
        }
    );
    assert_eq!(store.kind().await.unwrap(), Some(StoreKind::System));
    assert!(same(
        &store.read(&provider).await.unwrap().unwrap(),
        NEW_KEY
    ));
    assert!(
        EncryptedFile::open(fallback)
            .unwrap()
            .read(&provider)
            .await
            .unwrap()
            .is_some()
    );
    assert!(store.delete(&provider).await.unwrap());
    assert_eq!(keyring_items(&goblins_items).await, 0);
}

#[tokio::test]
#[ignore = "runs inside its outer test, on a private bus"]
async fn inside_an_isolated_keyring() {
    on_private_bus();
    let root = tempfile::tempdir().unwrap();
    let store = recorded(root.path());
    let provider = SecretAddress::provider("openrouter");
    let variable = SecretAddress::variable("all_projects", "REGISTRY_TOKEN");
    secret_tool(
        &[
            "store",
            "--label=OpenRouter",
            "service",
            "goblins-v2",
            "provider",
            "openrouter",
        ],
        Some(OWNER_KEY),
    );

    assert_eq!(store.location().await.unwrap(), Some(StoreLocation::System));
    assert_eq!(store.state().await.unwrap(), KeyringState::Available);
    assert!(
        store
            .find(&provider)
            .await
            .unwrap()
            .unwrap()
            .modified_ms
            .is_some()
    );
    assert!(same(
        &store.read(&provider).await.unwrap().unwrap(),
        OWNER_KEY
    ));

    store.write(&provider, &secret(NEW_KEY)).await.unwrap();
    store.write(&variable, &secret(TOKEN)).await.unwrap();
    assert!(same(
        &store.read(&provider).await.unwrap().unwrap(),
        NEW_KEY
    ));
    let stored = secret_tool(
        &[
            "lookup",
            "service",
            "goblins-v2",
            "variable",
            "REGISTRY_TOKEN",
        ],
        None,
    );
    assert_eq!(stored.trim_end(), TOKEN);
    let listed = secret_tool(
        &[
            "search",
            "--all",
            "service",
            "goblins-v2",
            "provider",
            "openrouter",
        ],
        None,
    );
    let items = listed.lines().filter(|line| line.starts_with('[')).count();
    assert_eq!(items, 1, "saving a key replaces the item saved by hand");
    assert!(store.delete(&variable).await.unwrap());
    assert!(store.read(&variable).await.unwrap().is_none());
    assert_eq!(store.kind().await.unwrap(), Some(StoreKind::System));
    let hand_saved = [("service", "goblins-v2"), ("provider", "openrouter")];

    let to_file = store.switch(StoreKind::File).await.unwrap();
    let in_file = keyring_items(&hand_saved).await;
    let read_from_file = store.read(&provider).await.unwrap().unwrap();
    let to_system = store.switch(StoreKind::System).await.unwrap();

    assert_eq!(to_file, moved_cleanly(1));
    assert_eq!(to_system, moved_cleanly(1));
    assert_eq!(in_file, 0);
    assert!(same(&read_from_file, NEW_KEY));
    assert_eq!(keyring_items(&hand_saved).await, 1);
    assert_eq!(store.kind().await.unwrap(), Some(StoreKind::System));
    assert!(
        EncryptedFile::open(root.path().join("fallback"))
            .unwrap()
            .read(&provider)
            .await
            .unwrap()
            .is_none()
    );

    let service = secret_service::SecretService::connect(secret_service::EncryptionType::Dh)
        .await
        .unwrap();
    service
        .get_default_collection()
        .await
        .unwrap()
        .lock()
        .await
        .unwrap();

    assert_eq!(store.state().await.unwrap(), KeyringState::Locked);
    assert!(store.find(&provider).await.unwrap().is_some());
    assert!(matches!(
        store.read(&provider).await,
        Err(SecretError::Locked)
    ));
    assert!(matches!(
        store.write(&variable, &secret(TOKEN)).await,
        Err(SecretError::Locked)
    ));
    assert_eq!(store.kind().await.unwrap(), Some(StoreKind::System));
}

#[test]
fn a_missing_keyring_falls_back_to_an_owner_only_encrypted_file() {
    let root = tempfile::tempdir().unwrap();
    let nowhere = format!("unix:path={}", root.path().join("no-bus").display());

    run_inside("without_a_keyring", &nowhere);
    run_inside("a_recorded_keyring_that_is_gone", &nowhere);
}

#[tokio::test]
#[ignore = "runs inside its outer test, with no session bus"]
async fn without_a_keyring() {
    on_private_bus();
    let root = tempfile::tempdir().unwrap();
    let fallback = root.path().join("fallback");
    let store = recorded(root.path());
    let provider = SecretAddress::provider("openrouter");

    store.write(&provider, &secret(OWNER_KEY)).await.unwrap();

    assert_eq!(
        store.location().await.unwrap(),
        Some(StoreLocation::File {
            directory: fallback.clone()
        })
    );
    assert_eq!(store.state().await.unwrap(), KeyringState::Missing);
    assert_eq!(store.kind().await.unwrap(), Some(StoreKind::File));
    assert_eq!(
        fs::metadata(root.path().join("secret-store.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert!(same(
        &store.read(&provider).await.unwrap().unwrap(),
        OWNER_KEY
    ));
    assert_eq!(
        fs::metadata(&fallback).unwrap().permissions().mode() & 0o777,
        0o700
    );
    for entry in fs::read_dir(&fallback).unwrap() {
        let path = entry.unwrap().path();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600,
            "{}",
            path.display()
        );
        let bytes = fs::read(&path).unwrap();
        assert!(
            !bytes
                .windows(OWNER_KEY.len())
                .any(|window| window == OWNER_KEY.as_bytes())
        );
    }
}

#[tokio::test]
#[ignore = "runs inside its outer test, with no session bus"]
async fn a_recorded_keyring_that_is_gone() {
    on_private_bus();
    let root = tempfile::tempdir().unwrap();
    let record = root.path().join("secret-store.json");
    fs::write(&record, "{\"kind\":\"system\"}").unwrap();
    fs::set_permissions(&record, fs::Permissions::from_mode(0o600)).unwrap();
    let store = recorded(root.path());

    let written = store
        .write(&SecretAddress::provider("openrouter"), &secret(OWNER_KEY))
        .await;

    assert!(
        matches!(written, Err(SecretError::Unreachable(_))),
        "{written:?}"
    );
    assert_eq!(store.state().await.unwrap(), KeyringState::Missing);
    assert_eq!(store.kind().await.unwrap(), Some(StoreKind::System));
    assert!(!root.path().join("fallback").exists());
    assert_eq!(
        fs::read_to_string(&record).unwrap(),
        "{\"kind\":\"system\"}"
    );
}

struct CountingBus {
    socket: PathBuf,
    accepted: Arc<AtomicUsize>,
    sentinels: usize,
}

impl CountingBus {
    fn listen(socket: PathBuf) -> Self {
        let listener = UnixListener::bind(&socket).unwrap();
        let accepted = Arc::new(AtomicUsize::new(0));
        let counted = accepted.clone();
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                counted.fetch_add(1, Ordering::SeqCst);
                drop(connection);
            }
        });
        Self {
            socket,
            accepted,
            sentinels: 0,
        }
    }

    fn address(&self) -> String {
        format!("unix:path={}", self.socket.display())
    }

    fn connections_so_far(&mut self) -> usize {
        let mut sentinel = UnixStream::connect(&self.socket).unwrap();
        assert_eq!(sentinel.read(&mut [0_u8; 1]).unwrap(), 0);
        self.sentinels += 1;
        self.accepted.load(Ordering::SeqCst) - self.sentinels
    }
}

#[test]
fn under_wsl_no_store_operation_reaches_the_session_bus() {
    let root = tempfile::tempdir().unwrap();
    let mut bus = CountingBus::listen(root.path().join("bus"));

    run_inside("every_store_operation_under_wsl", &bus.address());
    let under_wsl = bus.connections_so_far();
    run_inside("a_store_off_wsl_with_no_record", &bus.address());
    let off_wsl = bus.connections_so_far();

    assert_eq!(under_wsl, 0);
    assert!(off_wsl > 0, "the stand-in bus never saw the engine off WSL");
}

#[tokio::test]
#[ignore = "runs inside its outer test, against a bus that counts connections"]
async fn every_store_operation_under_wsl() {
    on_private_bus();
    let root = tempfile::tempdir().unwrap();
    let record = root.path().join("secret-store.json");
    fs::write(&record, "{\"kind\":\"system\"}").unwrap();
    fs::set_permissions(&record, fs::Permissions::from_mode(0o600)).unwrap();
    let store = recorded_on(root.path(), Host::Wsl);
    let provider = SecretAddress::provider("openrouter");

    assert!(store.keyring_left_behind().unwrap());
    assert_eq!(store.state().await.unwrap(), KeyringState::Missing);
    assert_eq!(store.kind().await.unwrap(), Some(StoreKind::File));
    assert!(store.find(&provider).await.unwrap().is_none());
    assert!(store.read(&provider).await.unwrap().is_none());
    assert!(matches!(
        store.switch(StoreKind::System).await,
        Err(SecretError::KeyringNotUsedOnWindows)
    ));
    store.write(&provider, &secret(NEW_KEY)).await.unwrap();
    assert!(same(
        &store.read(&provider).await.unwrap().unwrap(),
        NEW_KEY
    ));
    assert_eq!(
        store.location().await.unwrap(),
        Some(StoreLocation::File {
            directory: root.path().join("fallback")
        })
    );
    assert_eq!(
        store.switch(StoreKind::File).await.unwrap(),
        moved_cleanly(0)
    );
    assert!(
        SecretStore::open_location(&StoreLocation::System, Host::Wsl)
            .await
            .is_err()
    );
    assert!(store.delete(&provider).await.unwrap());
    assert!(!store.keyring_left_behind().unwrap());
}

#[tokio::test]
#[ignore = "runs inside its outer test, against a bus that counts connections"]
async fn a_store_off_wsl_with_no_record() {
    on_private_bus();
    let root = tempfile::tempdir().unwrap();
    let store = recorded(root.path());

    assert_eq!(store.state().await.unwrap(), KeyringState::Missing);
}
