use super::{Containment, LaunchDescriptor, SandboxMode, sandbox};
use crate::secrets::Scrubber;
use agent_client_protocol::v1::schema::{
    CreateTerminalRequest, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse,
};
use anyhow::{Result, ensure};
use serde_json::json;
use std::{
    fs::{File, OpenOptions},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::process::{Child, Command};
use uuid::Uuid;

pub(super) struct Authority {
    project: File,
    cwd: PathBuf,
    sandbox: PathBuf,
}

pub(super) struct PendingCommand {
    command: Command,
    allow_id: String,
}

impl Authority {
    pub(super) fn new(descriptor: &LaunchDescriptor) -> Option<Self> {
        let Containment::Bubblewrap { program, .. } = &descriptor.containment else {
            return None;
        };
        if descriptor.options.sandbox.mode != SandboxMode::ProjectWrite
            || descriptor.options.sandbox.product.is_some()
            || descriptor.options.restricted_review
            || descriptor.interactive
            || !sandbox::only_root_can_replace(program)
            || descriptor.cwd.canonicalize().ok()? != descriptor.cwd
        {
            return None;
        }
        let project = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&descriptor.cwd)
            .ok()?;
        Some(Self {
            project,
            cwd: descriptor.cwd.clone(),
            sandbox: program.clone(),
        })
    }

    pub(super) fn prepare(
        &self,
        request: CreateTerminalRequest,
        scrubber: &Scrubber,
    ) -> Result<(PendingCommand, RequestPermissionRequest)> {
        ensure!(
            request.env.is_empty()
                && request.meta.is_none()
                && request.cwd.as_ref().is_none_or(|cwd| cwd == &self.cwd),
            "terminal overrides refused"
        );
        ensure!(
            request.args.len() <= 64 && !request.command.is_empty(),
            "invalid terminal command"
        );
        let requested = Path::new(&request.command);
        let executable = if requested.is_absolute() {
            requested.to_owned()
        } else {
            ensure!(
                requested.file_name() == Some(requested.as_os_str()),
                "relative terminal path refused"
            );
            Path::new("/usr/bin").join(requested)
        };
        let executable = crate::controller::executable_path(&executable, &self.cwd)?;
        ensure!(
            executable.starts_with("/usr/bin") && sandbox::only_root_can_replace(&executable),
            "terminal program must be a system executable"
        );
        let argv: Vec<_> = std::iter::once(executable.to_string_lossy().into_owned())
            .chain(request.args)
            .collect();
        let title = serde_json::to_string(&argv)?;
        ensure!(
            title.len() <= 256
                && scrubber.scrub(&title) == title
                && !argv.iter().any(|arg| arg.chars().any(char::is_control)),
            "terminal command cannot be shown in full"
        );
        let current = std::fs::symlink_metadata(&self.cwd)?;
        let pinned = self.project.metadata()?;
        ensure!(
            current.is_dir() && (current.dev(), current.ino()) == (pinned.dev(), pinned.ino()),
            "project folder changed"
        );
        let mut mounts = vec![(self.project.try_clone()?, self.cwd.clone(), true)];
        let git = self.cwd.join(".git");
        match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&git)
        {
            Ok(file) => mounts.push((file, git, false)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let allow_id = Uuid::new_v4().to_string();
        let permission = serde_json::from_value(json!({
            "sessionId":request.session_id,
            "toolCall":{"toolCallId":Uuid::new_v4().to_string(),"kind":"execute","title":title,
                "rawInput":{"command":argv,"cwd":self.cwd}},
            "options":[{"optionId":allow_id,"name":"Allow once","kind":"allow_once"},
                {"optionId":Uuid::new_v4().to_string(),"name":"Reject","kind":"reject_once"}]
        }))?;
        let launch = sandbox::terminal_launch(&self.sandbox, &self.cwd, argv);
        let command = Command::from(launch.launch_with_mounts(&[], mounts)?);
        Ok((PendingCommand { command, allow_id }, permission))
    }
}

impl PendingCommand {
    pub(super) fn spawn(mut self, response: RequestPermissionResponse) -> Result<Child> {
        ensure!(
            matches!(response.outcome,RequestPermissionOutcome::Selected(selected) if selected.option_id.0.as_ref()==self.allow_id),
            "no permission for this terminal command"
        );
        Ok(self
            .command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?)
    }
}

#[cfg(test)]
pub(in crate::harness) mod tests {
    use super::*;
    use agent_client_protocol::v1::schema::SelectedPermissionOutcome;
    pub(in crate::harness) fn descriptor(root: &Path) -> LaunchDescriptor {
        serde_json::from_value(json!({
            "version":1,"turn_id":"one","kind":"acp","executable":"/usr/bin/true","cwd":root,"text":"test",
            "pi_session_file":root.join("session"),"environment":{},"options":{"sandbox":{"mode":"project_write"}},
            "containment":{"bubblewrap":{"program":"/usr/bin/bwrap","readable":[],"home":null}}
        })).unwrap()
    }

    fn request() -> CreateTerminalRequest {
        CreateTerminalRequest::new("session", "printf")
            .args(vec!["%s".into(), "one argument".into()])
    }

    fn allow(permission: &RequestPermissionRequest) -> RequestPermissionResponse {
        RequestPermissionResponse::new(RequestPermissionOutcome::Selected(
            SelectedPermissionOutcome::new(permission.options[0].option_id.clone()),
        ))
    }

    #[tokio::test]
    async fn authorization_only_starts_the_exact_argv_in_its_original_directory() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("work");
        std::fs::create_dir(&folder).unwrap();
        let authority = Authority::new(&descriptor(&folder)).unwrap();
        let scrubber = Scrubber::default();
        let (first, grant) = authority.prepare(request(), &scrubber).unwrap();
        let (second, other) = authority.prepare(request(), &scrubber).unwrap();
        assert_ne!(grant.options[0].option_id, other.options[0].option_id);
        assert!(second.spawn(allow(&grant)).is_err());
        let finished = first
            .spawn(allow(&grant))
            .unwrap()
            .wait_with_output()
            .await
            .unwrap();
        assert!(
            finished.status.success(),
            "{}",
            String::from_utf8_lossy(&finished.stderr)
        );
        assert_eq!(finished.stdout, b"one argument");
        std::fs::rename(&folder, root.path().join("before")).unwrap();
        std::fs::create_dir(&folder).unwrap();
        assert!(authority.prepare(request(), &scrubber).is_err());
    }

    #[test]
    fn terminal_authority_refuses_ambient_access_and_agent_overrides() {
        let root = tempfile::tempdir().unwrap();
        let mut turn = descriptor(root.path());
        let authority = Authority::new(&turn).unwrap();
        for extra in [
            json!({"cwd":"/tmp"}),
            json!({"command":"./local"}),
            json!({"command":"/tmp/other"}),
            json!({"env":[{"name":"LD_PRELOAD","value":"untrusted"}]}),
            json!({"_meta":{"allow":true}}),
        ] {
            let mut value = serde_json::to_value(request()).unwrap();
            value
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert!(
                authority
                    .prepare(serde_json::from_value(value).unwrap(), &Scrubber::default())
                    .is_err()
            );
        }
        turn.options.restricted_review = true;
        assert!(Authority::new(&turn).is_none());
        turn.options.restricted_review = false;
        turn.options.sandbox.mode = SandboxMode::ProjectReadonly;
        assert!(Authority::new(&turn).is_none());
        turn.options.sandbox.mode = SandboxMode::ProjectWrite;
        turn.containment = Containment::Uncontained;
        assert!(Authority::new(&turn).is_none());
    }
}
