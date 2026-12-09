//! Native shell trust boundary. No lasting credential in URLs, logs or WebView IPC.
use std::{
    io::Read,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tauri::Url;

type Failure = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Failure>;

pub fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_millis(1500))
        .build()?)
}

/// The public protocol check. It shows that a Goblins controller answers at
/// this origin, not which one: identity also needs the instance token.
pub fn health(client: &reqwest::blocking::Client, origin: &str) -> Result<()> {
    let response = client
        .get(format!("{origin}/v2/health"))
        .send()?
        .error_for_status()?;
    let mut health = Vec::new();
    response.take(4097).read_to_end(&mut health)?;
    if health.len() > 4096 {
        return Err("oversized controller health response".into());
    }
    let health: serde_json::Value = serde_json::from_slice(&health)?;
    if health["protocol_version"] != 1
        || health["api"] != "goblins_v2"
        || health["status"] != "ready"
    {
        return Err("unsupported controller health response".into());
    }
    Ok(())
}

const LAUNCH_AGAIN_PATH: &str = "/launch-again";

// On Windows the shell serves its page itself, from the http origin WebView2
// gives a custom scheme, so the page can list what the setup will change.
#[cfg(not(windows))]
pub const PAGE: &str = "index.html";
#[cfg(not(windows))]
const OFFLINE: &str = "tauri://localhost/index.html";
#[cfg(windows)]
pub const SCHEME: &str = "goblins";
#[cfg(windows)]
pub const PAGE: &str = "windows.html";
#[cfg(windows)]
const OFFLINE: &str = "http://goblins.localhost/windows.html";

pub fn offline() -> Url {
    Url::parse(OFFLINE).expect("constant URL")
}

/// The packaged page with one of its blocks shown. The page has no script:
/// its stylesheet shows the block the fragment names.
pub fn offline_at(anchor: &str) -> Url {
    let mut url = offline();
    url.set_fragment(Some(anchor));
    url
}

pub fn reloaded(mut url: Url) -> Url {
    static SHOWN: AtomicU64 = AtomicU64::new(0);
    url.set_query(Some(&format!(
        "shown={}",
        SHOWN.fetch_add(1, Ordering::Relaxed)
    )));
    url
}

/// The one action the packaged page offers is a plain link to this address,
/// so trying again needs neither a script nor a native command.
pub fn is_retry(url: &Url) -> bool {
    is_packaged_origin(url) && url.path() == "/retry"
}

pub fn is_press(url: &Url, current: Option<&Url>) -> bool {
    is_retry(url) && current.is_some_and(is_packaged_origin)
}

#[cfg(not(windows))]
fn is_packaged_origin(url: &Url) -> bool {
    url.scheme() == "tauri" && url.host_str() == Some("localhost")
}

#[cfg(windows)]
fn is_packaged_origin(url: &Url) -> bool {
    url.scheme() == "http" && url.host_str() == Some("goblins.localhost") && url.port().is_none()
}

pub fn launched(mut home: Url, code: &str) -> Option<Url> {
    if code.len() != 64 || !code.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    home.set_fragment(Some(&format!("launch={code}&shell")));
    Some(home)
}

pub fn is_launch_again(url: &Url, connected: Option<&Url>) -> bool {
    url.path() == LAUNCH_AGAIN_PATH && connected.is_some_and(|base| url.origin() == base.origin())
}

pub fn allowed_navigation(url: &Url, connected: Option<&Url>) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if is_packaged_origin(url) {
        return url.path() == "/" || url.path() == offline().path();
    }
    is_engine_page(url, connected)
}

pub fn is_kept_page(live: Option<&Url>, connected: Option<&Url>) -> bool {
    live.is_some_and(|live| allowed_navigation(live, connected))
}

pub fn is_engine_page(url: &Url, connected: Option<&Url>) -> bool {
    connected.is_some_and(|base| url.scheme() == "http" && url.origin() == base.origin())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Navigation {
    Load,
    Press,
    Reconnect,
    Refuse,
}

pub fn navigation(
    url: &Url,
    live: Option<&Url>,
    opening: Option<&Url>,
    connected: Option<&Url>,
) -> Navigation {
    if is_retry(url) {
        return if is_press(url, live) {
            Navigation::Press
        } else {
            Navigation::Refuse
        };
    }
    if is_launch_again(url, connected) {
        return Navigation::Reconnect;
    }
    if !allowed_navigation(url, connected) {
        return Navigation::Refuse;
    }
    if !is_engine_page(url, connected) || opening == Some(url) || is_fragment_of(url, live) {
        return Navigation::Load;
    }
    Navigation::Reconnect
}

fn is_fragment_of(url: &Url, live: Option<&Url>) -> bool {
    let without_fragment = |page: &Url| {
        let mut page = page.clone();
        page.set_fragment(None);
        page
    };
    live.is_some_and(|live| {
        url.fragment().is_some() && url != live && without_fragment(url) == without_fragment(live)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_verified_origin_or_offline_page_is_allowed() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        for (url, expected) in [
            ("http://127.0.0.1:4729/", true),
            ("http://127.0.0.1:4729/v2/health", true),
            ("http://127.0.0.1:4730/", false),
            ("https://127.0.0.1:4729/", false),
            ("https://example.com/", false),
            ("http://name@127.0.0.1:4729/", false),
            ("http://127.0.0.1.example.com:4729/", false),
            #[cfg(not(windows))]
            ("tauri://localhost/index.html", true),
            #[cfg(not(windows))]
            ("tauri://localhost/other", false),
            #[cfg(windows)]
            ("http://goblins.localhost/windows.html", true),
            #[cfg(windows)]
            ("http://goblins.localhost/index.html", false),
            #[cfg(windows)]
            ("http://goblins.localhost/other", false),
            #[cfg(windows)]
            ("http://goblins.localhost:4729/windows.html", false),
            #[cfg(windows)]
            ("http://name@goblins.localhost/windows.html", false),
            #[cfg(windows)]
            ("http://tauri.localhost/windows.html", false),
            #[cfg(windows)]
            ("tauri://localhost/index.html", false),
        ] {
            assert_eq!(
                allowed_navigation(&Url::parse(url).unwrap(), Some(&home)),
                expected,
                "{url}"
            );
        }
        assert!(!allowed_navigation(&home, None));
        assert!(allowed_navigation(&offline(), None));
    }

    fn code() -> String {
        "0123456789abcdef".repeat(4)
    }

    #[test]
    fn the_home_address_carries_a_well_formed_launch_code() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();

        let address = launched(home.clone(), &code()).unwrap();

        assert_eq!(
            address.as_str(),
            format!("http://127.0.0.1:4729/#launch={}&shell", code())
        );
        assert_eq!(address.origin(), home.origin());
        assert_eq!(address.query(), None);
    }

    #[test]
    fn a_launch_code_does_not_widen_the_navigation_allow_list() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        let address = launched(home.clone(), &code()).unwrap();
        let elsewhere = launched(Url::parse("http://127.0.0.1:4730/").unwrap(), &code()).unwrap();

        for url in [
            home.clone(),
            home.join("v2/health").unwrap(),
            address.clone(),
            elsewhere,
            Url::parse("http://127.0.0.1:4730/").unwrap(),
            Url::parse("http://localhost:4729/").unwrap(),
            Url::parse("https://127.0.0.1:4729/").unwrap(),
            Url::parse("https://example.com/").unwrap(),
            Url::parse("http://name@127.0.0.1:4729/").unwrap(),
            Url::parse("http://127.0.0.1.example.com:4729/").unwrap(),
            offline(),
        ] {
            assert_eq!(
                allowed_navigation(&url, Some(&address)),
                allowed_navigation(&url, Some(&home)),
                "{url}"
            );
        }
        assert!(allowed_navigation(&address, Some(&home)));
        assert!(!allowed_navigation(&address, None));
    }

    #[test]
    fn the_window_loads_the_engine_only_as_the_shells_own_opening_or_a_fragment_of_its_page() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        let opening = launched(home.clone(), &code()).unwrap();
        let shown = home.join("#shell").unwrap();
        let packaged = offline_at("setup-plan");
        let page = |address: &str| Url::parse(address).unwrap();
        for (url, live, pending, expected) in [
            (
                opening.clone(),
                Some(&packaged),
                Some(&opening),
                Navigation::Load,
            ),
            (opening.clone(), Some(&shown), None, Navigation::Load),
            (
                opening.clone(),
                Some(&packaged),
                None,
                Navigation::Reconnect,
            ),
            (
                home.join("#legacy").unwrap(),
                Some(&shown),
                None,
                Navigation::Load,
            ),
            (
                home.join("#").unwrap(),
                Some(&shown),
                None,
                Navigation::Load,
            ),
            (shown.clone(), Some(&shown), None, Navigation::Reconnect),
            (home.clone(), Some(&shown), None, Navigation::Reconnect),
            (
                home.join("v2/health").unwrap(),
                Some(&shown),
                None,
                Navigation::Reconnect,
            ),
            (
                home.join("#legacy").unwrap(),
                Some(&packaged),
                None,
                Navigation::Reconnect,
            ),
            (
                home.join("#legacy").unwrap(),
                None,
                None,
                Navigation::Reconnect,
            ),
            (
                home.join("launch-again").unwrap(),
                Some(&shown),
                None,
                Navigation::Reconnect,
            ),
            (
                page("http://127.0.0.1:4730/#shell"),
                Some(&shown),
                None,
                Navigation::Refuse,
            ),
            (
                page("http://name@127.0.0.1:4729/#x"),
                Some(&shown),
                None,
                Navigation::Refuse,
            ),
            (
                page("https://example.com/"),
                Some(&shown),
                None,
                Navigation::Refuse,
            ),
            (offline(), Some(&shown), None, Navigation::Load),
            (packaged.clone(), None, None, Navigation::Load),
            (
                offline().join("other").unwrap(),
                Some(&packaged),
                None,
                Navigation::Refuse,
            ),
            (
                offline().join("retry").unwrap(),
                Some(&packaged),
                None,
                Navigation::Press,
            ),
            (
                offline().join("retry").unwrap(),
                Some(&shown),
                None,
                Navigation::Refuse,
            ),
            (
                offline().join("retry").unwrap(),
                None,
                None,
                Navigation::Refuse,
            ),
        ] {
            assert_eq!(
                navigation(&url, live, pending, Some(&opening)),
                expected,
                "{url} while showing {live:?}"
            );
        }
        assert_eq!(
            navigation(&opening, Some(&packaged), Some(&opening), None),
            Navigation::Refuse
        );
    }

    #[test]
    fn a_page_the_window_shows_is_kept_only_when_it_is_the_engines_or_the_packaged_page() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        let page = |address: &str| Url::parse(address).unwrap();
        for (live, connected, expected) in [
            (Some(home.join("#shell").unwrap()), Some(&home), true),
            (Some(reloaded(offline_at("setup-plan"))), Some(&home), true),
            (Some(offline()), None, true),
            (Some(home.join("#shell").unwrap()), None, false),
            (Some(page("http://127.0.0.1:4730/")), Some(&home), false),
            (Some(page("https://example.com/")), Some(&home), false),
            (
                Some(page("http://name@127.0.0.1:4729/")),
                Some(&home),
                false,
            ),
            (Some(offline().join("other").unwrap()), Some(&home), false),
            (Some(page("about:blank")), Some(&home), false),
            (None, Some(&home), false),
        ] {
            assert_eq!(is_kept_page(live.as_ref(), connected), expected, "{live:?}");
        }
    }

    #[test]
    fn only_the_verified_engine_page_asks_for_a_new_launch_code() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        for (url, expected) in [
            ("http://127.0.0.1:4729/launch-again", true),
            ("http://127.0.0.1:4730/launch-again", false),
            ("http://localhost:4729/launch-again", false),
            ("http://127.0.0.1:4729/launch-again/more", false),
            ("http://127.0.0.1:4729/", false),
        ] {
            assert_eq!(
                is_launch_again(&Url::parse(url).unwrap(), Some(&home)),
                expected,
                "{url}"
            );
        }
        assert!(!is_launch_again(&home.join("launch-again").unwrap(), None));
    }

    #[test]
    fn a_block_of_the_offline_page_is_allowed_and_only_its_own_link_retries() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        let block = offline_at("wsl-missing");
        assert_eq!(block.fragment(), Some("wsl-missing"));
        assert!(allowed_navigation(&block, None));
        assert!(!is_retry(&block));
        let retry = offline().join("retry").unwrap();
        assert!(is_retry(&retry));
        // The link is handled natively and is never a page to load.
        assert!(!allowed_navigation(&retry, Some(&home)));
        assert!(!is_retry(&home.join("retry").unwrap()));
    }

    #[test]
    fn only_the_shells_own_page_can_press() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        let press = offline().join("retry").unwrap();
        let own = offline_at("setup-plan");
        assert!(is_press(&press, Some(&own)));
        assert!(is_press(&press, Some(&reloaded(own))));
        assert!(!is_press(&press, Some(&home)));
        assert!(!is_press(&press, None));
        assert!(!is_press(&home.join("retry").unwrap(), Some(&offline())));
    }

    #[test]
    fn a_shown_wait_is_a_fresh_page_that_keeps_its_block_and_its_press() {
        let first = reloaded(offline_at("setup-plan"));
        let second = reloaded(offline_at("setup-plan"));
        assert_ne!(first, second);
        assert_eq!(first.fragment(), Some("setup-plan"));
        assert!(allowed_navigation(&first, None));
        assert!(is_retry(&first.join("retry").unwrap()));
    }
}
