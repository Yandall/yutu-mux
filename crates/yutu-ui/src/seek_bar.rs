//! Progress seek bar canvas: red fill + white knob, Pointer cursor,
//! press/drag previews without committing, release commits the seek.
//!
//! The stock slider cannot do this: its Grab/Grabbing cursor is fixed
//! and every tick seeks live (dragging to the end would advance
//! mid-drag). Here press jumps the preview, drags slide it, and only
//! release pushes `SeekRelease`; the app pauses while held and resumes
//! on release when it was playing. Pure math is unit-tested; the
//! [`Program`] only wires pointer events to preview/commit messages.

use crate::painted::{painted, underlay, Shape};
use crate::{knob_edge_width, tk, Message};
use iced::widget::canvas::{self, Action, Event, Geometry, Program};
use iced::{Length, Point, Rectangle, Size};

/// Bar height: knob + touch padding.
pub const SEEK_HEIGHT: f32 = 26.0;
const KNOB_R: f32 = 8.0;
const TRACK_W: f32 = 4.0;

/// Canvas x for a value (knob-radius inset so the knob never clips).
#[must_use]
pub fn value_to_x(value: f32, max: f32, width: f32) -> f32 {
    x_at(value, max, width, KNOB_R)
}

fn x_at(value: f32, max: f32, width: f32, inset: f32) -> f32 {
    if max <= 0.0 || width <= 2.0 * inset {
        return inset;
    }
    inset + (value.clamp(0.0, max) / max) * (width - 2.0 * inset)
}

/// Canvas x to a whole-second value (matches the old 1s slider steps).
#[cfg(test)]
fn x_to_value(x: f32, max: f32, width: f32) -> f32 {
    value_at(x, max, width, KNOB_R)
}

fn value_at(x: f32, max: f32, width: f32, inset: f32) -> f32 {
    if max <= 0.0 || width <= 2.0 * inset {
        return 0.0;
    }
    (((x - inset) / (width - 2.0 * inset) * max).round()).clamp(0.0, max)
}

/// The canvas program: current value + max (fresh props per view),
/// dragging flag in state. Press/move publish previews only on real
/// changes; release commits. Cursor is Pointer on hover (and while
/// dragging, even off-bounds); it abstains otherwise so ancestor votes
/// win elsewhere.
pub struct SeekBar {
    pub value: f32,
    pub max: f32,
    /// Room kept at each end (the knob's).
    pub inset: f32,
}

impl Program<Message> for SeekBar {
    type State = bool;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                *state = true;
                let value = value_at(p.x, self.max, bounds.width, self.inset);
                if value != self.value {
                    Some(Action::publish(Message::SeekPreview(value)).and_capture())
                } else {
                    Some(Action::capture())
                }
            }
            Event::Mouse(iced::mouse::Event::CursorMoved { .. }) => {
                if !*state {
                    return None;
                }
                let p = match cursor.position_in(bounds) {
                    Some(p) => p,
                    // Overshot mid-drag: pin to the bar edge instead of
                    // freezing (x_to_value clamps).
                    None => {
                        let abs = cursor.position()?;
                        Point::new(abs.x - bounds.x, abs.y - bounds.y)
                    }
                };
                let value = value_at(p.x, self.max, bounds.width, self.inset);
                if value != self.value {
                    Some(Action::publish(Message::SeekPreview(value)).and_capture())
                } else {
                    Some(Action::capture())
                }
            }
            Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                if *state {
                    *state = false;
                    Some(Action::publish(Message::SeekRelease).and_capture())
                } else {
                    None
                }
            }
            Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. }) => {
                // Arrow steps commit at once (the stock slider's keys).
                let delta = match key {
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowUp)
                    | iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowRight) => 5.0,
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowDown)
                    | iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowLeft) => -5.0,
                    _ => return None,
                };
                cursor.position_in(bounds)?;
                let value = (self.value + delta).clamp(0.0, self.max.max(0.0));
                Some(Action::publish(Message::SeekTo(value)).and_capture())
            }
            _ => None,
        }
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> iced::mouse::Interaction {
        // Gated on hover: the canvas widget forwards our vote without
        // checking bounds, so an unconditional Pointer wins the
        // ancestor max-merge everywhere (hand over rows and empty
        // space, outranking Idle but losing to Text/Grab). Dragging
        // keeps the hand even off-bounds (update pins overshoots to
        // the bar edge, so leaving mid-drag is routine).
        if *state || cursor.is_over(bounds) {
            iced::mouse::Interaction::Pointer
        } else {
            iced::mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        _renderer: &iced::Renderer,
        _theme: &iced::Theme,
        _bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry> {
        // Painted as quads under the canvas (`shapes`): a canvas path
        // would make the renderer allocate its window-sized MSAA buffer.
        vec![]
    }
}

/// The bar's shapes for a `size` box: the track, the accent fill up to
/// the knob, then the knob (with the theme's edge ring). Round caps
/// stick out half the track width past each end, like a stroked line.
#[must_use]
pub fn shapes(value: f32, max: f32, size: Size) -> Vec<Shape> {
    let mid = size.height / 2.0;
    let track = tk().seek_height.unwrap_or(TRACK_W);
    let cap = track / 2.0;
    let end = (size.width - KNOB_R).max(KNOB_R);
    let span = |to: f32, color| {
        Shape::rounded(
            Rectangle::new(
                Point::new(KNOB_R - cap, mid - cap),
                Size::new(to - KNOB_R + track, track),
            ),
            cap,
            color,
        )
    };
    let mut out = vec![span(end, tk().outline)];
    if max > 0.0 {
        let knob = value_to_x(value, max, size.width);
        out.push(span(knob, tk().seek));
        if tk().seek_knob != Some(false) {
            out.push(
                Shape::circle(Point::new(knob, mid), KNOB_R, tk().handle)
                    .with_edge(knob_edge_width(), tk().handle_edge),
            );
        }
    }
    out
}

/// Height of the [`edge_bar`]'s press area, under the line.
pub const EDGE_HEIGHT: f32 = 10.0;
const EDGE_LINE: f32 = 3.0;

/// A thin progress line along the top edge of the player bar, end to
/// end, no knob. `radius` is the bar's: the line follows its corners.
/// Same gestures as [`seek_bar`].
#[must_use]
pub fn edge_bar<'a>(value: f32, max: f32, radius: f32) -> iced::Element<'a, Message> {
    let bar = SeekBar {
        value,
        max,
        inset: 0.0,
    };
    underlay(
        canvas::Canvas::new(bar)
            .width(Length::Fill)
            .height(Length::Fixed(EDGE_HEIGHT)),
        move |renderer, bounds| {
            use iced::advanced::Renderer as _;
            for (width, color) in edge_lines(value, max, bounds.width) {
                let clip = Rectangle {
                    width,
                    height: edge_line_h(),
                    ..bounds
                };
                // The top of a box rounded like the bar.
                let quad = iced::advanced::renderer::Quad {
                    bounds: Rectangle {
                        height: 2.0 * radius + clip.height,
                        ..bounds
                    },
                    border: iced::border::rounded(iced::border::top(radius)),
                    ..Default::default()
                };
                renderer.with_layer(clip, |renderer| renderer.fill_quad(quad, color));
            }
        },
    )
    .into()
}

fn edge_line_h() -> f32 {
    tk().seek_height.unwrap_or(EDGE_LINE).min(EDGE_HEIGHT)
}

/// Widths and colors of the track and the played part.
fn edge_lines(value: f32, max: f32, width: f32) -> Vec<(f32, iced::Color)> {
    let mut out = vec![(width, tk().outline)];
    let played = x_at(value, max, width, 0.0);
    if played > 0.0 {
        out.push((played, tk().seek));
    }
    out
}

/// Widget constructor: fixed height, full width, fresh value per view.
#[must_use]
pub fn seek_bar<'a>(value: f32, max: f32) -> iced::Element<'a, Message> {
    painted(
        canvas::Canvas::new(SeekBar {
            value,
            max,
            inset: KNOB_R,
        })
        .width(Length::Fill)
        .height(Length::Fixed(SEEK_HEIGHT)),
        move |size| shapes(value, max, size),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::mouse::{self, Button, Cursor};
    use iced::widget::canvas::Event as CanvasEvent;

    fn bounds() -> Rectangle {
        Rectangle {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: SEEK_HEIGHT,
        }
    }

    #[test]
    fn values_round_trip_and_clamp() {
        // Whole seconds survive; edges clamp (knob never clips).
        for v in [0.0, 1.0, 30.0, 199.0, 200.0] {
            assert_eq!(x_to_value(value_to_x(v, 200.0, 400.0), 200.0, 400.0), v);
        }
        assert_eq!(x_to_value(-50.0, 200.0, 400.0), 0.0);
        assert_eq!(x_to_value(500.0, 200.0, 400.0), 200.0);
        assert_eq!(x_to_value(200.0, 0.0, 400.0), 0.0);
        assert_eq!(value_to_x(50.0, 200.0, 0.0), KNOB_R);
    }

    #[test]
    fn shapes_match_the_stroked_bar() {
        // Quads in place of canvas paths (no MSAA buffer): the track
        // spans the knob-inset line plus its round caps, the fill ends
        // at the knob, the knob is a circle on the value.
        let size = Size::new(400.0, SEEK_HEIGHT);
        let s = shapes(100.0, 200.0, size);
        assert_eq!(s.len(), 3);
        let (track, fill, knob) = (s[0], s[1], s[2]);
        let cap = TRACK_W / 2.0;
        assert_eq!(track.rect.x, KNOB_R - cap);
        assert_eq!(track.rect.x + track.rect.width, 400.0 - KNOB_R + cap);
        assert_eq!(track.rect.center_y(), SEEK_HEIGHT / 2.0);
        assert_eq!(track.radius, cap);
        let x = value_to_x(100.0, 200.0, 400.0);
        assert_eq!(fill.rect.x + fill.rect.width, x + cap);
        assert_eq!(knob.rect.center(), Point::new(x, SEEK_HEIGHT / 2.0));
        assert_eq!(knob.radius, KNOB_R);
        assert_eq!(knob.rect.width, 2.0 * KNOB_R);
        // No duration yet: the track alone.
        assert_eq!(shapes(0.0, 0.0, size).len(), 1);
    }

    #[test]
    fn the_edge_line_runs_end_to_end() {
        let widths = |v, max| {
            let lines = edge_lines(v, max, 400.0);
            lines.iter().map(|(w, _)| *w).collect::<Vec<_>>()
        };
        assert_eq!(widths(100.0, 200.0), [400.0, 200.0]);
        assert_eq!(widths(200.0, 200.0), [400.0, 400.0]);
        assert_eq!(widths(0.0, 200.0), [400.0]);
        assert_eq!(widths(0.0, 0.0), [400.0]);
        // A press lands where the line then ends.
        let v = value_at(300.0, 200.0, 400.0, 0.0);
        assert_eq!(x_at(v, 200.0, 400.0, 0.0), 300.0);
    }

    #[test]
    fn cursor_is_pointer_only_over_the_bar() {
        // Regression: the canvas widget forwards our vote without
        // checking bounds, so an unconditional Pointer won the ancestor
        // max-merge everywhere (hand over rows and empty space).
        let bar = SeekBar {
            value: 10.0,
            max: 200.0,
            inset: KNOB_R,
        };
        assert_eq!(
            bar.mouse_interaction(&false, bounds(), Cursor::Available(Point::new(300.0, 13.0))),
            mouse::Interaction::Pointer
        );
        assert_eq!(
            bar.mouse_interaction(
                &false,
                bounds(),
                Cursor::Available(Point::new(300.0, 300.0))
            ),
            mouse::Interaction::None
        );
        assert_eq!(
            bar.mouse_interaction(&false, bounds(), Cursor::Unavailable),
            mouse::Interaction::None
        );
        // Dragging keeps the hand even off-bounds (overshoot pins to
        // the bar edge instead of dropping the drag).
        assert_eq!(
            bar.mouse_interaction(&true, bounds(), Cursor::Available(Point::new(300.0, 300.0))),
            mouse::Interaction::Pointer
        );
    }

    #[test]
    fn press_drags_and_release_commits() {
        let bar = SeekBar {
            value: 10.0,
            max: 200.0,
            inset: KNOB_R,
        };
        let mut dragging = false;
        let press = CanvasEvent::Mouse(mouse::Event::ButtonPressed(Button::Left));
        // Press elsewhere jumps the preview and captures the drag.
        let action = bar.update(
            &mut dragging,
            &press,
            bounds(),
            Cursor::Available(Point::new(300.0, 13.0)),
        );
        assert!(action.is_some());
        assert!(dragging);
        // Press on the live value captures without a message.
        let same = SeekBar {
            value: x_to_value(300.0, 200.0, 400.0),
            max: 200.0,
            inset: KNOB_R,
        };
        let mut dragging2 = false;
        let action = same.update(
            &mut dragging2,
            &press,
            bounds(),
            Cursor::Available(Point::new(300.0, 13.0)),
        );
        assert!(action.is_some());
        assert!(dragging2);
        // Move without a drag is ignored.
        let moved = CanvasEvent::Mouse(mouse::Event::CursorMoved {
            position: Point::new(100.0, 13.0),
        });
        let mut idle = false;
        assert!(bar
            .update(
                &mut idle,
                &moved,
                bounds(),
                Cursor::Available(Point::new(100.0, 13.0))
            )
            .is_none());
        // Release without a drag is ignored; with one it commits.
        let release = CanvasEvent::Mouse(mouse::Event::ButtonReleased(Button::Left));
        assert!(bar
            .update(
                &mut idle,
                &release,
                bounds(),
                Cursor::Available(Point::new(100.0, 13.0))
            )
            .is_none());
        let action = bar.update(
            &mut dragging,
            &release,
            bounds(),
            Cursor::Available(Point::new(300.0, 13.0)),
        );
        assert!(action.is_some());
        assert!(!dragging);
    }

    #[test]
    fn arrows_step_five_seconds() {
        use iced::keyboard::{self, key::Named, Key};
        let bar = SeekBar {
            value: 10.0,
            max: 200.0,
            inset: KNOB_R,
        };
        let mut dragging = false;
        let at = Cursor::Available(Point::new(100.0, 13.0));
        let key = |named| {
            CanvasEvent::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(named),
                modified_key: Key::Named(named),
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::empty(),
                text: None,
                repeat: false,
            })
        };
        assert!(bar
            .update(&mut dragging, &key(Named::ArrowRight), bounds(), at)
            .is_some());
        assert!(!dragging, "keyboard never captures the drag");
        assert!(bar
            .update(&mut dragging, &key(Named::Enter), bounds(), at)
            .is_none());
    }
}
