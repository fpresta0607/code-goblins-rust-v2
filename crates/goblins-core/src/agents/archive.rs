use super::{AgentError, Result, failure::plain};
use flate2::read::{DeflateDecoder, GzDecoder};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) const OUT_OF_TIME: &str = "the install ran out of time and was stopped";

const MAX_UNPACKED: u64 = 4 * 1024 * 1024 * 1024;
const MAX_MEMBERS: usize = 200_000;
const MAX_NAME: u64 = 64 * 1024;
const MAX_DIRECTORY: u64 = 64 * 1024 * 1024;
const BLOCK: usize = 512;
const UNIX_HOST: u64 = 3;
const FILE_TYPE: u64 = 0o170_000;
const REGULAR: u64 = 0o100_000;
const DIRECTORY: u64 = 0o040_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Packing {
    Zip,
    TarGzip,
}

impl Packing {
    pub(super) fn of(path: &str) -> Option<Self> {
        let path = path.to_ascii_lowercase();
        if path.ends_with(".zip") {
            Some(Self::Zip)
        } else if path.ends_with(".tar.gz") {
            Some(Self::TarGzip)
        } else {
            None
        }
    }
}

fn refused(reason: &str) -> AgentError {
    AgentError::Install(format!("the archive was not unpacked: {reason}"))
}

fn shown(name: &str) -> String {
    plain(&name.chars().take(160).collect::<String>())
}

struct Unpacking<'a> {
    root: &'a Path,
    members: usize,
    bytes: u64,
    deadline: Instant,
    shutdown: tokio_util::sync::CancellationToken,
}

impl Unpacking<'_> {
    fn on_time(&self) -> Result<()> {
        if self.shutdown.is_cancelled() {
            return Err(AgentError::Install("the engine is stopping".into()));
        }
        if Instant::now() >= self.deadline {
            return Err(AgentError::Install(OUT_OF_TIME.into()));
        }
        Ok(())
    }

    fn admit(&mut self, bytes: u64) -> Result<()> {
        self.members += 1;
        self.bytes = self.bytes.saturating_add(bytes);
        if self.members > MAX_MEMBERS {
            return Err(refused("it holds more entries than an agent may take"));
        }
        if self.bytes > MAX_UNPACKED {
            return Err(refused("it unpacks to more bytes than an agent may take"));
        }
        self.on_time()
    }

    fn place(&self, name: &str) -> Result<PathBuf> {
        let parts: Vec<&str> = name
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let leaves = name.starts_with('/')
            || name.contains(['\\', '\0'])
            || parts.iter().any(|part| *part == ".." || part.contains(':'));
        if leaves {
            return Err(refused(&format!(
                "a member's name leaves the install folder: {}",
                shown(name)
            )));
        }
        Ok(self.root.join(parts.iter().collect::<PathBuf>()))
    }

    fn folder(&self, name: &str) -> Result<()> {
        let path = self.place(name)?;
        fs::create_dir_all(&path)?;
        Ok(())
    }

    fn file(
        &mut self,
        name: &str,
        executable: bool,
        size: u64,
        content: &mut impl Read,
    ) -> Result<()> {
        let path = self.place(name)?;
        if path == self.root {
            return Err(refused("a file has no name"));
        }
        if size > MAX_UNPACKED.saturating_sub(self.bytes) {
            return Err(refused("it unpacks to more bytes than an agent may take"));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::AlreadyExists => {
                    refused(&format!("a member appears twice: {}", shown(name)))
                }
                _ => error.into(),
            })?;
        let mut written = 0_u64;
        let mut buffer = vec![0_u8; 64 * 1024];
        loop {
            let read = content.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            written += read as u64;
            self.bytes += read as u64;
            if written > size {
                return Err(refused(&format!(
                    "a member holds more than it says: {}",
                    shown(name)
                )));
            }
            if self.bytes > MAX_UNPACKED {
                return Err(refused("it unpacks to more bytes than an agent may take"));
            }
            self.on_time()?;
            file.write_all(&buffer[..read])?;
        }
        if written != size {
            return Err(refused(&format!("a member is cut short: {}", shown(name))));
        }
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if executable { 0o755 } else { 0o644 };
            fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = executable;
        Ok(())
    }
}

fn little(bytes: &[u8], at: usize, width: usize) -> Result<u64> {
    let field = bytes
        .get(at..at + width)
        .ok_or_else(|| refused("its zip directory is cut short"))?;
    Ok(field
        .iter()
        .rev()
        .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte)))
}

fn utf8(name: &[u8]) -> Result<&str> {
    std::str::from_utf8(name).map_err(|_| refused("a member's name is not UTF-8"))
}

fn unzip(mut file: fs::File, into: &mut Unpacking) -> Result<()> {
    let length = file.metadata()?.len();
    let tail_length = length.min(65_557);
    file.seek(SeekFrom::Start(length - tail_length))?;
    let mut tail = vec![0_u8; usize::try_from(tail_length).unwrap_or_default()];
    file.read_exact(&mut tail)?;
    let end = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|at| tail[*at..*at + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or_else(|| refused("it is not a zip archive"))?;
    let count = little(&tail, end + 10, 2)?;
    let directory_size = little(&tail, end + 12, 4)?;
    let directory_offset = little(&tail, end + 16, 4)?;
    if count == 0xffff || directory_offset == 0xffff_ffff || directory_size == 0xffff_ffff {
        return Err(refused("it uses zip64, which is not supported"));
    }
    if directory_size > MAX_DIRECTORY {
        return Err(refused("its zip directory is too large"));
    }
    file.seek(SeekFrom::Start(directory_offset))?;
    let mut directory = Vec::new();
    (&mut file)
        .take(directory_size)
        .read_to_end(&mut directory)?;
    let mut at = 0_usize;
    for _ in 0..count {
        into.admit(0)?;
        if little(&directory, at, 4)? != 0x0201_4b50 {
            return Err(refused("its zip directory is damaged"));
        }
        let made_by = little(&directory, at + 4, 2)?;
        let flags = little(&directory, at + 8, 2)?;
        let method = little(&directory, at + 10, 2)?;
        let packed = little(&directory, at + 20, 4)?;
        let size = little(&directory, at + 24, 4)?;
        let name_length = usize::try_from(little(&directory, at + 28, 2)?).unwrap_or(usize::MAX);
        let extra_length = usize::try_from(little(&directory, at + 30, 2)?).unwrap_or(usize::MAX);
        let comment_length = usize::try_from(little(&directory, at + 32, 2)?).unwrap_or(usize::MAX);
        let attributes = little(&directory, at + 38, 4)?;
        let local = little(&directory, at + 42, 4)?;
        let name = directory
            .get(at + 46..at + 46 + name_length)
            .ok_or_else(|| refused("its zip directory is cut short"))?;
        let name = utf8(name)?;
        at += 46 + name_length + extra_length + comment_length;
        if packed == 0xffff_ffff || size == 0xffff_ffff || local == 0xffff_ffff {
            return Err(refused("it uses zip64, which is not supported"));
        }
        if flags & 1 != 0 {
            return Err(refused("a member is encrypted"));
        }
        let mode = attributes >> 16;
        let unix = (made_by >> 8) == UNIX_HOST && mode != 0;
        let kind = mode & FILE_TYPE;
        if unix && kind != REGULAR && kind != DIRECTORY {
            return Err(refused(&format!(
                "a member is a link or a special file: {}",
                shown(name)
            )));
        }
        if name.ends_with('/') || (unix && kind == DIRECTORY) {
            into.folder(name)?;
            continue;
        }
        file.seek(SeekFrom::Start(local))?;
        let mut header = [0_u8; 30];
        file.read_exact(&mut header)?;
        if little(&header, 0, 4)? != 0x0403_4b50 {
            return Err(refused("a zip member is damaged"));
        }
        let skip = little(&header, 26, 2)? + little(&header, 28, 2)?;
        file.seek(SeekFrom::Current(i64::try_from(skip).unwrap_or_default()))?;
        let mut data = (&mut file).take(packed);
        let executable = unix && mode & 0o111 != 0;
        match method {
            0 if packed == size => into.file(name, executable, size, &mut data)?,
            8 => into.file(name, executable, size, &mut DeflateDecoder::new(data))?,
            _ => {
                return Err(refused(&format!(
                    "a member is compressed in a way that is not supported: {}",
                    shown(name)
                )));
            }
        }
    }
    Ok(())
}

fn text(field: &[u8]) -> &[u8] {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    &field[..end]
}

fn octal(field: &[u8]) -> Result<u64> {
    if field.first().is_some_and(|byte| byte & 0x80 != 0) {
        return Err(refused("a member is too large to describe in octal"));
    }
    let digits = std::str::from_utf8(text(field)).unwrap_or("?");
    let digits = digits.trim_matches([' ', '\0']);
    if digits.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(digits, 8).map_err(|_| refused("a tar header field is not a number"))
}

fn fill(source: &mut impl Read, buffer: &mut [u8]) -> Result<bool> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = source.read(&mut buffer[filled..])?;
        if read == 0 {
            return if filled == 0 {
                Ok(false)
            } else {
                Err(refused("its tar stream is cut short"))
            };
        }
        filled += read;
    }
    Ok(true)
}

fn padding(source: &mut impl Read, size: u64) -> Result<()> {
    let left = size.next_multiple_of(BLOCK as u64) - size;
    let mut skipped = [0_u8; BLOCK];
    fill(
        source,
        &mut skipped[..usize::try_from(left).unwrap_or_default()],
    )?;
    Ok(())
}

fn record(source: &mut impl Read, size: u64) -> Result<Vec<u8>> {
    if size > MAX_NAME {
        return Err(refused("a member's name record is too long"));
    }
    let mut kept = vec![0_u8; usize::try_from(size).unwrap_or_default()];
    fill(source, &mut kept)?;
    padding(source, size)?;
    Ok(kept)
}

#[derive(Default)]
struct Extended {
    path: Option<String>,
    size: Option<u64>,
}

fn pax(records: &[u8]) -> Result<Extended> {
    let mut extended = Extended::default();
    for line in utf8(records)?.lines() {
        let Some((_, entry)) = line.split_once(' ') else {
            continue;
        };
        if let Some(path) = entry.strip_prefix("path=") {
            extended.path = Some(path.to_owned());
        } else if let Some(size) = entry.strip_prefix("size=") {
            extended.size = Some(
                size.parse()
                    .map_err(|_| refused("a member's size is not a number"))?,
            );
        }
    }
    Ok(extended)
}

fn untar(source: &mut impl Read, into: &mut Unpacking) -> Result<()> {
    let mut header = [0_u8; BLOCK];
    let mut extended = Extended::default();
    loop {
        if !fill(source, &mut header)? || header.iter().all(|byte| *byte == 0) {
            return Ok(());
        }
        let expected = octal(&header[148..156])?;
        let sum: u64 = header
            .iter()
            .enumerate()
            .map(|(at, byte)| {
                u64::from(if (148..156).contains(&at) {
                    b' '
                } else {
                    *byte
                })
            })
            .sum();
        if sum != expected {
            return Err(refused("a tar header is damaged"));
        }
        let size = extended.size.take().unwrap_or(octal(&header[124..136])?);
        let kind = header[156];
        into.admit(if matches!(kind, b'L' | b'x' | b'g') {
            size
        } else {
            0
        })?;
        let name = match extended.path.take() {
            Some(path) => path,
            None => {
                let short = utf8(text(&header[..100]))?;
                let prefix = if header[257..263] == *b"ustar\0" {
                    utf8(text(&header[345..500]))?
                } else {
                    ""
                };
                if prefix.is_empty() {
                    short.to_owned()
                } else {
                    format!("{prefix}/{short}")
                }
            }
        };
        match kind {
            b'L' => extended.path = Some(utf8(text(&record(source, size)?))?.to_owned()),
            b'x' => extended = pax(&record(source, size)?)?,
            b'g' => {
                record(source, size)?;
            }
            b'0' | 0 | b'7' => {
                let executable = octal(&header[100..108])? & 0o111 != 0;
                into.file(&name, executable, size, &mut source.by_ref().take(size))?;
                padding(source, size)?;
            }
            b'5' if size == 0 => into.folder(&name)?,
            _ => {
                return Err(refused(&format!(
                    "a member is a link or a special file: {}",
                    shown(&name)
                )));
            }
        }
    }
}

pub(super) fn unpack(
    packing: Packing,
    archive: fs::File,
    into: &Path,
    deadline: Instant,
    shutdown: tokio_util::sync::CancellationToken,
) -> Result<()> {
    let mut unpacking = Unpacking {
        root: into,
        members: 0,
        bytes: 0,
        deadline,
        shutdown,
    };
    match packing {
        Packing::Zip => unzip(archive, &mut unpacking),
        Packing::TarGzip => untar(&mut GzDecoder::new(archive), &mut unpacking),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(name: &str, kind: u8, size: u64) -> Vec<u8> {
        let mut block = vec![0_u8; BLOCK];
        block[..name.len()].copy_from_slice(name.as_bytes());
        block[100..107].copy_from_slice(b"0000755");
        let size = format!("{size:011o}");
        block[124..135].copy_from_slice(size.as_bytes());
        block[156] = kind;
        block[257..263].copy_from_slice(b"ustar\0");
        block[148..156].copy_from_slice(b"        ");
        let sum: u64 = block.iter().map(|byte| u64::from(*byte)).sum();
        block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        block
    }

    fn tar(members: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut stream = Vec::new();
        for (name, kind, data) in members {
            stream.extend(header(name, *kind, data.len() as u64));
            stream.extend_from_slice(data);
            stream.resize(stream.len().div_ceil(BLOCK) * BLOCK, 0);
        }
        stream.resize(stream.len() + 2 * BLOCK, 0);
        stream
    }

    fn unpacked(stream: &[u8]) -> (tempfile::TempDir, Result<()>) {
        let folder = tempfile::tempdir().unwrap();
        let mut unpacking = Unpacking {
            root: folder.path(),
            members: 0,
            bytes: 0,
            shutdown: Default::default(),
            deadline: Instant::now() + std::time::Duration::from_secs(60),
        };
        let mut reader = stream;
        let result = untar(&mut reader, &mut unpacking);
        (folder, result)
    }

    #[test]
    fn plain_files_and_folders_are_written_and_links_or_escapes_are_refused() {
        let (folder, result) = unpacked(&tar(&[
            ("./", b'5', b""),
            ("bin/", b'5', b""),
            ("bin/agent", b'0', b"#!/bin/sh\n"),
        ]));
        result.unwrap();
        assert_eq!(
            fs::read(folder.path().join("bin/agent")).unwrap(),
            b"#!/bin/sh\n"
        );
        for bad in [
            tar(&[("bin/agent", b'2', b"")]),
            tar(&[("bin/agent", b'1', b"")]),
            tar(&[("../escape", b'0', b"x")]),
            tar(&[("/etc/passwd", b'0', b"x")]),
            tar(&[("bin/../../escape", b'0', b"x")]),
            tar(&[("dev/null", b'3', b"")]),
            tar(&[("twice", b'0', b"a"), ("twice", b'0', b"b")]),
            tar(&[("c:\\windows", b'0', b"x")]),
        ] {
            let (_folder, result) = unpacked(&bad);
            assert!(result.is_err());
        }
    }

    #[test]
    fn a_long_name_record_is_checked_like_any_other_name() {
        for escaping in [
            tar(&[
                ("././@LongLink", b'L', b"../../escape\0"),
                ("short", b'0', b"x"),
            ]),
            tar(&[
                ("pax", b'x', b"25 path=../../outside/x\n"),
                ("short", b'0', b"x"),
            ]),
        ] {
            let (folder, result) = unpacked(&escaping);
            assert!(result.is_err());
            assert!(!folder.path().join("short").exists());
        }
    }

    fn zip(members: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut archive = Vec::new();
        let mut directory = Vec::new();
        for (name, mode, data) in members {
            let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
            packed.write_all(data).unwrap();
            let packed = packed.finish().unwrap();
            let sizes = [packed.len() as u32, data.len() as u32];
            let offset = archive.len() as u32;
            archive.extend(0x0403_4b50_u32.to_le_bytes());
            archive.extend([20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            sizes
                .iter()
                .for_each(|size| archive.extend(size.to_le_bytes()));
            archive.extend((name.len() as u16).to_le_bytes());
            archive.extend([0, 0]);
            archive.extend(name.as_bytes());
            archive.extend(&packed);
            directory.extend(0x0201_4b50_u32.to_le_bytes());
            directory.extend([20, 3, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            sizes
                .iter()
                .for_each(|size| directory.extend(size.to_le_bytes()));
            directory.extend((name.len() as u16).to_le_bytes());
            directory.extend([0, 0, 0, 0, 0, 0, 0, 0]);
            directory.extend((mode << 16).to_le_bytes());
            directory.extend(offset.to_le_bytes());
            directory.extend(name.as_bytes());
        }
        let start = archive.len() as u32;
        let count = (members.len() as u16).to_le_bytes();
        archive.extend(&directory);
        archive.extend(0x0605_4b50_u32.to_le_bytes());
        archive.extend([0, 0, 0, 0]);
        archive.extend(count);
        archive.extend(count);
        archive.extend((directory.len() as u32).to_le_bytes());
        archive.extend(start.to_le_bytes());
        archive.extend([0, 0]);
        archive
    }

    fn unzipped(members: &[(&str, u32, &[u8])]) -> (tempfile::TempDir, Result<()>) {
        let folder = tempfile::tempdir().unwrap();
        let archive = folder.path().join("agent.zip");
        fs::write(&archive, zip(members)).unwrap();
        let into = folder.path().join("into");
        fs::create_dir(&into).unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        let result = unpack(
            Packing::Zip,
            fs::File::open(&archive).unwrap(),
            &into,
            deadline,
            Default::default(),
        );
        (folder, result)
    }

    #[test]
    fn a_zip_is_written_by_the_reader_that_checks_it() {
        let (folder, result) = unzipped(&[
            ("bin/", 0o040_755, b""),
            ("bin/agent", 0o100_755, b"#!/bin/sh\n"),
        ]);
        result.unwrap();
        let program = folder.path().join("into/bin/agent");
        assert_eq!(fs::read(&program).unwrap(), b"#!/bin/sh\n");
        #[cfg(unix)]
        assert_ne!(
            std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&program).unwrap().permissions())
                & 0o111,
            0
        );
        for bad in [
            [("bin/agent", 0o120_777, b"/etc/passwd".as_slice())],
            [("../agent", 0o100_644, b"x".as_slice())],
        ] {
            let (folder, result) = unzipped(&bad);
            assert!(result.is_err());
            assert!(!folder.path().join("agent").exists());
        }
    }

    #[test]
    fn cancellation_stops_unpack_before_the_next_member() {
        let folder = tempfile::tempdir().unwrap();
        let mut unpacking = Unpacking {
            root: folder.path(),
            members: 0,
            bytes: 0,
            deadline: Instant::now() + std::time::Duration::from_secs(60),
            shutdown: Default::default(),
        };
        unpacking.admit(1).unwrap();
        unpacking.shutdown.cancel();

        assert!(
            unpacking
                .admit(1)
                .unwrap_err()
                .to_string()
                .contains("stopping")
        );
    }

    #[test]
    fn records_count_against_the_budget_and_the_deadline_stops_the_reader() {
        let endless: Vec<(&str, u8, &[u8])> = vec![("global", b'g', b"10 a=bcdef\n"); 64];
        let stream = tar(&endless);
        let folder = tempfile::tempdir().unwrap();
        let mut over_budget = Unpacking {
            root: folder.path(),
            members: MAX_MEMBERS - 10,
            bytes: 0,
            shutdown: Default::default(),
            deadline: Instant::now() + std::time::Duration::from_secs(60),
        };
        let mut late = Unpacking {
            root: folder.path(),
            members: 0,
            bytes: 0,
            shutdown: Default::default(),
            deadline: Instant::now(),
        };

        let counted = untar(&mut stream.as_slice(), &mut over_budget).unwrap_err();
        let stopped = untar(&mut stream.as_slice(), &mut late).unwrap_err();

        assert!(counted.to_string().contains("more entries"), "{counted}");
        assert!(stopped.to_string().contains("ran out of time"), "{stopped}");
    }

    #[test]
    fn a_damaged_header_or_a_member_past_the_limit_is_refused() {
        let mut damaged = tar(&[("agent", b'0', b"x")]);
        damaged[0] = b'b';
        let mut huge = header("big", b'0', MAX_UNPACKED + 1);
        huge.resize(BLOCK * 4, 0);
        for stream in [damaged, huge] {
            let (_folder, result) = unpacked(&stream);
            assert!(result.is_err());
        }
    }
}
