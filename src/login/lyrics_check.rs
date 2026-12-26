//! `yutu-mux-login --lyrics-check`: the Better Lyrics API's browser
//! check, run where nobody sees it.
//!
//! The API hands out lyrics sessions only to a browser that passed
//! Cloudflare Turnstile on its own `/challenge` page. Its browser
//! extension loads that page in a zero-size frame, so its users never
//! see it; this does the same with a window that is never shown. The
//! page's widget is set to "interaction-only": when Cloudflare trusts
//! the browser it passes by itself and the page posts the token.
//!
//! Nothing here solves, fakes or disguises anything: the real page runs
//! in the real system web view, as itself. When the widget asks for a
//! person (its before-interactive callback), the check gives up and says
//! `interactive`; the app then keeps using the open Unison catalog.
//!
//! Protocol (stdout, last line): `token <turnstile token>`,
//! `interactive` or `failed <reason>`. `YUTU_LYRICS_CHECK_DEBUG=1`
//! logs page loads and the page's messages (tokens cut) on stderr,
//! which the app drops.

use std::time::{Duration, Instant};

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

/// The API's own check page (the one its extension embeds).
const CHALLENGE: &str = "https://lyrics.api.dacubeking.com/challenge";
/// A pass takes seconds, or about a minute when the widget retries
/// by itself after a first failure (600010); past this it gives up.
const GIVE_UP_AFTER: Duration = Duration::from_secs(90);
/// Token cap: a Turnstile token is about 1 KB.
const MAX_TOKEN_LEN: usize = 8 * 1024;

/// The page posts its result to `window.parent`, which is the page
/// itself at the top level: hand those messages to the helper. The page
/// gives no sign when the widget wants a person, so the widget also gets
/// a before-interactive callback (read when it renders, after
/// DOMContentLoaded listeners like this one have run).
const BRIDGE: &str = r#"
(function () {
  function send(data) {
    try { window.ipc.postMessage(JSON.stringify(data)); } catch (e) {}
  }
  window.addEventListener('message', function (e) {
    var d = e.data;
    if (d && typeof d.type === 'string' && d.type.indexOf('turnstile-') === 0) {
      send(d);
    }
  });
  window.yutuNeedsPerson = function () { send({ type: 'turnstile-interactive' }); };
  document.addEventListener('DOMContentLoaded', function () {
    var boxes = document.querySelectorAll('.cf-turnstile');
    for (var i = 0; i < boxes.length; i++) {
      boxes[i].setAttribute('data-before-interactive-callback', 'yutuNeedsPerson');
    }
  });
})();
"#;

/// How the check ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Token(String),
    Interactive,
    Failed(String),
}

impl Outcome {
    /// The stdout line for the app.
    pub fn line(&self) -> String {
        match self {
            Outcome::Token(t) => format!("token {t}"),
            Outcome::Interactive => "interactive".to_owned(),
            Outcome::Failed(e) => format!("failed {e}"),
        }
    }
}

/// What one bridge message means for the check.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// The check is over.
    Done(Outcome),
    /// A failure the page's widget retries by itself (Turnstile's
    /// documented retryable codes): keep waiting, report it if time
    /// runs out.
    Retrying(String),
    /// Nothing to act on (an expired token the widget renews itself).
    Wait,
}

/// Turnstile error codes its widget retries on its own.
fn retryable(code: &str) -> bool {
    let Ok(n) = code.parse::<u32>() else {
        return false;
    };
    matches!(n, 110600 | 110620 | 200500 | 300000..=300999 | 600000..=600999)
}

/// Read one message the page posted.
pub fn read_message(body: &str) -> Step {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return Step::Wait;
    };
    match v.get("type").and_then(|t| t.as_str()) {
        Some("turnstile-token") => Step::Done(
            match v.get("token").and_then(|t| t.as_str()).map(str::trim) {
                Some(t)
                    if !t.is_empty()
                        && t.len() <= MAX_TOKEN_LEN
                        && !t.contains(char::is_whitespace) =>
                {
                    Outcome::Token(t.to_owned())
                }
                _ => Outcome::Failed("the check returned no token".to_owned()),
            },
        ),
        Some("turnstile-interactive") => Step::Done(Outcome::Interactive),
        Some("turnstile-error") => {
            // Error codes are numbers or short strings: never page text.
            let code: String = v
                .get("error")
                .map(|e| match e {
                    serde_json::Value::String(s) => s.chars().take(16).collect(),
                    other => other.to_string().chars().take(16).collect(),
                })
                .unwrap_or_default();
            let reason = format!("the check failed ({code})");
            if retryable(&code) {
                Step::Retrying(reason)
            } else {
                Step::Done(Outcome::Failed(reason))
            }
        }
        Some("turnstile-timeout") => Step::Done(Outcome::Failed("the check timed out".to_owned())),
        _ => Step::Wait,
    }
}

/// Run the check in a window that is never shown.
pub fn run() -> Outcome {
    match std::panic::catch_unwind(run_hidden) {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(e)) => Outcome::Failed(e),
        Err(_) => Outcome::Failed("the check crashed".to_owned()),
    }
}

fn run_hidden() -> Result<Outcome, String> {
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<String>::with_user_event().build();
    // macOS: no Dock icon and no stealing focus from the app in front.
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
        event_loop.set_activate_ignoring_other_apps(false);
    }
    let window = WindowBuilder::new()
        .with_title("yutu-mux")
        .with_inner_size(tao::dpi::LogicalSize::new(320.0, 120.0))
        .with_visible(false)
        .with_focused(false)
        .build(&event_loop)
        .map_err(|e| format!("could not create the window: {e}"))?;
    let proxy = event_loop.create_proxy();
    let builder = WebViewBuilder::new()
        .with_incognito(true)
        .with_focused(false)
        .with_initialization_script(BRIDGE)
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(req.body().clone());
        })
        .with_on_page_load_handler(move |ev, url| {
            if std::env::var_os("YUTU_LYRICS_CHECK_DEBUG").is_some() {
                let done = matches!(ev, wry::PageLoadEvent::Finished);
                eprintln!("page finished={done} {url}");
            }
        })
        .with_url(CHALLENGE);
    let webview = crate::build_in(builder, &window)
        .map_err(|e| format!("could not start the system web view: {e}"))?;

    // The last retryable failure, for the watchdog's answer.
    let last = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    // Watchdog: the event loop may never wake on its own (a hidden GTK
    // window can sit with no events at all), so the answer and the exit
    // come from here when time runs out.
    {
        let last = last.clone();
        std::thread::spawn(move || {
            std::thread::sleep(GIVE_UP_AFTER);
            let reason = last
                .lock()
                .ok()
                .and_then(|l| l.clone())
                .unwrap_or_else(|| "the check did not finish in time".to_owned());
            println!("{}", Outcome::Failed(reason).line());
            std::process::exit(0);
        });
    }
    let debug = std::env::var_os("YUTU_LYRICS_CHECK_DEBUG").is_some();
    let started = Instant::now();
    let mut outcome = Outcome::Failed("the check did not finish in time".to_owned());
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(body) => {
                if debug {
                    let shown: String = body.chars().take(80).collect();
                    eprintln!("[{:?}] {shown}", started.elapsed());
                }
                match read_message(&body) {
                    Step::Done(done) => {
                        outcome = done;
                        *flow = ControlFlow::Exit;
                    }
                    Step::Retrying(reason) => {
                        if let Ok(mut l) = last.lock() {
                            *l = Some(reason);
                        }
                    }
                    Step::Wait => {}
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *flow = ControlFlow::Exit,
            _ => {}
        }
    });
    drop(webview);
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_pages_messages() {
        assert_eq!(
            read_message(r#"{"type":"turnstile-token","token":"0.abc-DEF_1"}"#),
            Step::Done(Outcome::Token("0.abc-DEF_1".into()))
        );
        assert_eq!(
            read_message(r#"{"type":"turnstile-interactive"}"#),
            Step::Done(Outcome::Interactive)
        );
        assert_eq!(
            read_message(r#"{"type":"turnstile-error","error":110200}"#),
            Step::Done(Outcome::Failed("the check failed (110200)".into()))
        );
        // Turnstile's widget retries these by itself: keep waiting.
        assert_eq!(
            read_message(r#"{"type":"turnstile-error","error":"600010"}"#),
            Step::Retrying("the check failed (600010)".into())
        );
        assert!(matches!(
            read_message(r#"{"type":"turnstile-timeout"}"#),
            Step::Done(Outcome::Failed(_))
        ));
        // The widget renews an expired token by itself: keep waiting.
        assert_eq!(read_message(r#"{"type":"turnstile-expired"}"#), Step::Wait);
        assert_eq!(read_message("not json"), Step::Wait);
        assert_eq!(read_message(r#"{"type":"other"}"#), Step::Wait);
    }

    #[test]
    fn bad_tokens_never_reach_the_app() {
        for body in [
            r#"{"type":"turnstile-token"}"#,
            r#"{"type":"turnstile-token","token":""}"#,
            r#"{"type":"turnstile-token","token":"a b"}"#,
            r#"{"type":"turnstile-token","token":"a\nfailed x"}"#,
        ] {
            assert!(
                matches!(read_message(body), Step::Done(Outcome::Failed(_))),
                "{body}"
            );
        }
        let huge = format!(
            r#"{{"type":"turnstile-token","token":"{}"}}"#,
            "a".repeat(9000)
        );
        assert!(matches!(
            read_message(&huge),
            Step::Done(Outcome::Failed(_))
        ));
    }

    #[test]
    fn answers_are_one_line() {
        assert_eq!(Outcome::Token("t".into()).line(), "token t");
        assert_eq!(Outcome::Interactive.line(), "interactive");
        assert_eq!(Outcome::Failed("x".into()).line(), "failed x");
    }
}
