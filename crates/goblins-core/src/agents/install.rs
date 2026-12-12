//! Getting one registry agent's files into a staging folder. A package is
//! installed by npm with its scripts disabled; an archive is downloaded,
//! checked against the registry's SHA-256 and unpacked. Nothing here runs the
//! agent, and the caller decides when the folder becomes the installed one.

use super::{
    AgentConfig, AgentError, Result,
    archive::{self, Packing},
    failure::{after_the_cut, plain},
};
use crate::{
    controller::executable_path,
    harness::{Sandbox, ToolMounts},
    integrations::{AgentManifest, DistributionChoice},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    future::Future,
    io::{Read, Seek},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Component, Path, PathBuf},
    pin::Pin,
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{io::AsyncReadExt, io::AsyncWriteExt, process::Command, time::Instant};

const MAX_ARCHIVE: u64 = 1024 * 1024 * 1024;
const MAX_MANIFEST: u64 = 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
const KEPT_OUTPUT: usize = 8 * 1024;

pub type FetchFuture<'a> = Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send + 'a>>;

/// The one seam between an install and the network: write the document at a
/// URL to a file, refusing more than `limit` bytes.
pub trait Fetch: Send + Sync {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a>;
}

/// Downloads over HTTPS only, following a few HTTPS redirects.
pub struct HttpsFetch;

fn public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let [first, second, third, _] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || first == 0
                || first >= 240
                || (first == 100 && (64..128).contains(&second))
                || (first == 198 && (18..20).contains(&second))
                || (first == 192 && second == 0 && third == 0))
        }
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            let joined =
                |high: u16, low: u16| Ipv4Addr::from((u32::from(high) << 16) | u32::from(low));
            let embedded = match segments {
                [0x64, 0xff9b, 0, 0, 0, 0, high, low] | [0x2002, high, low, ..] => {
                    Some(joined(high, low))
                }
                _ => v6.to_ipv4(),
            };
            match embedded {
                Some(v4) => public_address(IpAddr::V4(v4)),
                None => {
                    !(v6.is_loopback()
                        || v6.is_unspecified()
                        || v6.is_multicast()
                        || v6.is_unique_local()
                        || v6.is_unicast_link_local()
                        || segments[..2] == [0x64, 0xff9b]
                        || segments[..2] == [0x2001, 0]
                        || segments[0] & 0xffc0 == 0xfec0)
                }
            }
        }
    }
}

fn public_name(name: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    name.contains('.')
        && ![".local", ".localhost", ".internal", ".lan", ".home.arpa"]
            .iter()
            .any(|local| name.ends_with(local))
}

pub(super) fn https_url(url: &url::Url) -> anyhow::Result<()> {
    let public = match url.host() {
        Some(url::Host::Domain(name)) => public_name(name),
        Some(url::Host::Ipv4(address)) => public_address(IpAddr::V4(address)),
        Some(url::Host::Ipv6(address)) => public_address(IpAddr::V6(address)),
        None => false,
    };
    anyhow::ensure!(
        url.scheme() == "https" && public && url.username().is_empty() && url.password().is_none(),
        "only credential-free HTTPS downloads from a public address are allowed"
    );
    Ok(())
}

struct PublicResolver;

impl reqwest_mcp::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest_mcp::dns::Name) -> reqwest_mcp::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 443))
                .await?
                .collect();
            if addresses.is_empty() || !addresses.iter().all(|address| public_address(address.ip()))
            {
                return Err(format!("{host} does not resolve to public addresses only").into());
            }
            let addresses: reqwest_mcp::dns::Addrs = Box::new(addresses.into_iter());
            Ok(addresses)
        })
    }
}

impl Fetch for HttpsFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            let url = url::Url::parse(url)?;
            https_url(&url)?;
            let redirects = reqwest_mcp::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 {
                    attempt.error("the download was redirected too many times")
                } else if let Err(error) = https_url(attempt.url()) {
                    attempt.error(error.to_string())
                } else {
                    attempt.follow()
                }
            });
            let client = reqwest_mcp::Client::builder()
                .timeout(DOWNLOAD_TIMEOUT)
                .redirect(redirects)
                .no_proxy()
                .dns_resolver(Arc::new(PublicResolver))
                .build()?;
            let mut response = client.get(url).send().await?.error_for_status()?;
            let mut file = tokio::fs::File::create(destination).await?;
            let mut written = 0_u64;
            while let Some(chunk) = response.chunk().await? {
                written += chunk.len() as u64;
                anyhow::ensure!(written <= limit, "the download exceeds its size limit");
                file.write_all(&chunk).await?;
            }
            file.sync_all().await?;
            Ok(())
        })
    }
}

/// What an install will do, decided before anything is written or fetched.
#[derive(Debug)]
pub(super) enum Plan {
    Package {
        /// The exact package the registry names, such as `@scope/agent@1.2.3`.
        package: String,
        arguments: Vec<String>,
        environment: BTreeMap<String, String>,
    },
    Archive {
        url: String,
        sha256: String,
        /// The program inside the unpacked archive.
        program: PathBuf,
        arguments: Vec<String>,
        environment: BTreeMap<String, String>,
    },
}

impl Plan {
    pub(super) fn distribution(&self) -> &'static str {
        match self {
            Self::Package { .. } => "npx",
            Self::Archive { .. } => "binary",
        }
    }

    pub(super) fn source(&self) -> &str {
        match self {
            Self::Package { package, .. } => package,
            Self::Archive { url, .. } => url,
        }
    }

    pub(super) fn arguments(&self) -> &[String] {
        match self {
            Self::Package { arguments, .. } | Self::Archive { arguments, .. } => arguments,
        }
    }

    pub(super) fn environment(&self) -> &BTreeMap<String, String> {
        match self {
            Self::Package { environment, .. } | Self::Archive { environment, .. } => environment,
        }
    }
}

fn packing(url: &str) -> Result<Packing> {
    let url = url::Url::parse(url)
        .map_err(|_| AgentError::Invalid("the registry archive address is not a URL".into()))?;
    Packing::of(url.path()).ok_or_else(|| {
        AgentError::Unsupported("the registry archive is neither a .tar.gz nor a .zip file".into())
    })
}

pub(super) fn npm_name(name: &str) -> bool {
    let (scope, package) = match name.strip_prefix('@') {
        Some(scoped) => match scoped.split_once('/') {
            Some((scope, package)) => (Some(scope), package),
            None => return false,
        },
        None => (None, name),
    };
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '_', '-'])
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._~".contains(&b))
    };
    name.len() <= 214 && scope.is_none_or(part) && part(package)
}

/// A path that stays inside the folder it is joined to.
pub(super) fn inside(path: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let relative: PathBuf = parts.iter().collect();
    (!parts.is_empty()
        && relative
            .components()
            .all(|part| matches!(part, Component::Normal(_))))
    .then_some(relative)
}

pub(super) fn plan(agent: &AgentManifest, platform: &str) -> Result<Plan> {
    let invalid = |reason: &str| AgentError::Invalid(format!("agent {}: {reason}", agent.id));
    match agent.distribution.choose(platform) {
        None => Err(AgentError::Unsupported(format!(
            "agent {} has no distribution for {platform}",
            agent.id
        ))),
        Some(DistributionChoice::Uvx(_)) => Err(AgentError::Unsupported(format!(
            "agent {} is published only for uvx, which this build cannot install yet",
            agent.id
        ))),
        Some(DistributionChoice::Npx(target)) => {
            let spec = &target.package;
            let name = package_name(spec);
            let exact = spec
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('@'))
                == Some(agent.version.as_str());
            if !npm_name(name) || !exact {
                return Err(invalid(
                    "its package is not one exact release of a registry package at the listed version",
                ));
            }
            Ok(Plan::Package {
                package: spec.clone(),
                arguments: target.args.clone(),
                environment: target.env.clone(),
            })
        }
        Some(DistributionChoice::Binary(binary)) => {
            let url = binary
                .archive
                .clone()
                .ok_or_else(|| invalid("its binary names no archive"))?;
            packing(&url)?;
            let sha256 = binary
                .sha256
                .clone()
                .ok_or_else(|| invalid("its archive has no published SHA-256 to pin it"))?;
            if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid("its checksum is not a SHA-256"));
            }
            Ok(Plan::Archive {
                url,
                sha256,
                program: inside(&binary.cmd)
                    .ok_or_else(|| invalid("its binary names no program inside the archive"))?,
                arguments: binary.args.clone(),
                environment: binary.env.clone(),
            })
        }
    }
}

/// `@scope/agent@1.2.3` and `agent@1.2.3` name the packages `@scope/agent` and `agent`.
fn package_name(package: &str) -> &str {
    match package.rfind('@') {
        Some(0) | None => package,
        Some(index) => &package[..index],
    }
}

/// Runs a fetch tool to its end, keeping only the tail of what it printed.
async fn run(mut command: Command, what: &str) -> Result<()> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|error| AgentError::Install(format!("{what} could not start: {error}")))?;
    let mut tail = Vec::new();
    let mut cut = false;
    if let Some(mut stderr) = child.stderr.take() {
        let mut buffer = [0_u8; 4096];
        loop {
            let read = stderr.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            tail.extend_from_slice(&buffer[..read]);
            if tail.len() > KEPT_OUTPUT {
                tail.drain(..tail.len() - KEPT_OUTPUT);
                cut = true;
            }
        }
    }
    if child.wait().await?.success() {
        return Ok(());
    }
    let printed = String::from_utf8_lossy(&tail);
    let printed = if cut {
        after_the_cut(&printed)
    } else {
        &printed
    };
    Err(AgentError::Install(format!(
        "{what} failed: {}",
        plain(printed)
    )))
}

fn tool(program: &Path, cwd: &Path, purpose: &str) -> Result<PathBuf> {
    executable_path(program, cwd).map_err(|_| {
        AgentError::Install(format!(
            "{} was not found; {purpose}",
            program.to_string_lossy()
        ))
    })
}

async fn package(
    config: &AgentConfig,
    (sandbox, tools): (&Sandbox, &ToolMounts),
    package: &str,
    version: &str,
    staging: &Path,
) -> Result<PathBuf> {
    let npm = tool(
        &config.npm,
        staging,
        "installing this agent needs Node.js and npm",
    )?;
    let arguments = [
        "install",
        "--prefix",
        &staging.to_string_lossy(),
        "--ignore-scripts",
        "--no-audit",
        "--no-fund",
        package,
    ]
    .map(str::to_owned)
    .to_vec();
    let launch = sandbox.install_launch(staging, &npm, arguments, tools)?;
    let mut command = if launch.is_contained {
        tokio::process::Command::from(launch.launcher(&[])?)
    } else {
        let mut command = super::async_agent_process(&launch.executable);
        command.args(&launch.args);
        command
    };
    command.current_dir(staging);
    run(command, "npm install").await?;
    let name = package_name(package);
    let manifest = staging.join("node_modules").join(name).join("package.json");
    let mut bytes = Vec::new();
    std::fs::File::open(&manifest)
        .map_err(|_| AgentError::Install(format!("npm did not install {name}")))?
        .take(MAX_MANIFEST)
        .read_to_end(&mut bytes)?;
    let manifest: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| AgentError::Install(format!("{name} has an unreadable package.json")))?;
    let installed = manifest["version"].as_str().unwrap_or_default();
    if installed != version {
        return Err(AgentError::Install(format!(
            "npm installed {name} {}, not the registry's version {version}",
            plain(installed)
        )));
    }
    let unscoped = name.rsplit('/').next().unwrap_or(name);
    // The program npx would run: the package's only one, or the one named after it.
    let program = match &manifest["bin"] {
        serde_json::Value::String(_) => Some(unscoped),
        serde_json::Value::Object(programs) if programs.len() == 1 => {
            programs.keys().next().map(String::as_str)
        }
        serde_json::Value::Object(programs) => programs.contains_key(unscoped).then_some(unscoped),
        _ => None,
    }
    .and_then(inside)
    .filter(|program| program.components().count() == 1)
    .ok_or_else(|| AgentError::Install(format!("{name} does not name one program to run")))?;
    Ok(Path::new("node_modules").join(".bin").join(program))
}

fn sha256(
    reader: &mut impl Read,
    shutdown: &tokio_util::sync::CancellationToken,
) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        if shutdown.is_cancelled() {
            return Err(AgentError::Install("the engine is stopping".into()));
        }
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex::encode(hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

fn checked_unpack(
    download: &Path,
    expected: &str,
    packing: Packing,
    staging: &Path,
    deadline: std::time::Instant,
    shutdown: tokio_util::sync::CancellationToken,
) -> Result<String> {
    let mut file = std::fs::File::open(download)?;
    let digest = sha256(&mut file, &shutdown)?;
    if !expected.eq_ignore_ascii_case(&digest) {
        return Err(AgentError::Install(format!(
            "the archive does not match the registry checksum: expected {expected}, downloaded {digest}"
        )));
    }
    file.rewind()?;
    archive::unpack(packing, file, staging, deadline, shutdown)?;
    Ok(digest)
}

async fn archive(
    config: &AgentConfig,
    url: &str,
    expected: &str,
    staging: &Path,
    deadline: Instant,
    shutdown: tokio_util::sync::CancellationToken,
) -> Result<String> {
    let download = staging.join(".download");
    match tokio::time::timeout_at(deadline, config.fetch.fetch(url, &download, MAX_ARCHIVE)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            return Err(AgentError::Install(format!(
                "the archive could not be downloaded: {}",
                plain(&error.to_string())
            )));
        }
        Err(_) => return Err(AgentError::Install(archive::OUT_OF_TIME.into())),
    }
    let packing = packing(url)?;
    let digest = {
        let (download, expected, staging) =
            (download.clone(), expected.to_owned(), staging.to_owned());
        tokio::task::spawn_blocking(move || {
            checked_unpack(
                &download,
                &expected,
                packing,
                &staging,
                deadline.into_std(),
                shutdown,
            )
        })
        .await
        .map_err(|error| AgentError::Other(error.into()))??
    };
    std::fs::remove_file(&download)?;
    Ok(digest)
}

fn tree_entries(
    root: &Path,
    folder: &Path,
    hasher: &mut Sha256,
    shutdown: &tokio_util::sync::CancellationToken,
) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(folder)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if shutdown.is_cancelled() {
            return Err(AgentError::Install("the engine is stopping".into()));
        }
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            let target = std::fs::read_link(&path)?;
            hasher.update(format!("link\0{relative}\0{}\0", target.to_string_lossy()));
        } else if metadata.is_dir() {
            hasher.update(format!("folder\0{relative}\0"));
            tree_entries(root, &path, hasher, shutdown)?;
        } else if metadata.is_file() {
            #[cfg(unix)]
            let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o111;
            #[cfg(not(unix))]
            let mode = 0;
            let content = sha256(&mut std::fs::File::open(&path)?, shutdown)?;
            hasher.update(format!("file\0{relative}\0{mode:o}\0{content}\0"));
        } else {
            return Err(AgentError::Install(format!(
                "the install folder holds a special file: {relative}"
            )));
        }
    }
    Ok(())
}

pub fn unpack_tar_gz(archive: &Path, into: &Path, deadline: std::time::Instant) -> Result<()> {
    archive::unpack(
        Packing::TarGzip,
        std::fs::File::open(archive)?,
        into,
        deadline,
        Default::default(),
    )
}

pub(super) fn tree_digest(
    root: &Path,
    shutdown: &tokio_util::sync::CancellationToken,
) -> Result<String> {
    let mut hasher = Sha256::new();
    tree_entries(root, root, &mut hasher, shutdown)?;
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(unix)]
fn allow_writes(path: &Path, writable: bool) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::symlink_metadata(path)?.permissions().mode();
    let mode = if writable {
        mode | 0o200
    } else {
        mode & !0o222
    };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn allow_writes(path: &Path, writable: bool) -> std::io::Result<()> {
    let mut permissions = std::fs::symlink_metadata(path)?.permissions();
    permissions.set_readonly(!writable);
    std::fs::set_permissions(path, permissions)
}

fn mark(folder: &Path, writable: bool) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            mark(&entry.path(), writable)?;
        } else if !kind.is_symlink() {
            allow_writes(&entry.path(), writable)?;
        }
    }
    allow_writes(folder, writable)
}

pub(super) fn seal(folder: &Path) -> Result<()> {
    Ok(mark(folder, false)?)
}

pub(super) fn remove(folder: &Path) -> Result<()> {
    match std::fs::symlink_metadata(folder) {
        Ok(metadata) if metadata.is_dir() => {
            mark(folder, true)?;
            std::fs::remove_dir_all(folder)?;
        }
        Ok(_) => std::fs::remove_file(folder)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

pub(super) struct Fetched {
    /// The program to run, relative to the install folder.
    pub program: PathBuf,
    /// The SHA-256 the archive was checked against.
    pub checksum: Option<String>,
}

/// Bring the planned files into `staging`, and stop by `deadline`.
pub(super) async fn fetch(
    config: &AgentConfig,
    sandbox: (&Sandbox, &ToolMounts),
    plan: &Plan,
    version: &str,
    staging: &Path,
    deadline: Instant,
    shutdown: tokio_util::sync::CancellationToken,
) -> Result<Fetched> {
    match plan {
        Plan::Package { package: name, .. } => Ok(Fetched {
            program: tokio::time::timeout_at(
                deadline,
                package(config, sandbox, name, version, staging),
            )
            .await
            .map_err(|_| AgentError::Install(archive::OUT_OF_TIME.into()))??,
            checksum: None,
        }),
        Plan::Archive {
            url,
            sha256,
            program,
            ..
        } => Ok(Fetched {
            checksum: Some(archive(config, url, sha256, staging, deadline, shutdown).await?),
            program: program.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(input: &str) -> bool {
        url::Url::parse(input).is_ok_and(|url| https_url(&url).is_ok())
    }

    #[test]
    fn only_credential_free_https_addresses_on_the_public_internet_are_downloaded() {
        assert!(allowed("https://example.invalid/agent.tar.gz"));
        assert!(allowed("https://93.184.216.34/agent.tar.gz"));
        assert!(allowed("https://[64:ff9b::5db8:d822]/agent.tar.gz"));
        for refused in [
            "https://[64:ff9b::7f00:1]/agent.tar.gz",
            "https://[64:ff9b:1::5db8:d822]/agent.tar.gz",
            "https://[2002:a00:8::1]/agent.tar.gz",
            "https://[2001:0:4136:e378:8000:63bf:3fff:fdd2]/agent.tar.gz",
            "https://[::127.0.0.1]/agent.tar.gz",
            "https://[fec0::1]/agent.tar.gz",
            "https://198.18.0.1/agent.tar.gz",
            "https://198.19.255.1/agent.tar.gz",
            "https://192.0.0.8/agent.tar.gz",
            "http://example.invalid/agent.tar.gz",
            "file:///etc/passwd",
            "https://user:secret@example.invalid/agent.tar.gz",
            "not a url",
            "https://127.0.0.1/agent.tar.gz",
            "https://10.0.0.8/agent.tar.gz",
            "https://172.20.1.1/agent.tar.gz",
            "https://192.168.1.10/agent.tar.gz",
            "https://169.254.169.254/latest/meta-data",
            "https://100.100.1.1/agent.tar.gz",
            "https://0.0.0.0/agent.tar.gz",
            "https://[::1]/agent.tar.gz",
            "https://[fe80::1]/agent.tar.gz",
            "https://[fd00::1]/agent.tar.gz",
            "https://[::ffff:127.0.0.1]/agent.tar.gz",
        ] {
            assert!(!allowed(refused), "{refused}");
        }
    }

    #[test]
    fn a_local_or_single_label_name_is_not_a_public_host() {
        for refused in [
            "https://localhost/device",
            "https://LOCALHOST./device",
            "https://localhost:8443/device",
            "https://intranet/device",
            "https://printer.local/device",
            "https://login.example.com.local./device",
            "https://app.localhost/device",
            "https://db.internal/device",
            "https://nas.lan/device",
            "https://router.home.arpa/device",
        ] {
            assert!(!allowed(refused), "{refused}");
        }
        for kept in [
            "https://login.example.com/device",
            "https://local.example.com/device",
            "https://internal.example.com/device",
            "https://example.invalid/agent.tar.gz",
        ] {
            assert!(allowed(kept), "{kept}");
        }
    }

    #[test]
    fn a_program_path_cannot_leave_the_install_folder() {
        assert_eq!(
            inside("./bin\\agent.exe"),
            Some(PathBuf::from("bin/agent.exe"))
        );
        assert_eq!(inside("./agent"), Some(PathBuf::from("agent")));
        for refused in ["", "./", "../agent", "bin/../../agent"] {
            assert_eq!(inside(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_package_is_named_without_its_version() {
        assert_eq!(package_name("@scope/agent@1.2.3"), "@scope/agent");
        assert_eq!(package_name("agent@1.2.3"), "agent");
        assert_eq!(package_name("@scope/agent"), "@scope/agent");
        assert_eq!(package_name("agent"), "agent");
    }
}
