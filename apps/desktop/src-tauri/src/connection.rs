//! Native shell trust boundary. No credentials in URLs, logs or WebView IPC.
use tauri::Url;

type Failure = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Failure>;

// WebView2 has no custom schemes, so on Windows Tauri serves the packaged
// disconnected screen from an http origin instead of tauri://localhost.
#[cfg(not(windows))]
const OFFLINE: &str = "tauri://localhost/index.html";
#[cfg(windows)]
const OFFLINE: &str = "http://tauri.localhost/index.html";

pub fn offline() -> Url {
    Url::parse(OFFLINE).expect("constant URL")
}

#[cfg(not(windows))]
fn is_packaged_origin(url: &Url) -> bool {
    url.scheme() == "tauri" && url.host_str() == Some("localhost")
}

#[cfg(windows)]
fn is_packaged_origin(url: &Url) -> bool {
    url.scheme() == "http" && url.host_str() == Some("tauri.localhost") && url.port().is_none()
}

pub fn allowed_navigation(url: &Url, connected: Option<&Url>) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    if is_packaged_origin(url) {
        return matches!(url.path(), "/" | "/index.html");
    }
    connected.is_some_and(|base| {
        url.scheme() == "http" && url.origin() == base.origin()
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
            ("http://tauri.localhost/index.html", true),
            #[cfg(windows)]
            ("http://tauri.localhost/other", false),
            #[cfg(windows)]
            ("http://tauri.localhost:4729/index.html", false),
            #[cfg(windows)]
            ("http://name@tauri.localhost/index.html", false),
            #[cfg(windows)]
            ("tauri://localhost/index.html", false),
        ] {
            assert_eq!(allowed_navigation(&Url::parse(url).unwrap(), Some(&home)), expected, "{url}");
        }
        assert!(!allowed_navigation(&home, None));
        assert!(allowed_navigation(&offline(), None));
    }
}
