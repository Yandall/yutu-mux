//! Live song visualizer: wherever the song that is playing shows with
//! its art (cards, song rows, the top search result), small bouncing
//! bars sit over the dimmed art; the album page's live row shows them
//! in place of its track number. The bars are decorative (no audio is
//! read): they move on unrelated sines while the song plays and rest
//! where they stopped while it is paused or loading.
//!
//! One clock (`live_vis_t`) drives every visualizer. It ticks on
//! `LIVE_VIS_TICK_MS` only while one was drawn in the last main window
//! frame (`live_vis_drawn`), the song plays, the window is focused and
//! animations are on (`live_vis_running`), like the lava lamp.

#[allow(unused_imports)]
use super::*;
use crate::painted::Shape;

/// Frame interval: bars look smooth at 30 fps.
pub(crate) const LIVE_VIS_TICK_MS: u64 = 33;
/// Longest step one tick may take (a stalled clock never jumps).
const LIVE_VIS_MAX_STEP: f32 = 0.2;
/// Bars side, as a share of the art side (cards and heroes).
const BARS_SHARE: f32 = 0.28;
/// Smallest bars side (row art).
const BARS_MIN: f32 = 16.0;
/// Bar count of the visualizer.
const BARS: usize = 4;
/// Per bar: two (speed rad/s, phase) sines summed, unrelated so no two
/// bars move in step.
const BAR_SINES: [[(f32, f32); 2]; BARS] = [
    [(7.1, 0.0), (11.3, 1.7)],
    [(9.4, 2.1), (5.9, 0.4)],
    [(6.3, 4.0), (13.1, 2.9)],
    [(8.7, 1.2), (10.2, 5.1)],
];
/// Shortest bar, as a share of the full height (bars never vanish).
const BAR_MIN: f32 = 0.18;

/// Height share (`BAR_MIN..=1`) of bar `i` at clock `t`.
pub(crate) fn bar_level(i: usize, t: f32) -> f32 {
    let [(s1, p1), (s2, p2)] = BAR_SINES[i % BARS];
    let raw = 0.5 + 0.3 * (t * s1 + p1).sin() + 0.2 * (t * s2 + p2).sin();
    BAR_MIN + (1.0 - BAR_MIN) * raw.clamp(0.0, 1.0)
}

/// `BARS` rounded bars bottom-aligned in a `size` box, as quads (a
/// canvas path would make the renderer allocate its window-sized MSAA
/// buffer, see `painted`).
pub(crate) fn bar_shapes(size: iced::Size, t: f32, color: iced::Color) -> Vec<Shape> {
    let gap = (size.width / (BARS as f32 * 3.0 - 1.0)).max(1.0);
    let bar_w = gap * 2.0;
    (0..BARS)
        .map(|i| {
            let h = (size.height * bar_level(i, t)).max(bar_w);
            let x = i as f32 * (bar_w + gap);
            let y = size.height - h;
            Shape::rounded(
                iced::Rectangle::new(iced::Point::new(x, y), iced::Size::new(bar_w, h)),
                bar_w / 2.0,
                color,
            )
        })
        .collect()
}

impl AppState {
    /// `id` is the song playing (or paused) right now.
    pub(crate) fn is_live_id(&self, id: &str) -> bool {
        self.queue.current().is_some_and(|c| c.id == id)
    }

    /// Square art (`size`) with the live visualizer on top when it is
    /// the live song: the art dims and the bars sit centered. Other
    /// songs keep the art as is.
    pub(crate) fn live_art<'a>(
        &self,
        art: iced::Element<'a, Message>,
        id: &str,
        size: f32,
    ) -> iced::Element<'a, Message> {
        // A loading mix keeps its spinner on the art alone.
        if !self.is_live_id(id) || self.pending_look(PendingKind::Mix, id).is_some() {
            return art;
        }
        self.live_vis_drawn.set(true);
        let radius = tk().shape.art;
        let bars = (size * BARS_SHARE).max(BARS_MIN).min(size);
        let veil = iced::widget::container(self.live_bars(bars, ART_FG))
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(LIVE_VIS_VEIL)),
                border: iced::Border {
                    radius: radius.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .width(iced::Length::Fixed(size))
            .height(iced::Length::Fixed(size));
        iced::widget::stack![art, veil].into()
    }

    /// Accent bars for the album page's live row (`side` square).
    pub(crate) fn live_row_bars(&self, side: f32) -> iced::Element<'static, Message> {
        self.live_vis_drawn.set(true);
        self.live_bars(side, tk().accent)
    }

    fn live_bars(&self, side: f32, color: iced::Color) -> iced::Element<'static, Message> {
        let t = self.live_vis_t;
        crate::painted::painted(
            iced::widget::Space::new()
                .width(iced::Length::Fixed(side))
                .height(iced::Length::Fixed(side)),
            move |size| bar_shapes(size, t, color),
        )
        .into()
    }

    /// The visualizer clock runs: one was drawn in the last main window
    /// frame, the song plays, animations are on and the main window is
    /// focused (Now Playing does not cover the page).
    pub(crate) fn live_vis_running(&self) -> bool {
        self.live_vis_drawn.get()
            && self.animations_enabled
            && self.main_focused
            && !self.main_closed
            && !self.main_hidden
            && !self.paused
            && self.loading_track.is_none()
            && self.drawer_anim < 1.0
    }

    /// One tick: advance by the real time since the last tick, capped
    /// (a paused clock resumes where it stopped).
    pub(crate) fn live_vis_tick(&mut self, now: std::time::Instant) {
        let step = self
            .live_vis_at
            .map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f32())
            .min(LIVE_VIS_MAX_STEP);
        self.live_vis_at = Some(now);
        self.live_vis_t += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_stay_in_range_and_move_apart() {
        for i in 0..BARS {
            for k in 0..500 {
                let l = bar_level(i, k as f32 * 0.033);
                assert!((BAR_MIN..=1.0).contains(&l), "bar {i} at {k}: {l}");
            }
        }
        // Quads fill the box bottom-aligned, side by side, never past it.
        let side = iced::Size::new(16.0, 16.0);
        for k in 0..50 {
            let shapes = bar_shapes(side, k as f32 * 0.1, ART_FG);
            assert_eq!(shapes.len(), BARS);
            for s in &shapes {
                assert!((s.rect.y + s.rect.height - side.height).abs() < 1e-4);
                assert!(s.rect.y >= 0.0 && s.rect.x + s.rect.width <= side.width + 1e-4);
                assert_eq!(s.radius, s.rect.width / 2.0);
            }
        }
        // Not in step: two bars differ at some point of the clock.
        assert!((0..100).any(|k| {
            let t = k as f32 * 0.05;
            (bar_level(0, t) - bar_level(1, t)).abs() > 0.2
        }));
    }
}
