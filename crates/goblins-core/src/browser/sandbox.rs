use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;

use crate::{
    agents::async_agent_process,
    harness::{bind, namespace_arguments, only_root_can_replace},
};

pub(super) const CHROMIUM: &str = "/chromium";
pub(super) const PROFILE: &str = "/profile";
const START_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) struct BrowserSandbox {
    pub(super) bwrap: PathBuf,
    pub(super) pasta: PathBuf,
}

impl Default for BrowserSandbox {
    fn default() -> Self {
        Self {
            bwrap: "/usr/bin/bwrap".into(),
            pasta: "/usr/bin/pasta".into(),
        }
    }
}

impl BrowserSandbox {
    pub(super) async fn ready(&self) -> Option<Self> {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return None;
        }
        let trusted = |path: &Path| {
            path.canonicalize()
                .ok()
                .filter(|installed| installed.is_file() && only_root_can_replace(installed))
        };
        let sandbox = Self {
            bwrap: trusted(&self.bwrap)?,
            pasta: trusted(&self.pasta)?,
        };
        let mut arguments = arguments();
        mount(
            &mut arguments,
            Path::new("/usr/bin/printf"),
            "/probe",
            false,
        );
        arguments.extend(["--".into(), "/probe".into(), "ready".into()]);
        let mut command = sandbox.command(None, arguments);
        let result = tokio::time::timeout(
            START_TIMEOUT,
            command
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output(),
        )
        .await
        .ok()?
        .ok()?;
        (result.status.success() && result.stdout == b"ready").then_some(sandbox)
    }

    fn command(&self, proxy_port: Option<u16>, arguments: Vec<String>) -> Command {
        let forwarding = proxy_port.map_or_else(|| "none".into(), |port| port.to_string());
        let mut command = async_agent_process(&self.pasta);
        command
            .env_clear()
            .args([
                "--foreground",
                "--quiet",
                "--ipv4-only",
                "--tcp-ports",
                "none",
                "--tcp-ns",
                &forwarding,
                "--no-udp",
                "--no-icmp",
                "--no-dhcp",
                "--no-ndp",
                "--no-ra",
                "--no-map-gw",
                "--",
            ])
            .arg(&self.bwrap)
            .args(arguments)
            .stdin(Stdio::null())
            .kill_on_drop(true);
        command
    }

    pub(super) fn browser(
        &self,
        folder: &Path,
        profile: &Path,
        port: u16,
        program: &Path,
        browser_arguments: &[&str],
    ) -> Command {
        let mut arguments = arguments();
        mount(&mut arguments, folder, CHROMIUM, false);
        mount(&mut arguments, profile, PROFILE, true);
        arguments.extend([
            "--chdir".into(),
            CHROMIUM.into(),
            "--setenv".into(),
            "HOME".into(),
            PROFILE.into(),
            "--".into(),
            program.to_string_lossy().into_owned(),
        ]);
        arguments.extend(browser_arguments.iter().map(|value| (*value).to_owned()));
        self.command(Some(port), arguments)
    }
}

fn mount(arguments: &mut Vec<String>, source: &Path, destination: &str, is_writable: bool) {
    bind(arguments, source, Path::new(destination), is_writable);
}

fn arguments() -> Vec<String> {
    let mut arguments = namespace_arguments(true);
    arguments.extend(["--disable-userns".into(), "--clearenv".into()]);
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
            mount(&mut arguments, Path::new(path), path, false);
        }
    }
    arguments
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::*;
    use std::fs;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[tokio::test]
    async fn the_real_sandbox_mounts_only_the_install_and_profile_and_forwards_one_port() {
        let owner = tempfile::tempdir_in(std::env::var_os("HOME").unwrap()).unwrap();
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("install");
        let profile = root.path().join("profile");
        let project = root.path().join("project");
        let engine = root.path().join("engine");
        for folder in [&install, &profile, &project, &engine] {
            fs::create_dir(folder).unwrap();
        }
        let files = [
            owner.path().join("sentinel"),
            project.join("sentinel"),
            engine.join("sentinel"),
        ];
        for file in &files {
            fs::write(file, "private").unwrap();
            assert_eq!(fs::read_to_string(file).unwrap(), "private");
        }
        fs::copy("/usr/bin/bash", install.join("stand-in")).unwrap();
        let sandbox = BrowserSandbox::default()
            .ready()
            .await
            .expect("Bubblewrap and pasta");
        let allowed = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let private = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = allowed.local_addr().unwrap().port();
        let private_port = private.local_addr().unwrap().port();
        let exchange = tokio::spawn(async move {
            let (mut client, _) = allowed.accept().await.unwrap();
            let mut word = [0; 5];
            client.read_exact(&mut word).await.unwrap();
            assert_eq!(&word, b"hello");
            client.write_all(b"site\n").await.unwrap();
        });
        let script = r#"
set -eu
for file in "$1" "$2" "$3"; do
    test ! -e "$file"
    if (read -r < "$file") 2>/dev/null; then exit 1; fi
done
test -z "${E07_OWNER_VALUE:-}"
test "$HOME" = /profile
if (echo modified > /chromium/sentinel) 2>/dev/null; then exit 1; fi
echo profile > /profile/sentinel
if (echo denied > "/dev/tcp/127.0.0.1/$5") 2>/dev/null; then exit 1; fi
exec 9<>"/dev/tcp/127.0.0.1/$4"
printf hello >&9
IFS= read -r word <&9
test "$word" = site
printf verified
"#;
        let mut command = sandbox.browser(
            &install,
            &profile,
            port,
            Path::new("/chromium/stand-in"),
            &[
                "-c",
                script,
                "stand-in",
                files[0].to_str().unwrap(),
                files[1].to_str().unwrap(),
                files[2].to_str().unwrap(),
                &port.to_string(),
                &private_port.to_string(),
            ],
        );
        let output = tokio::time::timeout(
            START_TIMEOUT,
            command.env("E07_OWNER_VALUE", "outside").output(),
        )
        .await
        .unwrap()
        .unwrap();

        assert_eq!(output.stdout, b"verified", "{output:?}");
        assert!(output.status.success(), "{output:?}");
        exchange.await.unwrap();
        assert!(!install.join("sentinel").exists());
        assert_eq!(
            fs::read_to_string(profile.join("sentinel")).unwrap(),
            "profile\n"
        );
    }
}
