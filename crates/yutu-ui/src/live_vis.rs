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

/// Draws `BARS` rounded bars bottom-aligned in `area`.
fn draw_bars(
    frame: &mut iced::widget::canvas::Frame,
    area: iced::Rectangle,
    t: f32,
    color: iced::Color,
) {
    use iced::widget::canvas::Path;
    let gap = (area.width / (BARS as f32 * 3.0 - 1.0)).max(1.0);
    let bar_w = gap * 2.0;
    for i in 0..BARS {
        let h = (area.height * bar_level(i, t)).max(bar_w);
        let x = area.x + i as f32 * (bar_w + gap);
        let y = area.y + area.height - h;
        let bar = Path::rounded_rectangle(
            iced::Point::new(x, y),
            iced::Size::new(bar_w, h),
            (bar_w / 2.0).into(),
        );
        frame.fill(&bar, color);
    }
}

/// The bars, bottom-aligned in their square.
struct RowBars {
    t: f32,
    color: iced::Color,
}

impl iced::widget::canvas::Program<Message> for RowBars {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        let mut frame = iced::widget::canvas::Frame::new(renderer, bounds.size());
        draw_bars(
            &mut frame,
            iced::Rectangle::new(iced::Point::ORIGIN, bounds.size()),
            self.t,
            self.color,
        );
        vec![frame.into_geometry()]
    }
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
        iced::widget::canvas(RowBars {
            t: self.live_vis_t,
            color,
        })
        .width(iced::Length::Fixed(side))
        .height(iced::Length::Fixed(side))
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
        // Not in step: two bars differ at some point of the clock.
        assert!((0..100).any(|k| {
            let t = k as f32 * 0.05;
            (bar_level(0, t) - bar_level(1, t)).abs() > 0.2
        }));
    }
}
