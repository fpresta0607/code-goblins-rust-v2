mod relay;

#[cfg(windows)]
pub const CLIENT: &str = r#"import json, os, pathlib, sys
root, state, engine, attempt = sys.argv[1:]
commit = json.loads((pathlib.Path(root) / "selection.json").read_text())["selected"]
if len(commit) not in (40, 64) or any(c not in "0123456789abcdef" for c in commit):
    sys.exit(1)
binary = pathlib.Path(root) / "versions" / commit / "bin/goblinsd"
os.execv(binary, [binary, "--state-dir", state, "agent", "forward-sign-in", engine, attempt])"#;

fn authorized<'a>(
    label: &str,
    page: &url::Url,
    connected: Option<&url::Url>,
    mut allowed: impl Iterator<Item = &'a str>,
    attempt: &str,
) -> bool {
    let origin = page.origin().ascii_serialization();
    label == "workshop"
        && crate::connection::is_engine_page(page, connected)
        && allowed.any(|value| value == origin)
        && uuid::Uuid::parse_str(attempt).is_ok_and(|id| !id.is_nil() && id.to_string() == attempt)
}

#[cfg(windows)]
#[tauri::command]
pub async fn forward_sign_in(
    window: tauri::WebviewWindow,
    scope: tauri::ipc::CommandScope<String>,
    shell: tauri::State<'_, crate::Shell>,
    attempt: String,
) -> Result<(), &'static str> {
    use std::{process::Stdio, time::Duration};
    use tokio::{io::BufReader, process::Command, sync::Mutex};

    static ACTIVE: Mutex<Option<String>> = Mutex::const_new(None);
    const FAILED: &str = "Sign-in could not be forwarded";
    let page = window.url().map_err(|_| FAILED)?;
    let connected = shell.origin.lock().map_err(|_| FAILED)?.clone();
    if !authorized(
        window.label(),
        &page,
        connected.as_ref(),
        scope.allows().iter().map(|value| value.as_str()),
        &attempt,
    ) {
        return Err(FAILED);
    }

    let mut active = ACTIVE.lock().await;
    if active.as_ref() == Some(&attempt) {
        return Ok(());
    }
    let engine_port = page.port().ok_or(FAILED)?;
    let engine = shell.engine.clone();
    let requested = attempt.clone();
    let command =
        tauri::async_runtime::spawn_blocking(move || engine.sign_in_client(&page, &requested))
            .await
            .map_err(|_| FAILED)?
            .ok_or(FAILED)?;
    let mut child = Command::from(command)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;
    let mut reader = BufReader::new(child.stdout.take().ok_or(FAILED)?);
    let listener = tokio::time::timeout(
        Duration::from_secs(15),
        relay::listen(&mut reader, engine_port),
    )
    .await
    .map_err(|_| FAILED)?
    .map_err(|_| FAILED)?;
    *active = Some(attempt.clone());
    tauri::async_runtime::spawn(async move {
        let _ = relay::forward(listener, reader).await;
        let _ = child.kill().await;
        let mut active = ACTIVE.lock().await;
        if active.as_ref() == Some(&attempt) {
            *active = None;
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_connected_scoped_workshop_can_request_a_valid_attempt() {
        let origin = "http://127.0.0.1:4567";
        let page = url::Url::parse(origin).unwrap();
        let other = url::Url::parse("http://127.0.0.1:4568").unwrap();
        let id = uuid::Uuid::from_u128(1).to_string();
        let allows = |label, connected, scope, attempt| {
            authorized(label, &page, connected, std::iter::once(scope), attempt)
        };
        assert!(allows("workshop", Some(&page), origin, &id));
        assert!(!allows("phone", Some(&page), origin, &id));
        assert!(!allows("workshop", None, origin, &id));
        assert!(!allows("workshop", Some(&other), origin, &id));
        assert!(!allows("workshop", Some(&page), other.as_str(), &id));
        for invalid in [
            "",
            "bad",
            "------------------------------------",
            &uuid::Uuid::nil().to_string(),
        ] {
            assert!(!allows("workshop", Some(&page), origin, invalid));
        }
    }
}
