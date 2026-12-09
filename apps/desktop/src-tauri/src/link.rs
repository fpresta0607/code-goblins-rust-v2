#[cfg(unix)]
use std::process::{Command, Stdio};
use std::{net::IpAddr, thread};
use tauri::Url;

#[cfg(target_os = "macos")]
const SYSTEM_OPENER: &str = "open";
#[cfg(all(unix, not(target_os = "macos")))]
const SYSTEM_OPENER: &str = "xdg-open";

pub struct BrowserAddress(Url);

impl BrowserAddress {
    pub fn checked(url: &Url) -> Option<Self> {
        let is_plain_https =
            url.scheme() == "https" && url.username().is_empty() && url.password().is_none();
        let is_elsewhere = url.host_str().is_some_and(|host| !is_this_machine(host));
        (is_plain_https && is_elsewhere).then(|| Self(url.clone()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn open(self) {
        thread::spawn(move || {
            if !hand_to_system_browser(&self) {
                eprintln!("desktop link: the system browser did not take the address");
            }
        });
    }
}

fn is_this_machine(host: &str) -> bool {
    let name = host.trim_end_matches('.');
    if name == "localhost" || name.ends_with(".localhost") {
        return true;
    }
    let literal = name
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(name);
    match literal.parse::<IpAddr>() {
        Ok(address) => {
            let address = address.to_canonical();
            address.is_loopback() || address.is_unspecified()
        }
        Err(_) => false,
    }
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

    fn checked(address: &str) -> Option<String> {
        BrowserAddress::checked(&Url::parse(address).unwrap()).map(|url| url.as_str().to_string())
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

    #[test]
    #[ignore = "opens a page in the signed-in user's default browser"]
    fn live_an_https_address_reaches_the_system_browser() {
        let address = BrowserAddress::checked(&Url::parse("https://example.com/").unwrap())
            .expect("an https address of another machine");

        assert!(hand_to_system_browser(&address));
    }
}
