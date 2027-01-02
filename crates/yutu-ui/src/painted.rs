//! Drawing under a child widget, from the child's bounds: rounded quads
//! (`painted`) or any renderer call (`underlay`).
//!
//! Canvas paths are triangle meshes, and the first mesh iced's wgpu
//! renderer draws makes it allocate a window-sized 4x multisample
//! buffer plus its resolve copy (about 160 MB on a 3600x2260 window)
//! that it never frees. Shapes that are only rounded rectangles and
//! circles (the seek bar, the live visualizer bars) paint as quads
//! instead: quads are antialiased in their shader, so they look the
//! same and never touch that buffer. The child (a canvas that draws
//! nothing, or empty space) keeps events and layout.

use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Renderer as _, Shell};
use iced::{Color, Element, Event, Length, Rectangle, Size, Vector};

/// One rounded rectangle, in the widget's own coordinates (origin at
/// its top-left corner). `edge` is a border drawn inside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub rect: Rectangle,
    pub radius: f32,
    pub color: Color,
    pub edge: Option<(f32, Color)>,
}

impl Shape {
    /// A filled rounded rectangle.
    #[must_use]
    pub fn rounded(rect: Rectangle, radius: f32, color: Color) -> Self {
        Self {
            rect,
            radius,
            color,
            edge: None,
        }
    }

    /// A filled circle.
    #[must_use]
    pub fn circle(center: iced::Point, r: f32, color: Color) -> Self {
        Self::rounded(
            Rectangle::new(
                iced::Point::new(center.x - r, center.y - r),
                Size::new(2.0 * r, 2.0 * r),
            ),
            r,
            color,
        )
    }

    /// The same shape with a border `width` wide inside its edge.
    #[must_use]
    pub fn with_edge(self, width: f32, color: Color) -> Self {
        Self {
            edge: (width > 0.0).then_some((width, color)),
            ..self
        }
    }
}

type PaintFn<'a> = Box<dyn Fn(&mut iced::Renderer, Rectangle) + 'a>;

pub struct Painted<'a, Message> {
    content: Element<'a, Message>,
    paint: PaintFn<'a>,
    /// Paint and content each get a layer of their own.
    layered: bool,
}

/// `content` with the shapes `paint` returns for its size drawn under it.
pub fn painted<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    shapes: impl Fn(Size) -> Vec<Shape> + 'a,
) -> Painted<'a, Message> {
    underlay(content, move |renderer, bounds| {
        let origin = Vector::new(bounds.x, bounds.y);
        for s in shapes(bounds.size()) {
            if s.rect.width <= 0.0 || s.rect.height <= 0.0 {
                continue;
            }
            let (width, color) = s.edge.unwrap_or((0.0, Color::TRANSPARENT));
            renderer.fill_quad(
                Quad {
                    bounds: s.rect + origin,
                    border: iced::Border {
                        color,
                        width,
                        radius: s.radius.into(),
                    },
                    ..Quad::default()
                },
                s.color,
            );
        }
    })
}

/// `content` with `paint` run first on every draw, given the renderer
/// and the content's bounds (skipped while they are empty).
pub fn underlay<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    paint: impl Fn(&mut iced::Renderer, Rectangle) + 'a,
) -> Painted<'a, Message> {
    Painted {
        content: content.into(),
        paint: Box::new(paint),
        layered: false,
    }
}

/// [`underlay`] with `paint` above everything drawn so far and the
/// content above it, whatever kinds of things they draw (a layer draws
/// its boxes first, then pictures, then text).
pub fn layered<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    paint: impl Fn(&mut iced::Renderer, Rectangle) + 'a,
) -> Painted<'a, Message> {
    Painted {
        layered: true,
        ..underlay(content, paint)
    }
}

impl<'a, Message> widget::Widget<Message, iced::Theme, iced::Renderer> for Painted<'a, Message>
where
    Message: 'a,
{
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
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        Node::with_children(child.size(), vec![child])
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
        let bounds = layout.bounds();
        if self.layered {
            let Some(clip) = bounds.intersection(viewport) else {
                return;
            };
            renderer.with_layer(clip, |renderer| (self.paint)(renderer, bounds));
            if let Some(child) = layout.children().next() {
                renderer.with_layer(*viewport, |renderer| {
                    self.content.as_widget().draw(
                        &tree.children[0],
                        renderer,
                        theme,
                        style,
                        child,
                        cursor,
                        viewport,
                    );
                });
            }
            return;
        }
        if bounds.width > 0.0 && bounds.height > 0.0 {
            (self.paint)(renderer, bounds);
        }
        if let Some(child) = layout.children().next() {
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

impl<'a, Message> From<Painted<'a, Message>> for Element<'a, Message>
where
    Message: 'a,
{
    fn from(p: Painted<'a, Message>) -> Self {
        Element::new(p)
    }
}
