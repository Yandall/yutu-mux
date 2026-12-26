//! Evict off-screen covers from the GPU.
//!
//! iced 0.14's wgpu image cache keeps a texture per decoded image and
//! drops the ones not drawn since its last trim, but it only trims in a
//! frame where a new image entered the cache, and the set of images
//! drawn keeps growing until then. Browsing art that is already cached
//! (or simply going idle) therefore pins every cover seen so far: about
//! 1.2 MB of GPU memory per 544px cover, 266 MB in one macOS session.
//!
//! Every window draws one transparent 1x1 image (`with_sweep`). Swapping
//! it for a fresh handle (`ImageSweep::sweep`) makes the next frame
//! insert a new image, so the cache trims: the first swap clears the
//! drawn set, the second drops what was not drawn since. Activity arms
//! two swaps `IMAGE_SWEEP_SECS` apart (`touch`), so a cover stays
//! uploaded while it was on screen in the last few seconds (scrolling
//! back never flashes a placeholder) and an idle app stops waking up.

use crate::painted::underlay;
use iced::widget::image::Handle;
use iced::{Element, Rectangle, Size};

/// Seconds between two swaps while armed.
pub(crate) const IMAGE_SWEEP_SECS: u64 = 3;
/// Swaps armed by activity: one clears the drawn set, one evicts.
const SWEEPS: u8 = 2;

pub(crate) struct ImageSweep {
    handle: Handle,
    pending: u8,
}

impl Default for ImageSweep {
    fn default() -> Self {
        Self {
            handle: pixel(),
            pending: SWEEPS,
        }
    }
}

/// A fresh transparent pixel (a new image id every call).
fn pixel() -> Handle {
    Handle::from_rgba(1, 1, vec![0u8; 4])
}

impl ImageSweep {
    /// Something happened (a message): arm the swaps again.
    pub(crate) fn touch(&mut self) {
        self.pending = SWEEPS;
    }

    /// Swaps are still due (the timer runs only then).
    pub(crate) fn running(&self) -> bool {
        self.pending > 0
    }

    /// One swap: a new pixel handle, one fewer due.
    pub(crate) fn sweep(&mut self) {
        self.handle = pixel();
        self.pending = self.pending.saturating_sub(1);
    }

    /// `content` with the sweep pixel drawn under its top-left corner.
    pub(crate) fn with_sweep<'a, Message: 'a>(
        &self,
        content: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let handle = self.handle.clone();
        underlay(content, move |renderer, bounds| {
            use iced::advanced::image::Renderer as _;
            let at = Rectangle::new(bounds.position(), Size::new(1.0, 1.0));
            renderer.draw_image(iced::advanced::image::Image::new(handle.clone()), at, at);
        })
        .into()
    }

    #[cfg(test)]
    pub(crate) fn handle(&self) -> &Handle {
        &self.handle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_arms_two_swaps_with_new_images() {
        let mut s = ImageSweep::default();
        let first = s.handle().id();
        assert!(s.running());
        s.sweep();
        assert_ne!(s.handle().id(), first, "a swap inserts a new image");
        assert!(s.running(), "one swap only clears the drawn set");
        s.sweep();
        assert!(!s.running(), "idle after the evicting swap");
        s.sweep();
        assert!(!s.running());
        s.touch();
        assert!(s.running());
    }
}
