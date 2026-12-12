use std::{
    path::{Component, Path, PathBuf},
    process::Command,
};

use serde::Deserialize;
use tauri::{State, WebviewWindow};

use crate::{Shell, connection};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Editor,
    Reveal,
}

fn inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    if relative.is_empty()
        || relative.contains(['\\', ':'])
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let file = root.join(path).canonicalize().ok()?;
    (file.starts_with(root) && file.is_file()).then_some(file)
}

#[cfg(target_os = "linux")]
fn launch(file: &Path, action: Action) -> Result<(), &'static str> {
    use webkit2gtk::gio::{self, prelude::*};

    let file = gio::File::for_path(file);
    match action {
        Action::Editor => gio::AppInfo::default_for_type("text/plain", false)
            .ok_or("Editor unavailable")?
            .launch(&[file], None::<&gio::AppLaunchContext>)
            .map_err(|_| "File could not be opened"),
        Action::Reveal => {
            let bus = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>)
                .map_err(|_| "File manager unavailable")?;
            bus.call_sync(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1",
                "ShowItems",
                Some(&(vec![file.uri().to_string()], "").to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                5000,
                None::<&gio::Cancellable>,
            )
            .map_err(|_| "File manager unavailable")?;
            Ok(())
        }
    }
}

#[cfg(target_os = "macos")]
fn launch(file: &Path, action: Action) -> Result<(), &'static str> {
    let flag = match action {
        Action::Editor => "-t",
        Action::Reveal => "-R",
    };
    Command::new("/usr/bin/open")
        .arg(flag)
        .arg(file)
        .status()
        .is_ok_and(|status| status.success())
        .then_some(())
        .ok_or("File could not be opened")
}

#[cfg(windows)]
fn launch(file: &Path, action: Action) -> Result<(), &'static str> {
    let system = crate::native_windows::system_directory().ok_or("Windows unavailable")?;
    let mut command = match action {
        Action::Editor => Command::new(system.join("notepad.exe")),
        Action::Reveal => {
            let mut command = Command::new(
                system
                    .parent()
                    .ok_or("Folder unavailable")?
                    .join("explorer.exe"),
            );
            command.arg("/select,");
            command
        }
    };
    start(&mut command, file)
}

fn start(command: &mut Command, file: &Path) -> Result<(), &'static str> {
    let mut child = command
        .arg(file)
        .spawn()
        .map_err(|_| "File could not be opened")?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
pub async fn open_project_file(
    window: WebviewWindow,
    shell: State<'_, Shell>,
    project_id: String,
    path: String,
    action: Action,
) -> Result<(), &'static str> {
    let page = window.url().map_err(|_| "Workshop unavailable")?;
    let connected = shell
        .origin
        .lock()
        .map_err(|_| "Engine unavailable")?
        .clone();
    if window.label() != "workshop" || !connection::is_engine_page(&page, connected.as_ref()) {
        return Err("Workshop unavailable");
    }
    let engine = shell.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = engine
            .project_root(&page, &project_id)
            .ok_or("Project unavailable")?;
        let file = inside(&root, &path).ok_or("File outside project or unavailable")?;
        if matches!(action, Action::Editor)
            && let Some(program) = std::env::var_os("VISUAL").or_else(|| std::env::var_os("EDITOR"))
        {
            #[cfg(windows)]
            if !Path::new(&program)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                return Err("Editor must be an executable");
            }
            return start(&mut Command::new(program), &file);
        }
        launch(&file, action)
    })
    .await
    .map_err(|_| "File could not be opened")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_existing_files_beneath_the_project_can_open() {
        let tree = tempfile::tempdir().unwrap();
        let root = tree.path().join("project");
        fs::create_dir_all(root.join("src")).unwrap();
        let file = root.join("a file.rs");
        fs::write(&file, "").unwrap();
        fs::write(tree.path().join("outside"), "").unwrap();

        assert_eq!(
            inside(&root, "a file.rs"),
            Some(file.canonicalize().unwrap())
        );
        for path in [
            "",
            "missing",
            "src",
            "../outside",
            "src/../a file.rs",
            "/outside",
            r"..\outside",
            "C:/outside",
        ] {
            assert_eq!(inside(&root, path), None, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_resolved_before_the_project_boundary_is_checked() {
        use std::os::unix::fs::symlink;

        let tree = tempfile::tempdir().unwrap();
        let root = tree.path().join("project");
        fs::create_dir(&root).unwrap();
        let file = root.join("file");
        fs::write(&file, "").unwrap();
        fs::write(tree.path().join("outside"), "").unwrap();
        symlink(&file, root.join("inside")).unwrap();
        symlink("../outside", root.join("escape")).unwrap();
        symlink("..", root.join("parent")).unwrap();

        assert_eq!(inside(&root, "inside"), Some(file.canonicalize().unwrap()));
        assert_eq!(inside(&root, "escape"), None);
        assert_eq!(inside(&root, "parent/outside"), None);
    }
}
