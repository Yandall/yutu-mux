//! The session as the app wants it: one `Cookie` header for YouTube
//! Music, from everything the web view's cookie store holds. No web
//! engine here, so it is tested on its own.

/// The only domains whose cookies a browser sends to music.youtube.com.
/// The sign-in also leaves cookies for Google's own sites, which are not
/// the app's business.
const MUSIC_DOMAINS: [&str; 2] = ["youtube.com", "music.youtube.com"];

/// The cookie only a signed-in session has.
const SIGNED_IN: &str = "SAPISID";

/// One stored cookie.
#[derive(Clone, Copy)]
pub struct Stored<'a> {
    pub domain: &'a str,
    pub name: &'a str,
    pub value: &'a str,
}

impl Stored<'_> {
    fn is_for_music(&self) -> bool {
        // Some engines keep the leading dot of a domain cookie.
        let domain = self.domain.strip_prefix('.').unwrap_or(self.domain);
        MUSIC_DOMAINS.iter().any(|d| d.eq_ignore_ascii_case(domain))
    }

    /// Fits in a header without ending its own pair or the line.
    fn is_clean(&self) -> bool {
        let breaks = |c: char| matches!(c, ';' | '\r' | '\n');
        !self.name.is_empty() && !self.name.contains(breaks) && !self.value.contains(breaks)
    }
}

/// The header, in store order, or `None` while nobody is signed in.
pub fn music_header<'a>(store: impl IntoIterator<Item = Stored<'a>>) -> Option<String> {
    let mut header = String::new();
    let mut signed_in = false;
    for cookie in store {
        if !cookie.is_for_music() || !cookie.is_clean() {
            continue;
        }
        signed_in |= cookie.name == SIGNED_IN && !cookie.value.trim().is_empty();
        if !header.is_empty() {
            header.push_str("; ");
        }
        header.push_str(cookie.name);
        header.push('=');
        header.push_str(cookie.value);
    }
    signed_in.then_some(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(rows: &[(&str, &str, &str)]) -> Option<String> {
        music_header(rows.iter().map(|&(domain, name, value)| Stored {
            domain,
            name,
            value,
        }))
    }

    #[test]
    fn a_session_counts_only_on_youtube_domains() {
        for (domain, sent) in [
            ("youtube.com", true),
            (".youtube.com", true),
            (".YouTube.com", true),
            ("music.youtube.com", true),
            ("studio.youtube.com", false),
            (".google.com", false),
            ("notyoutube.com", false),
            ("youtube.com.example", false),
            ("com", false),
            (".", false),
            ("", false),
        ] {
            let got = header(&[(domain, "SAPISID", "v")]);
            assert_eq!(got.is_some(), sent, "{domain:?}");
        }
    }

    #[test]
    fn no_header_until_signed_in() {
        assert_eq!(header(&[]), None);
        assert_eq!(header(&[(".youtube.com", "PREF", "a")]), None);
        assert_eq!(header(&[(".youtube.com", "SAPISID", "  ")]), None);
    }

    #[test]
    fn keeps_order_and_drops_what_would_break_the_header() {
        let got = header(&[
            (".google.com", "NID", "other-site"),
            ("music.youtube.com", "PREF", "tz=UTC&f6=8"),
            (".youtube.com", "SPLIT", "one;two"),
            (".youtube.com", "LINE\n", "x"),
            (".youtube.com", "", "nameless"),
            (".youtube.com", "SAPISID", "abc/def"),
            (".youtube.com", "SID", "last"),
        ]);
        assert_eq!(
            got.as_deref(),
            Some("PREF=tz=UTC&f6=8; SAPISID=abc/def; SID=last")
        );
    }
}
