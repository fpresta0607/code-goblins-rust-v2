#[cfg(unix)]
use std::process::{Command, Stdio};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use tauri::Url;

#[cfg(target_os = "macos")]
const SYSTEM_OPENER: &str = "open";
#[cfg(all(unix, not(target_os = "macos")))]
const SYSTEM_OPENER: &str = "xdg-open";
const THIS_MACHINE_SUFFIXES: [&str; 4] = [".localhost", ".local", ".internal", ".localdomain"];
const NAT64_PREFIX: [u16; 6] = [0x64, 0xff9b, 0, 0, 0, 0];

const IS_NEW_WINDOW_DECIDED_AS_A_NAVIGATION: bool = cfg!(target_os = "macos");
const BURST: Duration = Duration::from_secs(2);

static RECENT: Mutex<Recent> = Mutex::new(Recent(Vec::new()));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    NewWindow,
    Navigation,
}

#[derive(Default)]
struct Recent(Vec<(String, Instant)>);

impl Recent {
    fn admits(&mut self, address: &str, now: Instant) -> bool {
        self.0
            .retain(|(_, at)| now.saturating_duration_since(*at) < BURST);
        let is_repeat = self.0.iter().any(|(asked, _)| asked == address);
        self.0.retain(|(asked, _)| asked != address);
        self.0.push((address.to_owned(), now));
        !is_repeat
    }
}

pub struct BrowserAddress(Url);

impl BrowserAddress {
    pub fn requested(url: &Url, request: Request) -> Option<Self> {
        let may_open = match request {
            Request::NewWindow => true,
            Request::Navigation => IS_NEW_WINDOW_DECIDED_AS_A_NAVIGATION,
        };
        may_open.then(|| Self::checked(url)).flatten()
    }

    pub fn checked(url: &Url) -> Option<Self> {
        Self::checked_on(url, machine_name().as_deref())
    }

    fn checked_on(url: &Url, machine: Option<&str>) -> Option<Self> {
        let is_plain_https =
            url.scheme() == "https" && url.username().is_empty() && url.password().is_none();
        let is_elsewhere = url
            .host_str()
            .is_some_and(|host| !is_this_machine(host, machine));
        (is_plain_https && is_elsewhere).then(|| Self(url.clone()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn open(self) {
        let is_admitted = RECENT
            .lock()
            .is_ok_and(|mut recent| recent.admits(self.as_str(), Instant::now()));
        if !is_admitted {
            return;
        }
        thread::spawn(move || {
            if !hand_to_system_browser(&self) {
                eprintln!("desktop link: the system browser did not take the address");
            }
        });
    }
}

fn is_this_machine(host: &str, machine: Option<&str>) -> bool {
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    let literal = name
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(&name);
    if let Ok(address) = literal.parse::<IpAddr>() {
        return is_this_machine_address(address);
    }
    let first_label = name.split('.').next().unwrap_or_default();
    name == "localhost"
        || THIS_MACHINE_SUFFIXES
            .iter()
            .any(|suffix| name.ends_with(suffix))
        || machine
            .and_then(|machine| machine.split('.').next())
            .is_some_and(|machine| !machine.is_empty() && machine.eq_ignore_ascii_case(first_label))
}

fn is_this_machine_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => address.is_loopback() || address.octets()[0] == 0,
        IpAddr::V6(address) => {
            let segments = address.segments();
            let embedded = if segments[..6] == NAT64_PREFIX {
                let [high, low] = [segments[6], segments[7]].map(u16::to_be_bytes);
                Some(Ipv4Addr::new(high[0], high[1], low[0], low[1]))
            } else {
                address.to_ipv4()
            };
            address.is_loopback()
                || address.is_unspecified()
                || embedded.is_some_and(|embedded| is_this_machine_address(IpAddr::V4(embedded)))
        }
    }
}

#[cfg(windows)]
fn machine_name() -> Option<String> {
    crate::native_windows::machine_name()
}

#[cfg(unix)]
fn machine_name() -> Option<String> {
    let mut name = [0u8; 256];
    // SAFETY: the buffer is writable for the length passed with it.
    let status = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
    let length = name.iter().position(|byte| *byte == 0)?;
    (status == 0).then(|| String::from_utf8_lossy(&name[..length]).into_owned())
}

#[cfg(windows)]
fn hand_to_system_browser(address: &BrowserAddress) -> bool {
    crate::native_windows::open_in_browser(address)
}

#[cfg(unix)]
fn hand_to_system_browser(address: &BrowserAddress) -> bool {
    Command::new(SYSTEM_OPENER)
        .arg(address.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection;

    const MACHINE: &str = "Goblin-Box";

    fn checked(address: &str) -> Option<String> {
        BrowserAddress::checked_on(&Url::parse(address).unwrap(), Some(MACHINE))
            .map(|url| url.as_str().to_string())
    }

    #[test]
    fn only_an_https_address_of_another_machine_goes_to_the_system_browser() {
        for (address, expected) in [
            (
                "https://github.com/owner/repository/pull/7",
                Some("https://github.com/owner/repository/pull/7"),
            ),
            (
                "https://example.com:8443/sign-in?step=2#top",
                Some("https://example.com:8443/sign-in?step=2#top"),
            ),
            ("HTTPS://Example.COM/Path", Some("https://example.com/Path")),
            ("https://192.0.2.7/", Some("https://192.0.2.7/")),
            ("https://[2001:db8::7]/", Some("https://[2001:db8::7]/")),
            (
                "https://[64:ff9b::c000:207]/",
                Some("https://[64:ff9b::c000:207]/"),
            ),
            (
                "https://goblin-boxes.example.com/",
                Some("https://goblin-boxes.example.com/"),
            ),
            (
                "https://example.local.example.com/",
                Some("https://example.local.example.com/"),
            ),
            ("http://example.com/", None),
            ("http://github.com/owner/repository/pull/7", None),
            ("file:///etc/passwd", None),
            ("file:///C:/Windows/System32/cmd.exe", None),
            ("javascript:alert(1)", None),
            ("data:text/html,<p>page</p>", None),
            ("blob:https://example.com/0f6e", None),
            ("about:blank", None),
            ("mailto:someone@example.com", None),
            ("ftp://example.com/file", None),
            ("wss://example.com/socket", None),
            ("ms-settings:privacy-microphone", None),
            ("vscode://file/home/notes.txt", None),
            ("goblins://localhost/windows.html", None),
            ("tauri://localhost/index.html", None),
            ("http://127.0.0.1:4729/", None),
            ("https://127.0.0.1:4729/", None),
            ("https://127.0.0.2/", None),
            ("https://127.1/", None),
            ("https://0x7f.1/", None),
            ("https://0.0.0.0/", None),
            ("https://[::1]:4729/", None),
            ("https://[::]/", None),
            ("https://[::ffff:127.0.0.1]/", None),
            ("https://localhost/", None),
            ("https://LOCALHOST./", None),
            ("https://goblins.localhost/windows.html", None),
            ("https://tauri.localhost/index.html", None),
            ("http://goblins.localhost/windows.html", None),
            ("https://name@example.com/", None),
            ("https://name:word@example.com/", None),
            ("https://:word@example.com/", None),
            ("https://0.1.2.3/", None),
            ("https://[::7f00:1]/", None),
            ("https://[::127.0.0.1]/", None),
            ("https://[64:ff9b::7f00:1]/", None),
            ("https://[64:ff9b::]/", None),
            ("https://[::ffff:0.0.0.0]/", None),
            ("https://goblin-box.local/", None),
            ("https://printer.local./", None),
            ("https://build.internal/", None),
            ("https://localhost.localdomain/", None),
            ("https://goblin-box/", None),
            ("https://GOBLIN-BOX:8443/", None),
            ("https://goblin-box.corp.example.com/", None),
        ] {
            assert_eq!(checked(address).as_deref(), expected, "{address}");
        }
    }

    #[test]
    fn no_address_the_window_keeps_is_handed_to_the_system_browser() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        let kept: Vec<Url> = [
            home.clone(),
            home.join("v2/health").unwrap(),
            connection::launched(home.clone(), &"0123456789abcdef".repeat(4)).unwrap(),
            connection::offline(),
            connection::offline_at("setup-plan"),
            connection::reloaded(connection::offline_at("setup-plan")),
        ]
        .into_iter()
        .filter(|url| connection::allowed_navigation(url, Some(&home)))
        .collect();

        assert_eq!(kept.len(), 6);
        for url in kept {
            assert!(BrowserAddress::checked(&url).is_none(), "{url}");
        }
    }

    const ELSEWHERE: [&str; 3] = [
        "https://github.com/owner/repository/pull/7",
        "https://example.com/sign-in",
        "https://preview.example.com/",
    ];

    #[test]
    fn a_new_window_request_reaches_the_system_browser_on_every_platform() {
        for address in ELSEWHERE {
            let url = Url::parse(address).unwrap();
            assert!(
                BrowserAddress::requested(&url, Request::NewWindow).is_some(),
                "{address}"
            );
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_navigation_never_reaches_the_system_browser_where_new_windows_are_asked_for_apart() {
        for address in ELSEWHERE {
            let url = Url::parse(address).unwrap();
            assert!(
                BrowserAddress::requested(&url, Request::Navigation).is_none(),
                "{address}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_a_navigation_reaches_the_system_browser_because_webkit_decides_new_windows_by_it() {
        for address in ELSEWHERE {
            let url = Url::parse(address).unwrap();
            assert!(
                BrowserAddress::requested(&url, Request::Navigation).is_some(),
                "{address}"
            );
        }
    }

    #[test]
    fn an_address_asked_for_again_within_a_burst_is_opened_once() {
        let start = Instant::now();
        let at = |milliseconds| start + Duration::from_millis(milliseconds);
        let mut recent = Recent::default();
        let first = "https://example.com/";
        let second = "https://example.org/";

        assert!(recent.admits(first, at(0)));
        assert!(!recent.admits(first, at(500)));
        assert!(recent.admits(second, at(600)));
        assert!(!recent.admits(first, at(2_400)));
        assert!(!recent.admits(second, at(2_500)));
        assert!(!recent.admits(first, at(4_300)));
        assert!(recent.admits(first, at(6_400)));
        assert!(recent.admits(second, at(6_400)));
    }

    #[test]
    fn this_machine_by_its_own_name_is_never_handed_to_the_system_browser() {
        let machine = machine_name().expect("the machine's name");
        let own = Url::parse(&format!("https://{machine}/")).unwrap();

        assert!(!machine.is_empty());
        assert!(BrowserAddress::checked(&own).is_none(), "{own}");
    }

    #[test]
    #[ignore = "opens a page in the signed-in user's default browser"]
    fn live_an_https_address_reaches_the_system_browser() {
        let address = BrowserAddress::checked(&Url::parse("https://example.com/").unwrap())
            .expect("an https address of another machine");

        assert!(hand_to_system_browser(&address));
    }
}
