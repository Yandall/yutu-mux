//! macOS only: mouse back/forward sent as swipe gestures by mouse
//! utilities (see `yutu_desktop::macos_nav`) reach `NavBack` /
//! `NavForward`. The AppKit monitor runs on the main thread and hands
//! gestures to this subscription through a channel.

use super::*;
use futures::channel::mpsc::{unbounded, Sender, UnboundedSender};
use futures::{SinkExt, StreamExt};
use std::sync::Mutex;
use yutu_desktop::macos_nav::NavGesture;

/// Live subscription's inbox (None until it starts).
static NAV_TX: Mutex<Option<UnboundedSender<Message>>> = Mutex::new(None);

/// Install the swipe monitor from the main window (AppKit's thread).
pub(crate) fn install(id: iced::window::Id) -> iced::Task<Message> {
    iced::window::run(id, |_w| {
        if !yutu_desktop::macos_nav::install_swipe_monitor(forward) {
            yutu_core::app_log::warn("nav", "swipe navigation monitor unavailable");
        }
    })
    .discard()
}

fn forward(gesture: NavGesture) {
    let msg = match gesture {
        NavGesture::Back => Message::NavBack,
        NavGesture::Forward => Message::NavForward,
    };
    if let Ok(slot) = NAV_TX.lock() {
        if let Some(tx) = slot.as_ref() {
            let _ = tx.unbounded_send(msg);
        }
    }
}

pub(crate) fn subscription() -> iced::Subscription<Message> {
    iced::Subscription::run(stream)
}

fn stream() -> impl futures::Stream<Item = Message> {
    iced::stream::channel(8, async move |mut out: Sender<Message>| {
        let (tx, mut rx) = unbounded();
        if let Ok(mut slot) = NAV_TX.lock() {
            *slot = Some(tx);
        }
        while let Some(msg) = rx.next().await {
            if out.send(msg).await.is_err() {
                break;
            }
        }
    })
}
