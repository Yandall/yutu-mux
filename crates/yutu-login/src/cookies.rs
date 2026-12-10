//! Pure helpers of the sign-in window (no web engine): which cookies go
//! to YouTube Music and the argument parsing. Tested on their own.

/// The cookie only a signed-in Google session has.
pub const SESSION_COOKIE: &str = "SAPISID";

/// Whether a cookie set for `domain` (".youtube.com", "youtube.com",
/// "music.youtube.com") goes to `host`.
pub fn domain_matches(host: &str, domain: &str) -> bool {
    let domain = domain.trim_start_matches('.').to_ascii_lowercase();
    let host = host.to_ascii_lowercase();
    !domain.is_empty() && (host == domain || host.ends_with(&format!(".{domain}")))
}

/// The `Cookie` header a browser would send to `host`, from the store's
/// `(domain, name, value)` rows, or `None` while the session is not
/// signed in (no non-empty [`SESSION_COOKIE`] among them). Rows for other
/// sites (accounts.google.com, google.com) are left out, and so are
/// names or values that could break the header (`;`, line breaks).
pub fn session_header(jar: &[(String, String, String)], host: &str) -> Option<String> {
    let safe = |s: &str| !s.contains([';', '\r', '\n']);
    let rows: Vec<&(String, String, String)> = jar
        .iter()
        .filter(|(d, n, v)| domain_matches(host, d) && !n.is_empty() && safe(n) && safe(v))
        .collect();
    let signed_in = rows
        .iter()
        .any(|(_, n, v)| n == SESSION_COOKIE && !v.trim().is_empty());
    signed_in.then(|| {
        rows.iter()
            .map(|(_, n, v)| format!("{n}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    })
}

/// The `--title <text>` argument, when given (the app passes the window
/// title in its own language).
pub fn title_arg(mut args: impl Iterator<Item = String>) -> Option<String> {
    while let Some(a) = args.next() {
        if a == "--title" {
            return args.next().filter(|t| !t.trim().is_empty());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(d: &str, n: &str, v: &str) -> (String, String, String) {
        (d.into(), n.into(), v.into())
    }

    #[test]
    fn parent_domain_cookies_go_to_subdomains() {
        assert!(domain_matches("music.youtube.com", ".youtube.com"));
        assert!(domain_matches("music.youtube.com", "youtube.com"));
        assert!(domain_matches("music.youtube.com", "music.youtube.com"));
        assert!(domain_matches("music.youtube.com", ".YouTube.com"));
        assert!(!domain_matches("music.youtube.com", "accounts.google.com"));
        assert!(!domain_matches("music.youtube.com", "tube.com"));
        assert!(!domain_matches("evilyoutube.com", ".youtube.com"));
        assert!(!domain_matches("music.youtube.com", ""));
        assert!(!domain_matches("music.youtube.com", "."));
    }

    #[test]
    fn header_waits_for_a_signed_in_session() {
        let signed_out = [row(".youtube.com", "VISITOR_INFO1_LIVE", "x")];
        assert_eq!(session_header(&signed_out, "music.youtube.com"), None);
        let empty_sid = [row(".youtube.com", "SAPISID", " ")];
        assert_eq!(session_header(&empty_sid, "music.youtube.com"), None);
        // SAPISID for another site does not count.
        let google_only = [row(".google.com", "SAPISID", "g")];
        assert_eq!(session_header(&google_only, "music.youtube.com"), None);
    }

    #[test]
    fn header_keeps_only_youtube_rows_in_store_order() {
        let jar = [
            row(".google.com", "SID", "g"),
            row(".youtube.com", "SID", "s"),
            row("accounts.google.com", "LSID", "l"),
            row(".youtube.com", "SAPISID", "a/b"),
            row("music.youtube.com", "PREF", "f=1"),
            row(".youtube.com", "BAD", "x; y"),
            row(".youtube.com", "", "nameless"),
        ];
        assert_eq!(
            session_header(&jar, "music.youtube.com").as_deref(),
            Some("SID=s; SAPISID=a/b; PREF=f=1")
        );
    }

    #[test]
    fn title_comes_from_its_flag() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            title_arg(args(&["--title", "Entrar"]).into_iter()).as_deref(),
            Some("Entrar")
        );
        assert_eq!(title_arg(args(&[]).into_iter()), None);
        assert_eq!(title_arg(args(&["--title"]).into_iter()), None);
        assert_eq!(title_arg(args(&["--title", " "]).into_iter()), None);
    }
}
