use goblins_desktop_update::{
    Event, Update, Version, key, manifest, recorded::Recorded, signature,
};
use std::{
    convert::Infallible,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use tauri::{AppHandle, Manager, State, Url, WebviewWindow, ipc::CommandScope};
use tauri_plugin_updater::{Error, UpdaterExt};

const CONFIG: &str = include_str!("../tauri.conf.json");
pub const MENU_ID: &str = "update";
pub const MENU_LABEL: &str = "Update Code Goblins";

pub struct AppUpdate {
    pub recorded: Arc<Recorded>,
    runtime: PathBuf,
    busy: AtomicBool,
}

impl AppUpdate {
    pub fn open(local_data: PathBuf, resources: PathBuf, shell: &str) -> Result<Self, String> {
        let shell = Version::try_from(shell.to_string())?;
        let (recorded, problem) = Recorded::open(local_data.join("app-update"), shell);
        if let Some(problem) = problem {
            eprintln!("app update: {problem}");
        }
        Ok(Self {
            recorded: Arc::new(recorded),
            runtime: resources.join("runtime"),
            busy: AtomicBool::new(false),
        })
    }
}

fn is_signature(error: &Error) -> bool {
    matches!(
        error,
        Error::Minisign(_)
            | Error::Base64(_)
            | Error::SignatureUtf8(_)
            | Error::SignedVersionMismatch { .. }
            | Error::MissingSignedVersion
    )
}

fn tell(app: &AppHandle, line: &str) {
    eprintln!("app update: {line}");
    let title = format!("Code Goblins | {line}");
    let main = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = main.get_webview_window("workshop") {
            let _ = window.set_title(&title);
        }
    });
}

#[tauri::command]
pub async fn check_app_update(
    window: WebviewWindow,
    scope: CommandScope<String>,
    shell: State<'_, crate::Shell>,
) -> Result<Option<Version>, String> {
    crate::workshop_page(&window, &scope, &shell)?;
    let app = window.app_handle();
    let state = app.state::<AppUpdate>();
    let offer = updater(app, state.recorded.shell())?
        .check()
        .await
        .map_err(|error| format!("Update not checked: {error}"))?;
    offer
        .map(|offer| Version::try_from(offer.version))
        .transpose()
}

#[tauri::command]
pub fn install_app_update(
    window: WebviewWindow,
    scope: CommandScope<String>,
    shell: State<'_, crate::Shell>,
    version: Version,
) -> Result<(), String> {
    crate::workshop_page(&window, &scope, &shell)?;
    begin(window.app_handle(), Some(version))
}

pub fn press(app: &AppHandle) {
    if let Err(reason) = begin(app, None) {
        tell(app, &reason);
    }
}

fn begin(app: &AppHandle, expected: Option<Version>) -> Result<(), String> {
    let Some(update) = app.try_state::<AppUpdate>() else {
        return Err("Desktop updater unavailable".into());
    };
    if update.busy.swap(true, Ordering::AcqRel) {
        return Err("An update is already under way".into());
    }
    let app = app.clone();
    thread::spawn(move || {
        let state = app.state::<AppUpdate>();
        let line = match run(&app, &state, expected.as_ref()) {
            Err(line) => line,
            Ok(never) => match never {},
        };
        tell(&app, &line);
        state.busy.store(false, Ordering::Release);
    });
    Ok(())
}

#[cfg(windows)]
pub fn engine_answered(app: &AppHandle) {
    if let Some(update) = app.try_state::<AppUpdate>()
        && let Err(problem) = update.recorded.mark_engine_answered()
    {
        eprintln!("app update: {problem}");
    }
}

fn refuse(recorded: &Recorded, event: Event, line: String) -> String {
    match recorded.apply(event).and_then(|_| recorded.tidy()) {
        Ok(()) => line,
        Err(problem) => format!("{line}; {problem}"),
    }
}

fn updater(app: &AppHandle, shell: &Version) -> Result<tauri_plugin_updater::Updater, String> {
    let addresses = manifest::addresses(shell)
        .iter()
        .map(|address| Url::parse(address))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Update not checked: {error}"))?;
    app.updater_builder()
        .endpoints(addresses)
        .and_then(|builder| builder.build())
        .map_err(|error| format!("Update not checked: {error}"))
}

fn run(
    app: &AppHandle,
    state: &AppUpdate,
    expected: Option<&Version>,
) -> Result<Infallible, String> {
    let recorded = &state.recorded;
    let shell = recorded.shell().clone();
    let key = key::from_config(CONFIG).map_err(|problem| format!("Update refused: {problem}"))?;
    let updater = updater(app, &shell)?;
    tell(app, "Looking for a signed update");
    let offer = tauri::async_runtime::block_on(updater.check())
        .map_err(|error| format!("Update not checked: {error}"))?
        .ok_or_else(|| format!("Code Goblins {shell} is the newest version"))?;
    let offered =
        Version::try_from(offer.version.clone()).map_err(|why| format!("Update refused: {why}"))?;
    if expected.is_some_and(|version| version != &offered) {
        return Err("The offered release changed. Check for updates again.".into());
    }
    let asked = recorded
        .apply(Event::Asked {
            version: offered.clone(),
        })
        .map_err(|problem| format!("Update refused: {problem}"))?;
    if !matches!(asked, Update::Pending { .. }) {
        return Err(format!(
            "Update refused: Code Goblins {offered} is not newer than {shell}, or an update is under way"
        ));
    }
    tell(app, &format!("Downloading Code Goblins {offered}"));
    let package = match tauri::async_runtime::block_on(offer.download(|_, _| {}, || {})) {
        Ok(package) => package,
        Err(error) if is_signature(&error) => {
            let reason = format!("the package's signature was refused: {error}");
            let _ = recorded.apply(Event::Downloaded);
            return Err(refuse(
                recorded,
                Event::SignatureRefused {
                    reason: reason.clone(),
                },
                format!("Update refused: {reason}"),
            ));
        }
        Err(error) => {
            let reason = format!("the package was not downloaded: {error}");
            return Err(refuse(
                recorded,
                Event::PackageFailed {
                    reason: reason.clone(),
                },
                format!("Update stopped: {reason}"),
            ));
        }
    };
    recorded
        .apply(Event::Downloaded)
        .map_err(|problem| format!("Update stopped: {problem}"))?;
    if let Err(refusal) = signature::verify(&key, &offer.signature, &package, &offered) {
        return Err(refuse(
            recorded,
            Event::SignatureRefused {
                reason: refusal.to_string(),
            },
            format!("Update refused: {refusal}"),
        ));
    }
    recorded
        .apply(Event::Verified)
        .map_err(|problem| format!("Update stopped: {problem}"))?;
    #[cfg(unix)]
    if let Err(error) = recorded.builds().keep(&shell, &state.runtime) {
        let reason =
            format!("the running build could not be kept, so nothing was installed: {error}");
        return Err(refuse(
            recorded,
            Event::PackageFailed {
                reason: reason.clone(),
            },
            format!("Update stopped: {reason}"),
        ));
    }
    #[cfg(windows)]
    let _ = &state.runtime;
    tell(app, &format!("Installing Code Goblins {offered}"));
    if let Err(error) = offer.install(&package) {
        let reason = format!("the package was not installed: {error}");
        return Err(refuse(
            recorded,
            Event::PackageFailed {
                reason: reason.clone(),
            },
            format!("Update stopped: {reason}"),
        ));
    }
    recorded
        .apply(Event::PackageInstalled)
        .map_err(|problem| format!("Update stopped: {problem}"))?;
    tell(
        app,
        &format!("Code Goblins {offered} is installed; starting it"),
    );
    app.restart()
}
