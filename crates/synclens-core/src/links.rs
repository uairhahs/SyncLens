//! Where a link in the WebUI goes: the page itself or the desktop.

use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkAction {
    /// Load it in the page.
    Load,
    /// Hand it to the browser or mail client.
    OpenExternally,
    /// Do neither: a scheme such as `file:` that must not reach the desktop.
    Drop,
}

/// Scheme, host and port match. Unparsable URLs match nothing.
pub fn same_origin(a: &str, b: &str) -> bool {
    match (Url::parse(a), Url::parse(b)) {
        (Ok(a), Ok(b)) => a.origin().is_tuple() && a.origin() == b.origin(),
        _ => false,
    }
}

/// What to do with a URL that leaves the app.
pub fn external(url: &str) -> LinkAction {
    match Url::parse(url) {
        Ok(url) if matches!(url.scheme(), "http" | "https" | "mailto") => {
            LinkAction::OpenExternally
        }
        _ => LinkAction::Drop,
    }
}

/// What to do with a navigation inside the page.
pub fn navigation(instance: &str, url: &str, main_frame: bool, clicked: bool) -> LinkAction {
    let mailto = Url::parse(url).is_ok_and(|url| url.scheme() == "mailto");
    if mailto || (main_frame && clicked && !same_origin(instance, url)) {
        external(url)
    } else {
        LinkAction::Load
    }
}

/// Whether it is a full `http:` or `https:` address, as an instance needs.
pub fn is_web(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|h| !h.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UI: &str = "http://127.0.0.1:8888/gui/";

    #[test]
    fn origins() {
        assert!(same_origin(UI, "http://127.0.0.1:8888/other?x=1"));
        assert!(same_origin("http://NAS/gui/", "http://nas:80/"));
        assert!(!same_origin(UI, "https://127.0.0.1:8888/gui/"));
        assert!(!same_origin(UI, "http://127.0.0.1:8889/gui/"));
        assert!(!same_origin("about:blank", "about:blank"));
        assert!(!same_origin("", ""));
    }

    #[test]
    fn navigations() {
        let go = |url, main, clicked| navigation(UI, url, main, clicked);
        assert_eq!(go("http://127.0.0.1:8888/x", true, true), LinkAction::Load);
        assert_eq!(
            go("https://resilio.com/", true, true),
            LinkAction::OpenExternally
        );
        // Redirects and frames stay in the page.
        assert_eq!(go("https://resilio.com/", true, false), LinkAction::Load);
        assert_eq!(go("https://resilio.com/", false, true), LinkAction::Load);
        assert_eq!(go("mailto:a@b.c", false, false), LinkAction::OpenExternally);
        assert_eq!(go("file:///etc/passwd", true, true), LinkAction::Drop);
        assert_eq!(go("javascript:alert(1)", true, true), LinkAction::Drop);
    }

    #[test]
    fn web_addresses() {
        assert!(is_web("http://127.0.0.1:8888/gui/") && is_web("https://sync.example.org"));
        for url in [
            "",
            "127.0.0.1:8888",
            "ftp://x/",
            "file:///x",
            "http://",
            "x y",
        ] {
            assert!(!is_web(url), "{url}");
        }
    }
}
