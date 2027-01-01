//! Partial reveal: lays its child out at its natural size, then takes
//! only a fraction of it along one axis, clipped. One edge of the child
//! stays pinned to the same edge of the slot, so animating the fraction
//! slides the child in or out from the other side (panels, header and
//! player bar around fullscreen Now Playing). At fraction 1 it is the
//! child exactly (no clip layer, same size); the wrapper itself stays in
//! the tree at every fraction, so the child keeps its state.

use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Renderer as _, Shell};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Axis the reveal shrinks along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Edge of the child that stays visible (pinned to the slot's same
/// edge) while the fraction shrinks: `Start` = left/top, `End` =
/// right/bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Start,
    End,
}

pub struct Reveal<'a, Message> {
    content: Element<'a, Message>,
    frac: f32,
    axis: Axis,
    keep: Keep,
}

/// Show `frac` (0..=1) of `content` along `axis`, keeping its `keep` edge.
pub fn reveal<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    frac: f32,
    axis: Axis,
    keep: Keep,
) -> Reveal<'a, Message> {
    Reveal {
        content: content.into(),
        frac: if frac.is_finite() {
            frac.clamp(0.0, 1.0)
        } else {
            1.0
        },
        axis,
        keep,
    }
}

impl<Message> Reveal<'_, Message> {
    fn full(&self) -> bool {
        self.frac >= 1.0
    }

    /// The cursor only reaches the child over the shown part.
    fn cursor_in(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> mouse::Cursor {
        if self.full() || cursor.is_over(layout.bounds()) {
            cursor
        } else {
            mouse::Cursor::Unavailable
        }
    }
}

impl<'a, Message> widget::Widget<Message, iced::Theme, iced::Renderer> for Reveal<'a, Message>
where
    Message: 'a,
{
    fn size(&self) -> Size<Length> {
        let inner = self.content.as_widget().size();
        if self.full() {
            return inner;
        }
        match self.axis {
            Axis::Horizontal => Size::new(Length::Shrink, inner.height),
            Axis::Vertical => Size::new(inner.width, Length::Shrink),
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> Node {
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        if self.full() {
            return Node::with_children(child.size(), vec![child]);
        }
        let full = child.size();
        let (size, offset) = match self.axis {
            Axis::Horizontal => {
                let w = full.width * self.frac;
                let dx = match self.keep {
                    Keep::Start => 0.0,
                    Keep::End => w - full.width,
                };
                (Size::new(w, full.height), Vector::new(dx, 0.0))
            }
            Axis::Vertical => {
                let h = full.height * self.frac;
                let dy = match self.keep {
                    Keep::Start => 0.0,
                    Keep::End => h - full.height,
                };
                (Size::new(full.width, h), Vector::new(0.0, dy))
            }
        };
        Node::with_children(size, vec![child.translate(offset)])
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
        let Some(child) = layout.children().next() else {
            return;
        };
        let cursor = self.cursor_in(layout, cursor);
        if self.full() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child,
                cursor,
                viewport,
            );
            return;
        }
        let bounds = layout.bounds();
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        renderer.with_layer(clip, |renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child,
                cursor,
                &clip,
            );
        });
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        if let Some(child) = layout.children().next() {
            // A container: what slid out of it is hidden.
            operation.container(None, layout.bounds());
            operation.traverse(&mut |operation| {
                self.content.as_widget_mut().operate(
                    &mut tree.children[0],
                    child,
                    renderer,
                    operation,
                );
            });
        }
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
        let cursor = self.cursor_in(layout, cursor);
        if let Some(child) = layout.children().next() {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let cursor = self.cursor_in(layout, cursor);
        layout
            .children()
            .next()
            .map(|child| {
                self.content.as_widget().mouse_interaction(
                    &tree.children[0],
                    child,
                    cursor,
                    viewport,
                    renderer,
                )
            })
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let child = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            child,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message> From<Reveal<'a, Message>> for Element<'a, Message>
where
    Message: 'a,
{
    fn from(r: Reveal<'a, Message>) -> Self {
        Element::new(r)
    }
}
