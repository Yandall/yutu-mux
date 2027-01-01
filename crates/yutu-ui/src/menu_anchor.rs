//! Cursor-anchored placement for context menus. Fills its slot (the
//! window), lays the menu out at its natural size (capped to the slot),
//! then places it from that measured size: below the cursor when it
//! fits, above it when that fits, else shifted to stay fully on screen.
//! A menu keeps `MENU_MARGIN` from every window edge (only a window too
//! small for the card plus margins gives it up) and scrolls (its own
//! scrollable) when it is taller than the window minus the margins. A
//! soft drop shadow is drawn beneath it (outside the scrollable, which
//! would clip it). While it opens it unrolls from the cursor: the card
//! keeps its final place and only a growing part of it shows.

// A menu keeps this width even when the margins would squeeze it (it
// gives up the side margins first on a very narrow window).
use crate::widgets::MENU_MIN_W;
use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Renderer as _, Shell};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

/// Gap kept between a menu and the window edges when there is room.
pub(crate) const MENU_MARGIN: f32 = 8.0;

/// Top-left corner of a `menu`-sized card anchored at `at` inside
/// `slot`: opens down from the cursor when it fits below, up when it
/// fits above, else clamped into the slot (fully visible whenever it
/// is no taller than the slot). Horizontally it starts at the cursor
/// and shifts left to stay on screen.
pub(crate) fn menu_origin(at: Point, menu: Size, slot: Size) -> Point {
    fn clamp_axis(want: f32, len: f32, room: f32) -> f32 {
        if len + 2.0 * MENU_MARGIN <= room {
            want.clamp(MENU_MARGIN, room - len - MENU_MARGIN)
        } else {
            want.clamp(0.0, (room - len).max(0.0))
        }
    }
    let fits_below = at.y + menu.height + MENU_MARGIN <= slot.height;
    let fits_above = at.y - menu.height >= MENU_MARGIN;
    let want_y = if !fits_below && fits_above {
        at.y - menu.height
    } else {
        at.y
    };
    Point::new(
        clamp_axis(at.x, menu.width, slot.width),
        clamp_axis(want_y, menu.height, slot.height),
    )
}

pub struct Anchored<'a, Message> {
    content: Element<'a, Message>,
    at: Point,
    open: f32,
}

pub fn anchored<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    at: Point,
    open: f32,
) -> Anchored<'a, Message> {
    Anchored {
        content: content.into(),
        at,
        open,
    }
}

/// The part of a menu card at `menu` shown at `open` (0..=1): it grows
/// down from the top edge, or up from the bottom edge when the card
/// sits above the cursor.
pub(crate) fn unrolled(menu: Rectangle, at: Point, open: f32) -> Rectangle {
    let height = menu.height * open.clamp(0.0, 1.0);
    let above = menu.y < at.y && menu.y + menu.height <= at.y + 0.5;
    Rectangle {
        y: if above {
            menu.y + menu.height - height
        } else {
            menu.y
        },
        height,
        ..menu
    }
}

impl<Message> Anchored<'_, Message> {
    /// Shown part of the card, in window coordinates (`slot` is the
    /// widget's own layout, `at` is relative to it).
    fn shown(&self, slot: Layout<'_>, child: Layout<'_>) -> Rectangle {
        let origin = slot.position();
        let at = Point::new(origin.x + self.at.x, origin.y + self.at.y);
        unrolled(child.bounds(), at, self.open)
    }

    /// The cursor only reaches the card over its shown part.
    fn cursor_in(
        &self,
        slot: Layout<'_>,
        child: Layout<'_>,
        cursor: mouse::Cursor,
    ) -> mouse::Cursor {
        if self.open >= 1.0 || cursor.is_over(self.shown(slot, child)) {
            cursor
        } else {
            mouse::Cursor::Unavailable
        }
    }
}

impl<'a, Message> widget::Widget<Message, iced::Theme, iced::Renderer> for Anchored<'a, Message>
where
    Message: 'a,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> Node {
        let slot = limits.max();
        // Room inside the margins: a taller menu scrolls there instead
        // of touching the window edges.
        let inner = Size::new(
            (slot.width - 2.0 * MENU_MARGIN).max(slot.width.min(MENU_MIN_W)),
            (slot.height - 2.0 * MENU_MARGIN).max(0.0),
        );
        let child = self.content.as_widget_mut().layout(
            &mut tree.children[0],
            renderer,
            &layout::Limits::new(Size::ZERO, inner),
        );
        let origin = menu_origin(self.at, child.size(), slot);
        Node::with_children(slot, vec![child.move_to(origin)])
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
        if let Some(child) = layout.children().next() {
            let shown = self.shown(layout, child);
            if self.open < 1.0 {
                let Some(clip) = shown.intersection(viewport) else {
                    return;
                };
                crate::theme::draw_menu_shadow(renderer, shown);
                let cursor = self.cursor_in(layout, child, cursor);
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
                return;
            }
            crate::theme::draw_menu_shadow(renderer, shown);
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child,
                cursor,
                viewport,
            );
        }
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
            self.content
                .as_widget_mut()
                .operate(&mut tree.children[0], child, renderer, operation);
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
        if let Some(child) = layout.children().next() {
            let cursor = self.cursor_in(layout, child, cursor);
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
        layout
            .children()
            .next()
            .map(|child| {
                let cursor = self.cursor_in(layout, child, cursor);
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

impl<'a, Message> From<Anchored<'a, Message>> for Element<'a, Message>
where
    Message: 'a,
{
    fn from(a: Anchored<'a, Message>) -> Self {
        Element::new(a)
    }
}
