//! Blurred lyric lines (`[lyrics] blur`): the child drawn as several
//! faint copies around its place, which reads as soft text. iced has no
//! blur for text, and a picture of every line would have to be redrawn
//! at each size of a line change.
//!
//! The child's colors must come from [`copy_color`], so the copies add
//! up to the line's own opacity. Only drawing changes: layout, events
//! and measuring stay the child's.

use crate::{tk, Message};
use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Renderer as _, Shell};
use iced::{Color, Element, Event, Length, Rectangle, Size, Vector};

/// Copies per line: one in place and two rings.
const INNER: usize = 5;
const OUTER: usize = 8;
const COPIES: usize = 1 + INNER + OUTER;
/// Ring radii over the blur.
const INNER_R: f32 = 0.75;
const OUTER_R: f32 = 1.6;
/// How much every further line adds, and the lines it goes on for.
const GROWTH: f32 = 0.75;
const GROWTH_LINES: f32 = 5.0;
/// Below this nothing would show.
const LEAST: f32 = 0.2;

/// Blur of a line `distance` lines from the current one.
pub(crate) fn line_blur(distance: f32) -> f32 {
    let x = distance.abs();
    let blur = tk().lyrics.blur;
    if x <= 1.0 {
        blur * x
    } else {
        blur * (1.0 + GROWTH * (x - 1.0).min(GROWTH_LINES))
    }
}

/// The color one of the copies of a line in `color` is drawn in.
pub(crate) fn copy_color(color: Color, blur: f32) -> Color {
    if blur < LEAST {
        return color;
    }
    Color {
        a: 1.0 - (1.0 - color.a.clamp(0.0, 1.0)).powf(1.0 / COPIES as f32),
        ..color
    }
}

/// Where the copies go.
fn offsets(blur: f32) -> impl Iterator<Item = Vector> {
    let ring = move |n: usize, r: f32, turn: f32| {
        (0..n).map(move |i| {
            let a = std::f32::consts::TAU * (i as f32 + turn) / n as f32;
            Vector::new(a.cos() * r * blur, a.sin() * r * blur)
        })
    };
    std::iter::once(Vector::ZERO)
        .chain(ring(INNER, INNER_R, 0.0))
        .chain(ring(OUTER, OUTER_R, 0.5))
}

/// `content` blurred by `blur` pixels. Themes without blur get the
/// content itself; with it every line is wrapped, sharp ones too, so a
/// line keeps its widget state while it comes into focus.
pub(crate) fn blurred(content: Element<'_, Message>, blur: f32) -> Element<'_, Message> {
    if tk().lyrics.blur <= 0.0 {
        return content;
    }
    Element::new(Blurred { content, blur })
}

struct Blurred<'a> {
    content: Element<'a, Message>,
    blur: f32,
}

impl widget::Widget<Message, iced::Theme, iced::Renderer> for Blurred<'_> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let content = self.content.as_widget();
        if self.blur < LEAST {
            content.draw(tree, renderer, theme, style, layout, cursor, viewport);
            return;
        }
        // Lines out of view cost nothing.
        if !layout.bounds().intersects(viewport) {
            return;
        }
        for by in offsets(self.blur) {
            renderer.with_translation(by, |renderer| {
                content.draw(tree, renderer, theme, style, layout, cursor, viewport);
            });
        }
    }

    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_add_up_to_the_lines_opacity() {
        let c = copy_color(tk().text.scale_alpha(0.4), 2.0);
        let mut left = 1.0_f32;
        for _ in offsets(2.0) {
            left *= 1.0 - c.a;
        }
        assert!((1.0 - left - 0.4_f32).abs() < 0.001);
        // A sharp line keeps its color.
        assert_eq!(copy_color(tk().text, 0.0), tk().text);
    }

    #[test]
    fn blur_grows_with_distance_then_stays() {
        let mut t = tk();
        t.lyrics.blur = 2.0;
        crate::set_tokens(t);
        assert_eq!(line_blur(0.0), 0.0);
        assert_eq!(line_blur(-1.0), 2.0);
        assert!(line_blur(3.0) > line_blur(2.0));
        assert_eq!(line_blur(40.0), line_blur(6.0));
        crate::set_tokens(crate::Tokens::DARK);
    }
}
