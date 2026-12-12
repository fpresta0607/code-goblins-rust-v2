use crate::{Shell, status::Quiet};
use goblins_desktop_update::{
    Event, Update, Version, key, manifest, recorded::Recorded, signature,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use tauri::{AppHandle, Manager, Url};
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
        let runtime = recorded
            .retained_runtime()
            .unwrap_or_else(|| resources.join("runtime"));
        Ok(Self {
            recorded: Arc::new(recorded),
            runtime,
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

pub fn press(app: &AppHandle) {
    let Some(update) = app.try_state::<AppUpdate>() else {
        return;
    };
    if update.busy.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        let state = app.state::<AppUpdate>();
        let line = match run(&app, &state) {
            Err(line) => line,
            Ok(()) => return,
        };
        tell(&app, &line);
        state.busy.store(false, Ordering::Release);
    });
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

fn run(app: &AppHandle, state: &AppUpdate) -> Result<(), String> {
    let recorded = &state.recorded;
    let shell = recorded.shell().clone();
    let key = key::from_config(CONFIG).map_err(|problem| format!("Update refused: {problem}"))?;
    let addresses = manifest::addresses(&shell)
        .iter()
        .map(|address| Url::parse(address))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Update not checked: {error}"))?;
    let updater = app
        .updater_builder()
        .endpoints(addresses)
        .and_then(|builder| builder.build())
        .map_err(|error| format!("Update not checked: {error}"))?;
    tell(app, "Looking for a signed update");
    let offer = tauri::async_runtime::block_on(updater.check())
        .map_err(|error| format!("Update not checked: {error}"))?
        .ok_or_else(|| format!("Code Goblins {shell} is the newest version"))?;
    let offered =
        Version::try_from(offer.version.clone()).map_err(|why| format!("Update refused: {why}"))?;
    let asked = recorded
        .apply(Event::Asked {
            version: offered.clone(),
        })
        .map_err(|problem| format!("Update refused: {problem}"))?;
    let upgrade = match &asked {
        Update::Pending {
            upgrade,
            preparing: goblins_desktop_update::Preparing::Download,
        } if upgrade.to() == &offered && upgrade.from() == &shell => upgrade,
        _ => {
            return Err(format!(
                "Update refused: Code Goblins {offered} is not newer than {shell}, or an update is under way"
            ));
        }
    };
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
    let kept = std::env::current_exe().and_then(|executable| {
        recorded.builds().retire_state_copy(upgrade)?;
        recorded
            .builds()
            .keep_installed(&shell, &state.runtime, &executable)?;
        Ok(executable)
    });
    let executable = match kept {
        Ok(executable) => executable,
        Err(error) => {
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
    };
    let desktop = app.state::<Shell>();
    let prepare = || {
        if desktop.busy.swap(true, Ordering::AcqRel) {
            return Err("Another desktop operation is under way".to_owned());
        }
        if crate::save(app) != Ok(true) {
            crate::report(app, None, "Drafts and layout are unsaved");
            return Err("Drafts and layout are unsaved".to_owned());
        }
        match desktop.engine.stop_when_quiet() {
            Quiet::Stopped | Quiet::NotRunning => Ok(()),
            refused => {
                let reason = refused.refusal("Update deferred");
                crate::report(app, None, &reason);
                Err(reason)
            }
        }
    };
    if let Err(reason) = prepare() {
        return Err(refuse(
            recorded,
            Event::PackageFailed {
                reason: reason.clone(),
            },
            reason,
        ));
    }
    tell(app, &format!("Installing Code Goblins {offered}"));
    if let Err(error) = offer.install(&package) {
        desktop.busy.store(false, Ordering::Release);
        crate::refresh(app, false);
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
    #[cfg(target_os = "linux")]
    {
        if let Err(reason) = supervise(app, recorded, &executable, &offered) {
            crate::report(app, None, &reason);
            return Err(reason);
        }
        desktop.quitting.store(true, Ordering::Release);
        app.exit(0);
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = executable;
        app.restart()
    }
}

#[cfg(target_os = "linux")]
fn supervise(
    app: &AppHandle,
    recorded: &Recorded,
    executable: &std::path::Path,
    offered: &Version,
) -> Result<(), String> {
    use goblins_desktop_update::launch;
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    let shell = recorded.shell();
    let mut candidate = Command::new(executable).spawn().ok();
    let deadline = Instant::now() + Duration::from_secs(120);
    if let Some(window) = app.get_webview_window("workshop") {
        let _ = window.hide();
    }
    loop {
        let latest = recorded
            .builds()
            .read(shell)
            .map_err(|error| error.to_string())?;
        if matches!(&latest, Update::Switched { upgrade } if upgrade.to() == offered) {
            return Ok(());
        }
        if matches!(&latest, Update::Returned { .. } | Update::RolledBack { .. }) {
            return Ok(());
        }
        if let Some(child) = &mut candidate
            && child
                .try_wait()
                .map_err(|error| error.to_string())?
                .is_none()
        {
            if Instant::now() >= deadline {
                return Err(
                    "Startup has not finished. Check the new window before trying again.".into(),
                );
            }
            thread::park_timeout(Duration::from_millis(500));
            continue;
        }
        let latest = recorded
            .builds()
            .read(shell)
            .map_err(|error| error.to_string())?;
        let Some(returned) = launch::interrupted(&latest, shell, offered) else {
            return Ok(());
        };
        let desktop = app.state::<Shell>();
        if let Update::Switching { upgrade } = &latest {
            desktop.engine.restore_interrupted(upgrade)?;
        }
        recorded.set(returned)?;
        let kept = recorded
            .builds()
            .kept(shell)
            .ok_or("The previous desktop is unavailable")?;
        let mut previous = Command::new(kept.join("desktop"))
            .spawn()
            .map_err(|error| error.to_string())?;
        thread::spawn(move || previous.wait());
        return Ok(());
    }
}
