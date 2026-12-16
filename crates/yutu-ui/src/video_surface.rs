//! Video surface: draws the music video's latest frame, letterboxed on
//! black, and keeps its window redrawing while it is on screen (frames
//! arrive from the video engine's thread, not as messages, so no view
//! rebuild happens per frame: only a redraw).
//!
//! One image handle per frame, shared by every window that shows the
//! video (Now Playing, full screen, picture in picture), so a frame is
//! uploaded once.

use iced::advanced::image::{self, Renderer as _};
use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{mouse, Clipboard, Shell};
use iced::{Element, Event, Length, Rectangle, Size};
use std::sync::Arc;
use yutu_player::FrameSlot;

/// Redraw cadence while the picture shows (frames are 24 to 60 fps).
const REDRAW: std::time::Duration = std::time::Duration::from_millis(16);

std::thread_local! {
    /// Image of the latest frame: (frame serial, handle, frame size).
    static FRAME_IMAGE: std::cell::RefCell<Option<(u64, image::Handle, Size)>> =
        const { std::cell::RefCell::new(None) };
}

/// Handle for the slot's current frame (rebuilt only when the frame
/// changed).
fn current_image(frames: &FrameSlot) -> Option<(image::Handle, Size)> {
    let serial = frames.serial();
    FRAME_IMAGE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some((s, h, size)) = slot.as_ref() {
            if *s == serial {
                return Some((h.clone(), *size));
            }
        }
        let frame = frames.frame()?;
        let handle = image::Handle::from_rgba(frame.width, frame.height, frame.pixels);
        let size = Size::new(frame.width as f32, frame.height as f32);
        *slot = Some((serial, handle.clone(), size));
        Some((handle, size))
    })
}

/// Largest rect of the frame's aspect inside `bounds`, centered.
pub(crate) fn letterbox(bounds: Rectangle, frame: Size) -> Rectangle {
    if frame.width <= 0.0 || frame.height <= 0.0 || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width / frame.width).min(bounds.height / frame.height);
    let (w, h) = (frame.width * scale, frame.height * scale);
    Rectangle {
        x: bounds.x + (bounds.width - w) / 2.0,
        y: bounds.y + (bounds.height - h) / 2.0,
        width: w,
        height: h,
    }
}

pub(crate) struct VideoSurface {
    frames: Arc<FrameSlot>,
    width: Length,
    height: Length,
    radius: f32,
}

impl VideoSurface {
    pub(crate) fn new(frames: Arc<FrameSlot>, width: Length, height: Length, radius: f32) -> Self {
        Self {
            frames,
            width,
            height,
            radius,
        }
    }
}

impl<Message> widget::Widget<Message, iced::Theme, iced::Renderer> for VideoSurface {
    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> Node {
        layout::atomic(limits, self.width, self.height)
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            shell.request_redraw_at(*now + REDRAW);
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: iced::Border::default().rounded(self.radius),
                ..Default::default()
            },
            crate::VIDEO_BG,
        );
        if let Some((handle, size)) = current_image(&self.frames) {
            let mut img = image::Image::new(handle);
            img.filter_method = image::FilterMethod::Linear;
            img.border_radius = self.radius.into();
            renderer.draw_image(img, letterbox(bounds, size), clip);
        }
    }
}

impl<'a, Message: 'a> From<VideoSurface> for Element<'a, Message> {
    fn from(surface: VideoSurface) -> Self {
        Element::new(surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_fits_and_centers() {
        let wide = letterbox(
            Rectangle::new([0.0, 0.0].into(), Size::new(400.0, 400.0)),
            Size::new(1280.0, 720.0),
        );
        assert_eq!((wide.width, wide.height), (400.0, 225.0));
        assert_eq!((wide.x, wide.y), (0.0, 87.5));
        let tall = letterbox(
            Rectangle::new([10.0, 0.0].into(), Size::new(320.0, 90.0)),
            Size::new(1280.0, 720.0),
        );
        assert_eq!((tall.width, tall.height), (160.0, 90.0));
        assert_eq!(tall.x, 90.0);
    }
}
