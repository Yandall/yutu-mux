//! Select any text with Alt held, to copy it.
//!
//! [`selectable`] wraps a whole window. While Alt is held alone, a press
//! on a text starts a selection instead of reaching the widget under it;
//! the drag extends it over the neighboring texts. The selection outlives
//! Alt, so Ctrl+C (Cmd+C on macOS) works with or without it; a plain
//! press or Esc drops it.
//!
//! iced's texts know nothing about selections, so the wrapper reads them
//! from outside: a widget operation reports each text's place, and the
//! paragraphs it was shaped into come from the widget tree. Rich texts
//! report nothing in iced 0.14: they go through [`RichLine`], which
//! answers the wrapper's operation itself. Texts are only collected while
//! Alt is held or something is selected.
//!
//! A selection stays in the scroll area it started in (the rest of the
//! window counts as one more area). Opaque layers carry [`COVER`], so a
//! text hidden under a card is never picked.

use crate::state::Message;
use crate::tk;
use iced::advanced::graphics::text::cosmic_text::Cursor as Caret;
use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, paragraph::Plain, Paragraph as _, Span};
use iced::advanced::widget::{self, operation::Scrollable, tree, Id, Tree};
use iced::advanced::{clipboard, mouse, Clipboard, Renderer as _, Shell};
use iced::{
    keyboard, window, Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Vector,
};
use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

/// Id of a `container` that hides what is drawn under it (cards,
/// floating panels). Shared by all of them.
pub(crate) const COVER: Id = Id::new("text-cover");

/// Opacity of the accent over selected text.
const HIGHLIGHT_ALPHA: f32 = 0.4;

/// A text on screen.
struct Item {
    content: String,
    paragraph: Paragraph,
    /// Where the paragraph is drawn.
    origin: Point,
    /// What a press can hit: the text's box, clipped.
    visible: Option<Rectangle>,
    /// Limits of its highlight.
    clip: Rectangle,
    /// The scroll area it sits in (0: none).
    region: usize,
}

impl Item {
    /// The caret nearest to a window point, as (line, byte).
    fn caret(&self, at: Point) -> (usize, usize) {
        self.paragraph
            .buffer()
            .hit(at.x - self.origin.x, at.y - self.origin.y)
            .map_or((0, 0), |c| (c.line, c.index))
    }

    fn end(&self) -> (usize, usize) {
        let lines = &self.paragraph.buffer().lines;
        lines
            .last()
            .map_or((0, 0), |l| (lines.len() - 1, l.text().len()))
    }

    fn slice(&self, from: (usize, usize), to: (usize, usize)) -> String {
        let lines = &self.paragraph.buffer().lines;
        let parts: Vec<&str> = (from.0..=to.0)
            .filter_map(|i| {
                let line = lines.get(i)?.text();
                let start = if i == from.0 { from.1 } else { 0 };
                let end = if i == to.0 { to.1 } else { line.len() };
                line.get(start..end)
            })
            .collect();
        parts.join("\n")
    }

    fn highlight(&self, from: (usize, usize), to: (usize, usize)) -> Vec<Rectangle> {
        let (from, to) = (Caret::new(from.0, from.1), Caret::new(to.0, to.1));
        self.paragraph
            .buffer()
            .layout_runs()
            .filter_map(|run| {
                let (x, width) = run.highlight(from, to)?;
                Rectangle::new(
                    self.origin + Vector::new(x, run.line_top),
                    Size::new(width, run.line_height),
                )
                .intersection(&self.clip)
            })
            .collect()
    }

    fn center_y(&self) -> f32 {
        self.origin.y + self.paragraph.min_bounds().height / 2.0
    }
}

/// A text as the operation reports it, before its paragraph is known.
struct Found {
    content: String,
    bounds: Rectangle,
    clip: Option<Rectangle>,
    region: usize,
    /// Covered or slid out of view. Kept until the paragraphs are
    /// matched: an equal text may come later.
    hidden: bool,
    /// Set for a [`RichLine`].
    paragraph: Option<Paragraph>,
}

/// What surrounds the widgets being walked.
#[derive(Clone, Copy)]
struct Scope {
    /// From layout to window coordinates (scroll offsets).
    offset: Vector,
    /// The part of the window they can show in.
    clip: Option<Rectangle>,
    /// The same without the scroll areas: nothing left means hidden,
    /// not just scrolled away.
    frame: Option<Rectangle>,
    region: usize,
}

/// Collects every text with its place in the window.
struct Collect {
    scope: Scope,
    /// The scope of the children about to be walked.
    next: Option<Scope>,
    regions: usize,
    found: Vec<Found>,
}

/// Sent through `Operation::custom` by a [`RichLine`].
enum RichProbe {
    Ask { wanted: bool },
    Answer(Paragraph),
}

impl Collect {
    fn push(&mut self, bounds: Rectangle, content: String, paragraph: Option<Paragraph>) {
        let hidden = content.is_empty() || self.scope.frame.is_none();
        self.found.push(Found {
            content,
            bounds: bounds + self.scope.offset,
            clip: self.scope.clip,
            region: self.scope.region,
            hidden,
            paragraph,
        });
    }
}

fn cut(a: Option<Rectangle>, b: Rectangle) -> Option<Rectangle> {
    a.and_then(|a| a.intersection(&b))
}

impl widget::Operation for Collect {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn widget::Operation)) {
        let outer = self.scope;
        self.scope = self.next.take().unwrap_or(outer);
        operate(self);
        self.scope = outer;
        self.next = None;
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        let at = bounds + self.scope.offset;
        let clip = cut(self.scope.clip, at);
        if let (Some(cover), true) = (clip, id == Some(&COVER)) {
            for f in &mut self.found {
                f.hidden |=
                    cut(f.clip, f.bounds).is_some_and(|seen| seen.intersection(&cover).is_some());
            }
        }
        self.next = Some(Scope {
            clip,
            frame: cut(self.scope.frame, at),
            ..self.scope
        });
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        let at = bounds + self.scope.offset;
        self.regions += 1;
        self.next = Some(Scope {
            offset: self.scope.offset - translation,
            clip: cut(self.scope.clip, at),
            frame: cut(self.scope.frame, at).map(|_| Rectangle::INFINITE),
            region: self.regions,
        });
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &str) {
        self.push(bounds, text.to_string(), None);
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        match state.downcast_mut::<RichProbe>() {
            Some(RichProbe::Ask { wanted }) => *wanted = true,
            Some(RichProbe::Answer(paragraph)) => {
                let lines = &paragraph.buffer().lines;
                let content: Vec<&str> = lines.iter().map(|l| l.text()).collect();
                let content = content.join("\n");
                self.push(bounds, content, Some(paragraph.clone()));
            }
            None => {}
        }
    }
}

/// Every plain text's paragraph in the tree, by content, in tree order
/// (the order the operation walks).
fn paragraphs<'t>(tree: &'t Tree, out: &mut HashMap<&'t str, VecDeque<&'t Paragraph>>) {
    if tree.tag == tree::Tag::of::<Plain<Paragraph>>() {
        let plain = tree.state.downcast_ref::<Plain<Paragraph>>();
        out.entry(plain.content())
            .or_default()
            .push_back(plain.raw());
    }
    for child in &tree.children {
        paragraphs(child, out);
    }
}

/// One end of a selection. Views rebuild under it, so it names its text
/// by content (the nth one that reads like this), not by position.
#[derive(Debug, Clone)]
struct End {
    content: String,
    nth: usize,
    caret: (usize, usize),
}

#[derive(Default)]
struct State {
    /// Alt is held alone.
    alt: bool,
    /// The cursor is over a text.
    over_text: bool,
    /// The button is down on a selection.
    dragging: bool,
    /// Where it started and where it ends now.
    ends: Option<(End, End)>,
    items: Vec<Item>,
    /// The selected text and its highlight.
    selected: String,
    highlight: Vec<Rectangle>,
}

impl State {
    fn clear(&mut self) {
        self.dragging = false;
        self.ends = None;
        self.selected.clear();
        self.highlight.clear();
    }

    /// The topmost text under a point.
    fn hit(&self, at: Point) -> Option<usize> {
        self.items
            .iter()
            .rposition(|i| i.visible.is_some_and(|v| v.contains(at)))
    }

    /// The text of `region` nearest to a point, rows before columns.
    fn nearest(&self, at: Point, region: usize) -> Option<usize> {
        let gap = |p: f32, start: f32, len: f32| (start - p).max(p - start - len).max(0.0);
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.region == region)
            .filter_map(|(i, item)| {
                let v = item.visible?;
                Some((i, gap(at.y, v.y, v.height), gap(at.x, v.x, v.width)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(i, _, _)| i)
    }

    fn end_at(&self, index: usize, at: Point) -> End {
        let item = &self.items[index];
        End {
            content: item.content.clone(),
            nth: self.items[..index]
                .iter()
                .filter(|i| i.content == item.content)
                .count(),
            caret: item.caret(at),
        }
    }

    fn find(&self, end: &End) -> Option<usize> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.content == end.content)
            .nth(end.nth)
            .map(|(i, _)| i)
    }

    fn drag_to(&mut self, at: Point) {
        let Some(start) = self.ends.as_ref().and_then(|(a, _)| self.find(a)) else {
            return;
        };
        let Some(i) = self.nearest(at, self.items[start].region) else {
            return;
        };
        let end = self.end_at(i, at);
        if let Some(ends) = &mut self.ends {
            ends.1 = end;
        }
    }

    /// Rebuild the selected text and its highlight from the live texts.
    /// A selection whose text left the screen is dropped.
    fn refresh(&mut self) {
        let Some((a, b)) = &self.ends else {
            return;
        };
        let (Some(ia), Some(ib)) = (self.find(a), self.find(b)) else {
            self.clear();
            return;
        };
        let (from, to) = if (ia, a.caret) <= (ib, b.caret) {
            ((ia, a.caret), (ib, b.caret))
        } else {
            ((ib, b.caret), (ia, a.caret))
        };
        let mut selected = String::new();
        let mut highlight = Vec::new();
        let mut last: Option<&Item> = None;
        for i in from.0..=to.0 {
            let item = &self.items[i];
            if item.region != self.items[from.0].region {
                continue;
            }
            let start = if i == from.0 { from.1 } else { (0, 0) };
            let end = if i == to.0 { to.1 } else { item.end() };
            let part = item.slice(start, end);
            if part.is_empty() {
                continue;
            }
            // Texts side by side read as one line.
            if let Some(last) = last {
                let half = last.paragraph.min_bounds().height / 2.0;
                let beside = (item.center_y() - last.center_y()).abs() < half;
                selected.push(if beside { ' ' } else { '\n' });
            }
            selected.push_str(&part);
            highlight.extend(item.highlight(start, end));
            last = Some(item);
        }
        self.selected = selected;
        self.highlight = highlight;
    }
}

/// Alt with no other modifier (AltGr is Ctrl+Alt on Windows).
pub(crate) fn alt_alone(modifiers: keyboard::Modifiers) -> bool {
    modifiers.alt() && !modifiers.control() && !modifiers.logo() && !modifiers.shift()
}

/// A window whose texts can be selected (see the module docs).
pub(crate) struct Selectable<'a> {
    content: Element<'a, Message>,
}

pub(crate) fn selectable<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Selectable {
        content: content.into(),
    })
}

impl Selectable<'_> {
    fn collect(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
    ) -> Vec<Item> {
        let window = Some(layout.bounds());
        let mut collect = Collect {
            scope: Scope {
                offset: Vector::ZERO,
                clip: window,
                frame: window,
                region: 0,
            },
            next: None,
            regions: 0,
            found: Vec::new(),
        };
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, &mut collect);
        let mut shaped = HashMap::new();
        paragraphs(tree, &mut shaped);
        collect
            .found
            .into_iter()
            .filter_map(|f| {
                let paragraph = match f.paragraph {
                    Some(p) => p,
                    None => shaped.get_mut(f.content.as_str())?.pop_front()?.clone(),
                };
                if f.hidden {
                    return None;
                }
                let origin = f.bounds.anchor(
                    paragraph.min_bounds(),
                    paragraph.align_x(),
                    paragraph.align_y(),
                );
                Some(Item {
                    content: f.content,
                    paragraph,
                    origin,
                    visible: cut(f.clip, f.bounds),
                    clip: f.clip.unwrap_or_default(),
                    region: f.region,
                })
            })
            .collect()
    }
}

impl widget::Widget<Message, iced::Theme, iced::Renderer> for Selectable<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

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
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        let Tree {
            state, children, ..
        } = tree;
        let state = state.downcast_mut::<State>();
        let child = &mut children[0];
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                state.alt = alt_alone(*m);
                // The texts are read on the next frame.
                shell.request_redraw();
            }
            Event::Window(window::Event::Unfocused) => {
                state.alt = false;
                state.dragging = false;
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                if state.ends.is_some() {
                    state.clear();
                    shell.request_redraw();
                }
                if state.alt && *button == mouse::Button::Left {
                    state.items = self.collect(child, layout, renderer);
                    let hit = cursor
                        .position()
                        .and_then(|at| state.hit(at).map(|i| state.end_at(i, at)));
                    if let Some(end) = hit {
                        state.ends = Some((end.clone(), end));
                        state.dragging = true;
                        shell.capture_event();
                        return;
                    }
                }
            }
            // The widgets below stay as they were during the drag.
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.dragging => {
                if let Some(at) = cursor.position() {
                    state.drag_to(at);
                    state.refresh();
                }
                shell.request_redraw();
                shell.capture_event();
                return;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.alt => {
                state.over_text = cursor.position().is_some_and(|at| state.hit(at).is_some());
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.dragging => {
                state.dragging = false;
                if state.selected.is_empty() {
                    state.clear();
                }
                shell.capture_event();
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                ..
            }) if !state.selected.is_empty() => {
                if modifiers.command() && key.to_latin(*physical_key) == Some('c') {
                    clipboard.write(clipboard::Kind::Standard, state.selected.clone());
                    shell.capture_event();
                    return;
                }
                if *key == keyboard::Key::Named(keyboard::key::Named::Escape) {
                    state.clear();
                    shell.request_redraw();
                    shell.capture_event();
                    return;
                }
            }
            _ => {}
        }

        self.content.as_widget_mut().update(
            child, event, layout, cursor, renderer, clipboard, shell, viewport,
        );

        // The view may have changed or scrolled since the last frame.
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            if state.alt || state.ends.is_some() {
                state.items = self.collect(child, layout, renderer);
                let at = cursor.position();
                if let (true, Some(at)) = (state.dragging, at) {
                    state.drag_to(at);
                }
                state.refresh();
                state.over_text = at.is_some_and(|at| state.hit(at).is_some());
            } else if !state.items.is_empty() {
                state.items = Vec::new();
            }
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
        let state = tree.state.downcast_ref::<State>();
        if state.dragging || (state.alt && state.over_text) {
            return mouse::Interaction::Text;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let state = tree.state.downcast_ref::<State>();
        if state.highlight.is_empty() {
            return;
        }
        renderer.with_layer(layout.bounds(), |renderer| {
            for bounds in &state.highlight {
                renderer.fill_quad(
                    Quad {
                        bounds: *bounds,
                        ..Quad::default()
                    },
                    tk().accent.scale_alpha(HIGHLIGHT_ALPHA),
                );
            }
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// iced's rich text, readable by [`selectable`]. Use it in place of
/// `rich_text` everywhere.
pub(crate) struct RichLine<'a, Link: Clone + 'static = Message> {
    spans: Arc<[Span<'a, Link, Font>]>,
    size: Option<Pixels>,
    font: Option<Font>,
    width: Length,
    align_x: text::Alignment,
    wrapping: text::Wrapping,
    on_link: Option<Box<dyn Fn(Link) -> Message + 'a>>,
}

impl<'a, Link: Clone + 'static> RichLine<'a, Link> {
    pub(crate) fn new(spans: impl Into<Arc<[Span<'a, Link, Font>]>>) -> Self {
        Self {
            spans: spans.into(),
            size: None,
            font: None,
            width: Length::Shrink,
            align_x: text::Alignment::Default,
            wrapping: text::Wrapping::default(),
            on_link: None,
        }
    }

    pub(crate) fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = Some(size.into());
        self
    }

    pub(crate) fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }

    pub(crate) fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub(crate) fn align_x(mut self, align: impl Into<text::Alignment>) -> Self {
        self.align_x = align.into();
        self
    }

    pub(crate) fn wrapping(mut self, wrapping: text::Wrapping) -> Self {
        self.wrapping = wrapping;
        self
    }

    pub(crate) fn on_link_click(mut self, f: impl Fn(Link) -> Message + 'a) -> Self {
        self.on_link = Some(Box::new(f));
        self
    }
}

impl<'a, Link: Clone + 'static> From<RichLine<'a, Link>> for Element<'a, Message> {
    fn from(line: RichLine<'a, Link>) -> Self {
        let mut rich = iced::widget::text::Rich::with_spans(line.spans.clone())
            .width(line.width)
            .align_x(line.align_x)
            .wrapping(line.wrapping);
        if let Some(size) = line.size {
            rich = rich.size(size);
        }
        if let Some(font) = line.font {
            rich = rich.font(font);
        }
        if let Some(f) = line.on_link {
            rich = rich.on_link_click(f);
        }
        Element::new(Readable {
            rich: rich.into(),
            spans: line.spans,
            size: line.size,
            font: line.font,
            width: line.width,
            align_x: line.align_x,
            wrapping: line.wrapping,
        })
    }
}

/// The widget behind [`RichLine`]: iced keeps a rich text's paragraph
/// private, so the same one is shaped again when a selection asks.
struct Readable<'a, Link: Clone + 'static> {
    rich: Element<'a, Message>,
    spans: Arc<[Span<'a, Link, Font>]>,
    size: Option<Pixels>,
    font: Option<Font>,
    width: Length,
    align_x: text::Alignment,
    wrapping: text::Wrapping,
}

#[derive(Default)]
struct ReadableState {
    /// The room the text was laid out in.
    room: Size,
    /// Its paragraph, once asked for.
    shaped: Option<Paragraph>,
}

impl<Link: Clone + 'static> widget::Widget<Message, iced::Theme, iced::Renderer>
    for Readable<'_, Link>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<ReadableState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(ReadableState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.rich.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.rich.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.rich.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> Node {
        *tree.state.downcast_mut::<ReadableState>() = ReadableState {
            room: limits.width(self.width).height(Length::Shrink).max(),
            shaped: None,
        };
        self.rich
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        let mut probe = RichProbe::Ask { wanted: false };
        operation.custom(None, layout.bounds(), &mut probe);
        if !matches!(probe, RichProbe::Ask { wanted: true }) {
            return;
        }
        use iced::advanced::text::Renderer as _;
        let state = tree.state.downcast_mut::<ReadableState>();
        let room = state.room;
        let paragraph = state.shaped.get_or_insert_with(|| {
            Paragraph::with_spans(iced::advanced::Text {
                content: &self.spans[..],
                bounds: room,
                size: self.size.unwrap_or_else(|| renderer.default_size()),
                line_height: text::LineHeight::default(),
                font: self.font.unwrap_or_else(|| renderer.default_font()),
                align_x: self.align_x,
                align_y: iced::alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: self.wrapping,
            })
        });
        operation.custom(
            None,
            layout.bounds(),
            &mut RichProbe::Answer(paragraph.clone()),
        );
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
        self.rich.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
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
        self.rich.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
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
        self.rich.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::{button, column, container, row, scrollable, span, stack, text, Space};
    use iced_test::runtime::user_interface::{Cache, UserInterface};

    /// A clipboard that keeps what was written.
    #[derive(Default)]
    struct Copied(Option<String>);

    impl Clipboard for Copied {
        fn read(&self, _kind: clipboard::Kind) -> Option<String> {
            self.0.clone()
        }
        fn write(&mut self, _kind: clipboard::Kind, contents: String) {
            self.0 = Some(contents);
        }
    }

    /// A window driven by raw events.
    struct Window<F: Fn() -> Element<'static, Message>> {
        view: F,
        cache: Option<Cache>,
        renderer: iced::Renderer,
        cursor: Point,
        clipboard: Copied,
        messages: Vec<Message>,
    }

    impl<F: Fn() -> Element<'static, Message>> Window<F> {
        fn new(view: F) -> Self {
            use iced::advanced::renderer::Headless;
            let renderer = iced::futures::executor::block_on(iced::Renderer::new(
                Font::DEFAULT,
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .expect("software renderer");
            Self {
                view,
                cache: Some(Cache::new()),
                renderer,
                cursor: Point::ORIGIN,
                clipboard: Copied::default(),
                messages: Vec::new(),
            }
        }

        /// One event and a frame, on a freshly built view.
        fn send(&mut self, event: Event) {
            let mut ui = UserInterface::build(
                selectable((self.view)()),
                Size::new(400.0, 300.0),
                self.cache.take().unwrap(),
                &mut self.renderer,
            );
            let redraw = window::Event::RedrawRequested(std::time::Instant::now());
            for event in [event, Event::Window(redraw)] {
                let _ = ui.update(
                    &[event],
                    mouse::Cursor::Available(self.cursor),
                    &mut self.renderer,
                    &mut self.clipboard,
                    &mut self.messages,
                );
            }
            self.cache = Some(ui.into_cache());
        }

        fn hold(&mut self, modifiers: keyboard::Modifiers) {
            self.send(Event::Keyboard(keyboard::Event::ModifiersChanged(
                modifiers,
            )));
        }

        fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
            self.cursor = from.into();
            self.send(Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left,
            )));
            self.cursor = to.into();
            self.send(Event::Mouse(mouse::Event::CursorMoved {
                position: self.cursor,
            }));
            self.send(Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            )));
        }

        fn key(&mut self, key: keyboard::Key, modifiers: keyboard::Modifiers) {
            self.send(Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: keyboard::key::Physical::Unidentified(
                    keyboard::key::NativeCode::Unidentified,
                ),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            }));
        }

        /// What Ctrl+C puts on the clipboard.
        fn copy(&mut self) -> Option<String> {
            self.clipboard.0 = None;
            self.key(
                keyboard::Key::Character("c".into()),
                keyboard::Modifiers::COMMAND,
            );
            self.clipboard.0.take()
        }

        /// Select from one point to another with Alt, then copy.
        fn pick(&mut self, from: (f32, f32), to: (f32, f32)) -> Option<String> {
            self.hold(keyboard::Modifiers::ALT);
            self.drag(from, to);
            self.hold(keyboard::Modifiers::empty());
            self.copy()
        }
    }

    fn line(content: &'static str) -> Element<'static, Message> {
        container(text(content).size(16)).height(30).into()
    }

    #[test]
    fn alt_drag_selects_over_a_button_and_outlives_alt() {
        let mut w = Window::new(|| {
            button(text("Play this").size(16))
                .padding(0)
                .on_press(Message::NoOp)
                .into()
        });
        assert_eq!(
            w.pick((0.0, 8.0), (390.0, 8.0)).as_deref(),
            Some("Play this")
        );
        assert!(w.messages.is_empty(), "the button never saw the press");
        // Without Alt the button works and the selection goes.
        w.drag((5.0, 8.0), (5.0, 8.0));
        assert_eq!(w.messages.len(), 1);
        assert_eq!(w.copy(), None);
    }

    #[test]
    fn a_drag_takes_part_of_a_text_either_way() {
        let mut w = Window::new(|| text("Hello world").size(16).into());
        let part = w.pick((390.0, 8.0), (20.0, 8.0));
        assert_eq!(part, None, "a press off the text selects nothing");
        let forward = w.pick((20.0, 8.0), (390.0, 8.0)).unwrap();
        assert!("Hello world".ends_with(&forward) && forward.len() < 11);
        let back = w.pick((20.0, 8.0), (0.0, 8.0)).unwrap();
        assert_eq!(back + &forward, "Hello world");
    }

    #[test]
    fn a_drag_spans_texts_and_rich_lines() {
        let mut w = Window::new(|| {
            let rich = RichLine::<Message>::new(vec![span("Two "), span("halves")]).size(16);
            column![
                line("One"),
                container(rich).height(30),
                row![line("Left"), line("Right")].spacing(20),
            ]
            .into()
        });
        assert_eq!(
            w.pick((0.0, 8.0), (390.0, 70.0)).as_deref(),
            Some("One\nTwo halves\nLeft Right")
        );
    }

    #[test]
    fn a_selection_stays_in_its_scroll_area() {
        let mut w = Window::new(|| {
            let list = column![line("a1"), line("a2")].width(100);
            row![scrollable(list).height(100), line("outside")].into()
        });
        assert_eq!(
            w.pick((0.0, 8.0), (390.0, 250.0)).as_deref(),
            Some("a1\na2")
        );
    }

    #[test]
    fn covered_text_is_never_picked() {
        let mut w = Window::new(|| {
            let card = container(line("Card")).width(200).height(200).id(COVER);
            stack![
                column![line("Under"), line("Too"), Space::new().height(200)],
                card
            ]
            .into()
        });
        assert_eq!(w.pick((0.0, 8.0), (390.0, 250.0)).as_deref(), Some("Card"));
        // Blank card area over "Too".
        assert_eq!(w.pick((5.0, 38.0), (390.0, 250.0)), None);
    }

    #[test]
    fn esc_drops_the_selection() {
        let mut w = Window::new(|| line("Some text"));
        assert!(w.pick((0.0, 8.0), (390.0, 8.0)).is_some());
        w.key(
            keyboard::Key::Named(keyboard::key::Named::Escape),
            keyboard::Modifiers::empty(),
        );
        assert_eq!(w.copy(), None);
    }
}
