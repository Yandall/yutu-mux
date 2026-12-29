//! `yutu-mux-login --lyrics-check`: the Better Lyrics API's browser
//! check, run where nobody sees it.
//!
//! The API gives lyrics sessions only to a browser that passed
//! Cloudflare Turnstile on its `/challenge` page. Its extension keeps
//! that page in a zero-size frame; here it is a window that is never
//! shown. The page's widget only appears when Cloudflare wants a person,
//! otherwise it passes by itself.
//!
//! Nothing here solves, fakes or disguises the check: the real page runs
//! in the real system web view, as itself. When it wants a person the
//! check stops, and the app keeps using the open Unison catalog.
//!
//! `YUTU_LYRICS_CHECK_DEBUG=1` logs what the page reports on stderr
//! (messages cut short), which the app drops.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::page_window::{open, Page, Report};

const CHECK_PAGE: &str = "https://lyrics.api.dacubeking.com/challenge";
/// A pass takes seconds, or about a minute when the widget has to try
/// again.
const TIME_LIMIT: Duration = Duration::from_secs(90);
/// Real tokens are about 1 KB.
const MAX_TOKEN_BYTES: usize = 8 * 1024;

/// The page reports to the frame around it. Opened on its own that is
/// the page itself, so its `postMessage` is swapped for one that also
/// tells the helper. The widget is asked to call back before it wants a
/// person, by an attribute it has to carry before Turnstile draws it: the
/// observer adds it as soon as the element is parsed.
const PAGE_SCRIPT: &str = include_str!("lyrics_check.js");

/// How the check ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Passed(String),
    NeedsPerson,
    Failed(String),
}

impl Verdict {
    pub fn to_json(&self) -> Value {
        match self {
            Verdict::Passed(token) => json!({ "result": "passed", "token": token }),
            Verdict::NeedsPerson => json!({ "result": "needs-person" }),
            Verdict::Failed(why) => json!({ "result": "error", "why": why }),
        }
    }
}

/// The check as the page's messages move it along.
#[derive(Debug, Default)]
struct Progress {
    /// The latest error the widget may still recover from.
    last_error: Option<String>,
}

impl Progress {
    /// Take one message; an answer ends the check.
    fn hear(&mut self, message: &str) -> Option<Verdict> {
        let message: Value = serde_json::from_str(message).ok()?;
        match message["type"].as_str()? {
            "turnstile-token" => Some(match message["token"].as_str() {
                Some(token) if is_token(token) => Verdict::Passed(token.to_owned()),
                _ => Verdict::Failed("the check returned no usable token".to_owned()),
            }),
            "turnstile-timeout" => Some(Verdict::Failed("the check timed out".to_owned())),
            "turnstile-error" => {
                let code = error_code(&message["error"]);
                let why = match code {
                    Some(code) => format!("the check failed ({code})"),
                    None => "the check failed".to_owned(),
                };
                if code.is_some_and(is_setup_error) {
                    return Some(Verdict::Failed(why));
                }
                self.last_error = Some(why);
                None
            }
            "yutu-needs-person" => Some(Verdict::NeedsPerson),
            _ => None,
        }
    }

    /// The answer when time runs out.
    fn out_of_time(&self) -> Verdict {
        let why = self.last_error.as_deref();
        Verdict::Failed(why.unwrap_or("the check did not finish in time").to_owned())
    }
}

fn is_token(token: &str) -> bool {
    (1..=MAX_TOKEN_BYTES).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

/// Turnstile's error number, sent as a number or as text. Anything else
/// the page says is not repeated.
fn error_code(error: &Value) -> Option<u64> {
    match error {
        Value::String(text) => text.parse().ok(),
        other => other.as_u64(),
    }
}

/// Errors about how the site set the widget up (site key, domain): trying
/// again cannot help. The widget retries the others by itself.
fn is_setup_error(code: u64) -> bool {
    matches!(code / 100, 1101 | 1102 | 4000)
}

/// Run the check. `answer` gets the verdict, once.
pub fn run(answer: fn(&Verdict)) {
    let debug = std::env::var_os("YUTU_LYRICS_CHECK_DEBUG").is_some();
    let started = Instant::now();
    let progress = Arc::new(Mutex::new(Progress::default()));

    // The time limit ends the process from its own thread: a hidden GTK
    // window may get no events at all, so the event loop cannot keep it.
    let watched = Arc::clone(&progress);
    std::thread::spawn(move || {
        std::thread::sleep(TIME_LIMIT);
        let progress = watched.lock().unwrap_or_else(|e| e.into_inner());
        answer(&progress.out_of_time());
        std::process::exit(0);
    });

    let page = Page {
        title: "yutu-mux",
        url: CHECK_PAGE,
        size: (320.0, 120.0),
        shown: false,
        script: PAGE_SCRIPT,
        engine: |builder| builder,
    };
    let ended = open(page, |_, report| {
        if debug {
            let (what, text) = match &report {
                Report::Loaded(url) => ("loaded", url),
                Report::Said(message) => ("said", message),
            };
            let text: String = text.chars().take(80).collect();
            eprintln!("[{:?}] {what} {text}", started.elapsed());
        }
        let Report::Said(message) = report else {
            return None;
        };
        let mut progress = progress.lock().unwrap_or_else(|e| e.into_inner());
        progress.hear(&message)
    });
    answer(&match ended {
        Ok(Some(verdict)) => verdict,
        Ok(None) => Verdict::Failed("the check was closed".to_owned()),
        Err(why) => Verdict::Failed(why),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hear(message: Value) -> Option<Verdict> {
        Progress::default().hear(&message.to_string())
    }

    #[test]
    fn a_token_passes_the_check() {
        let got = hear(json!({ "type": "turnstile-token", "token": "1.x-Y_z" }));
        assert_eq!(got, Some(Verdict::Passed("1.x-Y_z".into())));
    }

    #[test]
    fn unusable_tokens_fail_it() {
        let long = "t".repeat(MAX_TOKEN_BYTES + 1);
        for token in [
            json!(null),
            json!(7),
            json!(""),
            json!("a b"),
            json!("a\nb"),
            json!(long),
        ] {
            let got = hear(json!({ "type": "turnstile-token", "token": token }));
            assert!(matches!(got, Some(Verdict::Failed(_))), "{token}");
        }
    }

    #[test]
    fn wanting_a_person_ends_it() {
        let got = hear(json!({ "type": "yutu-needs-person" }));
        assert_eq!(got, Some(Verdict::NeedsPerson));
    }

    #[test]
    fn only_setup_errors_end_it_early() {
        for code in [json!(110200), json!("110100"), json!("400020")] {
            let got = hear(json!({ "type": "turnstile-error", "error": code }));
            assert!(matches!(got, Some(Verdict::Failed(_))), "{code}");
        }
        for code in [
            json!("600010"),
            json!(300030),
            json!(110600),
            json!("odd"),
            json!(null),
        ] {
            let got = hear(json!({ "type": "turnstile-error", "error": code }));
            assert_eq!(got, None, "{code}");
        }
    }

    #[test]
    fn running_out_of_time_names_the_last_error() {
        let mut progress = Progress::default();
        let quiet = Verdict::Failed("the check did not finish in time".into());
        assert_eq!(progress.out_of_time(), quiet);
        progress.hear(r#"{"type":"turnstile-error","error":"600010"}"#);
        let named = Verdict::Failed("the check failed (600010)".into());
        assert_eq!(progress.out_of_time(), named);
        // Page text never travels in the reason.
        progress.hear(r#"{"type":"turnstile-error","error":"<b>hi</b>"}"#);
        let unnamed = Verdict::Failed("the check failed".into());
        assert_eq!(progress.out_of_time(), unnamed);
    }

    #[test]
    fn other_messages_are_ignored() {
        for message in [
            "",
            "nope",
            "[]",
            "{}",
            r#"{"type":1}"#,
            r#"{"type":"turnstile-expired"}"#,
        ] {
            assert_eq!(Progress::default().hear(message), None, "{message}");
        }
    }
}
