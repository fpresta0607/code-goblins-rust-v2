use super::{AgentError, Result};
use std::{io::Read, path::Path, process::Stdio};
use tokio::io::{AsyncRead, AsyncReadExt};

pub(super) const MAX_UNPACKED: u64 = 4 * 1024 * 1024 * 1024;
const MAX_MEMBERS: usize = 200_000;
const MAX_NAME: u64 = 64 * 1024;
const BLOCK: usize = 512;
const UNIX_HOST: u16 = 3;
const FILE_TYPE: u32 = 0o170_000;
const REGULAR: u32 = 0o100_000;
const DIRECTORY: u32 = 0o040_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Packing {
    Zip,
    Tar,
    Gzip,
    Xz,
    Bzip2,
}

impl Packing {
    pub(super) fn of(path: &str) -> Option<Self> {
        let path = path.to_ascii_lowercase();
        [
            (".zip", Self::Zip),
            (".tar.gz", Self::Gzip),
            (".tgz", Self::Gzip),
            (".tar.xz", Self::Xz),
            (".tar.bz2", Self::Bzip2),
            (".tar", Self::Tar),
        ]
        .into_iter()
        .find_map(|(suffix, packing)| path.ends_with(suffix).then_some(packing))
    }

    pub(super) fn decompressor(self) -> Option<&'static str> {
        match self {
            Self::Gzip => Some("gzip"),
            Self::Xz => Some("xz"),
            Self::Bzip2 => Some("bzip2"),
            Self::Zip | Self::Tar => None,
        }
    }
}

fn refused(reason: String) -> AgentError {
    AgentError::Install(format!("the archive was not unpacked: {reason}"))
}

#[derive(Default)]
struct Budget {
    members: usize,
    bytes: u64,
}

impl Budget {
    fn admit(&mut self, name: &str, directory: bool, size: u64) -> Result<()> {
        let unsafe_name = name.is_empty()
            || name.starts_with(['/', '\\'])
            || name.as_bytes().get(1) == Some(&b':')
            || name.contains('\0')
            || name.split(['/', '\\']).any(|part| part == "..");
        if unsafe_name {
            return Err(refused(format!(
                "a member's name leaves the install folder: {}",
                name.chars().take(160).collect::<String>()
            )));
        }
        self.members += 1;
        self.bytes = self.bytes.saturating_add(if directory { 0 } else { size });
        if self.members > MAX_MEMBERS || self.bytes > MAX_UNPACKED {
            return Err(refused(
                "it unpacks to more files or bytes than an agent may take".into(),
            ));
        }
        Ok(())
    }
}

fn little(bytes: &[u8], at: usize, width: usize) -> Result<u64> {
    let field = bytes
        .get(at..at + width)
        .ok_or_else(|| refused("its zip directory is cut short".into()))?;
    Ok(field
        .iter()
        .rev()
        .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte)))
}

pub(super) fn check_zip(path: &Path) -> Result<()> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut bytes)?;
    let search_from = bytes.len().saturating_sub(65_557);
    let end = (search_from..bytes.len().saturating_sub(21))
        .rev()
        .find(|at| bytes[*at..*at + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or_else(|| refused("it is not a zip archive".into()))?;
    let count = little(&bytes, end + 10, 2)?;
    let offset = little(&bytes, end + 16, 4)?;
    if count == 0xffff || offset == 0xffff_ffff {
        return Err(refused("it uses zip64, which is not supported".into()));
    }
    let mut at =
        usize::try_from(offset).map_err(|_| refused("its directory is out of range".into()))?;
    let mut budget = Budget::default();
    for _ in 0..count {
        if little(&bytes, at, 4)? != 0x0201_4b50 {
            return Err(refused("its zip directory is damaged".into()));
        }
        let made_by = little(&bytes, at + 4, 2)?;
        let size = little(&bytes, at + 24, 4)?;
        let name_length = usize::try_from(little(&bytes, at + 28, 2)?).unwrap_or(usize::MAX);
        let extra_length = usize::try_from(little(&bytes, at + 30, 2)?).unwrap_or(usize::MAX);
        let comment_length = usize::try_from(little(&bytes, at + 32, 2)?).unwrap_or(usize::MAX);
        let attributes = little(&bytes, at + 38, 4)?;
        let name = bytes
            .get(at + 46..at + 46 + name_length)
            .ok_or_else(|| refused("its zip directory is cut short".into()))?;
        let name = String::from_utf8_lossy(name).into_owned();
        if size == 0xffff_ffff {
            return Err(refused("it uses zip64, which is not supported".into()));
        }
        let mode = u32::try_from(attributes >> 16).unwrap_or(0);
        let directory = name.ends_with('/');
        let unix = (made_by >> 8) == u64::from(UNIX_HOST) && mode != 0;
        if unix {
            let kind = mode & FILE_TYPE;
            if !(kind == REGULAR || kind == DIRECTORY) {
                return Err(refused(format!(
                    "a member is a link or a special file: {}",
                    name.chars().take(160).collect::<String>()
                )));
            }
        }
        budget.admit(name.trim_end_matches('/'), directory, size)?;
        at += 46 + name_length + extra_length + comment_length;
    }
    Ok(())
}

async fn fill(source: &mut (impl AsyncRead + Unpin), buffer: &mut [u8]) -> Result<bool> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = source.read(&mut buffer[filled..]).await?;
        if read == 0 {
            return if filled == 0 {
                Ok(false)
            } else {
                Err(refused("its tar stream is cut short".into()))
            };
        }
        filled += read;
    }
    Ok(true)
}

async fn skip(source: &mut (impl AsyncRead + Unpin), size: u64) -> Result<Vec<u8>> {
    let padded = size.div_ceil(BLOCK as u64) * BLOCK as u64;
    let mut kept = Vec::new();
    let mut left = padded;
    let mut buffer = vec![0_u8; 64 * 1024];
    while left > 0 {
        let step = usize::try_from(left.min(buffer.len() as u64)).unwrap_or(buffer.len());
        if !fill(source, &mut buffer[..step]).await? {
            return Err(refused("its tar stream is cut short".into()));
        }
        if size <= MAX_NAME && (kept.len() as u64) < size {
            kept.extend_from_slice(&buffer[..step]);
        }
        left -= step as u64;
    }
    kept.truncate(usize::try_from(size).unwrap_or(kept.len()));
    Ok(kept)
}

fn text(field: &[u8]) -> String {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn octal(field: &[u8]) -> Result<u64> {
    if field.first().is_some_and(|byte| byte & 0x80 != 0) {
        return Err(refused("a member is too large to describe in octal".into()));
    }
    let digits = text(field);
    let digits = digits.trim_matches([' ', '\0']);
    if digits.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(digits, 8).map_err(|_| refused("a member's size is not a number".into()))
}

fn pax_path(records: &[u8]) -> Option<String> {
    String::from_utf8_lossy(records).lines().find_map(|line| {
        line.split_once(' ')?
            .1
            .strip_prefix("path=")
            .map(str::to_owned)
    })
}

pub(super) async fn check_tar(source: &mut (impl AsyncRead + Unpin)) -> Result<()> {
    let mut budget = Budget::default();
    let mut header = [0_u8; BLOCK];
    let mut long_name: Option<String> = None;
    loop {
        if !fill(source, &mut header).await? || header.iter().all(|byte| *byte == 0) {
            return Ok(());
        }
        let size = octal(&header[124..136])?;
        let kind = header[156];
        let short = text(&header[..100]);
        let prefix = if &header[257..262] == b"ustar" {
            text(&header[345..500])
        } else {
            String::new()
        };
        let name = long_name.take().unwrap_or_else(|| {
            if prefix.is_empty() {
                short
            } else {
                format!("{prefix}/{short}")
            }
        });
        match kind {
            b'L' | b'x' => {
                if size > MAX_NAME {
                    return Err(refused("a member's name is too long".into()));
                }
                let data = skip(source, size).await?;
                long_name = if kind == b'L' {
                    Some(text(&data))
                } else {
                    pax_path(&data)
                };
            }
            b'g' => {
                skip(source, size).await?;
            }
            b'0' | 0 | b'7' => {
                budget.admit(&name, false, size)?;
                skip(source, size).await?;
            }
            b'5' => {
                budget.admit(name.trim_end_matches('/'), true, 0)?;
                skip(source, size).await?;
            }
            _ => {
                return Err(refused(format!(
                    "a member is a link or a special file: {}",
                    name.chars().take(160).collect::<String>()
                )));
            }
        }
    }
}

pub(super) async fn check(
    packing: Packing,
    path: &Path,
    decompressor: Option<&Path>,
) -> Result<()> {
    match (packing, decompressor) {
        (Packing::Zip, _) => {
            let path = path.to_owned();
            tokio::task::spawn_blocking(move || check_zip(&path))
                .await
                .map_err(|error| AgentError::Other(error.into()))?
        }
        (Packing::Tar, _) => check_tar(&mut tokio::fs::File::open(path).await?).await,
        (_, Some(program)) => {
            let mut command = super::async_agent_process(program);
            command
                .arg("-dc")
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            let mut child = command.spawn().map_err(|error| {
                AgentError::Install(format!("the archive could not be read: {error}"))
            })?;
            let mut stream = child
                .stdout
                .take()
                .ok_or_else(|| AgentError::Install("the archive could not be read".into()))?
                .take(MAX_UNPACKED + 64 * 1024 * 1024);
            let checked = check_tar(&mut stream).await;
            drop(stream);
            let _ = child.kill().await;
            checked
        }
        (_, None) => Err(refused("it names no way to decompress it".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(name: &str, kind: u8, size: u64) -> Vec<u8> {
        let mut block = vec![0_u8; BLOCK];
        block[..name.len()].copy_from_slice(name.as_bytes());
        let size = format!("{size:011o}");
        block[124..135].copy_from_slice(size.as_bytes());
        block[156] = kind;
        block[257..262].copy_from_slice(b"ustar");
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

    #[tokio::test]
    async fn plain_files_and_folders_pass_and_links_or_escapes_are_refused() {
        let good = tar(&[("bin/", b'5', b""), ("bin/agent", b'0', b"#!/bin/sh\n")]);
        assert!(check_tar(&mut good.as_slice()).await.is_ok());
        for bad in [
            tar(&[("bin/agent", b'2', b"")]),
            tar(&[("bin/agent", b'1', b"")]),
            tar(&[("../escape", b'0', b"x")]),
            tar(&[("/etc/passwd", b'0', b"x")]),
            tar(&[("bin/../../escape", b'0', b"x")]),
            tar(&[("dev/null", b'3', b"")]),
        ] {
            assert!(check_tar(&mut bad.as_slice()).await.is_err());
        }
    }

    #[tokio::test]
    async fn a_long_name_record_is_checked_like_any_other_name() {
        let escaping = tar(&[
            ("././@LongLink", b'L', b"../../escape\0"),
            ("short", b'0', b"x"),
        ]);
        assert!(check_tar(&mut escaping.as_slice()).await.is_err());
        let pax = tar(&[
            ("pax", b'x', b"25 path=../../outside/x\n"),
            ("short", b'0', b"x"),
        ]);
        assert!(check_tar(&mut pax.as_slice()).await.is_err());
    }

    #[tokio::test]
    async fn an_archive_that_unpacks_past_the_limit_is_refused_before_it_is_unpacked() {
        let mut huge = header("big", b'0', MAX_UNPACKED + 1);
        huge.resize(BLOCK * 4, 0);
        assert!(check_tar(&mut huge.as_slice()).await.is_err());
    }
}
