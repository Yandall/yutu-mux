//! Player bar volume: one button that opens a vertical slider card
//! floating above the bar. Hovering or pressing the button opens it
//! (the press still reaches the button: mute / unmute);
//! it closes once the cursor leaves both the button and the card (the
//! gap between them counts as inside, so the cursor can travel up),
//! never mid-drag: a drag that wanders off keeps the card until the
//! release. Esc closes it too. The wheel over either changes the
//! volume. Open state is the widget's own (the bar keeps one fixed
//! button wide at every window width); `on_toggle` reports it, so the
//! fullscreen hover bar stays up while the card is open.

use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, tree, Tree};
use iced::advanced::{Clipboard, Shell};
use iced::{keyboard, Element, Event, Length, Point, Rectangle, Size, Vector};

/// Gap between the button and the card, in px.
pub(crate) const VOLUME_POPUP_GAP: f32 = 8.0;

/// Volume change per wheel line (5 %).
const WHEEL_STEP: f32 = 0.05;
/// Pixel wheels (touchpads): px per `WHEEL_STEP`.
const WHEEL_PX_PER_STEP: f32 = 20.0;

thread_local! {
    /// Layout snapshots render the card open (no cursor to hover with).
    static SNAPSHOT_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether new volume buttons start open (snapshots only).
pub(crate) fn snapshot_open() -> bool {
    SNAPSHOT_OPEN.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn set_snapshot_open(open: bool) {
    SNAPSHOT_OPEN.with(|c| c.set(open));
}

/// Button plus the card it opens.
pub(crate) struct VolumePopup<'a, Message> {
    face: Element<'a, Message>,
    card: Element<'a, Message>,
    on_wheel: Option<Box<dyn Fn(f32) -> Message + 'a>>,
    on_toggle: Option<Box<dyn Fn(bool) -> Message + 'a>>,
    start_open: bool,
}

#[derive(Debug, Default)]
struct State {
    open: bool,
    /// A press that started on the card is held (slider drag).
    dragging: bool,
}

/// Volume button `face` that floats `card` above itself on hover/press.
pub(crate) fn volume_popup<'a, Message: 'a>(
    face: impl Into<Element<'a, Message>>,
    card: impl Into<Element<'a, Message>>,
) -> VolumePopup<'a, Message> {
    VolumePopup {
        face: face.into(),
        card: card.into(),
        on_wheel: None,
        on_toggle: None,
        start_open: false,
    }
}

impl<'a, Message> VolumePopup<'a, Message> {
    /// Message for a wheel turn: the signed volume change (up = louder).
    #[must_use]
    pub(crate) fn on_wheel(mut self, f: impl Fn(f32) -> Message + 'a) -> Self {
        self.on_wheel = Some(Box::new(f));
        self
    }

    /// Message when the card opens (`true`) or closes (`false`).
    #[must_use]
    pub(crate) fn on_toggle(mut self, f: impl Fn(bool) -> Message + 'a) -> Self {
        self.on_toggle = Some(Box::new(f));
        self
    }

    /// Open from the first frame (layout snapshots, tests).
    #[must_use]
    pub(crate) fn start_open(mut self, open: bool) -> Self {
        self.start_open = open;
        self
    }
}

/// Volume change for one wheel event.
fn wheel_delta(delta: &mouse::ScrollDelta) -> f32 {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => y.signum() * WHEEL_STEP,
        mouse::ScrollDelta::Pixels { y, .. } => y / WHEEL_PX_PER_STEP * WHEEL_STEP,
    }
}

/// Card placement: centered over the face, `gap` above it, kept inside
/// `bounds` horizontally (flips below only when there is no room above).
fn card_origin(face: Rectangle, card: Size, bounds: Size, gap: f32) -> Point {
    let x = (face.center_x() - card.width / 2.0)
        .min(bounds.width - card.width)
        .max(0.0);
    let mut y = face.y - gap - card.height;
    if y < 0.0 {
        y = face.y + face.height + gap;
    }
    Point::new(x, y)
}

/// Inside the hover zone: the face, the card, or the corridor between
/// them (as wide as the wider of the two), so moving up never closes it.
fn in_zone(p: Point, face: Rectangle, card: Rectangle) -> bool {
    let left = face.x.min(card.x);
    let right = (face.x + face.width).max(card.x + card.width);
    let top = face.y.min(card.y);
    let bottom = (face.y + face.height).max(card.y + card.height);
    let corridor = Rectangle {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    };
    face.contains(p) || card.contains(p) || corridor.contains(p)
}

impl<'a, Message: 'a> widget::Widget<Message, iced::Theme, iced::Renderer>
    for VolumePopup<'a, Message>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            open: self.start_open,
            dragging: false,
        })
    }

    fn size(&self) -> Size<Length> {
        self.face.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> Node {
        self.face
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        self.face.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn children(&self) -> Vec<Tree> {
        vec![
            Tree::new(self.face.as_widget()),
            Tree::new(self.card.as_widget()),
        ]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.face.as_widget(), self.card.as_widget()]);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.face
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
        let over = cursor.is_over(layout.bounds());
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) if over && !state.open => {
                state.open = true;
                if let Some(f) = &self.on_toggle {
                    shell.publish(f(true));
                }
                shell.invalidate_layout();
                shell.request_redraw();
            }
            // The press opens the card too (already open after a hover)
            // and goes on to the face's own button (mute / unmute), which
            // captures it: the bar's Now Playing toggle never sees it.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if over && !state.open =>
            {
                state.open = true;
                if let Some(f) = &self.on_toggle {
                    shell.publish(f(true));
                }
                shell.invalidate_layout();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if over => {
                if let Some(f) = &self.on_wheel {
                    shell.publish(f(wheel_delta(delta)));
                    shell.capture_event();
                    return;
                }
            }
            _ => {}
        }
        self.face.as_widget_mut().update(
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
        self.face.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let (state, children) = (&mut tree.state, &mut tree.children);
        let state = state.downcast_mut::<State>();
        let mut kids = children.iter_mut();
        let face_tree = kids.next()?;
        let content =
            self.face
                .as_widget_mut()
                .overlay(face_tree, layout, renderer, viewport, translation);
        let card = if state.open {
            let position = layout.position() + translation;
            Some(overlay::Element::new(Box::new(CardOverlay {
                card: &mut self.card,
                tree: kids.next()?,
                state,
                on_wheel: self.on_wheel.as_deref(),
                on_toggle: self.on_toggle.as_deref(),
                face: Rectangle::new(position, layout.bounds().size()),
            })))
        } else {
            None
        };
        if content.is_some() || card.is_some() {
            Some(overlay::Group::with_children(content.into_iter().chain(card).collect()).overlay())
        } else {
            None
        }
    }
}

struct CardOverlay<'a, 'b, Message> {
    card: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    state: &'b mut State,
    on_wheel: Option<&'b (dyn Fn(f32) -> Message + 'a)>,
    on_toggle: Option<&'b (dyn Fn(bool) -> Message + 'a)>,
    face: Rectangle,
}

impl<Message> CardOverlay<'_, '_, Message> {
    fn close(&mut self, shell: &mut Shell<'_, Message>) {
        self.state.open = false;
        self.state.dragging = false;
        if let Some(f) = self.on_toggle {
            shell.publish(f(false));
        }
        shell.invalidate_layout();
        shell.request_redraw();
    }
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer>
    for CardOverlay<'_, '_, Message>
{
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let node = self
            .card
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let at = card_origin(self.face, node.size(), bounds, VOLUME_POPUP_GAP);
        Node::with_children(node.size(), vec![node]).translate(Vector::new(at.x, at.y))
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let child = layout.children().next().unwrap();
        self.card.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            child,
            cursor,
            &Rectangle::INFINITE,
        );
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        let child = layout.children().next().unwrap();
        self.card
            .as_widget_mut()
            .operate(self.tree, child, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let bounds = layout.bounds();
        let child = layout.children().next().unwrap();
        let on_card = cursor.is_over(bounds);
        match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => {
                self.close(shell);
                shell.capture_event();
                return;
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if on_card => {
                if let Some(f) = self.on_wheel {
                    shell.publish(f(wheel_delta(delta)));
                }
                shell.capture_event();
                return;
            }
            _ => {}
        }
        self.card.as_widget_mut().update(
            self.tree,
            event,
            child,
            cursor,
            renderer,
            clipboard,
            shell,
            &Rectangle::INFINITE,
        );
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) if on_card => {
                self.state.dragging = true;
                // Presses on the card's padding stay on the card.
                shell.capture_event();
            }
            // A press elsewhere (the face handles its own) closes.
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !cursor.is_over(self.face) => {
                self.close(shell);
            }
            Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                self.state.dragging = false;
                let inside = cursor
                    .position()
                    .is_some_and(|p| in_zone(p, self.face, bounds));
                if !inside {
                    self.close(shell);
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position })
                if !self.state.dragging && !in_zone(*position, self.face, bounds) =>
            {
                self.close(shell);
            }
            Event::Mouse(mouse::Event::CursorLeft) if !self.state.dragging => {
                self.close(shell);
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let child = layout.children().next().unwrap();
        let inner = self.card.as_widget().mouse_interaction(
            self.tree,
            child,
            cursor,
            &Rectangle::INFINITE,
            renderer,
        );
        // Anything over the card is the card's: never the row beneath.
        if inner == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            inner
        }
    }
}

impl<'a, Message: 'a> From<VolumePopup<'a, Message>> for Element<'a, Message> {
    fn from(p: VolumePopup<'a, Message>) -> Self {
        Element::new(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rectangle {
        Rectangle {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn card_sits_centered_above_the_button() {
        let face = rect(500.0, 700.0, 30.0, 30.0);
        let at = card_origin(face, Size::new(50.0, 160.0), Size::new(800.0, 800.0), 8.0);
        assert_eq!(at, Point::new(490.0, 700.0 - 8.0 - 160.0));
    }

    #[test]
    fn card_stays_inside_the_window_edges() {
        let face = rect(780.0, 700.0, 30.0, 30.0);
        let at = card_origin(face, Size::new(50.0, 160.0), Size::new(800.0, 800.0), 8.0);
        assert_eq!(at.x, 750.0);
        let face = rect(0.0, 700.0, 30.0, 30.0);
        let at = card_origin(face, Size::new(50.0, 160.0), Size::new(800.0, 800.0), 8.0);
        assert_eq!(at.x, 0.0);
    }

    #[test]
    fn the_gap_between_button_and_card_counts_as_inside() {
        let face = rect(500.0, 700.0, 30.0, 30.0);
        let card = rect(490.0, 532.0, 50.0, 160.0);
        assert!(in_zone(Point::new(515.0, 696.0), face, card));
        assert!(in_zone(Point::new(515.0, 600.0), face, card));
        assert!(!in_zone(Point::new(515.0, 760.0), face, card));
        assert!(!in_zone(Point::new(400.0, 600.0), face, card));
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Face,
        Volume(f32),
        Open(bool),
    }

    /// A volume button low in a 400x400 window, its card closed.
    fn sim() -> iced_test::Simulator<'static, Msg> {
        use iced::widget::{button, column, container, text, vertical_slider};
        let popup = volume_popup(
            button(text("V")).on_press(Msg::Face),
            container(column![
                text("card"),
                vertical_slider(0.0..=1.0, 0.5_f32, Msg::Volume).height(100),
            ])
            .padding(10),
        )
        .on_wheel(Msg::Volume)
        .on_toggle(Msg::Open);
        let root = container(popup)
            .padding(iced::Padding::default().top(300.0).left(150.0))
            .width(Length::Fill)
            .height(Length::Fill);
        iced_test::Simulator::with_size(iced::Settings::default(), Size::new(400.0, 400.0), root)
    }

    fn bounds_of(sim: &mut iced_test::Simulator<'static, Msg>, label: &'static str) -> Rectangle {
        sim.find(label).unwrap().visible_bounds().unwrap()
    }

    fn move_to(sim: &mut iced_test::Simulator<'static, Msg>, p: Point) {
        sim.point_at(p);
        let _ = sim.simulate([Event::Mouse(mouse::Event::CursorMoved { position: p })]);
    }

    fn is_open(sim: &mut iced_test::Simulator<'static, Msg>) -> bool {
        sim.find("card").is_ok()
    }

    #[test]
    fn hover_opens_the_card_and_leaving_closes_it() {
        let mut sim = sim();
        assert!(!is_open(&mut sim));
        let face = bounds_of(&mut sim, "V");
        move_to(&mut sim, face.center());
        assert!(is_open(&mut sim));
        // Traveling up through the gap onto the card keeps it.
        let card = bounds_of(&mut sim, "card");
        assert!(
            card.y + card.height < face.y,
            "card floats above the button"
        );
        move_to(&mut sim, Point::new(face.center_x(), face.y - 2.0));
        assert!(is_open(&mut sim));
        move_to(&mut sim, card.center());
        assert!(is_open(&mut sim));
        move_to(&mut sim, Point::new(20.0, 20.0));
        assert!(!is_open(&mut sim));
        let msgs: Vec<Msg> = sim.into_messages().collect();
        assert_eq!(msgs, vec![Msg::Open(true), Msg::Open(false)]);
    }

    #[test]
    fn a_click_opens_the_card_and_presses_the_button() {
        let mut sim = sim();
        let face = bounds_of(&mut sim, "V");
        sim.point_at(face.center());
        let statuses = sim.simulate([Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        assert_eq!(statuses, vec![iced::event::Status::Captured]);
        assert!(is_open(&mut sim));
        let _ = sim.simulate([Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        assert!(is_open(&mut sim), "the click closed the card");
        let msgs: Vec<Msg> = sim.into_messages().collect();
        assert_eq!(msgs, vec![Msg::Open(true), Msg::Face]);
    }

    #[test]
    fn a_drag_that_wanders_off_keeps_the_card_until_release() {
        let mut sim = sim();
        let face = bounds_of(&mut sim, "V");
        move_to(&mut sim, face.center());
        let card = bounds_of(&mut sim, "card");
        // `card` is the label's box: 40px below it is the slider.
        let grip = Point::new(card.center_x(), card.y + card.height + 40.0);
        move_to(&mut sim, grip);
        let _ = sim.simulate([Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        move_to(&mut sim, Point::new(20.0, 20.0));
        assert!(is_open(&mut sim), "closed mid-drag");
        let _ = sim.simulate([Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        assert!(!is_open(&mut sim));
    }

    #[test]
    fn escape_closes_and_the_wheel_steps_the_volume() {
        let mut sim = sim();
        let face = bounds_of(&mut sim, "V");
        move_to(&mut sim, face.center());
        let _ = sim.simulate([Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
        })]);
        let _ = sim.tap_key(keyboard::Key::Named(keyboard::key::Named::Escape));
        assert!(!is_open(&mut sim));
        let msgs: Vec<Msg> = sim.into_messages().collect();
        assert_eq!(
            msgs,
            vec![Msg::Open(true), Msg::Volume(WHEEL_STEP), Msg::Open(false)]
        );
    }

    #[test]
    fn wheel_up_is_louder() {
        let up = wheel_delta(&mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 });
        let down = wheel_delta(&mouse::ScrollDelta::Pixels { x: 0.0, y: -20.0 });
        assert!((up - WHEEL_STEP).abs() < 1e-6);
        assert!((down + WHEEL_STEP).abs() < 1e-6);
    }
}
