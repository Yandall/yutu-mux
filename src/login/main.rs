//! `yutu-mux-login`: the "Sign in with Google" window.
//!
//! Opens Google's own sign-in page in the system web view (WebKitGTK on
//! Linux, WKWebView on macOS, WebView2 on Windows), waits until
//! YouTube Music is open and signed in, then gives the app that session's
//! cookies (HttpOnly ones included) as one `Cookie` header.
//!
//! Its own process, so the app never links a web engine. The web view is
//! incognito, so nothing of the sign-in stays on disk either.
//!
//! The answer is one JSON object on the last line of stdout, told apart
//! by `result`:
//!
//! - `signed-in` with `cookies`, or `closed` (window closed first);
//! - for `--lyrics-check` (see `lyrics_check.rs`): `passed` with `token`,
//!   or `needs-person`;
//! - `error` with `why`, from either; it never quotes cookies.
//!
//! `--title <text>` sets the sign-in window's title (the app passes its
//! translation).

// A GUI program on Windows: no console window flashes up beside the
// sign-in page (stdout still reaches the app's pipe).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod cookies;
mod lyrics_check;
mod page_window;

use serde_json::{json, Value};
use wry::{WebView, WebViewBuilder};

use page_window::{open, Page, Report};

const MUSIC: &str = "https://music.youtube.com/";
/// Google's sign-in for YouTube, which then continues to [`MUSIC`].
const SIGN_IN: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";

/// Safari's user agent: WKWebView's own has no "Version/... Safari/...",
/// so YouTube Music takes it for an unknown browser and shows "not
/// optimized for your browser" instead of the site.
#[cfg(target_os = "macos")]
const SAFARI_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

/// Edge features the sign-in turns off. The first three are off in wry
/// already, but passing arguments drops its list. The other two tie a
/// session to a key that stays in this web view, so the app's copy would
/// stop working within hours.
#[cfg(windows)]
const EDGE_FEATURES_OFF: [&str; 5] = [
    "msWebOOUI",
    "msPdfOOUI",
    "msSmartScreenProtection",
    "DeviceBoundSessions",
    "EnableBoundSessionCredentials",
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Whatever goes wrong, the app gets an answer.
    let crashed = std::panic::catch_unwind(|| {
        if args.iter().any(|a| a == "--lyrics-check") {
            lyrics_check::run(|verdict| println!("{}", verdict.to_json()));
        } else {
            println!("{}", sign_in(title(&args)));
        }
    })
    .is_err();
    if crashed {
        println!("{}", error("the window crashed"));
    }
}

fn error(why: &str) -> Value {
    json!({ "result": "error", "why": why })
}

/// The text after `--title`, or the English title.
fn title(args: &[String]) -> &str {
    args.iter()
        .position(|a| a == "--title")
        .and_then(|at| args.get(at + 1))
        .map(String::as_str)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or("Sign in to YouTube Music")
}

fn sign_in(title: &str) -> Value {
    let page = Page {
        title,
        url: SIGN_IN,
        // Google's sign-in card plus margins.
        size: (480.0, 720.0),
        shown: true,
        script: "",
        engine: sign_in_engine,
    };
    let ended = open(page, |view, report| match report {
        // YouTube Music can also open signed out (a consent page, the
        // back button): `session` finds nothing then and the wait goes on.
        Report::Loaded(url) if url.starts_with(MUSIC) => session(view).transpose(),
        _ => None,
    });
    match ended {
        Ok(Some(Ok(cookies))) => json!({ "result": "signed-in", "cookies": cookies }),
        Ok(None) => json!({ "result": "closed" }),
        Ok(Some(Err(why))) | Err(why) => error(&why),
    }
}

/// The `Cookie` header once someone is signed in.
fn session(view: &WebView) -> Result<Option<String>, String> {
    let store = view
        .cookies()
        .map_err(|e| format!("could not read the session: {e}"))?;
    Ok(cookies::music_header(store.iter().map(|c| {
        cookies::Stored {
            domain: c.domain().unwrap_or_default(),
            name: c.name(),
            value: c.value(),
        }
    })))
}

fn sign_in_engine(builder: WebViewBuilder<'_>) -> WebViewBuilder<'_> {
    #[cfg(target_os = "macos")]
    let builder = builder.with_user_agent(SAFARI_UA);
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows as _;
        builder.with_additional_browser_args(format!(
            "--disable-features={}",
            EDGE_FEATURES_OFF.join(",")
        ))
    };
    builder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_falls_back_to_english() {
        let title_of = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            title(&args).to_owned()
        };
        assert_eq!(title_of(&["--title", "Entrar"]), "Entrar");
        for args in [&[][..], &["--title"], &["--title", " "]] {
            assert_eq!(title_of(args), "Sign in to YouTube Music", "{args:?}");
        }
    }
}
