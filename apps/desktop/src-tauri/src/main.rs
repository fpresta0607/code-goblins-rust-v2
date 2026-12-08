//! Thin Tauri client. All scheduling, provider access, state and HTTP remain
//! in goblinsd. A window close is not an engine shutdown.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod connection;
#[cfg(unix)]
#[path = "engine_unix.rs"]
mod engine;
#[cfg(windows)]
#[path = "engine_windows.rs"]
mod engine;
#[cfg(unix)]
mod record;
// The Windows host logic is built on other platforms only so its tests run
// there too.
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod status;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod wsl;

use std::{
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    thread,
};
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder,
    menu::{MenuBuilder, SubmenuBuilder},
    tray::TrayIconBuilder,
    webview::NewWindowResponse,
};

struct Shell {
    engine: Arc<engine::Engine>,
    origin: Arc<Mutex<Option<Url>>>,
    busy: Arc<AtomicBool>,
}

fn refresh(app: &AppHandle, start: bool) {
    let shell = app.state::<Shell>();
    let busy = shell.busy.clone();
    if busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let engine = shell.engine.clone();
    let origin = shell.origin.clone();
    let app = app.clone();
    thread::spawn(move || {
        let result = engine.start_or_connect(start);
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
            let engine = engine::Engine::locate(app.path().resource_dir()?)
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            let origin = Arc::new(Mutex::new(None));
            let navigation = origin.clone();
            app.manage(Shell {
                engine: Arc::new(engine),
                origin,
                busy: Arc::new(AtomicBool::new(false)),
            });
            let workshop = SubmenuBuilder::new(app, "Workshop")
                .text("start", "Start local engine")
                .text("reconnect", "Reconnect")
                .text("reload", "Restart UI")
                .separator()
                .text("quit", engine::QUIT_LABEL)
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
                // Never signals a Herdr job. What becomes of the controller
                // is each platform's `shell_exited`.
                app.exit(0);
            }
        })
        .build(tauri::generate_context!())
        .expect("native Goblins shell failed")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<Shell>().engine.shell_exited();
            }
        });
}
