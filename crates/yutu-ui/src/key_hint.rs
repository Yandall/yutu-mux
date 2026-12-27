//! Shortcut hints: while Alt is held alone, controls with a keyboard
//! shortcut show its key as a small keycap on their bottom edge (Space
//! on the play button, `/` in the search bar).
//!
//! [`AppState::key_hint`] wraps a control in a [`Stack`] whose top layer
//! is a [`KeyHint`]: a widget that takes no room of its own and draws
//! its keycap in an overlay, so it sits above every neighbor, is never
//! clamped to a small button's width and lets clicks through (an
//! overlay with no mouse interaction never takes the cursor). The
//! Stack is there with hints off too (an empty layer), so holding Alt
//! never rebuilds the control's widget state.
//!
//! [`Stack`]: iced::widget::Stack

#[allow(unused_imports)]
use super::*;
use crate::keybinds::{parts_width, KeyAction, KeyPart, PART_GAP};
use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::overlay;
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, Renderer as _};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{mouse, Renderer as _};
use iced::{Element, Length, Point, Rectangle, Size, Vector};

/// Keycap text size.
const HINT_TEXT: f32 = 10.0;
/// Keycap height.
const HINT_H: f32 = 16.0;
/// Room each side of the keycap text.
const HINT_PAD_X: f32 = 5.0;

/// Where an in-page search pill's keycap starts, from its left edge.
pub(crate) const PILL_HINT_LEFT: f32 = 12.0;
/// Room between that keycap and the pill's text.
pub(crate) const PILL_HINT_GAP: f32 = 6.0;

/// Where a keycap sits on its control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum HintAt {
    /// Centered on the bottom edge (buttons).
    Bottom,
    /// Centered on a point `x` from the left edge, vertically centered
    /// (over a field's leading icon, clear of its text).
    Left(f32),
}

/// The keycap layer (see the module docs).
pub(crate) struct KeyHint {
    label: Option<Vec<KeyPart>>,
    at: HintAt,
}

impl<Message> widget::Widget<Message, iced::Theme, iced::Renderer> for KeyHint {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> Node {
        Node::new(limits.max())
    }

    fn draw(
        &self,
        _tree: &Tree,
        _renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
    }

    fn overlay<'b>(
        &'b mut self,
        _tree: &'b mut Tree,
        layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let label = self.label.as_ref()?;
        let bounds = layout.bounds() + translation;
        let w = parts_width(label, HINT_TEXT).ceil() + 2.0 * HINT_PAD_X;
        let (x, y) = match self.at {
            HintAt::Bottom => (
                bounds.center_x() - w / 2.0,
                bounds.y + bounds.height - HINT_H / 2.0,
            ),
            HintAt::Left(x) => (bounds.x + x - w / 2.0, bounds.center_y() - HINT_H / 2.0),
        };
        Some(overlay::Element::new(Box::new(HintOverlay {
            label,
            rect: Rectangle::new(Point::new(x, y), Size::new(w, HINT_H)),
        })))
    }
}

struct HintOverlay<'a> {
    label: &'a [KeyPart],
    rect: Rectangle,
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer> for HintOverlay<'_> {
    fn layout(&mut self, _renderer: &iced::Renderer, bounds: Size) -> Node {
        // Kept on screen (a control at the window's edge).
        let x = self
            .rect
            .x
            .clamp(0.0, (bounds.width - self.rect.width).max(0.0));
        let y = self
            .rect
            .y
            .clamp(0.0, (bounds.height - self.rect.height).max(0.0));
        Node::new(self.rect.size()).translate(Vector::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        renderer.fill_quad(
            Quad {
                bounds,
                border: iced::Border::default().rounded(card_r(4.0)),
                snap: true,
                ..Quad::default()
            },
            tk().accent,
        );
        // Parts left to right, centered as a group.
        let mut x = bounds.center_x() - parts_width(self.label, HINT_TEXT) / 2.0;
        for part in self.label {
            match part {
                KeyPart::Icon(name) => {
                    let side = crate::keybinds::icon_size(HINT_TEXT);
                    let r = Rectangle::new(
                        Point::new(x, bounds.center_y() - side / 2.0),
                        Size::new(side, side),
                    );
                    iced::advanced::svg::Renderer::draw_svg(
                        renderer,
                        iced::advanced::svg::Svg::new(btn_icon_handle(name)).color(tk().on_accent),
                        r,
                        bounds,
                    );
                    x += side + PART_GAP;
                }
                KeyPart::Text(t) => {
                    let w = button_text_width(t, HINT_TEXT);
                    renderer.fill_text(
                        iced::advanced::Text {
                            content: t.clone(),
                            bounds: Size::new(w + 1.0, bounds.height),
                            size: iced::Pixels(HINT_TEXT),
                            line_height: text::LineHeight::default(),
                            font: medium_font(),
                            align_x: text::Alignment::Left,
                            align_y: iced::alignment::Vertical::Center,
                            shaping: text::Shaping::Advanced,
                            wrapping: text::Wrapping::None,
                        },
                        Point::new(x, bounds.center_y()),
                        tk().on_accent,
                        bounds,
                    );
                    x += w;
                }
            }
        }
    }
}

impl AppState {
    /// True while the shortcut hints show: Alt held alone, and no
    /// dialog floats over the controls (it would sit under the keycaps,
    /// which draw above everything). Overlay drawers keep them: only
    /// the account button's hint hides under the right one.
    pub(crate) fn key_hints_shown(&self) -> bool {
        self.key_hints && !self.modal_open()
    }

    /// Whether `action`'s keycap shows right now.
    pub(crate) fn hint_visible(&self, action: KeyAction) -> bool {
        self.key_hints_shown()
            && !(action == KeyAction::Settings
                && self.layout().panels_overlay()
                && self.right_latched)
    }

    /// The keycap an action's hint shows: its first bound key.
    #[cfg(test)]
    pub(crate) fn hint_label(&self, action: KeyAction) -> Option<String> {
        self.hint_chord(action).map(|c| c.label())
    }

    fn hint_chord(&self, action: KeyAction) -> Option<crate::keybinds::Chord> {
        self.keymap.get(action).iter().flatten().next().copied()
    }

    /// `el` with `action`'s keycap on its bottom edge while the hints
    /// show (see the module docs).
    pub(crate) fn key_hint<'a>(
        &self,
        el: impl Into<Element<'a, Message>>,
        action: KeyAction,
    ) -> Element<'a, Message> {
        self.key_hint_at(el, action, HintAt::Bottom)
    }

    pub(crate) fn key_hint_at<'a>(
        &self,
        el: impl Into<Element<'a, Message>>,
        action: KeyAction,
        at: HintAt,
    ) -> Element<'a, Message> {
        let label = self
            .hint_visible(action)
            .then(|| self.hint_chord(action).map(|c| c.parts()))
            .flatten();
        iced::widget::Stack::with_children(vec![el.into(), Element::new(KeyHint { label, at })])
            .into()
    }

    /// The width of `action`'s keycap while it shows.
    pub(crate) fn hint_width(&self, action: KeyAction) -> Option<f32> {
        if !self.hint_visible(action) {
            return None;
        }
        let parts = self.hint_chord(action)?.parts();
        Some(parts_width(&parts, HINT_TEXT).ceil() + 2.0 * HINT_PAD_X)
    }

    /// An in-page search pill (playlist, History) with the Search in
    /// this page keycap at its leading edge like the top search bar's:
    /// the text moves over while it shows, the pill keeps its size.
    pub(crate) fn page_search<'a>(
        &self,
        placeholder: &str,
        value: &str,
        on_input: fn(String) -> Message,
        width: f32,
    ) -> Element<'a, Message> {
        let keycap = self.hint_width(KeyAction::FindInPage);
        let lead = keycap.map(|w| PILL_HINT_LEFT + w + PILL_HINT_GAP);
        let input = crate::widgets::pill_search_input(placeholder, value, on_input, width, lead);
        let at = HintAt::Left(PILL_HINT_LEFT + keycap.unwrap_or(0.0) / 2.0);
        self.key_hint_at(
            self.edit_menu(input, value, Some(on_input), false),
            KeyAction::FindInPage,
            at,
        )
    }

    /// Alt alone shows the hints; any other modifier with it (a chord
    /// in the making, AltGr typing) hides them.
    pub(crate) fn set_key_hints(&mut self, modifiers: iced::keyboard::Modifiers) {
        self.key_hints =
            modifiers.alt() && !modifiers.control() && !modifiers.logo() && !modifiers.shift();
    }
}
