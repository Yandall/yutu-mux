//! Home backdrop: a soft gradient glowing behind the top of Home, picked
//! at random once per launch but never from random colors. Two harmony
//! rules only:
//! - Mono: one hue in two shades (a lighter vivid tone into a deeper
//!   one), so the glow reads as a single color with depth.
//! - Duo: two analogous hues (`DUO_SPREAD` apart on the color wheel)
//!   with matched saturation, so neither color fights the other.
//!
//! Hues come from `HUES`, a pool that skips the muddy yellow-greens
//! (they turn olive behind a dark veil). The glow reuses the collection
//! page backdrop layer (opacity, theme veil, scrolls away with the
//! page), so it reads like every other page glow on any theme.
//!
//! Lava lamp (`lava.rs`): three soft blobs in the gradient's own colors
//! drift over it, like every other page glow.

use crate::favorites_cover::{hsl, Rng};
use crate::lava::{lift, Lava};
use iced::widget::image::Handle;

/// Hues (degrees) that stay clean as a veiled glow: reds, oranges,
/// greens, teals, blues, purples and pinks; no 55-110 yellow-greens.
const HUES: [f32; 12] = [
    0.0, 18.0, 32.0, 145.0, 170.0, 192.0, 212.0, 232.0, 255.0, 278.0, 305.0, 330.0,
];
/// Small random shift around the chosen pool hue (more variety, same
/// families).
const HUE_JITTER: u32 = 8;
/// Analogous neighbour distance for Duo gradients.
const DUO_SPREAD: f32 = 40.0;
/// Raster size: tiny (the layer stretches it with linear filtering).
const GLOW_W: u32 = 96;
const GLOW_H: u32 = 48;
/// Which harmony rule built a gradient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Harmony {
    /// One hue, two shades.
    Mono,
    /// Two analogous hues.
    Duo,
}

/// One Home gradient: end colors and direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HomeGradient {
    pub(crate) harmony: Harmony,
    pub(crate) from: [u8; 3],
    pub(crate) to: [u8; 3],
    /// Direction in degrees (0 = left to right).
    pub(crate) angle: u16,
}

impl HomeGradient {
    /// One hue in two shades: a lighter vivid tone into a deeper one.
    pub(crate) fn mono(hue: f32, angle: u16) -> Self {
        Self {
            harmony: Harmony::Mono,
            from: hsl(hue, 0.70, 0.52),
            to: hsl(hue, 0.75, 0.26),
            angle: angle % 360,
        }
    }

    /// Two analogous hues with matched saturation. The neighbour goes
    /// the way that keeps it out of the muddy yellow-green band.
    pub(crate) fn duo(hue: f32, angle: u16) -> Self {
        let up = (hue + DUO_SPREAD).rem_euclid(360.0);
        let neighbour = if muddy(up) {
            (hue - DUO_SPREAD).rem_euclid(360.0)
        } else {
            up
        };
        Self {
            harmony: Harmony::Duo,
            from: hsl(hue, 0.70, 0.48),
            to: hsl(neighbour, 0.70, 0.40),
            angle: angle % 360,
        }
    }

    /// A fresh pick: a pool hue (jittered), Mono or Duo, and a mostly
    /// horizontal direction (the veil already fades it top to bottom).
    pub(crate) fn random() -> Self {
        let mut rng = Rng::seeded();
        let base = HUES[rng.next() as usize % HUES.len()];
        let jitter = (rng.next() % (2 * HUE_JITTER + 1)) as f32 - HUE_JITTER as f32;
        let hue = (base + jitter).rem_euclid(360.0);
        let angle = [0u16, 20, 160, 180][rng.next() as usize % 4];
        if rng.next().is_multiple_of(2) {
            Self::mono(hue, angle)
        } else {
            Self::duo(hue, angle)
        }
    }

    /// The glow raster (RGBA, `GLOW_W` x `GLOW_H`): the gradient from
    /// edge to edge along `angle`. Pure: same gradient, same pixels.
    pub(crate) fn render(self) -> Vec<u8> {
        let (w, h) = (GLOW_W as usize, GLOW_H as usize);
        let (sin, cos) = f32::from(self.angle).to_radians().sin_cos();
        let half = 0.5 * (cos.abs() + sin.abs());
        let mut out = vec![0u8; w * h * 4];
        for py in 0..h {
            for px in 0..w {
                let x = px as f32 / (w - 1) as f32 - 0.5;
                let y = py as f32 / (h - 1) as f32 - 0.5;
                let t = ((x * cos + y * sin) / (2.0 * half) + 0.5).clamp(0.0, 1.0);
                let i = (py * w + px) * 4;
                for c in 0..3 {
                    let (a, b) = (f32::from(self.from[c]), f32::from(self.to[c]));
                    out[i + c] = (a + (b - a) * t).round() as u8;
                }
                out[i + 3] = 255;
            }
        }
        out
    }

    /// Image handle for the backdrop layer.
    pub(crate) fn handle(self) -> Handle {
        Handle::from_rgba(GLOW_W, GLOW_H, self.render())
    }

    /// The three blob colors: each end and their mix, lifted toward
    /// white so they read as light moving over the gradient (same hues,
    /// so the blobs never bring a color the gradient does not have).
    pub(crate) fn blob_colors(self) -> [[u8; 3]; 3] {
        let mix: [u8; 3] =
            std::array::from_fn(|c| ((u16::from(self.from[c]) + u16::from(self.to[c])) / 2) as u8);
        [lift(self.from, 0.25), lift(self.to, 0.2), lift(mix, 0.3)]
    }

    /// Whether the gradient starts on the left (its `from` end).
    fn starts_left(self) -> bool {
        f32::from(self.angle).to_radians().cos() >= 0.0
    }

    /// The full glow: base gradient plus its lava blobs.
    pub(crate) fn glow(self) -> HomeGlow {
        let colors = self.blob_colors();
        let (a, b) = if self.starts_left() {
            (0.22, 0.78)
        } else {
            (0.78, 0.22)
        };
        let homes = [(a, 0.22), (b, 0.30), (0.5, 0.12)];
        HomeGlow {
            base: self.handle(),
            lava: Lava::new(colors, homes),
        }
    }
}

/// Home's glow: the gradient and the blobs drifting over it.
#[derive(Debug, Clone)]
pub(crate) struct HomeGlow {
    pub(crate) base: Handle,
    pub(crate) lava: Lava,
}

#[cfg(test)]
impl crate::AppState {
    /// Swap Home's gradient (snapshots and tests pick one).
    pub(crate) fn set_home_gradient(&mut self, gradient: HomeGradient) {
        self.home_backdrop = gradient.glow();
    }
}

/// Yellow-green band that turns olive behind a dark veil.
fn muddy(hue: f32) -> bool {
    (55.0..110.0).contains(&hue)
}

/// Snapshot override (`YUTU_SNAPSHOT_HOME_GRADIENT=mono:220` or
/// `duo:270`, optional `:angle`): renders a chosen gradient instead of
/// the random one.
#[cfg(test)]
pub(crate) fn parse_override(raw: &str) -> Option<HomeGradient> {
    let mut parts = raw.trim().split(':');
    let kind = parts.next()?;
    let hue: f32 = parts.next()?.trim().parse().ok()?;
    let angle: u16 = match parts.next() {
        Some(a) => a.trim().parse().ok()?,
        None => 0,
    };
    match kind {
        "mono" => Some(HomeGradient::mono(hue, angle)),
        "duo" => Some(HomeGradient::duo(hue, angle)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hue of an RGB color in degrees (`None` for grays).
    fn hue_of(c: [u8; 3]) -> Option<f32> {
        let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        if d < 1e-3 {
            return None;
        }
        let h = if max == r {
            60.0 * (((g - b) / d).rem_euclid(6.0))
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        Some(h)
    }

    fn hue_gap(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    #[test]
    fn mono_is_one_hue_in_two_shades() {
        for hue in HUES {
            let g = HomeGradient::mono(hue, 0);
            let (a, b) = (hue_of(g.from).unwrap(), hue_of(g.to).unwrap());
            assert!(hue_gap(a, b) < 4.0, "{hue}: {a} vs {b}");
            let luma = |c: [u8; 3]| c.iter().map(|&v| u32::from(v)).sum::<u32>();
            assert!(luma(g.from) > luma(g.to), "lighter into deeper");
        }
    }

    #[test]
    fn duo_hues_are_analogous_and_never_muddy() {
        for hue in HUES {
            let g = HomeGradient::duo(hue, 0);
            let (a, b) = (hue_of(g.from).unwrap(), hue_of(g.to).unwrap());
            let gap = hue_gap(a, b);
            assert!(
                (DUO_SPREAD - 4.0..=DUO_SPREAD + 4.0).contains(&gap),
                "{hue}: {gap}"
            );
            assert!(!muddy(b), "{hue}: neighbour {b} is muddy");
        }
    }

    #[test]
    fn random_picks_follow_a_rule_and_stay_out_of_the_muddy_band() {
        for _ in 0..200 {
            let g = HomeGradient::random();
            let (a, b) = (hue_of(g.from).unwrap(), hue_of(g.to).unwrap());
            assert!(!muddy(a) && !muddy(b), "{g:?}");
            let gap = hue_gap(a, b);
            match g.harmony {
                Harmony::Mono => assert!(gap < 4.0, "{g:?}"),
                Harmony::Duo => assert!(gap > 30.0 && gap < 50.0, "{g:?}"),
            }
            assert!([0, 20, 160, 180].contains(&g.angle));
        }
    }

    #[test]
    fn render_runs_edge_to_edge_and_is_pure() {
        let g = HomeGradient::duo(212.0, 0);
        let px = g.render();
        assert_eq!(px.len(), (GLOW_W * GLOW_H * 4) as usize);
        assert_eq!(px, g.render());
        assert_eq!(&px[..3], &g.from);
        let last = ((GLOW_W - 1) * 4) as usize;
        assert_eq!(&px[last..last + 3], &g.to);
    }

    #[test]
    fn blobs_use_only_the_gradient_colors() {
        let g = HomeGradient::duo(212.0, 0);
        let [a, b, mix] = g.blob_colors();
        let luma = |c: [u8; 3]| c.iter().map(|&v| u32::from(v)).sum::<u32>();
        assert!(luma(a) > luma(g.from) && luma(b) > luma(g.to), "lifted");
        assert!(hue_gap(hue_of(a).unwrap(), hue_of(g.from).unwrap()) < 4.0);
        assert!(hue_gap(hue_of(b).unwrap(), hue_of(g.to).unwrap()) < 4.0);
        let (ha, hb, hm) = (hue_of(a).unwrap(), hue_of(b).unwrap(), hue_of(mix).unwrap());
        assert!(hue_gap(hm, ha) <= hue_gap(ha, hb) && hue_gap(hm, hb) <= hue_gap(ha, hb));
    }

    #[test]
    fn the_from_blob_starts_on_the_gradient_from_side() {
        assert!(HomeGradient::duo(212.0, 0).glow().lava.blobs[0].home.0 < 0.5);
        assert!(HomeGradient::duo(212.0, 180).glow().lava.blobs[0].home.0 > 0.5);
    }

    #[test]
    fn snapshot_override_parses() {
        assert_eq!(
            parse_override("mono:220"),
            Some(HomeGradient::mono(220.0, 0))
        );
        assert_eq!(
            parse_override("duo:270:160"),
            Some(HomeGradient::duo(270.0, 160))
        );
        assert_eq!(parse_override("tri:1"), None);
        assert_eq!(parse_override("mono"), None);
    }
}
