use std::{
    fs::File,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use tauri::{
    AppHandle, Manager, State, Url, WebviewWindow,
    ipc::{CommandScope, Response},
};

use crate::{Shell, connection, dialog};

const MAX_FILES: usize = 8;
const MAX_BYTES: u64 = 20 * 1024 * 1024;
const UNAVAILABLE: &str = "Not added: drop the selection again";
const INVALID: &str =
    "Not added: choose up to eight regular files without links, each at most 20 MiB";

pub struct Selection {
    id: u64,
    page: Url,
    at: Instant,
    paths: Vec<PathBuf>,
}

#[cfg(target_os = "linux")]
pub fn observe_drag(
    webview: &webkit2gtk::WebView,
    internal: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use gtk::prelude::*;
    let started_here = internal.clone();
    webview.connect_drag_begin(move |_, _| started_here.store(true, Ordering::Release));
    webview.connect_drag_data_received(move |_, context, _, _, _, _, _| {
        internal.store(
            context.drag_get_source_widget().is_some(),
            Ordering::Release,
        );
    });
}

pub fn offer(app: &AppHandle, paths: Vec<PathBuf>, x: f64, y: f64) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    #[cfg(target_os = "linux")]
    if app.state::<Shell>().internal_drag.load(Ordering::Acquire) {
        return;
    }
    let Some(window) = app.get_webview_window("workshop") else {
        return;
    };
    let Ok(page) = window.url() else { return };
    let shell = app.state::<Shell>();
    let Ok(origin) = shell.origin.lock() else {
        return;
    };
    if !connection::is_engine_page(&page, origin.as_ref()) {
        return;
    }
    drop(origin);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let Ok(mut pending) = shell.selection.lock() else {
        return;
    };
    *pending = Some(Selection {
        id,
        page,
        at: Instant::now(),
        paths,
    });
    drop(pending);
    let scale = if cfg!(windows) {
        window.scale_factor().unwrap_or(0.0)
    } else {
        1.0
    };
    let Some((x, y)) = drop_point(x, y, scale) else {
        return;
    };
    let _ = window.eval(format!(
        "document.elementFromPoint({x},{y})?.closest('[data-mode]')?.querySelector('textarea')?.dispatchEvent(new CustomEvent('goblins-drop',{{detail:{id}}}))"
    ));
}

fn drop_point(x: f64, y: f64, scale: f64) -> Option<(f64, f64)> {
    let divisor = if cfg!(windows) { scale } else { 1.0 };
    (divisor > 0.0 && x.is_finite() && y.is_finite()).then_some((x / divisor, y / divisor))
}

fn take(
    pending: &Mutex<Option<Selection>>,
    page: &Url,
    id: u64,
) -> Result<Vec<PathBuf>, &'static str> {
    let mut pending = pending.lock().map_err(|_| UNAVAILABLE)?;
    pending
        .take_if(|entry| {
            entry.id == id && entry.page == *page && entry.at.elapsed() < Duration::from_secs(5)
        })
        .map(|entry| entry.paths)
        .ok_or(UNAVAILABLE)
}

fn authorized<'a>(
    label: &str,
    page: &Url,
    connected: Option<&Url>,
    mut allowed: impl Iterator<Item = &'a str>,
) -> bool {
    let origin = page.origin().ascii_serialization();
    label == "workshop"
        && connection::is_engine_page(page, connected)
        && allowed.any(|item| item == origin)
}

fn confirmed(
    paths: &[PathBuf],
    ask: impl FnOnce(&dialog::Prompt) -> bool,
) -> Result<Vec<u8>, &'static str> {
    if paths.is_empty() || paths.len() > MAX_FILES {
        return Err(INVALID);
    }
    let mut body = String::from("Attach these files and folder contents to this chat?\n");
    for path in paths {
        let name = path.to_str().ok_or(INVALID)?;
        if !path.is_absolute()
            || name.chars().any(|ch| {
                ch.is_control() || matches!(ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return Err(INVALID);
        }
        #[cfg(windows)]
        if name.starts_with(r"\\") && !name.starts_with(r"\\?\") {
            return Err("Share unsupported");
        }
        body.push('\n');
        body.push_str(name);
    }
    if !ask(&dialog::Prompt {
        title: "Attach files",
        body,
        confirm: Some("Attach"),
    }) {
        return Err("Attachment cancelled");
    }
    collect(paths).map_err(|_| INVALID)
}

#[tauri::command]
pub async fn take_attachment_drop(
    window: WebviewWindow,
    scope: CommandScope<String>,
    shell: State<'_, Shell>,
    selection: Option<u64>,
) -> Result<Response, &'static str> {
    let page = window.url().map_err(|_| UNAVAILABLE)?;
    let connected = shell.origin.lock().map_err(|_| UNAVAILABLE)?.clone();
    if !authorized(
        window.label(),
        &page,
        connected.as_ref(),
        scope.allows().iter().map(|entry| entry.as_str()),
    ) {
        return Err(UNAVAILABLE);
    }
    let paths = selection
        .map(|id| take(&shell.selection, &page, id))
        .transpose()?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let paths = match paths {
            Some(paths) => paths,
            None => crate::attachment_picker::choose(&app).ok_or("Attachment cancelled")?,
        };
        confirmed(&paths, |prompt| dialog::ask(&app, prompt)).map(Response::new)
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

#[derive(Default)]
struct Batch {
    data: Vec<u8>,
    files: usize,
    entries: usize,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}

fn collect(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    let mut batch = Batch::default();
    if paths.len() > MAX_FILES {
        return Err(invalid());
    }
    for path in paths {
        if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
            return Err(invalid());
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(invalid)?;
        let before = batch.files;
        platform::visit(path, name, &mut batch)?;
        if before == batch.files {
            return Err(invalid());
        }
    }
    if batch.files == 0 {
        return Err(invalid());
    }
    Ok(batch.data)
}

impl Batch {
    fn check(&mut self, name: &str) -> io::Result<()> {
        self.entries += 1;
        if self.entries > 512
            || name.len() > 255
            || name.contains('\\')
            || matches!(name.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..])
            || name.chars().any(char::is_control)
            || name.split('/').count() > 32
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn add(&mut self, name: &str, file: File) -> io::Result<()> {
        let metadata = file.metadata()?;
        let size = metadata.len();
        if !metadata.is_file() || !(1..=MAX_BYTES).contains(&size) || self.files >= MAX_FILES {
            return Err(invalid());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.nlink() != 1 {
                return Err(invalid());
            }
        }
        self.files += 1;
        self.data.push(name.len() as u8);
        self.data.extend_from_slice(name.as_bytes());
        self.data.extend_from_slice(&(size as u32).to_le_bytes());
        let read = file.take(size + 1).read_to_end(&mut self.data)?;
        if read as u64 != size {
            return Err(invalid());
        }
        Ok(())
    }
}

#[cfg(unix)]
mod platform {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat};

    use super::*;

    fn open(parent: &File, name: &OsStr, directory_only: bool) -> io::Result<File> {
        let seen = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let mut flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        match FileType::from_raw_mode(seen.st_mode) {
            FileType::Directory => flags |= OFlags::DIRECTORY,
            FileType::RegularFile if !directory_only => (),
            _ => return Err(invalid()),
        }
        let file = File::from(openat(parent, name, flags, Mode::empty())?);
        let opened = rustix::fs::fstat(&file)?;
        if (opened.st_dev, opened.st_ino) != (seen.st_dev, seen.st_ino) {
            return Err(invalid());
        }
        Ok(file)
    }

    pub(super) fn visit(path: &Path, name: &str, batch: &mut Batch) -> io::Result<()> {
        let mut parent = File::open("/")?;
        for part in path.parent().ok_or_else(invalid)?.components().skip(1) {
            parent = open(&parent, part.as_os_str(), true)?;
        }
        let root = open(&parent, OsStr::new(name), false)?;
        let device = rustix::fs::fstat(&root)?.st_dev;
        walk(root, name, batch, device)
    }

    #[test]
    fn an_entry_replaced_after_opening_the_parent_cannot_redirect_the_walk() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let parent = File::open(root.path()).unwrap();
        let entry = root.path().join("entry");
        std::fs::write(&entry, "inside").unwrap();
        let child = Dir::read_from(&parent)
            .unwrap()
            .map(Result::unwrap)
            .find(|child| child.file_name().to_bytes() == b"entry")
            .unwrap();
        std::fs::remove_file(&entry).unwrap();
        symlink(root.path(), &entry).unwrap();
        assert!(
            open(
                &parent,
                OsStr::from_bytes(child.file_name().to_bytes()),
                false
            )
            .is_err()
        );
        let device = rustix::fs::fstat(&parent).unwrap().st_dev;
        assert!(walk(parent, "folder", &mut Batch::default(), device ^ 1).is_err());
    }

    fn walk(file: File, name: &str, batch: &mut Batch, device: libc::dev_t) -> io::Result<()> {
        if rustix::fs::fstat(&file)?.st_dev != device {
            return Err(invalid());
        }
        batch.check(name)?;
        if !file.metadata()?.is_dir() {
            return batch.add(name, file);
        }
        for entry in Dir::read_from(&file)? {
            let entry = entry?;
            let child = OsStr::from_bytes(entry.file_name().to_bytes());
            if child == "." || child == ".." {
                continue;
            }
            let relative = format!("{name}/{}", child.to_str().ok_or_else(invalid)?);
            walk(open(&file, child, false)?, &relative, batch, device)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        fs,
        os::windows::ffi::OsStringExt,
        os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
        path::Prefix,
    };

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, GetFileInformationByHandle,
    };

    use super::*;

    fn final_path(file: &File) -> io::Result<PathBuf> {
        use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
        let mut path = vec![0u16; 32768];
        let length = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                path.as_mut_ptr(),
                path.len() as u32,
                0,
            )
        } as usize;
        if length == 0 || length >= path.len() {
            return Err(invalid());
        }
        Ok(std::ffi::OsString::from_wide(&path[..length]).into())
    }

    fn open(path: &Path) -> io::Result<File> {
        let file = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let metadata = file.metadata()?;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid());
        }
        if metadata.is_file() {
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
                return Err(io::Error::last_os_error());
            }
            if info.nNumberOfLinks != 1 {
                return Err(invalid());
            }
        }
        Ok(file)
    }

    pub(super) fn visit(path: &Path, name: &str, batch: &mut Batch) -> io::Result<()> {
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(invalid());
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
            return Err(invalid());
        }
        let mut parents = Vec::new();
        for parent in path
            .ancestors()
            .skip(1)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            parents.push(open(parent)?);
        }
        let file = open(path)?;
        let root = final_path(&file)?;
        walk(path, file, name, &root, batch)
    }

    fn walk(path: &Path, file: File, name: &str, root: &Path, batch: &mut Batch) -> io::Result<()> {
        batch.check(name)?;
        if !final_path(&file)?.starts_with(root) {
            return Err(invalid());
        }
        if !file.metadata()?.is_dir() {
            return batch.add(name, file);
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let relative = format!("{name}/{}", entry.file_name().to_str().ok_or_else(invalid)?);
            let child = entry.path();
            walk(&child, open(&child)?, &relative, root, batch)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a native GTK display"]
    fn a_webview_uri_list_is_an_internal_drag() {
        use gtk::{gdk, prelude::*};
        use std::sync::{Arc, atomic::AtomicBool};
        use webkit2gtk::{LoadEvent, WebView, WebViewExt};

        gtk::init().unwrap();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.txt");
        fs::write(&path, "fixture").unwrap();
        let uri = Url::from_file_path(&path).unwrap();
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let page = WebView::new();
        window.add(&page);
        window.show_all();
        let internal = Arc::new(AtomicBool::new(false));
        observe_drag(&page, internal.clone());
        page.connect_load_changed(|_, event| {
            if event == LoadEvent::Finished {
                gtk::main_quit();
            }
        });
        page.load_html(
            &format!(r#"<a draggable="true" href="{uri}">Fixture</a>"#),
            None,
        );
        gtk::main();
        let targets = gtk::TargetList::new(&[gtk::TargetEntry::new(
            "text/uri-list",
            gtk::TargetFlags::empty(),
            2,
        )]);
        let context = page
            .drag_begin_with_coordinates(&targets, gdk::DragAction::COPY, 1, None, 1, 1)
            .unwrap();
        assert!(context.drag_get_source_widget().is_some());
        assert!(internal.load(Ordering::Acquire));
        context.drag_cancel();
        assert_eq!(confirmed(&[path], |_| false), Err("Attachment cancelled"));
        window.close();
    }

    #[test]
    fn a_drop_needs_the_workshop_scope_and_a_live_selection() {
        let page = Url::parse("http://127.0.0.1:49212/").unwrap();
        let other = Url::parse("http://127.0.0.1:49213/").unwrap();
        let origin = page.origin().ascii_serialization();
        let allows =
            |label, connected, scoped| authorized(label, &page, connected, std::iter::once(scoped));
        assert!(allows("workshop", Some(&page), &origin));
        assert!(!allows("other", Some(&page), &origin));
        assert!(!allows("workshop", None, &origin));
        assert!(!allows("workshop", Some(&other), &origin));
        assert!(!allows("workshop", Some(&page), ""));
        let expired = Mutex::new(Some(Selection {
            id: 1,
            page: page.clone(),
            at: Instant::now() - Duration::from_secs(6),
            paths: vec![],
        }));
        assert!(take(&expired, &page, 1).is_err());
    }

    #[test]
    fn scaled_drop_positions_stay_on_the_intended_composer() {
        let expected = if cfg!(windows) {
            (200.0, 300.0)
        } else {
            (400.0, 600.0)
        };
        assert_eq!(drop_point(400.0, 600.0, 2.0), Some(expected));
    }

    #[test]
    fn declining_lists_the_full_selection_and_never_opens_it() {
        let root = tempfile::tempdir().unwrap();
        let paths = [root.path().join("one"), root.path().join("two")];
        let result = confirmed(&paths, |prompt| {
            for path in &paths {
                assert!(prompt.body.contains(path.to_str().unwrap()));
            }
            false
        });
        assert_eq!(result, Err("Attachment cancelled"));
        assert_eq!(confirmed(&paths, |_| true), Err(INVALID));
    }

    #[test]
    fn excessive_depth_and_directory_counts_are_refused_even_with_one_file() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let deep = root.join("deep");
        let last = deep.join("a/".repeat(31));
        fs::create_dir_all(&last).unwrap();
        fs::write(last.join("note"), "inside").unwrap();
        assert!(collect(&[deep]).is_err());

        let wide = root.join("wide");
        fs::create_dir(&wide).unwrap();
        fs::write(wide.join("note"), "inside").unwrap();
        for index in 0..511 {
            fs::create_dir(wide.join(index.to_string())).unwrap();
        }
        assert!(collect(&[wide]).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_fifo_and_a_link_swapped_in_during_confirmation_are_refused() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let src = root.join("src");
        let entry = src.join("note");
        fs::create_dir(&src).unwrap();
        fs::write(&entry, "inside").unwrap();
        let result = confirmed(std::slice::from_ref(&src), |_| {
            fs::remove_file(&entry).unwrap();
            symlink(&root, &entry).unwrap();
            true
        });
        assert_eq!(result, Err(INVALID));
        fs::remove_file(&entry).unwrap();
        rustix::fs::mkfifoat(rustix::fs::CWD, &entry, rustix::fs::Mode::RUSR).unwrap();
        assert!(collect(&[src]).is_err());
    }

    #[test]
    fn nested_files_have_relative_names_and_little_endian_lengths() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().canonicalize().unwrap().join("src");
        fs::create_dir_all(src.join("lib")).unwrap();
        fs::write(src.join("lib/data"), [1, 0, 2]).unwrap();

        assert_eq!(
            collect(&[src]).unwrap(),
            b"\x0csrc/lib/data\x03\0\0\0\x01\0\x02"
        );
    }

    #[test]
    fn empty_oversized_and_excess_selections_are_refused_whole() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().canonicalize().unwrap().join("src");
        fs::create_dir(&src).unwrap();
        let read = || collect(std::slice::from_ref(&src));
        assert!(read().is_err());
        let file = File::create(src.join("data")).unwrap();
        file.set_len(MAX_BYTES + 1).unwrap();
        drop(file);
        assert!(read().is_err());
        for number in 0..MAX_FILES {
            fs::write(src.join(number.to_string()), "same").unwrap();
        }
        fs::write(src.join("data"), "extra").unwrap();
        assert!(read().is_err());
        fs::remove_file(src.join("data")).unwrap();
        assert!(read().is_ok());
        let mut traversal = src.into_os_string();
        traversal.push(std::path::MAIN_SEPARATOR_STR);
        traversal.push("..");
        traversal.push(std::path::MAIN_SEPARATOR_STR);
        traversal.push("src");
        assert!(collect(&[traversal.into()]).is_err());
    }

    #[test]
    fn only_the_offered_page_can_take_the_latest_drop_once() {
        let page = Url::parse("http://127.0.0.1:49212/").unwrap();
        let other = Url::parse("http://127.0.0.1:49213/").unwrap();
        let pending = Mutex::new(Some(Selection {
            id: 4,
            page: page.clone(),
            at: Instant::now(),
            paths: vec![PathBuf::from("src")],
        }));

        assert!(take(&pending, &page, 3).is_err());
        assert!(take(&pending, &other, 4).is_err());
        assert_eq!(take(&pending, &page, 4).unwrap(), [PathBuf::from("src")]);
        assert!(take(&pending, &page, 4).is_err());
    }

    #[test]
    fn a_second_name_for_an_outside_file_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let src = root.join("src");
        let outside = root.join("outside");
        fs::create_dir(&src).unwrap();
        fs::write(&outside, "outside").unwrap();
        fs::hard_link(outside, src.join("linked")).unwrap();
        assert!(collect(&[src]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_cycles_and_replacements_after_selection_are_refused() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let src = root.join("src");
        let outside = root.join("outside");
        let selected = src.join("picked");
        fs::create_dir(&src).unwrap();
        fs::write(&outside, "outside").unwrap();
        fs::write(&selected, "inside").unwrap();
        let page = Url::parse("http://127.0.0.1:49212/").unwrap();
        let pending = Mutex::new(Some(Selection {
            id: 4,
            page: page.clone(),
            at: Instant::now(),
            paths: vec![selected.clone()],
        }));
        fs::remove_file(&selected).unwrap();
        symlink(&outside, &selected).unwrap();
        assert!(collect(&take(&pending, &page, 4).unwrap()).is_err());
        assert!(collect(std::slice::from_ref(&src)).is_err());
        fs::remove_file(&selected).unwrap();
        for target in [&root, &src] {
            symlink(target, &selected).unwrap();
            assert!(collect(std::slice::from_ref(&src)).is_err());
            assert!(collect(&[selected.join("outside")]).is_err());
            fs::remove_file(&selected).unwrap();
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_linux_share_explains_why_it_was_refused() {
        let paths = [PathBuf::from(r"\\wsl.localhost\Ubuntu\home\src")];
        assert_eq!(
            confirmed(&paths, |_| panic!("no share access")),
            Err("Share unsupported")
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_never_used_as_a_folder_or_parent() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside");
        let src = root.path().join("src");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("note"), "outside").unwrap();
        let status = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J", "src", "outside"])
            .current_dir(root.path())
            .status()
            .unwrap();
        assert!(status.success());
        assert!(collect(&[src.join("note")]).is_err());
        assert!(collect(&[root.path().to_path_buf()]).is_err());
        assert!(collect(&[src]).is_err());
    }
}
