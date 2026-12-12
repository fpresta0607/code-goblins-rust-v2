//! Thin Tauri client. All scheduling, provider access, state and HTTP remain
//! in goblinsd. A window close is not an engine shutdown.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod app_update;
mod connection;
mod edit_menu;
#[cfg(unix)]
#[path = "engine_unix.rs"]
mod engine;
#[cfg(windows)]
#[path = "engine_windows.rs"]
mod engine;
mod link;
#[cfg(windows)]
mod native_windows;
mod permission;
mod project_file;
#[cfg(unix)]
mod record;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod setup;
mod status;
// The Windows host logic is built on other platforms only so its tests run
// there too.
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod wsl;

use std::{
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    menu::{MenuBuilder, SubmenuBuilder},
    tray::TrayIconBuilder,
    webview::NewWindowResponse,
};
#[cfg(target_os = "linux")]
use webkit2gtk::{SettingsExt, WebViewExt};

use crate::connection::Navigation;

struct Shell {
    engine: Arc<engine::Engine>,
    origin: Arc<Mutex<Option<Url>>>,
    opening: Arc<Mutex<Option<Url>>>,
    busy: Arc<AtomicBool>,
}

fn show(app: &AppHandle, page: Url, title: &str) {
    if let Some(window) = app.get_webview_window("workshop") {
        let _ = window.navigate(page);
        let _ = window.set_title(title);
    }
}

/// Reach the engine, starting it when it is not running. The window shows one
/// line per step, then Home or the reason with the one action to take.
fn refresh(app: &AppHandle, is_pressed: bool) {
    let shell = app.state::<Shell>();
    let busy = shell.busy.clone();
    if busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let engine = shell.engine.clone();
    let origin = shell.origin.clone();
    let opening = shell.opening.clone();
    let app = app.clone();
    thread::spawn(move || {
        let stepping = app.clone();
        let result = engine.start_or_connect(
            &move |step: status::Step| {
                let main = stepping.clone();
                let _ = stepping.run_on_main_thread(move || {
                    show(
                        &main,
                        connection::offline_at(step.anchor),
                        &format!("Code Goblins | {}", step.line),
                    );
                });
            },
            is_pressed,
        );
        #[cfg(windows)]
        if result.is_ok() {
            app_update::engine_answered(&app);
        }
        #[cfg(unix)]
        if result.is_ok() {
            let again = app.clone();
            engine.when_previous_stops(move || refresh(&again, false));
        }
        let returned = app
            .try_state::<app_update::AppUpdate>()
            .and_then(|update| update.recorded.returned());
        let main = app.clone();
        let completed = busy.clone();
        if app
            .run_on_main_thread(move || {
                let (url, page, title) = match result {
                    Ok(url) => (
                        Some(url.clone()),
                        url,
                        returned.map_or_else(
                            || "Code Goblins".to_string(),
                            |line| format!("Code Goblins | {line}"),
                        ),
                    ),
                    Err(problem) => {
                        // The title carries our own reason and, for a failed
                        // install step, the installer's one-line refusal. It never
                        // carries agent output or a credential.
                        eprintln!("desktop connection: {}", problem.anchor);
                        (
                            None,
                            connection::reloaded(connection::offline_at(problem.anchor)),
                            format!("Code Goblins | {}", problem.reason),
                        )
                    }
                };
                if let Ok(mut pending) = opening.lock() {
                    pending.clone_from(&url);
                }
                if let Ok(mut allowed) = origin.lock() {
                    if let Some(connected) = url.as_ref()
                        && !connection::is_engine_page(connected, allowed.as_ref())
                        && main
                            .add_capability(project_file::capability(connected))
                            .is_err()
                    {
                        eprintln!("desktop connection: project files unavailable");
                    }
                    *allowed = url;
                }
                show(&main, page, &title);
                if let Some(window) = main.get_webview_window("workshop") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
                completed.store(false, Ordering::Release);
            })
            .is_err()
        {
            busy.store(false, Ordering::Release);
        }
    });
}

#[cfg(windows)]
fn run_elevated_step_if_asked() {
    let arguments: Vec<String> = std::env::args().collect();
    match setup::launch_of(&arguments) {
        setup::Launch::Shell => {}
        setup::Launch::Elevated(step) => std::process::exit(engine::prepare_windows(step)),
        setup::Launch::Refused => std::process::exit(setup::ELEVATED_REFUSED_EXIT),
    }
}

#[cfg(windows)]
const WINDOWS_PAGE: &str = include_str!("../../offline/windows.html");
#[cfg(windows)]
const PAGE_ASSETS: [&str; 4] = [
    "tokens.css",
    "style.css",
    "goblin-mark.svg",
    "pixelify-sans.woff2",
];
#[cfg(windows)]
const PAGE_POLICY: &str = "default-src 'self'; style-src 'self'; img-src 'self' data:; script-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

#[cfg(windows)]
fn serve_page(app: &AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode, header};
    let name = path.trim_start_matches('/');
    let response = Response::builder().header("Content-Security-Policy", PAGE_POLICY);
    let served = if name.is_empty() || name == connection::PAGE {
        let page = app.try_state::<Shell>().map_or_else(
            || WINDOWS_PAGE.to_string(),
            |shell| shell.engine.page(WINDOWS_PAGE),
        );
        response
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .body(page.into_bytes())
    } else {
        match PAGE_ASSETS
            .contains(&name)
            .then(|| app.asset_resolver().get(name.to_string()))
            .flatten()
        {
            Some(asset) => response
                .header(header::CONTENT_TYPE, asset.mime_type)
                .body(asset.bytes),
            None => response.status(StatusCode::NOT_FOUND).body(Vec::new()),
        }
    };
    served.unwrap_or_default()
}

#[cfg(windows)]
fn start_page() -> WebviewUrl {
    WebviewUrl::CustomProtocol(connection::offline())
}

#[cfg(not(windows))]
fn start_page() -> WebviewUrl {
    WebviewUrl::App(connection::PAGE.into())
}

fn main() {
    #[cfg(windows)]
    run_elevated_step_if_asked();
    let builder = tauri::Builder::default().plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(windows)]
    let builder = builder.register_uri_scheme_protocol(connection::SCHEME, |context, request| {
        serve_page(context.app_handle(), request.uri().path())
    });
    builder
        .invoke_handler(tauri::generate_handler![project_file::open_project_file])
        .setup(|app| {
            let resources = app.path().resource_dir()?;
            let local_data = app.path().app_local_data_dir()?;
            let updates = app_update::AppUpdate::open(
                local_data.clone(),
                resources.clone(),
                &app.package_info().version.to_string(),
            )
            .map_err(std::io::Error::other)?;
            #[cfg(unix)]
            let engine = engine::Engine::locate(resources, local_data, updates.recorded.clone());
            #[cfg(windows)]
            let engine = engine::Engine::locate(resources, local_data);
            let engine = engine.map_err(|error| std::io::Error::other(error.to_string()))?;
            app.manage(updates);
            let engine = Arc::new(engine);
            let origin = Arc::new(Mutex::new(None));
            let opening = Arc::new(Mutex::new(None));
            let navigation = origin.clone();
            let engine_origin = origin.clone();
            let loaded_origin = origin.clone();
            let shell_opening = opening.clone();
            let proving = engine.clone();
            app.manage(Shell {
                engine: engine.clone(),
                origin,
                opening,
                busy: Arc::new(AtomicBool::new(false)),
            });
            let workshop = SubmenuBuilder::new(app, "Workshop")
                .text("reconnect", "Reconnect")
                .text("reload", "Restart UI")
                .text(app_update::MENU_ID, app_update::MENU_LABEL)
                .separator()
                .text("quit", engine::QUIT_LABEL)
                .build()?;
            let mut menu_bar = MenuBuilder::new(app).item(&workshop);
            if edit_menu::IS_SHOWN {
                menu_bar = menu_bar.item(&edit_menu::build(app)?);
            }
            app.set_menu(menu_bar.build()?)?;
            let tray_menu = MenuBuilder::new(app)
                .text("reconnect", "Show / reconnect")
                .text(app_update::MENU_ID, app_update::MENU_LABEL)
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
            let retry = app.handle().clone();
            let leaving = app.handle().clone();
            let shown: Arc<OnceLock<WebviewWindow>> = Arc::new(OnceLock::new());
            let navigating = shown.clone();
            let window = WebviewWindowBuilder::new(app, "workshop", start_page())
                .title("Code Goblins | Connecting")
                .inner_size(1280.0, 860.0)
                .min_inner_size(680.0, 480.0)
                .on_navigation(move |url| {
                    let live = navigating.get().and_then(|window| window.url().ok());
                    let connected = navigation.lock().ok().and_then(|origin| origin.clone());
                    let Ok(mut pending) = shell_opening.lock() else {
                        return false;
                    };
                    let decided = connection::navigation(
                        url,
                        live.as_ref(),
                        pending.as_ref(),
                        connected.as_ref(),
                    );
                    if decided == Navigation::Load && pending.as_ref() == Some(url) {
                        *pending = None;
                    }
                    drop(pending);
                    match decided {
                        Navigation::Load => true,
                        Navigation::Press => {
                            refresh(&retry, true);
                            false
                        }
                        Navigation::Reconnect => {
                            refresh(&retry, false);
                            false
                        }
                        Navigation::Refuse => {
                            if let Some(address) =
                                link::BrowserAddress::requested(url, link::Request::Navigation)
                            {
                                address.open();
                            }
                            false
                        }
                    }
                })
                .on_page_load(move |window, _| {
                    let connected = loaded_origin.lock().ok().and_then(|origin| origin.clone());
                    if !connection::is_kept_page(window.url().ok().as_ref(), connected.as_ref()) {
                        let _ = window.navigate(connection::offline());
                        refresh(&leaving, false);
                    }
                })
                .on_new_window(|url, _| {
                    if let Some(address) =
                        link::BrowserAddress::requested(&url, link::Request::NewWindow)
                    {
                        address.open();
                    }
                    NewWindowResponse::Deny
                })
                .on_permission_request(move |webview, kind| {
                    let connected = engine_origin.lock().ok().and_then(|engine| engine.clone());
                    permission::answer_from_webview(
                        kind,
                        webview.url(),
                        connected.as_ref(),
                        |page| proving.proves(page),
                    )
                })
                .build()?;
            let _ = shown.set(window.clone());
            #[cfg(windows)]
            if let Ok(handle) = window.hwnd() {
                engine.set_owner(handle.0 as isize);
            }
            #[cfg(target_os = "linux")]
            window.with_webview(|webview| {
                if let Some(settings) = WebViewExt::settings(&webview.inner()) {
                    settings.set_enable_media_stream(true);
                }
            })?;
            #[cfg(target_os = "macos")]
            let _ = window;
            refresh(app.handle(), false);
            Ok(())
        })
        .on_menu_event(|app, event| {
            if event.id() == "reconnect" || event.id() == "reload" {
                refresh(app, false);
            } else if event.id() == app_update::MENU_ID {
                app_update::press(app);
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
