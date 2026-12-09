use crate::{
    link::BrowserAddress,
    setup::{self, Boot, Ended},
    wsl::{self, Presence},
};
use std::{
    env,
    ffi::{OsStr, OsString, c_void},
    iter,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process, ptr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_CANCELLED,
            ERROR_SERVICE_DOES_NOT_EXIST, GetLastError, HANDLE, LocalFree, STATUS_SUCCESS,
            WAIT_OBJECT_0,
        },
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            Cryptography::{
                BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
                BCryptHash,
            },
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::CreateDirectoryW,
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
                CoUninitialize,
            },
            Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW},
            Services::{
                CloseServiceHandle, OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT,
                SERVICE_QUERY_STATUS,
            },
            SystemInformation::{
                ComputerNameDnsHostname, GetComputerNameExW, GetSystemDirectoryW,
                GetSystemWindowsDirectoryW, GetTickCount64, OSVERSIONINFOW,
            },
            Threading::{
                CreateMutexW, GetExitCodeProcess, INFINITE, ReleaseMutex, WaitForSingleObject,
            },
        },
        UI::{
            Shell::{
                FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesCommon,
                FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86, SEE_MASK_FLAG_NO_UI,
                SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath,
                ShellExecuteExW,
            },
            WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL},
        },
    },
    core::{GUID, PWSTR},
};

const RUN_ONCE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_ONCE_VALUE: &str = "CodeGoblinsSetup";
const RUN_ONCE_COMMAND_LIMIT: usize = 260;
const RUN_ONCE_READ_LIMIT: usize = 1024;
const DIRECTORY_LIMIT: usize = 1024;
const PREPARATION_MUTEX: &str = r"Local\CodeGoblinsWindowsPreparation";
const ADMINISTRATORS_ONLY: &str = "D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)";
const BROWSER_OPEN_MASK: u32 = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(iter::once(0)).collect()
}

fn directory(read: impl Fn(*mut u16, u32) -> u32) -> Option<PathBuf> {
    let mut buffer = vec![0u16; DIRECTORY_LIMIT];
    let length =
        usize::try_from(read(buffer.as_mut_ptr(), u32::try_from(buffer.len()).ok()?)).ok()?;
    (length > 0 && length < buffer.len())
        .then(|| PathBuf::from(OsString::from_wide(&buffer[..length])))
}

pub fn nonce() -> Option<String> {
    let mut random = [0u8; 32];
    // SAFETY: the buffer is writable for the length passed with it, and the system generator needs no handle.
    let status = unsafe {
        BCryptGenRandom(
            ptr::null_mut(),
            random.as_mut_ptr(),
            random.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    (status == STATUS_SUCCESS).then(|| random.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn sha256(bytes: &[u8]) -> Option<String> {
    let mut digest = [0u8; 32];
    let length = u32::try_from(bytes.len()).ok()?;
    // SAFETY: both buffers are valid for the lengths passed with them, and the SHA-256 pseudo-handle needs no setup.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            ptr::null(),
            0,
            bytes.as_ptr(),
            length,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    (status == STATUS_SUCCESS).then(|| digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn system_directory() -> Option<PathBuf> {
    // SAFETY: the buffer is writable for the length passed with it.
    directory(|buffer, length| unsafe { GetSystemDirectoryW(buffer, length) })
}

fn windows_directory() -> Option<PathBuf> {
    // SAFETY: the buffer is writable for the length passed with it.
    directory(|buffer, length| unsafe { GetSystemWindowsDirectoryW(buffer, length) })
}

pub fn system_program_path(name: &str) -> Option<PathBuf> {
    Some(system_directory()?.join(name))
}

fn known_folder(folder: &GUID) -> Option<PathBuf> {
    let mut path: PWSTR = ptr::null_mut();
    // SAFETY: a valid folder id, the default flags and the caller's own token; the result is freed below.
    let status = unsafe { SHGetKnownFolderPath(folder, 0, ptr::null_mut(), &mut path) };
    let found = (status >= 0 && !path.is_null()).then(|| {
        // SAFETY: on success the result is a NUL-terminated wide string owned by this call.
        let length = (0..)
            .take_while(|index| unsafe { *path.add(*index) } != 0)
            .count();
        // SAFETY: the first `length` units of the string were read just above.
        PathBuf::from(OsString::from_wide(unsafe {
            std::slice::from_raw_parts(path, length)
        }))
    });
    // SAFETY: the string was allocated by SHGetKnownFolderPath and is freed once, even on failure.
    unsafe { CoTaskMemFree(path.cast()) };
    found
}

pub fn elevated_environment(temporary: &Path) -> Option<Vec<(&'static str, OsString)>> {
    let windows = windows_directory()?;
    let system = system_directory()?;
    let drive = windows.components().next()?.as_os_str().to_os_string();
    let path = env::join_paths([&system, &windows]).ok()?;
    let program_data = known_folder(&FOLDERID_ProgramData)?.into_os_string();
    Some(vec![
        ("SystemRoot", windows.clone().into_os_string()),
        ("windir", windows.into_os_string()),
        ("SystemDrive", drive),
        ("TEMP", temporary.as_os_str().to_os_string()),
        ("TMP", temporary.as_os_str().to_os_string()),
        ("PATH", path),
        ("ComSpec", system.join("cmd.exe").into_os_string()),
        (
            "ProgramFiles",
            known_folder(&FOLDERID_ProgramFiles)?.into_os_string(),
        ),
        (
            "ProgramFiles(x86)",
            known_folder(&FOLDERID_ProgramFilesX86)?.into_os_string(),
        ),
        (
            "ProgramW6432",
            known_folder(&FOLDERID_ProgramFilesX64)?.into_os_string(),
        ),
        (
            "CommonProgramFiles",
            known_folder(&FOLDERID_ProgramFilesCommon)?.into_os_string(),
        ),
        ("ProgramData", program_data.clone()),
        ("ALLUSERSPROFILE", program_data),
    ])
}

fn private_folder(parent: &Path, name: &str) -> Option<PathBuf> {
    let path = parent.join(name);
    let rules = wide(ADMINISTRATORS_ONLY);
    let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
    // SAFETY: a NUL-terminated SDDL string; the descriptor it returns is freed below.
    let is_converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rules.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        )
    } != 0;
    if !is_converted {
        return None;
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).ok()?,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let target = wide(&path);
    // SAFETY: a NUL-terminated path and attributes that point to a live descriptor.
    let is_created = unsafe { CreateDirectoryW(target.as_ptr(), &attributes) } != 0;
    // SAFETY: the descriptor came from the conversion above and is freed once.
    unsafe { LocalFree(descriptor) };
    is_created.then_some(path)
}

pub fn private_temporary() -> Option<PathBuf> {
    let name = format!(
        "CodeGoblinsPreparation-{}-{}",
        process::id(),
        // SAFETY: GetTickCount64 takes no arguments and only reads the system tick count.
        unsafe { GetTickCount64() }
    );
    private_folder(&windows_directory()?.join("Temp"), &name)
}

pub struct Held(HANDLE);

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: the mutex was created and is owned by this process, and is released and closed once.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

pub enum Preparation {
    Held(Held),
    Busy,
    Unavailable,
}

pub fn hold_preparation() -> Preparation {
    let name = wide(PREPARATION_MUTEX);
    // SAFETY: default security, an initial owner request and a NUL-terminated name.
    let handle = unsafe { CreateMutexW(ptr::null(), 1, name.as_ptr()) };
    // SAFETY: GetLastError reads this thread's last error, set by CreateMutexW.
    let error = unsafe { GetLastError() };
    if handle.is_null() {
        return if error == ERROR_ACCESS_DENIED {
            Preparation::Busy
        } else {
            Preparation::Unavailable
        };
    }
    if error == ERROR_ALREADY_EXISTS {
        // SAFETY: the handle was opened above, is not owned and is closed once.
        unsafe { CloseHandle(handle) };
        return Preparation::Busy;
    }
    Preparation::Held(Held(handle))
}

pub fn boot() -> Boot {
    // SAFETY: GetTickCount64 takes no arguments and only reads the system tick count.
    let since_start = Duration::from_millis(unsafe { GetTickCount64() });
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Boot(now.saturating_sub(since_start).as_secs())
}

fn windows_build() -> Option<u32> {
    let mut information = OSVERSIONINFOW {
        dwOSVersionInfoSize: u32::try_from(size_of::<OSVERSIONINFOW>()).ok()?,
        ..OSVERSIONINFOW::default()
    };
    // SAFETY: the structure is owned here and its size field is set as RtlGetVersion requires.
    let status = unsafe { RtlGetVersion(&mut information) };
    (status == STATUS_SUCCESS).then_some(information.dwBuildNumber)
}

fn service(name: &str) -> Presence {
    let name = wide(name);
    // SAFETY: null machine and database names select the local service manager.
    let manager = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if manager.is_null() {
        return Presence::Unknown;
    }
    // SAFETY: the manager handle is open and the name is NUL-terminated.
    let opened = unsafe { OpenServiceW(manager, name.as_ptr(), SERVICE_QUERY_STATUS) };
    // SAFETY: GetLastError reads this thread's last error, set by OpenServiceW.
    let error = unsafe { GetLastError() };
    let presence = if !opened.is_null() {
        // SAFETY: the service handle was opened above and is closed once.
        unsafe { CloseServiceHandle(opened) };
        Presence::Present
    } else if error == ERROR_SERVICE_DOES_NOT_EXIST {
        Presence::Absent
    } else {
        Presence::Unknown
    };
    // SAFETY: the manager handle was opened above and is closed once.
    unsafe { CloseServiceHandle(manager) };
    presence
}

pub fn components() -> Presence {
    match windows_build() {
        Some(build) => wsl::combined(
            wsl::required_services(build)
                .iter()
                .map(|name| service(name)),
        ),
        None => Presence::Unknown,
    }
}

struct Apartment {
    is_initialized: bool,
}

impl Apartment {
    fn enter() -> Self {
        // SAFETY: the reserved pointer is null as required; a failure leaves COM untouched.
        let result = unsafe {
            CoInitializeEx(
                ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        Self {
            is_initialized: result >= 0,
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.is_initialized {
            // SAFETY: balances the successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

pub fn elevate(owner: Option<isize>, step: setup::Step) -> Ended {
    let Some(argument) = step.elevated_argument() else {
        return Ended::Failed("this step does not run elevated".to_string());
    };
    let Ok(program) = env::current_exe() else {
        return Ended::Failed("Code Goblins could not find its own program".to_string());
    };
    let program = wide(program.as_os_str());
    let verb = wide("runas");
    let parameters = wide(format!("{} {argument}", setup::ELEVATED_FLAG));
    let _apartment = Apartment::enter();
    let mut execute = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: owner.map_or(ptr::null_mut(), |handle| handle as *mut c_void),
        lpVerb: verb.as_ptr(),
        lpFile: program.as_ptr(),
        lpParameters: parameters.as_ptr(),
        nShow: SW_HIDE,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: every string the structure points to is NUL-terminated and outlives the call.
    if unsafe { ShellExecuteExW(&mut execute) } == 0 {
        // SAFETY: GetLastError reads this thread's last error, set by ShellExecuteExW.
        return match unsafe { GetLastError() } {
            ERROR_CANCELLED => Ended::Declined,
            error => Ended::Failed(format!(
                "Windows did not start the preparation (error {error})"
            )),
        };
    }
    if execute.hProcess.is_null() {
        return Ended::Unknown;
    }
    let mut code = 0u32;
    // SAFETY: the process handle came from ShellExecuteExW and is closed once below.
    let ended = unsafe {
        if WaitForSingleObject(execute.hProcess, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(execute.hProcess, &mut code) != 0
        {
            setup::ended_from_elevated_exit(code)
        } else {
            Ended::Unknown
        }
    };
    // SAFETY: the handle is still open and owned here.
    unsafe { CloseHandle(execute.hProcess) };
    ended
}

pub fn machine_name() -> Option<String> {
    let mut name = vec![0u16; DIRECTORY_LIMIT];
    let mut length = u32::try_from(name.len()).ok()?;
    // SAFETY: the buffer is writable for the length passed with it, which the call updates.
    let is_read =
        unsafe { GetComputerNameExW(ComputerNameDnsHostname, name.as_mut_ptr(), &mut length) } != 0;
    let length = usize::try_from(length).ok()?;
    (is_read && length < name.len()).then(|| String::from_utf16_lossy(&name[..length]))
}

pub fn open_in_browser(address: &BrowserAddress) -> bool {
    let verb = wide("open");
    let file = wide(address.as_str());
    let _apartment = Apartment::enter();
    let mut execute = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: BROWSER_OPEN_MASK,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: every string the structure points to is NUL-terminated and outlives the call.
    unsafe { ShellExecuteExW(&mut execute) != 0 }
}

fn resume_command() -> Option<Vec<u16>> {
    let program = env::current_exe().ok()?;
    let command = format!("\"{}\"", wsl::plain_path(program.to_str()?));
    (command.len() <= RUN_ONCE_COMMAND_LIMIT).then(|| wide(command))
}

fn registered_resume() -> Option<Vec<u16>> {
    let key = wide(RUN_ONCE_KEY);
    let value = wide(RUN_ONCE_VALUE);
    let mut buffer = vec![0u16; RUN_ONCE_READ_LIMIT];
    let mut bytes = u32::try_from(buffer.len() * 2).ok()?;
    // SAFETY: the buffer holds `bytes` bytes and every name is NUL-terminated.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (status == 0).then(|| {
        buffer.truncate(bytes as usize / 2);
        buffer
    })
}

pub fn register_resume() -> bool {
    let Some(command) = resume_command() else {
        return false;
    };
    let key = wide(RUN_ONCE_KEY);
    let value = wide(RUN_ONCE_VALUE);
    let Ok(bytes) = u32::try_from(command.len() * 2) else {
        return false;
    };
    // SAFETY: the data is a NUL-terminated wide string of `bytes` bytes, as REG_SZ requires.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            REG_SZ,
            command.as_ptr().cast(),
            bytes,
        )
    };
    status == 0 && registered_resume() == Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows_sys::Win32::Security::{
        Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW,
        DACL_SECURITY_INFORMATION, GetFileSecurityW, SetFileSecurityW,
    };

    const PLANTED: [&str; 11] = [
        "SystemRoot",
        "windir",
        "SystemDrive",
        "PATH",
        "ComSpec",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "CommonProgramFiles",
        "ProgramData",
        "ALLUSERSPROFILE",
    ];

    #[test]
    fn sha256_matches_the_published_vectors() {
        assert_eq!(
            sha256(b"abc").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(
            sha256(b"").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
    }

    #[test]
    fn system_programs_and_the_elevated_environment_ignore_a_planted_environment() {
        let temporary = env::temp_dir().join("goblins-private-temporary");
        let before = system_program_path("wsl.exe").expect("the system directory");
        let clean = elevated_environment(&temporary).expect("an elevated environment");
        let planted = env::temp_dir().join("planted-environment");
        let originals: Vec<_> = PLANTED.iter().map(env::var_os).collect();
        for name in PLANTED {
            // SAFETY: no other test in this crate reads or writes these variables.
            unsafe { env::set_var(name, planted.join(name)) };
        }
        let during = system_program_path("wsl.exe");
        let environment = elevated_environment(&temporary);
        for (name, original) in PLANTED.iter().zip(originals) {
            // SAFETY: as above; this restores the value read before.
            unsafe {
                match original {
                    Some(value) => env::set_var(name, value),
                    None => env::remove_var(name),
                }
            }
        }
        assert_eq!(during.as_ref(), Some(&before));
        assert!(before.ends_with("wsl.exe") && !before.starts_with(&planted));
        assert_eq!(before.parent(), system_directory().as_deref());
        let environment = environment.expect("an elevated environment");
        assert_eq!(environment, clean);
        let names: Vec<_> = environment.iter().map(|(name, _)| *name).collect();
        for name in PLANTED.iter().chain(&["TEMP", "TMP"]) {
            assert!(names.contains(name), "{name} is missing");
        }
        assert!(
            environment
                .iter()
                .all(|(_, value)| !Path::new(value).starts_with(&planted))
        );
        let value = |wanted: &str| {
            environment
                .iter()
                .find(|(name, _)| *name == wanted)
                .map(|(_, value)| PathBuf::from(value))
        };
        assert_eq!(value("TEMP"), Some(temporary));
        assert_eq!(value("ComSpec"), system_program_path("cmd.exe"));
        assert_eq!(value("ProgramData"), value("ALLUSERSPROFILE"));
    }

    fn descriptor_of(path: &Path) -> String {
        let target = wide(path);
        let mut needed = 0u32;
        // SAFETY: a NUL-terminated path and a zero-length query for the needed size.
        unsafe {
            GetFileSecurityW(
                target.as_ptr(),
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        let mut buffer = vec![0u8; needed as usize];
        // SAFETY: the buffer holds the size the first call asked for.
        let is_read = unsafe {
            GetFileSecurityW(
                target.as_ptr(),
                DACL_SECURITY_INFORMATION,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        } != 0;
        assert!(is_read, "the folder's security could not be read");
        let mut text: PWSTR = ptr::null_mut();
        // SAFETY: a descriptor read above; the string it returns is freed below.
        let is_converted = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                buffer.as_mut_ptr().cast(),
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                ptr::null_mut(),
            )
        } != 0;
        assert!(is_converted);
        // SAFETY: the converted string is NUL-terminated and owned here.
        let length = (0..)
            .take_while(|index| unsafe { *text.add(*index) } != 0)
            .count();
        // SAFETY: the first `length` units were read just above.
        let rules = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
        // SAFETY: the string came from the conversion above and is freed once.
        unsafe { LocalFree(text.cast()) };
        rules
    }

    #[test]
    fn the_private_temporary_folder_admits_only_administrators_and_is_never_reused() {
        let parent = env::temp_dir();
        let name = format!("goblins-private-check-{}", process::id());
        let folder = private_folder(&parent, &name).expect("a new private folder");
        let rules = descriptor_of(&folder);
        let is_second = private_folder(&parent, &name).is_some();
        give_back_to_owner(&folder);
        let is_removed = fs::remove_dir(&folder).is_ok();
        assert_eq!(rules, ADMINISTRATORS_ONLY);
        assert!(!is_second, "an existing folder was taken as private");
        assert!(is_removed);
    }

    fn give_back_to_owner(path: &Path) {
        let rules = wide("D:(A;;FA;;;OW)");
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let target = wide(path);
        // SAFETY: a NUL-terminated SDDL string and path; the owner may always rewrite the list, and the descriptor is freed once.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rules.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            );
            SetFileSecurityW(target.as_ptr(), DACL_SECURITY_INFORMATION, descriptor);
            LocalFree(descriptor);
        }
    }

    #[test]
    fn the_browser_is_asked_without_a_dialog_from_a_background_thread() {
        assert_eq!(
            BROWSER_OPEN_MASK,
            SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            "a missing default browser must fail quietly, not raise a system dialog"
        );
    }

    #[test]
    fn a_second_preparation_is_refused_while_the_first_holds_it() {
        let first = hold_preparation();
        assert!(matches!(first, Preparation::Held(_)));
        assert!(matches!(hold_preparation(), Preparation::Busy));
        drop(first);
        assert!(matches!(hold_preparation(), Preparation::Held(_)));
    }
}
