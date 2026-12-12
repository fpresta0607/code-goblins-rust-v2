use std::{
    fs::File,
    io::{self, Seek, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::Path,
    path::PathBuf,
    process::Stdio,
    time::Duration,
};
use tokio::process::{Child, Command};

use super::{
    relay::{Launch, PROXY_DIRECTORY, RELAY_VARIABLE, Relay},
    seccomp,
};
use crate::{
    agents::async_agent_process,
    harness::{bind, namespace_arguments, only_root_can_replace},
};

pub(super) const CHROMIUM: &str = "/chromium";
pub(super) const PROFILE: &str = "/profile";
const RELAY_PROGRAM: &str = "/goblins-relay";
const START_TIMEOUT: Duration = Duration::from_secs(10);
const PROFILE_BYTES: u64 = 512 * 1024 * 1024;
const TMP_BYTES: u64 = 256 * 1024 * 1024;
const RUN_BYTES: u64 = 4 * 1024 * 1024;
const MAX_OPEN_FILES: u64 = 8192;
const MAX_PROCESSES: u64 = 2048;
const MAX_DATA_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const SECCOMP_DESCRIPTOR: i32 = 5;
const DESCRIPTOR_SCRATCH: i32 = 10;

pub(super) struct BrowserSandbox {
    pub(super) bwrap: PathBuf,
}

impl Default for BrowserSandbox {
    fn default() -> Self {
        Self {
            bwrap: "/usr/bin/bwrap".into(),
        }
    }
}

impl BrowserSandbox {
    pub(super) async fn ready(&self) -> Option<Self> {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return None;
        }
        let bwrap = self
            .bwrap
            .canonicalize()
            .ok()
            .filter(|installed| installed.is_file() && only_root_can_replace(installed))?;
        let sandbox = Self { bwrap };
        let mut arguments = arguments();
        bind(
            &mut arguments,
            Path::new("/usr/bin/printf"),
            Path::new("/probe"),
            false,
        );
        arguments.extend(["--".into(), "/probe".into(), "ready".into()]);
        let probe = sandbox.spawn(arguments, &[], Stdio::piped()).ok()?;
        let result = tokio::time::timeout(START_TIMEOUT, probe.wait_with_output())
            .await
            .ok()?
            .ok()?;
        (result.status.success() && result.stdout == b"ready").then_some(sandbox)
    }

    pub(super) fn launch(
        &self,
        folder: &Path,
        proxy_directory: &Path,
        relay: &Relay,
        program: &Path,
        browser_arguments: &[String],
        pipes: [&OwnedFd; 2],
    ) -> io::Result<Child> {
        if relay.program.as_os_str().is_empty() {
            return Err(io::Error::other("the engine program is not known"));
        }
        let launch = serde_json::to_string(&Launch {
            program: program.to_string_lossy().into_owned(),
            arguments: browser_arguments.to_vec(),
        })?;
        let mut arguments = arguments();
        bind(&mut arguments, folder, Path::new(CHROMIUM), false);
        bind(
            &mut arguments,
            proxy_directory,
            Path::new(PROXY_DIRECTORY),
            false,
        );
        bind(
            &mut arguments,
            &relay.program,
            Path::new(RELAY_PROGRAM),
            false,
        );
        arguments.extend([
            "--chdir".into(),
            CHROMIUM.into(),
            "--setenv".into(),
            "HOME".into(),
            PROFILE.into(),
            "--setenv".into(),
            RELAY_VARIABLE.into(),
            launch,
            "--".into(),
            RELAY_PROGRAM.into(),
        ]);
        arguments.extend(relay.arguments.iter().cloned());
        self.spawn(arguments, &pipes, Stdio::null())
    }

    fn spawn(
        &self,
        arguments: Vec<String>,
        descriptors: &[&OwnedFd],
        stdout: Stdio,
    ) -> io::Result<Child> {
        let filter = memory_file(&seccomp::program())?;
        let mut sources: Vec<i32> = descriptors.iter().map(|fd| fd.as_raw_fd()).collect();
        sources.push(filter.as_raw_fd());
        let mut command: Command = async_agent_process(&self.bwrap);
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(Stdio::null())
            .kill_on_drop(true);
        unsafe {
            command.pre_exec(move || {
                let mut copies = [0; 3];
                for (copy, source) in copies.iter_mut().zip(&sources) {
                    *copy = libc::fcntl(*source, libc::F_DUPFD, DESCRIPTOR_SCRATCH);
                    if *copy < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                let pipes = sources.len() - 1;
                for (index, copy) in copies.iter().take(pipes).enumerate() {
                    if libc::dup2(*copy, 3 + index as i32) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                if libc::dup2(copies[pipes], SECCOMP_DESCRIPTOR) < 0 {
                    return Err(io::Error::last_os_error());
                }
                for copy in copies.iter().take(sources.len()) {
                    libc::close(*copy);
                }
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                    return Err(io::Error::last_os_error());
                }
                for (resource, wanted) in [
                    (libc::RLIMIT_NOFILE, MAX_OPEN_FILES),
                    (libc::RLIMIT_NPROC, MAX_PROCESSES),
                    (libc::RLIMIT_DATA, MAX_DATA_BYTES),
                    (libc::RLIMIT_CORE, 0),
                ] {
                    let mut current = libc::rlimit {
                        rlim_cur: 0,
                        rlim_max: 0,
                    };
                    if libc::getrlimit(resource as _, &mut current) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    let capped = libc::rlimit {
                        rlim_cur: wanted.min(current.rlim_max),
                        rlim_max: wanted.min(current.rlim_max),
                    };
                    if libc::setrlimit(resource as _, &capped) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let child = command.spawn();
        drop(filter);
        child
    }
}

fn memory_file(contents: &[u8]) -> io::Result<OwnedFd> {
    let descriptor = unsafe { libc::memfd_create(c"seccomp".as_ptr(), libc::MFD_CLOEXEC) };
    if descriptor < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut file = File::from(unsafe { OwnedFd::from_raw_fd(descriptor) });
    file.write_all(contents)?;
    file.rewind()?;
    Ok(OwnedFd::from(file))
}

fn arguments() -> Vec<String> {
    let mut arguments = Vec::new();
    let mut inherited = namespace_arguments(true).into_iter();
    while let Some(argument) = inherited.next() {
        if argument == "--tmpfs" {
            let path = inherited.next().unwrap_or_default();
            let cap = if path == "/tmp" { TMP_BYTES } else { RUN_BYTES };
            arguments.extend(["--size".into(), cap.to_string(), argument, path]);
        } else {
            arguments.push(argument);
        }
    }
    arguments.extend([
        "--disable-userns".into(),
        "--unshare-net".into(),
        "--unshare-cgroup-try".into(),
        "--clearenv".into(),
        "--seccomp".into(),
        SECCOMP_DESCRIPTOR.to_string(),
        "--size".into(),
        PROFILE_BYTES.to_string(),
        "--tmpfs".into(),
        PROFILE.into(),
    ]);
    for path in [
        "/lib/x86_64-linux-gnu",
        "/usr/lib/x86_64-linux-gnu",
        "/lib64",
        "/usr/lib64",
        "/etc/ld.so.cache",
        "/etc/fonts",
        "/usr/share/fontconfig",
        "/usr/share/fonts",
    ] {
        if Path::new(path).exists() {
            bind(&mut arguments, Path::new(path), Path::new(path), false);
        }
    }
    arguments
}
