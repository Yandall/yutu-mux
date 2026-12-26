//! `yutu-mux-login`: the "Sign in with Google" window.
//!
//! Opens Google's own sign-in page in the system webview (WebKitGTK on
//! Linux, WKWebView on macOS, WebView2 on Windows), waits until the flow
//! lands on music.youtube.com signed in, then hands the session's cookies
//! (HttpOnly ones included) to the app as one `Cookie` header line.
//!
//! Its own process, so the app never links the web engine: the app spawns
//! it, reads its last stdout line and keeps nothing of the window. The
//! webview is incognito, so nothing of the sign-in stays on disk either.
//!
//! Protocol (stdout, last line): `cookie <header>`, `cancelled` or
//! `failed <reason>`. Reasons never quote cookie material. Arguments:
//! `--title <window title>` (optional, the app passes its translation).
//!
//! `--lyrics-check` runs the Better Lyrics API's browser check instead,
//! in a window that is never shown (see `lyrics_check.rs`).

// A GUI program on Windows: no console window flashes up beside the
// sign-in page (stdout still reaches the app's pipe).
#![cfg_attr(windows, windows_subsystem = "windows")]

mod cookies;
mod lyrics_check;

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::WindowBuilder;
use wry::{PageLoadEvent, WebViewBuilder};

/// Google's sign-in for YouTube, continuing to YouTube Music.
const START: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
/// Where the flow lands once signed in.
const HOME: &str = "https://music.youtube.com/";
/// Window size in logical pixels: Google's sign-in card plus margins.
const WINDOW_W: f64 = 480.0;
const WINDOW_H: f64 = 720.0;

/// Safari's user agent: WKWebView's own has no "Version/... Safari/...",
/// so YouTube Music takes it for an unknown browser and shows "not
/// optimized for your browser" instead of the site.
#[cfg(target_os = "macos")]
const SAFARI_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";

enum Outcome {
    Cookie(String),
    Cancelled,
    Failed(String),
}

fn main() {
    if std::env::args().skip(1).any(|a| a == "--lyrics-check") {
        println!("{}", lyrics_check::run().line());
        return;
    }
    let title = cookies::title_arg(std::env::args().skip(1))
        .unwrap_or_else(|| "Sign in to YouTube Music".to_owned());
    let line = match std::panic::catch_unwind(|| run(&title)) {
        Ok(Ok(Outcome::Cookie(c))) => format!("cookie {c}"),
        Ok(Ok(Outcome::Cancelled)) => "cancelled".to_owned(),
        Ok(Ok(Outcome::Failed(e))) => format!("failed {e}"),
        Ok(Err(e)) => format!("failed {e}"),
        Err(_) => "failed the sign-in window crashed".to_owned(),
    };
    println!("{line}");
}

/// Put the webview in its window. On Linux it goes in the GTK box tao
/// made for it: wry's plain `build` needs an X11 window, and Wayland has
/// none.
fn build_in<'a>(
    builder: WebViewBuilder<'a>,
    window: &'a tao::window::Window,
) -> Result<wry::WebView, String> {
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or("the window has no GTK box")?;
        builder.build_gtk(vbox).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "linux"))]
    builder.build(window).map_err(|e| e.to_string())
}

/// Engine-specific settings.
fn platform(builder: WebViewBuilder<'_>) -> WebViewBuilder<'_> {
    #[cfg(target_os = "macos")]
    let builder = builder.with_user_agent(SAFARI_UA);
    // Chromium binds a sign-in from a browser that offers device-bound
    // sessions to a key only that browser holds, so the copy the app
    // takes stops working after some hours. Without the feature Google
    // signs in the way it does Firefox and Safari. The first three are
    // wry's own defaults, which these arguments replace.
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        builder.with_additional_browser_args(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,DeviceBoundSessions,EnableBoundSessionCredentials",
        )
    };
    builder
}

fn run(title: &str) -> Result<Outcome, String> {
    let mut event_loop = EventLoopBuilder::<()>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(tao::dpi::LogicalSize::new(WINDOW_W, WINDOW_H))
        .build(&event_loop)
        .map_err(|e| format!("could not open the window: {e}"))?;
    let proxy = event_loop.create_proxy();
    let builder = platform(WebViewBuilder::new())
        .with_incognito(true)
        .with_url(START)
        .with_on_page_load_handler(move |ev, url| {
            if matches!(ev, PageLoadEvent::Finished) && url.starts_with(HOME) {
                let _ = proxy.send_event(());
            }
        });
    let webview = build_in(builder, &window)
        .map_err(|e| format!("could not start the system web view: {e}"))?;

    // Spawned from the app, the window can open behind it.
    window.set_focus();

    let mut outcome = Outcome::Cancelled;
    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            // Landing on YouTube Music signed out (a consent page, a
            // back button) also fires this: only a signed-in session
            // carries SAPISID, so keep waiting until it does.
            Event::UserEvent(()) => match webview.cookies() {
                Ok(all) => {
                    let jar: Vec<(String, String, String)> = all
                        .iter()
                        .map(|c| {
                            (
                                c.domain().unwrap_or_default().to_owned(),
                                c.name().to_owned(),
                                c.value().to_owned(),
                            )
                        })
                        .collect();
                    if let Some(header) = cookies::session_header(&jar, "music.youtube.com") {
                        outcome = Outcome::Cookie(header);
                        *flow = ControlFlow::Exit;
                    }
                }
                Err(e) => {
                    outcome = Outcome::Failed(format!("could not read the session: {e}"));
                    *flow = ControlFlow::Exit;
                }
            },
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
