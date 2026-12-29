//! One system web view in one window, for both of the helper's jobs: the
//! sign-in page (shown) and the lyrics check (never shown).

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Window, WindowBuilder};
use wry::{PageLoadEvent, WebView, WebViewBuilder};

/// What to open and how.
pub struct Page<'a> {
    pub title: &'a str,
    pub url: &'a str,
    /// Logical pixels.
    pub size: (f64, f64),
    /// A hidden page also stays out of the Dock and never takes focus.
    pub shown: bool,
    /// Script that runs before the page's own.
    pub script: &'a str,
    /// Engine settings only this page needs.
    pub engine: for<'b> fn(WebViewBuilder<'b>) -> WebViewBuilder<'b>,
}

/// What a page reports while it is open.
pub enum Report {
    /// Finished loading this address.
    Loaded(String),
    /// The page's script sent this text (`window.ipc.postMessage`).
    Said(String),
}

/// Keep `page` open until `on_report` returns an answer. `Ok(None)` when
/// the window was closed first. Nothing of the page stays on disk.
pub fn open<T>(
    page: Page<'_>,
    mut on_report: impl FnMut(&WebView, Report) -> Option<T>,
) -> Result<Option<T>, String> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut events = EventLoopBuilder::<Report>::with_user_event().build();
    #[cfg(target_os = "macos")]
    if !page.shown {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        events.set_activate_ignoring_other_apps(false);
        events.set_activation_policy(ActivationPolicy::Accessory);
    }
    let (width, height) = page.size;
    let window = WindowBuilder::new()
        .with_title(page.title)
        .with_inner_size(LogicalSize::new(width, height))
        .with_visible(page.shown)
        .with_focused(page.shown)
        .build(&events)
        .map_err(|e| format!("could not open the window: {e}"))?;

    let (loads, words) = (events.create_proxy(), events.create_proxy());
    let builder = (page.engine)(WebViewBuilder::new())
        .with_incognito(true)
        .with_focused(page.shown)
        .with_initialization_script(page.script)
        .with_on_page_load_handler(move |stage, url| {
            if let PageLoadEvent::Finished = stage {
                let _ = loads.send_event(Report::Loaded(url));
            }
        })
        .with_ipc_handler(move |message| {
            let _ = words.send_event(Report::Said(message.into_body()));
        })
        .with_url(page.url);
    let view = attach(builder, &window)
        .map_err(|e| format!("could not start the system web view: {e}"))?;
    if page.shown {
        // Spawned from the app, the window can open behind it.
        window.set_focus();
    }

    let mut answer = None;
    events.run_return(|event, _, flow| {
        let closed = match event {
            Event::UserEvent(report) => {
                answer = on_report(&view, report);
                false
            }
            Event::WindowEvent { event, .. } => matches!(event, WindowEvent::CloseRequested),
            _ => false,
        };
        *flow = if closed || answer.is_some() {
            ControlFlow::Exit
        } else {
            ControlFlow::Wait
        };
    });
    Ok(answer)
}

#[cfg(not(target_os = "linux"))]
fn attach(builder: WebViewBuilder<'_>, window: &Window) -> Result<WebView, String> {
    builder.build(window).map_err(|e| e.to_string())
}

/// WebKitGTK is a GTK widget: it needs a container, not a window handle
/// (which Wayland could not give it).
#[cfg(target_os = "linux")]
fn attach(builder: WebViewBuilder<'_>, window: &Window) -> Result<WebView, String> {
    use tao::platform::unix::WindowExtUnix as _;
    use wry::WebViewBuilderExtUnix as _;
    match window.default_vbox() {
        Some(container) => builder.build_gtk(container).map_err(|e| e.to_string()),
        None => Err("the window has no GTK container".to_owned()),
    }
}
