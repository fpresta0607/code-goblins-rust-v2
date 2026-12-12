#[cfg(any(unix, test))]
use std::path::PathBuf;
use std::path::{Component, Path};
#[cfg(any(windows, target_os = "macos"))]
use std::process::Command;

use serde::Deserialize;
use tauri::{
    State, Url, WebviewWindow,
    ipc::{CapabilityBuilder, CommandScope},
};

use crate::{Shell, connection};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Editor,
    Reveal,
}

pub fn capability(page: &Url) -> CapabilityBuilder {
    let origin = page.origin().ascii_serialization();
    let grant = CapabilityBuilder::new("project-file")
        .window("workshop")
        .local(false)
        .remote(origin.clone())
        .permission_scoped("allow-open-project-file", vec![origin.clone()], vec![]);
    #[cfg(windows)]
    let grant = grant.permission_scoped("allow-forward-sign-in", vec![origin], vec![]);
    grant
}

fn is_relative(relative: &str) -> bool {
    !relative.is_empty()
        && !relative.contains(['\\', ':'])
        && Path::new(relative)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(any(unix, test))]
pub fn inside(root: &Path, path: &str) -> Option<PathBuf> {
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

#[cfg(any(windows, all(test, target_os = "linux")))]
pub const WSL_RESOLVE: &str = r#"root = pathlib.Path(cwd).resolve(strict=True)
file = (root / relative).resolve(strict=True)
if not file.is_relative_to(root) or not file.is_file():
    sys.exit(1)
print(json.dumps(str(file)))"#;

#[cfg(any(windows, test))]
fn explorer_argument(path: &str) -> Option<String> {
    if path.contains('"') {
        return None;
    }
    let path = if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
    };
    Some(format!(r#"/select,"{path}""#))
}

#[cfg(windows)]
fn launch(file: &Path, action: Action) -> Result<(), &'static str> {
    use std::os::windows::process::CommandExt;

    let system = crate::native_windows::system_directory().ok_or("Windows unavailable")?;
    let mut command = match action {
        Action::Editor => {
            let mut command = Command::new(system.join("notepad.exe"));
            command.arg(file);
            command
        }
        Action::Reveal => {
            let mut command = Command::new(
                system
                    .parent()
                    .ok_or("Folder unavailable")?
                    .join("explorer.exe"),
            );
            let argument = file
                .to_str()
                .and_then(explorer_argument)
                .ok_or("Folder unavailable")?;
            command.raw_arg(argument);
            command
        }
    };
    let mut child = command.spawn().map_err(|_| "File could not be opened")?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
pub async fn open_project_file(
    window: WebviewWindow,
    scope: CommandScope<String>,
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
    let origin = page.origin().ascii_serialization();
    if window.label() != "workshop"
        || !connection::is_engine_page(&page, connected.as_ref())
        || !scope.allows().iter().any(|allowed| **allowed == origin)
    {
        return Err("Workshop unavailable");
    }
    if !is_relative(&path) {
        return Err("File outside project or unavailable");
    }
    let engine = shell.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let file = engine
            .project_file(&page, &project_id, &path)
            .ok_or("File outside project or unavailable")?;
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
    fn the_workshop_grant_excludes_other_loopback_origins() {
        use tauri::ipc::RuntimeCapability;
        use tauri::utils::{acl::capability::CapabilityFile, url::UrlPattern};

        let engine = tauri::Url::parse("http://127.0.0.1:49212/workshop").unwrap();
        let preview = tauri::Url::parse("http://127.0.0.1:49213/").unwrap();
        let CapabilityFile::Capability(grant) = capability(&engine).build() else {
            panic!("expected one workshop grant");
        };
        assert!(!grant.local);
        assert_eq!(grant.windows, ["workshop"]);
        let urls = grant.remote.unwrap().urls;
        assert_eq!(urls.len(), 1);
        let pattern: UrlPattern = urls[0].parse().unwrap();
        assert!(pattern.test(&engine));
        assert!(!pattern.test(&preview));
    }

    #[test]
    fn explorer_selects_a_single_quoted_path() {
        for (input, expected) in [
            (r"\\?\C:\repo\x,cmd.exe", r#"/select,"C:\repo\x,cmd.exe""#),
            (
                r"\\?\UNC\wsl.localhost\Ubuntu\work\one file",
                r#"/select,"\\wsl.localhost\Ubuntu\work\one file""#,
            ),
            (
                r"\\wsl.localhost\Ubuntu\repo\x,y",
                r#"/select,"\\wsl.localhost\Ubuntu\repo\x,y""#,
            ),
        ] {
            assert_eq!(explorer_argument(input).as_deref(), Some(expected));
        }
        assert!(explorer_argument(r#"C:\repo\x"y"#).is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wsl_resolves_links_under_the_registered_root_before_mapping_to_windows() {
        use std::os::unix::fs::symlink;

        let tree = tempfile::tempdir().unwrap();
        let root = tree.path().join("project");
        fs::create_dir(&root).unwrap();
        let registered = tree.path().join("registered");
        symlink(&root, &registered).unwrap();
        fs::write(root.join("file"), "").unwrap();
        fs::write(tree.path().join("outside"), "").unwrap();
        symlink("file", root.join("alias")).unwrap();
        symlink("..", root.join("escape")).unwrap();
        let resolve = |relative: &str| {
            let output = std::process::Command::new("/usr/bin/python3")
                .args([
                    "-I",
                    "-c",
                    &format!(
                        "import json, pathlib, sys\ncwd, relative = sys.argv[1:]\n{WSL_RESOLVE}"
                    ),
                ])
                .arg(&registered)
                .arg(relative)
                .output()
                .unwrap();
            output
                .status
                .success()
                .then(|| serde_json::from_slice::<PathBuf>(&output.stdout).unwrap())
        };
        assert_eq!(resolve("alias"), Some(root.join("file")));
        for path in ["escape/outside", "missing", "."] {
            assert_eq!(resolve(path), None);
        }
    }

    #[test]
    fn only_existing_files_beneath_the_project_can_open() {
        let tree = tempfile::tempdir().unwrap();
        let root = tree.path().join("project");
        fs::create_dir_all(root.join("src")).unwrap();
        let file = root.join("a file.rs");
        fs::write(&file, "").unwrap();
        fs::write(tree.path().join("outside"), "").unwrap();

        assert!(is_relative("a file.rs"));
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
            assert!(
                !is_relative(path) || inside(&root, path).is_none(),
                "{path}"
            );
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
        symlink(&root, root.join("alias")).unwrap();
        let checked = inside(&root, "alias/file").unwrap();
        fs::remove_file(root.join("alias")).unwrap();
        symlink("..", root.join("alias")).unwrap();
        assert_eq!(checked, file.canonicalize().unwrap());
    }
}
