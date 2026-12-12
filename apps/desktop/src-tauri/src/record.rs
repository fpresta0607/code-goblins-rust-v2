//! The controller's private connection record, read where it is written.
//! Ownership and mode checks need a Unix filesystem.
use crate::connection::{self, Result};
use serde::Deserialize;
use std::{
    fs::{self, DirBuilder, OpenOptions},
    io::Read,
    net::SocketAddr,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::Path,
};
use tauri::Url;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    protocol_version: u32,
    address: SocketAddr,
    instance: String,
    pid: u32,
}

pub fn private_state(path: &Path, create: bool) -> Result<()> {
    if !path.is_absolute() || path == Path::new("/") {
        return Err("state directory must be an absolute private path".into());
    }
    if create {
        DirBuilder::new().mode(0o700).recursive(true).create(path)?;
    }
    let metadata = fs::symlink_metadata(path)?;
    // SAFETY: geteuid has no arguments.
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
        || path.canonicalize()? != path
    {
        return Err("state directory is not a private canonical owner directory".into());
    }
    Ok(())
}

pub fn read_connection(path: &Path) -> Result<Connection> {
    private_state(path, false)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path.join("connection.json"))?;
    let metadata = file.metadata()?;
    // SAFETY: geteuid has no arguments.
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
        || metadata.len() > 4096
    {
        return Err("invalid private controller connection record".into());
    }
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes)?;
    if bytes.len() > 4096 {
        return Err("connection record exceeds size limit".into());
    }
    let record: Connection = serde_json::from_slice(&bytes)?;
    if record.protocol_version != 1
        || !record.address.ip().is_loopback()
        || record.address.port() == 0
        || record.pid == 0
        || uuid::Uuid::parse_str(&record.instance)
            .ok()
            .is_none_or(|id| id.to_string() != record.instance)
    {
        return Err("unrecognized controller identity or nonloopback address".into());
    }
    Ok(record)
}

/// Check the public protocol and a protected endpoint before allowing a
/// navigation. A loopback port alone does not prove controller identity.
pub fn connect(path: &Path) -> Result<Connection> {
    let record = read_connection(path)?;
    let origin = format!("http://{}", record.address);
    let client = connection::client()?;
    connection::health(&client, &origin)?;
    let protected = client
        .get(format!("{origin}/v2/resources"))
        .header("x-goblins-token", &record.instance)
        .send()?;
    if protected.status() != reqwest::StatusCode::OK {
        return Err("controller instance authentication failed".into());
    }
    Ok(record)
}

pub fn serves(record: &Connection, page: &Url) -> bool {
    page.origin().ascii_serialization() == format!("http://{}", record.address)
}

pub fn project_root(record: &Connection, project_id: &str) -> Option<std::path::PathBuf> {
    let response = connection::client()
        .ok()?
        .get(format!("http://{}/v2/projects", record.address))
        .header("x-goblins-token", &record.instance)
        .send()
        .ok()?
        .error_for_status()
        .ok()?;
    let listed: serde_json::Value = serde_json::from_reader(response.take(4 * 1024 * 1024)).ok()?;
    let project = listed["projects"]
        .as_array()?
        .iter()
        .find(|item| item["id"] == project_id)?;
    Some(project["cwd"].as_str()?.into())
}

pub fn post(record: &Connection, path: &str, body: &str) -> Result<()> {
    let origin = format!("http://{}", record.address);
    connection::client()?
        .post(format!("{origin}{path}"))
        .header("x-goblins-token", &record.instance)
        .header("origin", &origin)
        .header("content-type", "application/json")
        .body(body.to_owned())
        .send()?
        .error_for_status()?;
    Ok(())
}

pub fn home(record: &Connection) -> Result<Url> {
    let origin = format!("http://{}", record.address);
    let response = connection::client()?
        .post(format!("{origin}/v2/launch-code"))
        .header("x-goblins-token", &record.instance)
        .header("origin", &origin)
        .send()?
        .error_for_status()?;
    let mut minted = Vec::new();
    response.take(4096).read_to_end(&mut minted)?;
    let minted: serde_json::Value = serde_json::from_slice(&minted)?;
    let page = Url::parse(&format!("{origin}/"))?;
    minted["code"]
        .as_str()
        .and_then(|code| connection::launched(page, code))
        .ok_or_else(|| "the engine gave no well formed launch code".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        net::TcpListener,
        os::unix::fs::{PermissionsExt, symlink},
        thread,
    };

    #[test]
    fn the_home_address_carries_the_code_the_engine_minted() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let code = "0123456789abcdef".repeat(4);
        let body = format!("{{\"code\":\"{code}\"}}");
        let engine = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            String::from_utf8_lossy(&request[..read]).to_lowercase()
        });
        let instance = "11111111-1111-4111-8111-111111111111";
        let record = Connection {
            protocol_version: 1,
            address,
            instance: instance.into(),
            pid: 1,
        };

        let page = home(&record).unwrap();

        let request = engine.join().unwrap();
        let home_page = Url::parse(&format!("http://{address}/")).unwrap();
        assert_eq!(Some(page), connection::launched(home_page, &code));
        assert!(request.starts_with("post /v2/launch-code "), "{request}");
        assert!(request.contains(&format!("\r\norigin: http://{address}\r\n")));
        assert!(request.contains(&format!("\r\nx-goblins-token: {instance}\r\n")));
    }

    #[test]
    fn a_post_carries_the_owner_token_the_origin_and_the_json_body() {
        const BODY: &str = r#"{"version":"2.1.0","previous_version":"2.0.0","outcome":"switched"}"#;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let engine = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            while !request.ends_with(BODY.as_bytes()) {
                let read = stream.read(&mut chunk).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}"
            )
            .unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        let instance = "11111111-1111-4111-8111-111111111111";
        let record = Connection {
            protocol_version: 1,
            address,
            instance: instance.into(),
            pid: 1,
        };
        let body = BODY;

        post(&record, "/v2/updates/app/report", body).unwrap();

        let request = engine.join().unwrap();
        let lowered = request.to_lowercase();
        assert!(
            lowered.starts_with("post /v2/updates/app/report "),
            "{request}"
        );
        assert!(lowered.contains(&format!("\r\norigin: http://{address}\r\n")));
        assert!(lowered.contains(&format!("\r\nx-goblins-token: {instance}\r\n")));
        assert!(lowered.contains("\r\ncontent-type: application/json\r\n"));
        assert!(request.ends_with(body), "{request}");
    }

    #[test]
    fn a_record_serves_only_the_page_of_its_own_address() {
        let record = Connection {
            protocol_version: 1,
            address: "127.0.0.1:4729".parse().unwrap(),
            instance: "11111111-1111-4111-8111-111111111111".into(),
            pid: 1,
        };
        for (page, expected) in [
            ("http://127.0.0.1:4729/#shell", true),
            ("http://127.0.0.1:4729/v2/health", true),
            ("http://127.0.0.1:4730/", false),
            ("http://localhost:4729/", false),
            ("https://127.0.0.1:4729/", false),
        ] {
            assert_eq!(
                serves(&record, &Url::parse(page).unwrap()),
                expected,
                "{page}"
            );
        }
    }

    #[test]
    fn connection_requires_a_private_file_and_loopback() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().canonicalize().unwrap().join("state");
        private_state(&state, true).unwrap();
        let path = state.join("connection.json");
        let record = |address: &str| {
            serde_json::json!({
                "protocol_version": 1,
                "address": address,
                "instance": "11111111-1111-4111-8111-111111111111",
                "pid": 1,
            })
        };
        fs::write(&path, record("127.0.0.1:4729").to_string()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(read_connection(&state).is_ok());
        fs::write(&path, record("192.0.2.1:4729").to_string()).unwrap();
        assert!(read_connection(&state).is_err());
        fs::write(&path, record("127.0.0.1:4729").to_string()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_connection(&state).is_err());
        fs::rename(&path, state.join("other")).unwrap();
        symlink(state.join("other"), path).unwrap();
        assert!(read_connection(&state).is_err());
    }
}
