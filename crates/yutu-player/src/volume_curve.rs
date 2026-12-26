//! Volume slider curves: how a slider position (`0.0..=1.0`) becomes an
//! output gain (linear amplitude, `0.0..=1.0`).
//!
//! Loudness is heard on a log scale, so equal slider steps should be
//! equal decibel steps. The logarithmic curve maps the slider onto a
//! [`LOG_RANGE_DB`] window (top = 0 dB, bottom = -60 dB), the usual
//! choice for music volume controls (enough room for quiet listening,
//! no dead stretch at the bottom). A pure dB curve never reaches
//! silence, so the bottom [`LOG_ROLLOFF`] of the slider also fades
//! linearly down to true zero.
//!
//! Backends differ in what they take: rodio multiplies samples by the
//! value it gets (linear amplitude), while mpv's `volume` property is
//! already cubic (`gain = (v / 100)^3`). [`mpv_level`] undoes that so
//! the same curve plays on both.

/// Dynamic range of the logarithmic curve, in dB.
pub const LOG_RANGE_DB: f32 = 60.0;
/// Bottom share of the slider that fades linearly to silence.
pub const LOG_ROLLOFF: f32 = 0.1;

/// Sanitize a slider position: clamped, non-finite input is silence.
fn position(pos: f32) -> f32 {
    if pos.is_finite() {
        pos.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Output gain (linear amplitude) for a slider position on the
/// logarithmic curve: `10^((pos - 1) * range / 20)`, faded to 0 below
/// [`LOG_ROLLOFF`]. `0.0 -> 0.0`, `1.0 -> 1.0`, monotonic.
#[must_use]
pub fn log_gain(pos: f32) -> f32 {
    let pos = position(pos);
    if pos <= 0.0 {
        return 0.0;
    }
    let gain = 10f32.powf((pos - 1.0) * LOG_RANGE_DB / 20.0);
    if pos < LOG_ROLLOFF {
        gain * pos / LOG_ROLLOFF
    } else {
        gain
    }
}

/// Gain to hand a linear-amplitude backend (rodio) for a slider
/// position: [`log_gain`] when `log`, else the position itself.
#[must_use]
pub fn amplitude(pos: f32, log: bool) -> f32 {
    if log {
        log_gain(pos)
    } else {
        position(pos)
    }
}

/// Level (`0.0..=1.0`, scaled by 100 for mpv) to hand mpv's cubic
/// `volume` property for a slider position: with `log`, the cube root
/// of [`log_gain`], so mpv's own cube lands on the log curve; without,
/// the position itself (mpv's cubic curve, the app's default).
#[must_use]
pub fn mpv_level(pos: f32, log: bool) -> f32 {
    if log {
        log_gain(pos).cbrt()
    } else {
        position(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(gain: f32) -> f32 {
        20.0 * gain.log10()
    }

    #[test]
    fn log_curve_spans_silence_to_full() {
        assert_eq!(log_gain(0.0), 0.0);
        assert!((log_gain(1.0) - 1.0).abs() < 1e-6);
        assert_eq!(log_gain(f32::NAN), 0.0);
        assert_eq!(log_gain(-1.0), 0.0);
        assert!((log_gain(2.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn equal_slider_steps_are_equal_db_steps() {
        // Above the roll-off every tenth of the slider is 6 dB.
        for i in 1..10 {
            let lo = i as f32 / 10.0;
            let hi = lo + 0.1;
            let step = db(log_gain(hi)) - db(log_gain(lo));
            assert!((step - 6.0).abs() < 0.01, "step at {lo}: {step} dB");
        }
        assert!((db(log_gain(0.5)) + 30.0).abs() < 0.01);
    }

    #[test]
    fn log_curve_is_monotonic_through_the_rolloff() {
        let mut last = 0.0;
        for i in 1..=1000 {
            let g = log_gain(i as f32 / 1000.0);
            assert!(g > last, "not rising at {i}");
            last = g;
        }
    }

    #[test]
    fn mpv_level_lands_on_the_same_gain_after_mpv_cubes_it() {
        for i in 0..=20 {
            let pos = i as f32 / 20.0;
            let heard = mpv_level(pos, true).powi(3);
            assert!((heard - amplitude(pos, true)).abs() < 1e-5, "at {pos}");
        }
    }

    #[test]
    fn linear_mode_passes_the_position_through() {
        assert_eq!(amplitude(0.4, false), 0.4);
        assert_eq!(mpv_level(0.4, false), 0.4);
        assert_eq!(mpv_level(f32::INFINITY, false), 0.0);
    }
}
