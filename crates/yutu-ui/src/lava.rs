//! Lava lamp: three soft blobs drifting over a glow (Home's gradient,
//! a collection page's cover glow, the Now Playing sheet). They move on
//! slow, unrelated sine paths (`LAVA_PERIODS`, tens of seconds) and
//! breathe a little. Each blob is one tiny raster made once and only
//! moved, so a frame uploads nothing. Blob colors always come from the
//! glow under them, lifted toward white so they read as light moving
//! over it (never a color the glow does not have).
//!
//! One clock (`lava_t`) drives every glow. It ticks on `LAVA_TICK_MS`
//! only while a glow with blobs can be seen in a focused window with
//! animations on (`lava_running`); otherwise the blobs rest where they
//! stopped.

use iced::widget::image::Handle;

/// Blob raster side (a round alpha falloff, stretched to an ellipse).
const BLOB_PX: u32 = 64;
/// Blob center opacity: subtle, the veil and layer opacity come on top.
const BLOB_ALPHA: f32 = 0.8;
/// Lava frame interval: drifts look smooth at 30 fps.
pub(crate) const LAVA_TICK_MS: u64 = 33;
/// Longest step one tick may take (a stalled or resumed clock never
/// jumps the blobs).
const LAVA_MAX_STEP: f32 = 0.2;
/// Seconds per sway, per blob: (x, y, breathe). Unrelated values so
/// the three never fall into step.
const LAVA_PERIODS: [(f32, f32, f32); 3] =
    [(21.0, 17.0, 13.0), (25.0, 19.0, 15.0), (29.0, 23.0, 11.0)];
/// Sway reach, as a share of the band (x of its width, y of its height).
const LAVA_REACH_X: f32 = 0.22;
const LAVA_REACH_Y: f32 = 0.18;
/// Breathing: blob size swings by this share.
const LAVA_BREATHE: f32 = 0.15;
/// Resting centers (share of the band) when the glow has no direction
/// of its own: left, right and top middle.
pub(crate) const LAVA_HOMES: [(f32, f32); 3] = [(0.22, 0.22), (0.78, 0.30), (0.5, 0.12)];
/// How far each blob color is lifted toward white.
const LAVA_LIFT: [f32; 3] = [0.25, 0.2, 0.3];

/// One drifting blob: its raster, resting center (share of the band)
/// and phase offset.
#[derive(Debug, Clone)]
pub(crate) struct Blob {
    pub(crate) handle: Handle,
    pub(crate) home: (f32, f32),
    pub(crate) phase: f32,
}

/// The three blobs of one glow, plus their colors (veils count them).
#[derive(Debug, Clone)]
pub(crate) struct Lava {
    pub(crate) blobs: [Blob; 3],
    pub(crate) colors: [[u8; 3]; 3],
}

/// Where one blob sits at time `t`: top-left corner and size, in band
/// pixels. Pure (same time, same place), so snapshots stay stable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BlobFrame {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

/// `c` lifted toward white by `by` (0..1).
pub(crate) fn lift(c: [u8; 3], by: f32) -> [u8; 3] {
    c.map(|v| {
        let v = f32::from(v);
        (v + (255.0 - v) * by).round() as u8
    })
}

impl Lava {
    /// Blobs in these (already lifted) colors resting at `homes`.
    pub(crate) fn new(colors: [[u8; 3]; 3], homes: [(f32, f32); 3]) -> Self {
        Self {
            blobs: std::array::from_fn(|i| Blob {
                handle: Handle::from_rgba(BLOB_PX, BLOB_PX, blob_raster(colors[i])),
                home: homes[i],
                phase: i as f32 * 2.1,
            }),
            colors,
        }
    }

    /// Blobs for a square glow raster (RGBA, `px` x `px`, e.g. a cover's
    /// 8x8 downscale): each blob takes the glow's color around its
    /// resting spot, lifted. `None` for a raster of the wrong size.
    pub(crate) fn from_glow(rgba: &[u8], px: u32) -> Option<Self> {
        let n = px as usize;
        if n == 0 || rgba.len() != n * n * 4 {
            return None;
        }
        let colors = std::array::from_fn(|i| {
            let (hx, hy) = LAVA_HOMES[i];
            lift(sample(rgba, n, hx, hy), LAVA_LIFT[i])
        });
        Some(Self::new(colors, LAVA_HOMES))
    }

    /// The lightest blob color (the veil guards text against it).
    pub(crate) fn brightest(&self) -> yutu_core::theme::Rgba {
        self.colors
            .iter()
            .map(|c| yutu_core::theme::Rgba::rgb(c[0], c[1], c[2]))
            .max_by(|a, b| a.luminance().total_cmp(&b.luminance()))
            .unwrap_or(yutu_core::theme::Rgba::rgb(0, 0, 0))
    }

    /// Every blob's frame at `t` seconds in a `w` x `h` band.
    pub(crate) fn frames(&self, t: f32, w: f32, h: f32) -> [BlobFrame; 3] {
        let tau = std::f32::consts::TAU;
        std::array::from_fn(|i| {
            let blob = &self.blobs[i];
            let (px, py, pb) = LAVA_PERIODS[i];
            let cx = w * (blob.home.0 + LAVA_REACH_X * (tau * t / px + blob.phase).sin());
            let cy = h * (blob.home.1 + LAVA_REACH_Y * (tau * t / py + blob.phase * 1.7).sin());
            let scale = 1.0 + LAVA_BREATHE * (tau * t / pb + blob.phase).sin();
            let bw = w.max(480.0) * 0.55 * scale;
            let bh = h * 0.9 * scale;
            BlobFrame {
                x: cx - bw / 2.0,
                y: cy - bh / 2.0,
                w: bw,
                h: bh,
            }
        })
    }

    /// The blobs as layers for a `w` x `h` Stack at `t` (each pinned
    /// in place, fading at `opacity` like the glow under them).
    pub(crate) fn layers<'a, M: 'a>(
        &self,
        t: f32,
        w: f32,
        h: f32,
        opacity: f32,
    ) -> Vec<iced::Element<'a, M>> {
        use iced::widget::{image, pin};
        use iced::Fill;
        self.blobs
            .iter()
            .zip(self.frames(t, w, h))
            .map(|(blob, f)| {
                pin(image(blob.handle.clone())
                    .content_fit(iced::ContentFit::Fill)
                    .filter_method(image::FilterMethod::Linear)
                    .opacity(opacity)
                    .width(iced::Length::Fixed(f.w))
                    .height(iced::Length::Fixed(f.h)))
                .x(f.x)
                .y(f.y)
                .width(Fill)
                .height(Fill)
                .into()
            })
            .collect()
    }
}

/// Mean color of the 2x2 raster cells around `(x, y)` (share of the
/// side), so a blob never picks one stray pixel.
fn sample(rgba: &[u8], n: usize, x: f32, y: f32) -> [u8; 3] {
    let at = |v: f32| ((v * n as f32 - 0.5).floor().max(0.0) as usize).min(n.saturating_sub(2));
    let (x0, y0) = (at(x), at(y));
    let mut sum = [0u32; 3];
    let mut count = 0;
    for py in y0..(y0 + 2).min(n) {
        for px in x0..(x0 + 2).min(n) {
            let i = (py * n + px) * 4;
            for c in 0..3 {
                sum[c] += u32::from(rgba[i + c]);
            }
            count += 1;
        }
    }
    sum.map(|s| (s / count.max(1)) as u8)
}

/// A round blob raster in one color: full color, alpha easing from
/// `BLOB_ALPHA` at the center to zero at the rim (no hard edge).
pub(crate) fn blob_raster(color: [u8; 3]) -> Vec<u8> {
    let n = BLOB_PX as usize;
    let mut out = vec![0u8; n * n * 4];
    for py in 0..n {
        for px in 0..n {
            let x = (px as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let y = (py as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let fall = (1.0 - (x * x + y * y)).max(0.0);
            let i = (py * n + px) * 4;
            out[i..i + 3].copy_from_slice(&color);
            out[i + 3] = (BLOB_ALPHA * fall * fall * 255.0).round() as u8;
        }
    }
    out
}

impl crate::AppState {
    /// Blobs of the current page's glow (Home, Favorites, a playlist,
    /// album or artist), same source pick as `page_backdrop_handle`.
    pub(crate) fn page_lava(&self) -> Option<&Lava> {
        use crate::Route;
        if !crate::tk().backdrop.moving {
            return None;
        }
        if let Some(glow) = self.page_glow() {
            return Some(&glow.lava);
        }
        match &self.route {
            Route::PlaylistDetail(id) if id == Self::FAVORITES_ID => {
                self.favorites_cover().map(|c| &c.lava)
            }
            Route::PlaylistDetail(id) => self
                .playlist_cover_track(id)
                .and_then(|t| self.track_lava(&t)),
            _ => self.page_backdrop_url().and_then(|u| self.art_lava.get(&u)),
        }
    }

    /// Blobs of a song's glow (same URL pick as `track_blur`).
    pub(crate) fn track_lava(&self, t: &yutu_core::Track) -> Option<&Lava> {
        [self.hero_art_for(t), self.art_url_for(t, 40.0)]
            .into_iter()
            .flatten()
            .find(|u| self.art_blur.contains_key(u))
            .and_then(|u| self.art_lava.get(&u))
    }

    /// Blobs of the Now Playing sheet (the live song's glow).
    pub(crate) fn np_lava(&self) -> Option<&Lava> {
        self.queue
            .current()
            .filter(|_| crate::tk().backdrop.moving)
            .and_then(|t| match self.np_glow() {
                Some(glow) => Some(&glow.lava),
                None => self.track_lava(t),
            })
    }

    /// A glow is moving: animations are on, the main window is focused
    /// and either the page glow shows (not scrolled away, Now Playing
    /// does not cover it) or the Now Playing sheet does.
    pub(crate) fn lava_running(&self) -> bool {
        if !(self.animations_enabled && self.main_focused) {
            return false;
        }
        // A cover behind the whole window holds still.
        let still = self.window_cover().is_some();
        let page = !still
            && self.drawer_anim < 1.0
            && self.page_glow_scroll().is_some()
            && self.page_lava().is_some()
            && self.page_backdrop_handle().is_some();
        let np = !still && self.drawer_anim > 0.0 && self.np_lava().is_some();
        page || np
    }

    /// One lava tick: advance the clock by the real time since the last
    /// tick, capped (a paused clock resumes where it stopped).
    pub(crate) fn lava_tick(&mut self, now: std::time::Instant) {
        let step = self
            .lava_at
            .map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f32())
            .min(LAVA_MAX_STEP);
        self.lava_at = Some(now);
        self.lava_t += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blobs_drift_slowly_and_stay_near_home() {
        let lava = Lava::new([[200, 40, 40]; 3], LAVA_HOMES);
        let (w, h) = (1280.0, 460.0);
        let start = lava.frames(0.0, w, h);
        assert_eq!(start, lava.frames(0.0, w, h), "pure");
        // One frame moves a blob by a few pixels at most (no jumps).
        let next = lava.frames(LAVA_TICK_MS as f32 / 1000.0, w, h);
        for (a, b) in start.iter().zip(&next) {
            assert!(
                (a.x - b.x).abs() < 2.0 && (a.y - b.y).abs() < 2.0,
                "{a:?} {b:?}"
            );
        }
        // Over a minute every blob moves, but stays within its reach.
        for t in (0..600).map(|s| s as f32 * 0.1) {
            for (i, f) in lava.frames(t, w, h).iter().enumerate() {
                let (hx, hy) = lava.blobs[i].home;
                let cx = f.x + f.w / 2.0;
                let cy = f.y + f.h / 2.0;
                assert!((cx - hx * w).abs() <= LAVA_REACH_X * w + 0.5);
                assert!((cy - hy * h).abs() <= LAVA_REACH_Y * h + 0.5);
            }
        }
        let later = lava.frames(9.0, w, h);
        assert!(start.iter().zip(&later).all(|(a, b)| a != b));
    }

    #[test]
    fn blob_raster_is_soft_and_round() {
        let raster = blob_raster([10, 200, 90]);
        let n = BLOB_PX as usize;
        assert_eq!(raster[3], 0, "corner is transparent");
        let mid = (n / 2 * n + n / 2) * 4;
        assert!(raster[mid + 3] > 120, "center glows");
    }

    #[test]
    fn cover_blobs_take_the_glow_color_under_them() {
        // Left half red, right half blue (8x8).
        let n = 8usize;
        let mut rgba = Vec::with_capacity(n * n * 4);
        for _y in 0..n {
            for x in 0..n {
                rgba.extend(if x < n / 2 {
                    [200, 20, 20, 255]
                } else {
                    [20, 20, 200, 255]
                });
            }
        }
        let lava = Lava::from_glow(&rgba, n as u32).unwrap();
        let [left, right, _] = lava.colors;
        assert!(left[0] > left[2], "left blob is red: {left:?}");
        assert!(right[2] > right[0], "right blob is blue: {right:?}");
        // Lifted toward white, never darker than the glow.
        assert!(left[0] > 200 && left[1] > 20);
        assert!(Lava::from_glow(&rgba[..12], 8).is_none());
    }
}
