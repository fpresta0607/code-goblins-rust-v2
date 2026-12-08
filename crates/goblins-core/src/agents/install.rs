//! Getting one registry agent's files into a staging folder. A package is
//! installed by npm with its scripts disabled; an archive is downloaded,
//! checked against the registry's SHA-256 and unpacked. Nothing here runs the
//! agent, and the caller decides when the folder becomes the installed one.

use super::{AgentConfig, AgentError, Result, failure::plain};
use crate::{
    controller::executable_path,
    integrations::{AgentManifest, DistributionChoice},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    future::Future,
    io::Read,
    path::{Component, Path, PathBuf},
    pin::Pin,
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncReadExt, io::AsyncWriteExt, process::Command};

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

fn https_url(input: &str) -> anyhow::Result<url::Url> {
    let url = url::Url::parse(input)?;
    anyhow::ensure!(
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none(),
        "only credential-free HTTPS downloads are allowed"
    );
    Ok(url)
}

impl Fetch for HttpsFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            let url = https_url(url)?;
            let redirects = reqwest_mcp::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 || attempt.url().scheme() != "https" {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            });
            let client = reqwest_mcp::Client::builder()
                .timeout(DOWNLOAD_TIMEOUT)
                .redirect(redirects)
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
        sha256: Option<String>,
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

fn archive_is_zip(url: &str) -> Result<bool> {
    let path = url::Url::parse(url)
        .map_err(|_| AgentError::Invalid("the registry archive address is not a URL".into()))?
        .path()
        .to_ascii_lowercase();
    if path.ends_with(".zip") {
        return Ok(true);
    }
    if [".tar.gz", ".tgz", ".tar.xz", ".tar.bz2", ".tar"]
        .iter()
        .any(|suffix| path.ends_with(suffix))
    {
        return Ok(false);
    }
    Err(AgentError::Unsupported(
        "the registry archive is neither a tar nor a zip file".into(),
    ))
}

/// A path that stays inside the folder it is joined to.
fn inside(path: &str) -> Option<PathBuf> {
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
            // The package follows npm's own options on its command line, so
            // it must not be readable as one of them.
            let name = &target.package;
            if name.is_empty()
                || name.len() > 256
                || name.starts_with('-')
                || name.chars().any(|c| c.is_whitespace() || c.is_control())
                || inside(package_name(name)).is_none()
            {
                return Err(invalid("its package name is not usable"));
            }
            Ok(Plan::Package {
                package: name.clone(),
                arguments: target.args.clone(),
                environment: target.env.clone(),
            })
        }
        Some(DistributionChoice::Binary(binary)) => {
            let url = binary
                .archive
                .clone()
                .ok_or_else(|| invalid("its binary names no archive"))?;
            archive_is_zip(&url)?;
            let sha256 = binary.sha256.clone();
            if sha256
                .as_ref()
                .is_some_and(|sum| sum.len() != 64 || !sum.bytes().all(|b| b.is_ascii_hexdigit()))
            {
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
        .kill_on_drop(true)
        .env_remove("HC_TERMINAL_ID")
        .env_remove("HC_SOCKET")
        .env_remove("HC_SESSION")
        .env_remove("GOBLINS_TOKEN");
    let mut child = command
        .spawn()
        .map_err(|error| AgentError::Install(format!("{what} could not start: {error}")))?;
    let mut tail = Vec::new();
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
            }
        }
    }
    if child.wait().await?.success() {
        return Ok(());
    }
    Err(AgentError::Install(format!(
        "{what} failed: {}",
        plain(&String::from_utf8_lossy(&tail))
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
    package: &str,
    version: &str,
    staging: &Path,
) -> Result<PathBuf> {
    let npm = tool(
        &config.npm,
        staging,
        "installing this agent needs Node.js and npm",
    )?;
    let mut command = Command::new(npm);
    command
        .arg("install")
        .arg("--prefix")
        .arg(staging)
        .arg("--ignore-scripts")
        .arg(package)
        .current_dir(staging);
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
            "npm installed {name} {installed}, not the registry's version {version}"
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

fn sha256(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex::encode(hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

async fn archive(
    config: &AgentConfig,
    url: &str,
    expected: Option<&str>,
    staging: &Path,
) -> Result<Option<String>> {
    let download = staging.join(".download");
    config
        .fetch
        .fetch(url, &download, MAX_ARCHIVE)
        .await
        .map_err(|error| {
            AgentError::Install(format!(
                "the archive could not be downloaded: {}",
                plain(&error.to_string())
            ))
        })?;
    let digest = {
        let download = download.clone();
        tokio::task::spawn_blocking(move || sha256(&download))
            .await
            .map_err(|error| AgentError::Other(error.into()))??
    };
    if let Some(expected) = expected
        && !expected.eq_ignore_ascii_case(&digest)
    {
        return Err(AgentError::Install(format!(
            "the archive does not match the registry checksum: expected {expected}, downloaded {digest}"
        )));
    }
    let command = if archive_is_zip(url)? {
        let mut command = Command::new(tool(Path::new("unzip"), staging, "unpacking needs unzip")?);
        command.arg("-q").arg(&download).arg("-d").arg(staging);
        command
    } else {
        let mut command = Command::new(tool(Path::new("tar"), staging, "unpacking needs tar")?);
        command
            .arg("-xf")
            .arg(&download)
            .arg("--no-same-owner")
            .arg("-C")
            .arg(staging);
        command
    };
    run(command, "unpacking the archive").await?;
    std::fs::remove_file(&download)?;
    Ok(expected.map(|_| digest))
}

pub(super) struct Fetched {
    /// The program to run, relative to the install folder.
    pub program: PathBuf,
    /// The SHA-256 the archive was checked against.
    pub checksum: Option<String>,
}

/// Bring the planned files into `staging`. The caller bounds the time.
pub(super) async fn fetch(
    config: &AgentConfig,
    plan: &Plan,
    version: &str,
    staging: &Path,
) -> Result<Fetched> {
    match plan {
        Plan::Package { package: name, .. } => Ok(Fetched {
            program: package(config, name, version, staging).await?,
            checksum: None,
        }),
        Plan::Archive {
            url,
            sha256,
            program,
            ..
        } => Ok(Fetched {
            checksum: archive(config, url, sha256.as_deref(), staging).await?,
            program: program.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_credential_free_https_addresses_are_downloaded() {
        assert!(https_url("https://example.invalid/agent.tar.gz").is_ok());
        for refused in [
            "http://example.invalid/agent.tar.gz",
            "file:///etc/passwd",
            "https://user:secret@example.invalid/agent.tar.gz",
            "not a url",
        ] {
            assert!(https_url(refused).is_err(), "{refused}");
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
