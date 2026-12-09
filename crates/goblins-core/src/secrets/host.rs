use std::{ffi::CStr, io, path::Path};

const WSL_RUNTIME_FOLDER: &str = "/run/WSL";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Wsl,
    Other,
}

impl Host {
    pub fn running() -> io::Result<Self> {
        let mut system = unsafe { std::mem::zeroed::<libc::utsname>() };
        if unsafe { libc::uname(&mut system) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let release = unsafe { CStr::from_ptr(system.release.as_ptr()) };
        let has_wsl_runtime_folder = std::fs::symlink_metadata(Path::new(WSL_RUNTIME_FOLDER))
            .is_ok_and(|folder| folder.is_dir());
        Ok(Self::from_facts(
            &release.to_string_lossy(),
            has_wsl_runtime_folder,
        ))
    }

    fn from_facts(kernel_release: &str, has_wsl_runtime_folder: bool) -> Self {
        if has_wsl_runtime_folder || kernel_release.to_ascii_lowercase().contains("microsoft") {
            Self::Wsl
        } else {
            Self::Other
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_a_kernel_built_for_wsl_or_the_wsl_runtime_folder_means_wsl() {
        for (release, has_wsl_runtime_folder, host) in [
            ("6.6.87.2-microsoft-standard-WSL2", true, Host::Wsl),
            ("6.6.87.2-microsoft-standard-WSL2", false, Host::Wsl),
            ("5.15.167.4-microsoft-standard-WSL2+", false, Host::Wsl),
            ("4.4.0-22621-Microsoft", false, Host::Wsl),
            ("6.12.9-custom-built-for-wsl", true, Host::Wsl),
            ("6.8.0-49-generic", false, Host::Other),
            ("5.15.0-1057-azure", false, Host::Other),
            ("24.1.0", false, Host::Other),
            ("", false, Host::Other),
        ] {
            assert_eq!(
                Host::from_facts(release, has_wsl_runtime_folder),
                host,
                "{release} {has_wsl_runtime_folder}"
            );
        }
    }

    #[test]
    fn the_running_kernel_names_a_host() {
        assert!(Host::running().is_ok());
    }
}
