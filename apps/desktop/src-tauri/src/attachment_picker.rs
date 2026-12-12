use std::path::PathBuf;

#[cfg(target_os = "linux")]
pub fn choose(app: &tauri::AppHandle) -> Option<Vec<PathBuf>> {
    use gtk::{FileChooserAction, FileChooserDialog, ResponseType, prelude::*};

    let (sender, receiver) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let picker = FileChooserDialog::with_buttons(
            Some("Attach files"),
            None::<&gtk::Window>,
            FileChooserAction::Open,
            &[
                ("Cancel", ResponseType::Cancel),
                ("Attach", ResponseType::Accept),
            ],
        );
        picker.set_select_multiple(true);
        let paths = (picker.run() == ResponseType::Accept).then(|| picker.filenames());
        picker.close();
        let _ = sender.send(paths);
    })
    .ok()?;
    receiver.recv().ok()?
}

#[cfg(target_os = "macos")]
pub fn choose(_: &tauri::AppHandle) -> Option<Vec<PathBuf>> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", r#"const app = Application.currentApplication();
app.includeStandardAdditions = true;
JSON.stringify(app.chooseFile({withPrompt: "Attach files", multipleSelectionsAllowed: true}).map(file => file.toString()))"#])
        .output().ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice(&output.stdout).ok()
}

#[cfg(windows)]
pub fn choose(_: &tauri::AppHandle) -> Option<Vec<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};

    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_NODEREFERENCELINKS, OPENFILENAMEW,
    };

    let mut buffer = vec![0u16; 65536];
    let mut picker = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_ALLOWMULTISELECT
            | OFN_FILEMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_NODEREFERENCELINKS,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut picker) } == 0 {
        return None;
    }
    let mut parts = buffer
        .split(|unit| *unit == 0)
        .take_while(|part| !part.is_empty())
        .map(OsString::from_wide);
    let first = PathBuf::from(parts.next()?);
    let files: Vec<_> = parts.map(|name| first.join(name)).collect();
    Some(if files.is_empty() { vec![first] } else { files })
}
