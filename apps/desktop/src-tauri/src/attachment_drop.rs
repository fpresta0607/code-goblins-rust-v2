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

use crate::{Shell, connection};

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

pub fn offer(app: &AppHandle, paths: Vec<PathBuf>, x: f64, y: f64) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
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
    let _ = window.eval(format!(
        "document.elementFromPoint({x}/devicePixelRatio,{y}/devicePixelRatio)?.closest('[data-mode]')?.querySelector('textarea')?.dispatchEvent(new CustomEvent('goblins-drop',{{detail:{id}}}))"
    ));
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

#[tauri::command]
pub async fn take_attachment_drop(
    window: WebviewWindow,
    scope: CommandScope<String>,
    shell: State<'_, Shell>,
    selection: u64,
) -> Result<Response, &'static str> {
    let page = window.url().map_err(|_| UNAVAILABLE)?;
    let connected = shell.origin.lock().map_err(|_| UNAVAILABLE)?.clone();
    if window.label() != "workshop"
        || !connection::is_engine_page(&page, connected.as_ref())
        || !scope
            .allows()
            .iter()
            .any(|allowed| **allowed == page.origin().ascii_serialization())
    {
        return Err(UNAVAILABLE);
    }
    let paths = take(&shell.selection, &page, selection)?;
    tauri::async_runtime::spawn_blocking(move || collect(&paths))
        .await
        .map_err(|_| UNAVAILABLE)?
        .map(Response::new)
        .map_err(|_| INVALID)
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
            || name.contains(['\\', ':'])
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
        walk(open(&parent, OsStr::new(name), false)?, name, batch)
    }

    fn walk(file: File, name: &str, batch: &mut Batch) -> io::Result<()> {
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
            walk(open(&file, child, false)?, &relative, batch)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use std::{
        fs,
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
        walk(path, name, batch)
    }

    fn walk(path: &Path, name: &str, batch: &mut Batch) -> io::Result<()> {
        batch.check(name)?;
        let file = open(path)?;
        if !file.metadata()?.is_dir() {
            return batch.add(name, file);
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let relative = format!("{name}/{}", entry.file_name().to_str().ok_or_else(invalid)?);
            walk(&entry.path(), &relative, batch)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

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
        assert!(collect(&[src.join("../src")]).is_err());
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
        assert!(collect(&[src]).is_err());
    }
}
