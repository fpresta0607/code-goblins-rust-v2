use crate::link::{BrowserAddress, Request};
use std::sync::Mutex;
use tauri::{Url, webview::NewWindowResponse};

const CALLBACK: &str = "/v2/mcp/oauth/callback";

fn uses_engine_forward(link: &Url, engine: Option<&Url>) -> bool {
    let mut redirects = link.query_pairs().filter(|(key, _)| key == "redirect_uri");
    let Some((_, redirect)) = redirects.next() else {
        return true;
    };
    if !redirect.contains(CALLBACK) {
        return true;
    }
    redirects.next().is_none()
        && engine.is_some_and(|base| {
            base.scheme() == "http"
                && matches!(base.host_str(), Some("127.0.0.1" | "[::1]"))
                && redirect == format!("{}{CALLBACK}", base.origin().ascii_serialization())
        })
}

pub fn open<R: tauri::Runtime>(url: &Url, origin: &Mutex<Option<Url>>) -> NewWindowResponse<R> {
    let connected = origin.lock().ok().and_then(|origin| origin.clone());
    if uses_engine_forward(url, connected.as_ref())
        && let Some(address) = BrowserAddress::requested(url, Request::NewWindow)
    {
        address.open();
    }
    NewWindowResponse::Deny
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connector_callbacks_use_only_the_verified_engine_port() {
        let base = Url::parse("http://127.0.0.1:42500/").unwrap();
        for (origin, allowed) in [
            ("http://127.0.0.1:42500", true),
            ("http://127.0.0.1:42501", false),
            ("https://other.example", false),
        ] {
            let mut link = Url::parse("https://login.example/authorize").unwrap();
            link.query_pairs_mut()
                .append_pair("redirect_uri", &format!("{origin}{CALLBACK}"));
            assert_eq!(uses_engine_forward(&link, Some(&base)), allowed);
            assert!(!uses_engine_forward(&link, None));
        }
    }
}
