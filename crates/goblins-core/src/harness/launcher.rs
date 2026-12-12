#[cfg(not(target_os = "linux"))]
impl super::sandbox::SandboxedCommand {
    pub(crate) fn launcher(
        &self,
        _variables: &[(&str, &str)],
    ) -> super::types::Result<std::process::Command> {
        Err(super::types::HarnessError::Invalid(
            "a contained launch needs Bubblewrap, which only Linux has".into(),
        ))
    }
}

#[cfg(target_os = "linux")]
mod bubblewrap {
    use super::super::{
        sandbox::{SANDBOX_OWNED_VARIABLES, SandboxedCommand},
        types::*,
    };
    use std::{
        io::{Seek, Write},
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd},
            unix::process::CommandExt,
        },
        process::Command,
    };

    const LOAD_WORD: u16 = 0x20;
    const JUMP_IF_EQUAL: u16 = 0x15;
    const JUMP_IF_AT_LEAST: u16 = 0x35;
    const RETURN: u16 = 0x06;
    const ALLOW: u32 = 0x7fff_0000;
    const REFUSE: u32 = 0x0005_0000 | libc::EPERM as u32;
    const KILL: u32 = 0x8000_0000;
    const X32_SYSCALLS: u32 = 0x4000_0000;
    const SYSCALL_NUMBER: u32 = 0;
    const ARCHITECTURE: u32 = 4;
    const SECOND_ARGUMENT: u32 = 24;

    #[cfg(target_arch = "x86_64")]
    const TERMINAL_ABI: Option<[u32; 4]> = Some([0xC000_003E, 16, 0x4000_0003, 54]);
    #[cfg(target_arch = "aarch64")]
    const TERMINAL_ABI: Option<[u32; 4]> = Some([0xC000_00B7, 29, 0x4000_0028, 54]);
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const TERMINAL_ABI: Option<[u32; 4]> = None;

    fn terminal_filter() -> Result<Vec<u8>> {
        let [native, native_ioctl, compat, compat_ioctl] = TERMINAL_ABI.ok_or_else(|| {
            HarnessError::Invalid(
                "this processor has no filter against typing into the terminal, so a sandboxed terminal session is refused"
                    .into(),
            )
        })?;
        let program: [(u16, u8, u8, u32); 14] = [
            (LOAD_WORD, 0, 0, ARCHITECTURE),
            (JUMP_IF_EQUAL, 0, 3, native),
            (LOAD_WORD, 0, 0, SYSCALL_NUMBER),
            (JUMP_IF_AT_LEAST, 8, 0, X32_SYSCALLS),
            (JUMP_IF_EQUAL, 3, 6, native_ioctl),
            (JUMP_IF_EQUAL, 0, 7, compat),
            (LOAD_WORD, 0, 0, SYSCALL_NUMBER),
            (JUMP_IF_EQUAL, 0, 3, compat_ioctl),
            (LOAD_WORD, 0, 0, SECOND_ARGUMENT),
            (JUMP_IF_EQUAL, 2, 0, libc::TIOCSTI as u32),
            (JUMP_IF_EQUAL, 1, 0, libc::TIOCLINUX as u32),
            (RETURN, 0, 0, ALLOW),
            (RETURN, 0, 0, REFUSE),
            (RETURN, 0, 0, KILL),
        ];
        Ok(program
            .iter()
            .flat_map(|(code, yes, no, value)| {
                let mut instruction = code.to_le_bytes().to_vec();
                instruction.extend([*yes, *no]);
                instruction.extend(value.to_le_bytes());
                instruction
            })
            .collect())
    }

    fn memory_file(bytes: &[u8]) -> Result<OwnedFd> {
        // SAFETY: the name is a NUL-terminated literal and the call opens a new descriptor or fails.
        let raw = unsafe { libc::memfd_create(c"goblins-sandbox".as_ptr(), libc::MFD_CLOEXEC) };
        if raw < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: raw was just opened by this process and nothing else owns it.
        let mut file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(raw) });
        file.write_all(bytes)?;
        file.rewind()?;
        Ok(file.into())
    }

    impl SandboxedCommand {
        pub(crate) fn launcher(&self, variables: &[(&str, &str)]) -> Result<Command> {
            self.launch_with_mounts(variables, Vec::new())
        }

        pub(in crate::harness) fn launch_with_mounts(
            &self,
            variables: &[(&str, &str)],
            mounts: Vec<(std::fs::File, std::path::PathBuf, bool)>,
        ) -> Result<Command> {
            let mut args = self.args[..self.options_end].to_vec();
            for (name, value) in variables {
                if crate::child_process::steers_the_loader(name)
                    || SANDBOX_OWNED_VARIABLES.contains(name)
                {
                    return Err(HarnessError::Invalid(format!(
                        "{name} cannot be delivered to a sandboxed program, because the sandbox sets it or it changes what the loader runs"
                    )));
                }
                args.extend(["--setenv".into(), (*name).into(), (*value).into()]);
            }
            let mut files = Vec::new();
            for (file, target, writable) in mounts {
                args.extend([
                    if writable {
                        "--bind-fd"
                    } else {
                        "--ro-bind-fd"
                    }
                    .into(),
                    file.as_raw_fd().to_string(),
                    target.to_string_lossy().into_owned(),
                ]);
                files.push(OwnedFd::from(file));
            }
            for (target, text) in &self.context_files {
                let file = memory_file(text.as_bytes())?;
                args.extend([
                    "--ro-bind-data".into(),
                    file.as_raw_fd().to_string(),
                    target.to_string_lossy().into_owned(),
                ]);
                files.push(file);
            }
            let filter = self
                .is_terminal
                .then(|| memory_file(&terminal_filter()?))
                .transpose()?;
            if let Some(filter) = &filter {
                args.extend(["--seccomp".into(), filter.as_raw_fd().to_string()]);
            }
            let listed: Vec<u8> = args
                .iter()
                .flat_map(|argument| argument.bytes().chain(std::iter::once(0)))
                .collect();
            let listed = memory_file(&listed)?;
            let mut command = crate::agents::agent_process(&self.executable);
            command
                .env_clear()
                .arg("--args")
                .arg(listed.as_raw_fd().to_string())
                .args(&self.args[self.options_end..]);
            let is_terminal = self.is_terminal;
            let handed: Vec<OwnedFd> = std::iter::once(listed).chain(filter).chain(files).collect();
            // SAFETY: between fork and exec the hook only calls the async-signal-safe fcntl() and signal() on descriptors it owns.
            unsafe {
                command.pre_exec(move || {
                    for descriptor in &handed {
                        if libc::fcntl(descriptor.as_raw_fd(), libc::F_SETFD, 0) < 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                    }
                    if is_terminal {
                        libc::signal(libc::SIGINT, libc::SIG_IGN);
                        libc::signal(libc::SIGQUIT, libc::SIG_IGN);
                    }
                    Ok(())
                });
            }
            Ok(command)
        }
    }
}
