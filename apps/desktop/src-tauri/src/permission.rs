use crate::connection;
use tauri::{
    Url,
    webview::{PermissionKind, PermissionResponse},
};

pub fn answer(
    kind: PermissionKind,
    page: Option<&Url>,
    engine: Option<&Url>,
) -> PermissionResponse {
    match kind {
        PermissionKind::Microphone
            if page.is_some_and(|page| connection::is_engine_page(page, engine)) =>
        {
            PermissionResponse::Allow
        }
        PermissionKind::Microphone => PermissionResponse::Deny,
        _ => PermissionResponse::Default,
    }
}

pub fn answer_from_webview<E>(
    kind: PermissionKind,
    live: Result<Url, E>,
    engine: Option<&Url>,
) -> PermissionResponse {
    answer(kind, live.ok().as_ref(), engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_engines_own_page_is_given_the_microphone() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        let page = |address: &str| Url::parse(address).unwrap();
        for (asking, engine, expected) in [
            (
                Some(page("http://127.0.0.1:4729/")),
                Some(&home),
                PermissionResponse::Allow,
            ),
            (
                connection::launched(home.clone(), &"0123456789abcdef".repeat(4)),
                Some(&home),
                PermissionResponse::Allow,
            ),
            (
                Some(page("http://127.0.0.1:4729/#legacy")),
                Some(&home),
                PermissionResponse::Allow,
            ),
            (
                Some(page("http://127.0.0.1:4730/")),
                Some(&home),
                PermissionResponse::Deny,
            ),
            (
                Some(page("http://localhost:4729/")),
                Some(&home),
                PermissionResponse::Deny,
            ),
            (
                Some(page("https://127.0.0.1:4729/")),
                Some(&home),
                PermissionResponse::Deny,
            ),
            (
                Some(page("https://example.com/")),
                Some(&home),
                PermissionResponse::Deny,
            ),
            (
                Some(connection::offline()),
                Some(&home),
                PermissionResponse::Deny,
            ),
            (
                Some(page("http://127.0.0.1:4729/")),
                None,
                PermissionResponse::Deny,
            ),
            (None, Some(&home), PermissionResponse::Deny),
        ] {
            assert_eq!(
                answer(PermissionKind::Microphone, asking.as_ref(), engine),
                expected,
                "{asking:?}"
            );
        }
    }

    #[test]
    fn a_page_recorded_earlier_grants_nothing_once_the_webview_shows_another() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        let recorded = connection::launched(home.clone(), &"0123456789abcdef".repeat(4)).unwrap();
        let unreadable: Result<Url, ()> = Err(());
        assert_eq!(
            answer(PermissionKind::Microphone, Some(&recorded), Some(&home)),
            PermissionResponse::Allow
        );

        for (live, reported) in [
            (Ok(connection::offline()), "the packaged page"),
            (
                Url::parse("http://127.0.0.1:4730/").map_err(|_| ()),
                "another port",
            ),
            (unreadable, "an address the webview cannot report"),
        ] {
            assert_eq!(
                answer_from_webview(PermissionKind::Microphone, live, Some(&home)),
                PermissionResponse::Deny,
                "{reported}"
            );
        }
    }

    #[test]
    fn every_other_request_keeps_the_webviews_own_answer() {
        let home = Url::parse("http://127.0.0.1:4729/").unwrap();
        for kind in [
            PermissionKind::Camera,
            PermissionKind::DisplayCapture,
            PermissionKind::Notifications,
            PermissionKind::ClipboardRead,
            PermissionKind::Geolocation,
            PermissionKind::Other,
        ] {
            assert_eq!(
                answer(kind, Some(&home), Some(&home)),
                PermissionResponse::Default,
                "{kind}"
            );
        }
    }
}
