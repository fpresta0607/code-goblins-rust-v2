#![cfg(target_os = "linux")]

use goblins_core::secrets::read_from_terminal;
use std::{
    ffi::CStr,
    fs::{File, OpenOptions},
    io::{self, Read},
    os::{
        fd::{AsFd, AsRawFd, FromRawFd},
        unix::{fs::OpenOptionsExt, process::ExitStatusExt},
    },
    process::{Command, Stdio},
};

const INSIDE: &str = "GOBLINS_TEST_HIDDEN_PROMPT";
const PROMPT: &str = "Key (typing is hidden): ";

fn terminal_pair() -> (File, File) {
    let controller = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
    assert!(controller >= 0, "{}", io::Error::last_os_error());
    let controller = unsafe { File::from_raw_fd(controller) };
    assert_eq!(unsafe { libc::grantpt(controller.as_raw_fd()) }, 0);
    assert_eq!(unsafe { libc::unlockpt(controller.as_raw_fd()) }, 0);
    let mut name = [0 as libc::c_char; 128];
    assert_eq!(
        unsafe { libc::ptsname_r(controller.as_raw_fd(), name.as_mut_ptr(), name.len()) },
        0
    );
    let path = unsafe { CStr::from_ptr(name.as_ptr()) }
        .to_str()
        .unwrap()
        .to_owned();
    let terminal = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(path)
        .unwrap();
    (controller, terminal)
}

fn shown_until(controller: &mut File, expected: &str) {
    let mut shown = Vec::new();
    while !String::from_utf8_lossy(&shown).contains(expected) {
        let mut chunk = [0_u8; 256];
        let read = controller.read(&mut chunk).unwrap();
        assert!(read > 0, "{}", String::from_utf8_lossy(&shown));
        shown.extend_from_slice(&chunk[..read]);
    }
}

fn echoes(terminal: &File) -> bool {
    let mut settings = unsafe { std::mem::zeroed::<libc::termios>() };
    assert_eq!(
        unsafe { libc::tcgetattr(terminal.as_raw_fd(), &mut settings) },
        0
    );
    settings.c_lflag & libc::ECHO != 0
}

#[test]
#[ignore = "runs inside its outer test, with a pseudo-terminal for its input"]
fn waiting_at_the_hidden_prompt() {
    assert!(
        std::env::var_os(INSIDE).is_some(),
        "this test runs only inside its outer test"
    );
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) }, 0);
    let terminal = io::stdin();
    let mut shown = File::from(terminal.as_fd().try_clone_to_owned().unwrap());

    let typed = read_from_terminal(terminal.as_fd(), PROMPT, &mut shown);

    panic!("the prompt returned instead of ending: {:?}", typed.err());
}

#[test]
fn a_signal_at_the_hidden_prompt_ends_the_process_and_leaves_echo_on() {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
        let (mut controller, terminal) = terminal_pair();
        let mut prompting = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "waiting_at_the_hidden_prompt",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(INSIDE, "1")
            .env("RUST_BACKTRACE", "0")
            .stdin(Stdio::from(terminal.try_clone().unwrap()))
            .stdout(Stdio::from(terminal.try_clone().unwrap()))
            .stderr(Stdio::from(terminal.try_clone().unwrap()))
            .spawn()
            .unwrap();
        shown_until(&mut controller, PROMPT);
        let hidden_while_waiting = !echoes(&terminal);

        assert_eq!(
            unsafe { libc::kill(prompting.id() as libc::pid_t, signal) },
            0
        );
        let ended = prompting.wait().unwrap();

        assert!(hidden_while_waiting, "signal {signal}");
        assert_eq!(ended.signal(), Some(signal), "{ended:?}");
        assert!(echoes(&terminal), "echo stayed off after signal {signal}");
    }
}
