//! Thin Tauri client. All scheduling, provider access, state and HTTP remain
//! in goblinsd. A window close is not an engine shutdown.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod app_update;
mod connection;
mod dialog;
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
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use tauri::{
    AppHandle, Manager, RunEvent, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
    menu::{MenuBuilder, SubmenuBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::NewWindowResponse,
};
#[cfg(target_os = "linux")]
use webkit2gtk::{SettingsExt, WebViewExt};

use crate::{
    connection::Navigation,
    dialog::{Action, Plan},
    status::{Problem, Quiet},
};

struct Shell {
    engine: Arc<engine::Engine>,
    origin: Arc<Mutex<Option<Url>>>,
    opening: Arc<Mutex<Option<Url>>>,
    busy: Arc<AtomicBool>,
    keeps_in_tray: AtomicBool,
    quitting: AtomicBool,
    saving: Mutex<Option<(u64, mpsc::Sender<bool>)>>,
}

fn show(app: &AppHandle, page: Url, title: &str) {
    if let Some(window) = app.get_webview_window("workshop") {
        let _ = window.navigate(page);
        let _ = window.set_title(title);
    }
}

#[derive(Clone, Copy)]
enum Lifecycle {
    Connect { is_pressed: bool },
    RestartController,
    StopEngine,
    Reload,
    Quit,
}

const CONNECTED: &str = "Code Goblins";
const RESTARTED: &str = "Code Goblins | Controller restarted";

/// Reach the engine, starting it when it is not running. The window shows one
/// line per step, then Home or the reason with the one action to take.
fn refresh(app: &AppHandle, is_pressed: bool) {
    drive(app, Lifecycle::Connect { is_pressed });
}

fn save(app: &AppHandle) -> Result<bool, mpsc::RecvTimeoutError> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let shell = app.state::<Shell>();
    let connected = shell
        .origin
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if connected.is_none() {
        return Ok(true);
    }
    let Some(window) = app.get_webview_window("workshop") else {
        return Ok(false);
    };
    let Ok(page) = window.url() else {
        return Ok(false);
    };
    if !connection::is_engine_page(&page, connected.as_ref()) {
        return Ok(connection::allowed_navigation(&page, connected.as_ref()));
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (send, receive) = mpsc::channel();
    *shell
        .saving
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((id, send));
    let script = format!(
        r#"window.dispatchEvent(new CustomEvent("goblins-save", {{ detail: saved => {{
        document.title = "goblins-save:{id}:" + saved;
    }} }}))"#
    );
    let accepted = if window.eval(script).is_ok() {
        receive.recv_timeout(Duration::from_secs(6))
    } else {
        Ok(false)
    };
    shell
        .saving
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    accepted
}

fn acknowledge(saving: &Mutex<Option<(u64, mpsc::Sender<bool>)>>, title: &str) {
    let mut pending = saving
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((id, sender)) = pending.as_ref()
        && let Some(answer) = title.strip_prefix(&format!("goblins-save:{id}:"))
        && let Ok(saved) = answer.parse::<bool>()
    {
        let _ = sender.send(saved);
        pending.take();
    }
}

fn may_leave(
    saved: Result<bool, mpsc::RecvTimeoutError>,
    ask: impl FnOnce(&dialog::Prompt) -> bool,
) -> bool {
    saved == Ok(true)
        || ask(&dialog::Prompt {
            title: "Unsaved changes",
            body: "Unsaved drafts will be lost. Continue?".into(),
            confirm: Some("Continue"),
        })
}

fn admitted_action(action: Lifecycle, is_busy: bool, connected: bool) -> Option<Lifecycle> {
    if is_busy && (connected || !matches!(action, Lifecycle::Quit)) {
        return None;
    }
    Some(match action {
        Lifecycle::Reload if connected => Lifecycle::Connect { is_pressed: false },
        other => other,
    })
}

fn drive(app: &AppHandle, action: Lifecycle) {
    let shell = app.state::<Shell>();
    let is_busy = shell.busy.swap(true, Ordering::AcqRel);
    let connected = shell
        .origin
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_some();
    let Some(action) = admitted_action(action, is_busy, connected) else {
        return;
    };
    let app = app.clone();
    thread::spawn(move || {
        let shell = app.state::<Shell>();
        let engine = shell.engine.clone();
        if !may_leave(save(&app), |prompt| dialog::ask(&app, prompt)) {
            report(&app, None, "Drafts and layout are unsaved");
            return;
        }
        match action {
            Lifecycle::Reload => {
                if let Some(window) = app.get_webview_window("workshop") {
                    let _ = window.reload();
                }
                shell.busy.store(false, Ordering::Release);
            }
            Lifecycle::Quit => {
                if let Some(line) = engine.shell_exited() {
                    dialog::ask(
                        &app,
                        &dialog::Prompt {
                            title: "Quit desktop",
                            body: line,
                            confirm: None,
                        },
                    );
                }
                shell.quitting.store(true, Ordering::Release);
                app.exit(0);
            }
            Lifecycle::Connect { is_pressed } => connect(&app, &engine, is_pressed, CONNECTED),
            Lifecycle::RestartController => {
                let plan = dialog::plan(Action::RestartController, engine.work());
                if let Plan::NothingToStop = plan {
                    connect(&app, &engine, false, RESTARTED);
                } else if is_confirmed(&app, Action::RestartController, plan) {
                    match engine.stop_when_quiet() {
                        Quiet::Stopped | Quiet::NotRunning => {
                            connect(&app, &engine, false, RESTARTED);
                        }
                        refused => report(&app, None, &refused.refusal("Not restarted")),
                    }
                }
            }
            Lifecycle::StopEngine => {
                let plan = dialog::plan(Action::StopEngine, engine.work());
                if let Plan::NothingToStop = plan {
                    report_stopped(&app);
                } else if is_confirmed(&app, Action::StopEngine, plan) {
                    match engine.stop_when_quiet() {
                        Quiet::Stopped | Quiet::NotRunning => report_stopped(&app),
                        refused => report(&app, None, &refused.refusal("Not stopped")),
                    }
                }
            }
        }
    });
}

fn report_stopped(app: &AppHandle) {
    let stopped = Problem::engine_stopped();
    let line = stopped.reason.clone();
    report(app, Some(stopped), &line);
}

fn is_confirmed(app: &AppHandle, action: Action, plan: Plan) -> bool {
    match plan {
        Plan::NothingToStop => false,
        Plan::Confirm(prompt) => {
            let is_confirmed = dialog::ask(app, &prompt);
            if !is_confirmed {
                report(app, None, &action.cancelled());
            }
            is_confirmed
        }
        Plan::Refuse { prompt, line } => {
            dialog::ask(app, &prompt);
            report(app, None, &line);
            false
        }
    }
}

fn report(app: &AppHandle, stopped: Option<Problem>, line: &str) {
    let main = app.clone();
    let title = format!("Code Goblins | {line}");
    let shown = app.run_on_main_thread(move || {
        let shell = main.state::<Shell>();
        if let Some(stopped) = stopped {
            if let Ok(mut allowed) = shell.origin.lock() {
                *allowed = None;
            }
            if let Ok(mut pending) = shell.opening.lock() {
                *pending = None;
            }
            show(
                &main,
                connection::reloaded(connection::offline_at(stopped.anchor)),
                &title,
            );
        } else if let Some(window) = main.get_webview_window("workshop") {
            let _ = window.eval("document.documentElement.inert = false");
            let _ = window.set_title(&title);
        }
        reveal(&main);
        shell.busy.store(false, Ordering::Release);
    });
    if shown.is_err() {
        app.state::<Shell>().busy.store(false, Ordering::Release);
    }
}

fn reveal(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("workshop") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn set_engine_origin(
    current: &mut Option<Url>,
    next: Option<Url>,
) -> Option<tauri::ipc::CapabilityBuilder> {
    let previous = std::mem::replace(current, next);
    current
        .as_ref()
        .filter(|page| !connection::is_engine_page(page, previous.as_ref()))
        .map(project_file::capability)
}

fn connect(app: &AppHandle, engine: &engine::Engine, is_pressed: bool, connected: &'static str) {
    let shell = app.state::<Shell>();
    let busy = shell.busy.clone();
    let origin = shell.origin.clone();
    let opening = shell.opening.clone();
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
        app_update::engine_answered(app);
    }
    #[cfg(unix)]
    if result.is_ok() {
        let again = app.clone();
        engine.when_previous_stops(move || refresh(&again, false));
    }
    let result = result.map(|url| {
        if origin
            .lock()
            .is_ok_and(|current| connection::is_engine_page(&url, current.as_ref()))
        {
            connection::reloaded(url)
        } else {
            url
        }
    });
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
                        || connected.to_string(),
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
            if let Ok(mut allowed) = origin.lock()
                && let Some(grant) = set_engine_origin(&mut allowed, url)
                && main.add_capability(grant).is_err()
            {
                eprintln!("desktop connection: project files unavailable");
            }
            show(&main, page, &title);
            reveal(&main);
            completed.store(false, Ordering::Release);
        })
        .is_err()
    {
        busy.store(false, Ordering::Release);
    }
}

const KEEPS_RUNNING_IN_TRAY: bool = cfg!(any(windows, target_os = "macos"));

fn hide_on_close<R: Runtime>(app: &AppHandle<R>, event: &RunEvent, is_in_tray: bool) {
    if let RunEvent::WindowEvent {
        label,
        event: WindowEvent::CloseRequested { api, .. },
        ..
    } = event
        && is_in_tray
        && let Some(window) = app.get_webview_window(label)
    {
        api.prevent_close();
        let _ = window.hide();
    }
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
                keeps_in_tray: AtomicBool::new(false),
                quitting: AtomicBool::new(false),
                saving: Mutex::new(None),
            });
            let workshop = SubmenuBuilder::new(app, "Workshop")
                .text("reconnect", "Reconnect")
                .text("reload", "Restart UI")
                .text("restart-controller", "Restart controller")
                .text("stop-engine", "Stop engine")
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
                .text("reload", "Restart UI")
                .text("restart-controller", "Restart controller")
                .text("stop-engine", "Stop engine")
                .text(app_update::MENU_ID, app_update::MENU_LABEL)
                .text("quit", "Quit desktop")
                .build()?;
            // Not every Linux desktop provides a status-notifier host.
            // A failed tray never makes the main window unreachable.
            let is_in_tray = app.default_window_icon().is_some_and(|icon| {
                TrayIconBuilder::with_id("workshop")
                    .icon(icon.clone())
                    .menu(&tray_menu)
                    .show_menu_on_left_click(false)
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            reveal(tray.app_handle());
                        }
                    })
                    .build(app)
                    .is_ok()
            });
            let retry = app.handle().clone();
            let leaving = app.handle().clone();
            let shown: Arc<OnceLock<WebviewWindow>> = Arc::new(OnceLock::new());
            let navigating = shown.clone();
            let window = WebviewWindowBuilder::new(app, "workshop", start_page())
                .title("Code Goblins | Connecting")
                .inner_size(1280.0, 860.0)
                .min_inner_size(680.0, 480.0)
                .on_document_title_changed(|window, title| {
                    acknowledge(&window.state::<Shell>().saving, &title);
                })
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
            app.state::<Shell>()
                .keeps_in_tray
                .store(is_in_tray && KEEPS_RUNNING_IN_TRAY, Ordering::Release);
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
        .on_menu_event(|app, event| match event.id().as_ref() {
            "reconnect" => refresh(app, false),
            "reload" => drive(app, Lifecycle::Reload),
            "restart-controller" => drive(app, Lifecycle::RestartController),
            "stop-engine" => drive(app, Lifecycle::StopEngine),
            app_update::MENU_ID => app_update::press(app),
            "quit" => drive(app, Lifecycle::Quit),
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("native Goblins shell failed")
        .run(|app, event| {
            let is_in_tray = app
                .try_state::<Shell>()
                .is_some_and(|shell| shell.keeps_in_tray.load(Ordering::Acquire));
            hide_on_close(app, &event, is_in_tray);
            match event {
                RunEvent::WindowEvent {
                    event: WindowEvent::CloseRequested { api, .. },
                    ..
                } if !is_in_tray => {
                    api.prevent_close();
                    drive(app, Lifecycle::Quit);
                }
                RunEvent::ExitRequested { api, .. }
                    if !app.state::<Shell>().quitting.load(Ordering::Acquire) =>
                {
                    api.prevent_exit();
                    drive(app, Lifecycle::Quit);
                }
                #[cfg(target_os = "macos")]
                RunEvent::Reopen { .. } => reveal(app),
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};
    use tauri::{
        Manager, RunEvent, WebviewUrl, WebviewWindowBuilder,
        test::{mock_builder, mock_context, noop_assets},
    };

    #[test]
    fn project_file_grants_follow_the_verified_engine_across_restarts() {
        use tauri::{Url, ipc::RuntimeCapability, utils::acl::capability::CapabilityFile};

        use super::set_engine_origin;

        let first = Url::parse("http://127.0.0.1:49212/").unwrap();
        let restarted = Url::parse("http://127.0.0.1:49213/").unwrap();
        let mut current = None;
        assert!(set_engine_origin(&mut current, Some(first.clone())).is_some());
        let same = first.join("workshop").unwrap();
        assert!(set_engine_origin(&mut current, Some(same)).is_none());

        let grant = set_engine_origin(&mut current, Some(restarted.clone())).unwrap();
        let CapabilityFile::Capability(grant) = grant.build() else {
            panic!("expected one workshop grant");
        };
        assert_eq!(grant.remote.unwrap().urls, ["http://127.0.0.1:49213"]);
        assert_eq!(current, Some(restarted));
        assert!(!super::connection::is_engine_page(&first, current.as_ref()));

        assert!(set_engine_origin(&mut current, None).is_none());
        assert!(current.is_none());
        assert!(set_engine_origin(&mut current, Some(first)).is_some());
    }

    #[test]
    fn failed_and_timed_out_saves_require_explicit_permission_to_leave() {
        for reply in [Ok(false), Err(std::sync::mpsc::RecvTimeoutError::Timeout)] {
            for consent in [false, true] {
                let mut asked = false;
                let allowed = super::may_leave(reply, |prompt| {
                    asked = true;
                    assert_eq!(prompt.body, "Unsaved drafts will be lost. Continue?");
                    assert_eq!(prompt.confirm, Some("Continue"));
                    consent
                });

                assert!(asked);
                assert_eq!(allowed, consent);
            }
        }
        assert!(super::may_leave(Ok(true), |_| panic!("already saved")));
    }

    #[test]
    fn quit_can_interrupt_setup_only_before_an_engine_is_connected() {
        use super::{Lifecycle, admitted_action};

        assert!(admitted_action(Lifecycle::Quit, true, false).is_some());
        assert!(admitted_action(Lifecycle::Quit, true, true).is_none());
        assert!(admitted_action(Lifecycle::Reload, true, false).is_none());
        assert!(admitted_action(Lifecycle::Quit, false, true).is_some());
    }

    #[test]
    fn restart_ui_reconnects_in_the_admitted_action_before_busy_blocks_navigation() {
        use super::{Lifecycle, Navigation, admitted_action, connection};

        let home = tauri::Url::parse("http://127.0.0.1:4729/").unwrap();
        assert_eq!(
            connection::navigation(&home, Some(&home), None, Some(&home)),
            Navigation::Reconnect
        );
        let reconnect = Lifecycle::Connect { is_pressed: false };
        assert!(admitted_action(reconnect, true, true).is_none());
        assert!(matches!(
            admitted_action(Lifecycle::Reload, false, true),
            Some(Lifecycle::Connect { is_pressed: false })
        ));
        assert!(matches!(
            admitted_action(Lifecycle::Reload, false, false),
            Some(Lifecycle::Reload)
        ));
    }

    #[test]
    fn only_the_pending_save_can_release_navigation() {
        let (send, receive) = std::sync::mpsc::channel();
        let saving = Mutex::new(Some((2, send)));

        super::acknowledge(&saving, "goblins-save:1:true");
        super::acknowledge(&saving, "Code Goblins");
        super::acknowledge(&saving, "goblins-save:2:false");
        super::acknowledge(&saving, "goblins-save:2:true");

        assert_eq!(receive.try_iter().collect::<Vec<_>>(), [false]);
    }

    fn does_closing_end_the_app(is_in_tray: bool) -> bool {
        let app = mock_builder().build(mock_context(noop_assets())).unwrap();
        let window = WebviewWindowBuilder::new(&app, "workshop", WebviewUrl::default())
            .build()
            .unwrap();
        let seen: Arc<Mutex<Option<bool>>> = Arc::default();
        let recorded = seen.clone();
        app.run_return(move |app, event| {
            super::hide_on_close(app, &event, is_in_tray);
            let mut recorded = recorded.lock().unwrap();
            match event {
                RunEvent::Ready => window.close().unwrap(),
                RunEvent::ExitRequested { .. } if recorded.is_none() => *recorded = Some(true),
                RunEvent::MainEventsCleared if recorded.is_none() => {
                    *recorded = Some(false);
                    app.get_webview_window("workshop")
                        .unwrap()
                        .destroy()
                        .unwrap();
                }
                _ => {}
            }
        });
        seen.lock().unwrap().expect("the loop ran")
    }

    #[test]
    fn closing_the_last_window_keeps_the_app_in_the_tray() {
        assert!(!does_closing_end_the_app(true));
    }

    #[test]
    fn without_a_tray_closing_the_last_window_ends_the_app() {
        assert!(does_closing_end_the_app(false));
    }
}
