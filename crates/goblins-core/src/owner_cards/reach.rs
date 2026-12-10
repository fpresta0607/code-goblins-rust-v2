use crate::{
    harness::writable_roots,
    state::{Result as StateResult, StateError},
};
use rusqlite::Connection;
use std::{
    collections::{HashSet, VecDeque},
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    },
    path::{Component, Path, PathBuf},
};

const MAX_LINKS: usize = 40;
const MAX_NAME_BYTES: usize = 256;

type Identity = (u64, u64);

struct Mount {
    device: String,
    root: PathBuf,
    point: PathBuf,
}

pub(super) enum Walked {
    Inside,
    Outside(PathBuf),
}

/// What the agents can write, known by device and inode, so that no link, mount
/// or other spelling of a path hides that it lies there.
pub(super) struct Reach {
    roots: HashSet<Identity>,
    around_roots: HashSet<Identity>,
    mounts: Vec<Mount>,
    proc_device: u64,
}

fn identity(found: &fs::Metadata) -> Identity {
    (found.dev(), found.ino())
}

fn identity_of(path: &Path) -> Option<Identity> {
    fs::metadata(path).ok().map(|found| identity(&found))
}

pub(super) fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.".contains(&byte)
}

fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::ENOENT | libc::ENOTDIR | libc::ENAMETOOLONG)
    )
}

fn parts(path: &Path) -> impl DoubleEndedIterator<Item = OsString> {
    path.components().filter_map(|component| match component {
        Component::Normal(name) => Some(name.to_owned()),
        Component::ParentDir => Some("..".into()),
        Component::RootDir | Component::CurDir | Component::Prefix(_) => None,
    })
}

fn unescaped(field: &str) -> PathBuf {
    let mut bytes = Vec::new();
    let mut rest = field.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let octal: Vec<u8> = rest.by_ref().take(3).collect();
        let value = std::str::from_utf8(&octal)
            .ok()
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        bytes.push(value.unwrap_or(byte));
    }
    OsString::from_vec(bytes).into()
}

fn mounts() -> io::Result<Vec<Mount>> {
    Ok(fs::read_to_string("/proc/self/mountinfo")?
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(' ').skip(2);
            Some(Mount {
                device: fields.next()?.to_owned(),
                root: unescaped(fields.next()?),
                point: unescaped(fields.next()?),
            })
        })
        .collect())
}

impl Reach {
    pub(super) fn read(db: &Connection, state_dir: &Path) -> StateResult<Self> {
        let unreadable = |what: &Path, error: io::Error| {
            StateError::InvalidInput(format!(
                "{} cannot be read, so the engine cannot tell what agents write: {error}",
                what.display()
            ))
        };
        let mut roots = HashSet::new();
        let mut around_roots = HashSet::new();
        for root in writable_roots(db, state_dir)? {
            match fs::canonicalize(&root).and_then(|real| Ok((fs::metadata(&real)?, real))) {
                Ok((found, real)) => {
                    roots.insert(identity(&found));
                    around_roots.extend(real.ancestors().filter_map(identity_of));
                }
                Err(error) if is_absent(&error) => {}
                Err(error) => return Err(unreadable(&root, error)),
            }
        }
        let proc = Path::new("/proc");
        Ok(Self {
            roots,
            around_roots,
            mounts: mounts().map_err(|error| unreadable(proc, error))?,
            proc_device: fs::metadata(proc)
                .map_err(|error| unreadable(proc, error))?
                .dev(),
        })
    }

    fn is_root(&self, path: &Path) -> bool {
        identity_of(path).is_some_and(|found| self.roots.contains(&found))
    }

    /// Whether anything an agent writes lies in this folder, by its place or
    /// by a mount.
    pub(super) fn holds_a_root(&self, folder: &Path) -> bool {
        identity_of(folder).is_some_and(|found| self.around_roots.contains(&found))
            || self
                .mounts
                .iter()
                .filter(|mount| mount.point != folder && mount.point.starts_with(folder))
                .any(|mount| {
                    identity_of(&mount.point)
                        .is_some_and(|found| self.around_roots.contains(&found))
                        || matches!(self.walk(&mount.point), Ok(Walked::Inside))
                })
    }

    /// The same file as seen through another mount of its filesystem, where a
    /// folder bound from inside a root shows the root above it again.
    fn other_spellings(&self, real: &Path) -> Vec<PathBuf> {
        let Some(mount) = self
            .mounts
            .iter()
            .filter(|mount| real.starts_with(&mount.point))
            .max_by_key(|mount| mount.point.components().count())
        else {
            return Vec::new();
        };
        let Ok(inside) = real.strip_prefix(&mount.point) else {
            return Vec::new();
        };
        let in_filesystem = mount.root.join(inside);
        self.mounts
            .iter()
            .filter(|other| other.device == mount.device && other.point != mount.point)
            .filter_map(|other| {
                Some(
                    other
                        .point
                        .join(in_filesystem.strip_prefix(&other.root).ok()?),
                )
            })
            .filter(|other| identity_of(other) == identity_of(real))
            .collect()
    }

    /// Whether a name that does not exist begins with the name of something
    /// an agent writes and then punctuation, as in a list of paths.
    fn begins_inside(&self, folder: &Path, name: &OsStr) -> Result<bool, String> {
        let bytes = name.as_bytes();
        for end in 1..bytes.len().min(MAX_NAME_BYTES) {
            if is_name_byte(bytes[end]) {
                continue;
            }
            let first = folder.join(OsStr::from_bytes(&bytes[..end]));
            if fs::symlink_metadata(&first).is_ok() && matches!(self.walk(&first)?, Walked::Inside)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Walks an absolute path one step at a time, following every link, and
    /// answers whether any step lies in what an agent writes.
    pub(super) fn walk(&self, path: &Path) -> Result<Walked, String> {
        let mut pending: VecDeque<OsString> = parts(path).collect();
        let mut real = PathBuf::from("/");
        if self.is_root(&real) {
            return Ok(Walked::Inside);
        }
        let mut missing = PathBuf::new();
        let mut links = 0;
        while let Some(part) = pending.pop_front() {
            if part == ".." {
                real.pop();
                continue;
            }
            let next = real.join(&part);
            let found = match fs::symlink_metadata(&next) {
                Ok(found) => found,
                Err(error) if is_absent(&error) => {
                    if self.begins_inside(&real, &part)? {
                        return Ok(Walked::Inside);
                    }
                    missing.push(part);
                    missing.extend(pending.drain(..));
                    break;
                }
                Err(_) => {
                    return Err(format!(
                        "{} cannot be read, so the engine cannot tell who writes it",
                        next.display()
                    ));
                }
            };
            if found.is_symlink() {
                if found.dev() == self.proc_device {
                    return Err(format!(
                        "{} leads through /proc, which means something else to the process that runs",
                        path.display()
                    ));
                }
                links += 1;
                let target = fs::read_link(&next)
                    .ok()
                    .filter(|_| links <= MAX_LINKS)
                    .ok_or_else(|| format!("{} has links that do not end", path.display()))?;
                if target.is_absolute() {
                    real = PathBuf::from("/");
                }
                for part in parts(&target).rev() {
                    pending.push_front(part);
                }
            } else if self.roots.contains(&identity(&found)) {
                return Ok(Walked::Inside);
            } else {
                real = next;
            }
        }
        let is_bound_from_inside = self
            .other_spellings(&real)
            .iter()
            .any(|other| other.ancestors().any(|ancestor| self.is_root(ancestor)));
        Ok(if is_bound_from_inside {
            Walked::Inside
        } else {
            real.extend(missing.components());
            Walked::Outside(real)
        })
    }
}
