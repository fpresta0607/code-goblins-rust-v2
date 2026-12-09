use super::{Result, SecretError, SecretValue, value::MAX_SECRET_BYTES};
use std::{
    fs::File,
    io::{self, IsTerminal, Read, Write},
    os::fd::{AsRawFd, BorrowedFd},
};
use zeroize::{Zeroize, Zeroizing};

struct EchoOff<'a> {
    terminal: BorrowedFd<'a>,
    before: libc::termios,
}

impl<'a> EchoOff<'a> {
    fn start(terminal: BorrowedFd<'a>) -> io::Result<Self> {
        let mut before = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(terminal.as_raw_fd(), &mut before) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut hidden = before;
        hidden.c_lflag &= !libc::ECHO;
        hidden.c_lflag |= libc::ECHONL;
        if unsafe { libc::tcsetattr(terminal.as_raw_fd(), libc::TCSAFLUSH, &hidden) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { terminal, before })
    }
}

impl Drop for EchoOff<'_> {
    fn drop(&mut self) {
        unsafe { libc::tcsetattr(self.terminal.as_raw_fd(), libc::TCSAFLUSH, &self.before) };
    }
}

fn typed_line(terminal: BorrowedFd<'_>) -> Result<Zeroizing<Vec<u8>>> {
    let mut input = File::from(terminal.try_clone_to_owned()?);
    let mut line = Zeroizing::new(vec![0_u8; MAX_SECRET_BYTES + 1]);
    let mut filled = 0;
    loop {
        if let Some(end) = line[..filled].iter().position(|byte| *byte == b'\n') {
            line.truncate(end);
            return Ok(line);
        }
        if filled == line.len() {
            return Err(SecretError::Invalid("a key is at most 32768 bytes"));
        }
        let read = input.read(&mut line[filled..])?;
        if read == 0 {
            line.truncate(filled);
            return Ok(line);
        }
        filled += read;
    }
}

pub fn read_from_terminal(
    terminal: BorrowedFd<'_>,
    prompt: &str,
    shown_on: &mut impl Write,
) -> Result<SecretValue> {
    if !terminal.is_terminal() {
        return Err(SecretError::Invalid("a key is read only from a terminal"));
    }
    let echo_off = EchoOff::start(terminal)?;
    shown_on.write_all(prompt.as_bytes())?;
    shown_on.flush()?;
    let line = typed_line(terminal)?;
    drop(echo_off);
    let typed = String::from_utf8(line.to_vec()).map_err(|error| {
        error.into_bytes().zeroize();
        SecretError::Invalid("a key is UTF-8 text")
    })?;
    SecretValue::new(typed)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{
        ffi::CStr,
        fs::OpenOptions,
        os::{
            fd::{AsFd, FromRawFd},
            unix::fs::OpenOptionsExt,
        },
    };

    const TYPED: &str = "typed-recognisable-key-0452";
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

    fn shown_until(controller: &mut File, expected: &str) -> String {
        let mut shown = Vec::new();
        while !String::from_utf8_lossy(&shown).contains(expected) {
            let mut chunk = [0_u8; 256];
            let read = controller.read(&mut chunk).unwrap();
            assert!(read > 0, "{}", String::from_utf8_lossy(&shown));
            shown.extend_from_slice(&chunk[..read]);
        }
        String::from_utf8(shown).unwrap()
    }

    fn echoes(terminal: &File) -> bool {
        let mut settings = unsafe { std::mem::zeroed::<libc::termios>() };
        assert_eq!(
            unsafe { libc::tcgetattr(terminal.as_raw_fd(), &mut settings) },
            0
        );
        settings.c_lflag & libc::ECHO != 0
    }

    fn same(value: &SecretValue, expected: &str) -> bool {
        crate::secrets::Scrubber::new([value]).scrub(expected) == crate::secrets::REDACTED
    }

    fn typed_at(
        controller: &mut File,
        terminal: File,
        typing: &str,
    ) -> (Result<SecretValue>, File, String) {
        let reader = std::thread::spawn(move || {
            let mut prompt_on = terminal.try_clone().unwrap();
            let typed = read_from_terminal(terminal.as_fd(), PROMPT, &mut prompt_on);
            (typed, terminal)
        });
        let mut shown = shown_until(controller, PROMPT);
        controller.write_all(typing.as_bytes()).unwrap();
        let (typed, terminal) = reader.join().unwrap();
        shown.push_str(&shown_until(controller, "\n"));
        (typed, terminal, shown)
    }

    #[test]
    fn a_key_typed_at_a_terminal_is_read_without_echo_and_echo_comes_back() {
        let (mut controller, terminal) = terminal_pair();
        assert!(echoes(&terminal));

        let (typed, terminal, shown) = typed_at(&mut controller, terminal, &format!("{TYPED}\n"));

        assert!(same(&typed.unwrap(), TYPED));
        assert_eq!(shown, format!("{PROMPT}\r\n"));
        assert!(echoes(&terminal));
    }

    #[test]
    fn lines_typed_after_the_key_are_dropped_and_never_reach_the_shell() {
        let (mut controller, terminal) = terminal_pair();

        let (typed, terminal, _) = typed_at(
            &mut controller,
            terminal,
            &format!("{TYPED}\necho typed-after-the-key\n"),
        );
        let flags = unsafe { libc::fcntl(terminal.as_raw_fd(), libc::F_GETFL) };
        assert_eq!(
            unsafe {
                libc::fcntl(
                    terminal.as_raw_fd(),
                    libc::F_SETFL,
                    flags | libc::O_NONBLOCK,
                )
            },
            0
        );
        let left = (&terminal).read(&mut [0_u8; 64]);

        assert!(same(&typed.unwrap(), TYPED));
        assert_eq!(
            left.map_err(|error| error.kind()),
            Err(io::ErrorKind::WouldBlock)
        );
    }

    #[test]
    fn a_line_typed_before_the_prompt_is_dropped_and_never_taken_for_the_key() {
        let (mut controller, terminal) = terminal_pair();
        controller.write_all(b"typed-before-the-prompt\n").unwrap();

        let (typed, _, _) = typed_at(&mut controller, terminal, &format!("{TYPED}\n"));

        assert!(same(&typed.unwrap(), TYPED));
    }

    #[test]
    fn an_empty_line_is_refused() {
        let (mut controller, terminal) = terminal_pair();

        let (typed, terminal, _) = typed_at(&mut controller, terminal, "\n");

        assert!(matches!(typed, Err(SecretError::Invalid(_))));
        assert!(echoes(&terminal));
    }

    #[test]
    fn input_that_is_not_a_terminal_is_refused_and_left_unread() {
        let (mut reader, mut writer) = io::pipe().unwrap();
        writer.write_all(format!("{TYPED}\n").as_bytes()).unwrap();
        drop(writer);
        let mut prompt = Vec::new();

        let refused = read_from_terminal(reader.as_fd(), PROMPT, &mut prompt);
        let mut left = String::new();
        reader.read_to_string(&mut left).unwrap();

        assert!(matches!(
            refused,
            Err(SecretError::Invalid("a key is read only from a terminal"))
        ));
        assert!(prompt.is_empty());
        assert_eq!(left, format!("{TYPED}\n"));
    }
}
