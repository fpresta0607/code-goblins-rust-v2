//! Thin Tauri client. All scheduling, provider access, state and HTTP remain
//! in goblinsd. A window close is not an engine shutdown.
mod connection;

use std::{
    env,
    fs::{self, OpenOptions},
    os::unix::{fs::{MetadataExt, OpenOptionsExt, PermissionsExt}, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    thread,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder,
    menu::{MenuBuilder, SubmenuBuilder},
    tray::TrayIconBuilder,
    webview::NewWindowResponse,
};

struct Shell {
    state: PathBuf,
    resources: PathBuf,
    origin: Arc<Mutex<Option<Url>>>,
    busy: Arc<AtomicBool>,
}

fn home_dir() -> connection::Result<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from).ok_or("HOME is missing")?;
    Ok(home.canonicalize()?)
}

fn executable(path: &Path) -> connection::Result<PathBuf> {
    if !path.is_absolute() {
        return Err("executable path must be absolute".into());
    }
    let path = path.canonicalize()?;
    let meta = fs::metadata(&path)?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err("required executable is unavailable".into());
    }
    Ok(path)
}

fn herdr() -> connection::Result<PathBuf> {
    if let Some(path) = env::var_os("GOBLINS_HC") {
        return executable(Path::new(&path));
    }
    let home = home_dir()?;
    for path in [
        home.join(".local/bin/hc"),
        home.join(".cargo/bin/hc"),
        PathBuf::from("/opt/homebrew/bin/hc"),
        PathBuf::from("/usr/local/bin/hc"),
        PathBuf::from("/usr/bin/hc"),
    ] {
        if let Ok(path) = executable(&path) {
            return Ok(path);
        }
    }
    Err("install pinned Herdr Core 0.1.23 or set GOBLINS_HC".into())
}

fn start_or_connect(state: &Path, resources: &Path, start: bool) -> connection::Result<Url> {
    if let Ok(url) = connection::connect(state) {
        return Ok(url);
    }
    if !start {
        return Err("controller not connected; use Workshop > Start local engine or Reconnect".into());
    }
    connection::private_state(state, true)?;
    // A stale or ambiguous instance is not authority to launch another one.
    if fs::symlink_metadata(state.join("connection.json")).is_ok() {
        return Err("existing controller record could not be verified; inspect with the CLI before retrying".into());
    }
    let binary = executable(&resources.join("runtime/goblinsd"))?;
    let ui = resources.join("runtime/web").canonicalize()?;
    if !ui.join("index.html").is_file() {
        return Err("installed Home assets are missing".into());
    }
    let hc = herdr()?;
    let log = OpenOptions::new()
        .write(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(state.join("desktop-engine.log"))?;
    let metadata = log.metadata()?;
    // SAFETY: geteuid has no arguments.
    if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err("engine log is not a private regular file".into());
    }
    let stderr = log.try_clone()?;
    let mut child = Command::new(binary)
        .arg("--state-dir").arg(state)
        .arg("serve")
        .arg("--hc").arg(hc)
        .arg("--ui-dist").arg(ui)
        .arg("--listen").arg("127.0.0.1:0")
        .stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::from(stderr))
        .process_group(0)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if child.try_wait()?.is_some() {
            return Err("engine exited; inspect the private desktop-engine.log".into());
        }
        if let Ok(url) = connection::connect(state) {
            thread::spawn(move || { let _ = child.wait(); });
            return Ok(url);
        }
        thread::sleep(Duration::from_millis(200));
    }
    // Never kill or relaunch on timeout. Reconcile the possible live child.
    thread::spawn(move || { let _ = child.wait(); });
    Err("engine startup not confirmed; reconnect or inspect private diagnostics before trying again".into())
}

fn refresh(app: &AppHandle, start: bool) {
    let shell = app.state::<Shell>();
    let busy = shell.busy.clone();
    if busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let state = shell.state.clone();
    let resources = shell.resources.clone();
    let origin = shell.origin.clone();
    let app = app.clone();
    thread::spawn(move || {
        let result = start_or_connect(&state, &resources, start);
        let main = app.clone();
        let completed = busy.clone();
        if app.run_on_main_thread(move || {
            let Some(window) = main.get_webview_window("workshop") else {
                completed.store(false, Ordering::Release);
                return;
            };
            let (url, title) = match result {
                Ok(url) => (Some(url), "Code Goblins".to_string()),
                Err(error) => {
                    // Native error title contains only our diagnostic class,
                    // not arbitrary adapter output, paths or credentials.
                    let message = if start {
                        "Code Goblins | Startup not confirmed - inspect CLI and private engine log"
                    } else {
                        "Code Goblins | Controller disconnected"
                    };
                    eprintln!("desktop connection: {}", if error.to_string().contains("Herdr") {
                        "required Herdr executable unavailable"
                    } else {
                        "controller not verified"
                    });
                    (None, message.to_string())
                }
            };
            if let Ok(mut allowed) = origin.lock() {
                *allowed = url.clone();
            }
            let _ = window.navigate(url.unwrap_or_else(connection::offline));
            let _ = window.set_title(&title);
            let _ = window.show();
            let _ = window.set_focus();
            completed.store(false, Ordering::Release);
        }).is_err() {
            busy.store(false, Ordering::Release);
        }
    });
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let home = home_dir().map_err(|error| std::io::Error::other(error.to_string()))?;
            let state = env::var_os("GOBLINS_STATE_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".local/state/goblins-v2"));
            let resources = app.path().resource_dir()?;
            let origin = Arc::new(Mutex::new(None));
            let navigation = origin.clone();
            app.manage(Shell {
                state,
                resources,
                origin,
                busy: Arc::new(AtomicBool::new(false)),
            });
            let workshop = SubmenuBuilder::new(app, "Workshop")
                .text("start", "Start local engine")
                .text("reconnect", "Reconnect")
                .text("reload", "Restart UI")
                .separator()
                .text("quit", "Quit desktop (leave engine running)")
                .build()?;
            app.set_menu(MenuBuilder::new(app).item(&workshop).build()?)?;
            let tray_menu = MenuBuilder::new(app)
                .text("reconnect", "Show / reconnect")
                .text("start", "Start local engine")
                .text("quit", "Quit desktop")
                .build()?;
            if let Some(icon) = app.default_window_icon() {
                // Not every Linux desktop provides a status-notifier host.
                // A failed tray never makes the main window unreachable.
                let _ = TrayIconBuilder::with_id("workshop")
                    .icon(icon.clone())
                    .menu(&tray_menu)
                    .build(app);
            }
            WebviewWindowBuilder::new(app, "workshop", WebviewUrl::App("index.html".into()))
                .title("Code Goblins | Connecting")
                .inner_size(1280.0, 860.0)
                .min_inner_size(680.0, 480.0)
                .on_navigation(move |url| {
                    navigation.lock().ok().is_some_and(|origin| {
                        connection::allowed_navigation(url, origin.as_ref())
                    })
                })
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            refresh(app.handle(), false);
            Ok(())
        })
        .on_menu_event(|app, event| {
            if event.id() == "start" {
                refresh(app, true);
            } else if event.id() == "reconnect" || event.id() == "reload" {
                refresh(app, false);
            } else if event.id() == "quit" {
                // Do not signal the controller or any Herdr job.
                app.exit(0);
            }
        })
        .run(tauri::generate_context!())
        .expect("native Goblins shell failed");
}
