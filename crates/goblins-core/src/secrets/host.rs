use std::{ffi::CStr, io};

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
        Ok(Self::from_kernel_release(&release.to_string_lossy()))
    }

    fn from_kernel_release(release: &str) -> Self {
        if release.to_ascii_lowercase().contains("microsoft") {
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
    fn only_a_kernel_built_by_microsoft_for_wsl_is_taken_for_wsl() {
        for (release, host) in [
            ("6.6.87.2-microsoft-standard-WSL2", Host::Wsl),
            ("5.15.167.4-microsoft-standard-WSL2+", Host::Wsl),
            ("4.4.0-22621-Microsoft", Host::Wsl),
            ("6.8.0-49-generic", Host::Other),
            ("5.15.0-1057-azure", Host::Other),
            ("24.1.0", Host::Other),
            ("", Host::Other),
        ] {
            assert_eq!(Host::from_kernel_release(release), host, "{release}");
        }
    }

    #[test]
    fn the_running_kernel_names_a_host() {
        assert!(Host::running().is_ok());
    }
}
