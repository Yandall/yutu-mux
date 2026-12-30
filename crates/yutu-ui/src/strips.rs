//! yutu-ui strips: the sideways scrolling rows of cards or song columns
//! (Home, Explore, artist pages, Related) and the arrow buttons beside
//! their title.
//!
//! Rules:
//! - Every strip goes through [`AppState::strip_view`] and its header
//!   through [`AppState::strip_controls`], both fed the same [`Strip`].
//! - The arrows show only when the strip overflows, and go muted at the
//!   end they point to. Each press moves one page, landing on a whole
//!   item.
//! - The id names the page and the shelf: another id is another strip,
//!   so it starts at its first item ([`Keyed`]).

use super::*;
use iced::advanced::layout::{self, Layout, Node};
use iced::advanced::widget::{self, tree, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell};
use iced::{Element, Event, Length, Rectangle, Size, Vector};
use std::time::Instant;

/// Height of a strip's title row (its arrows, never less).
pub(crate) const STRIP_HEAD_H: f32 = 32.0;
/// Share of the animation speed set in Settings a page slide runs at
/// (it travels much further than a panel).
const SLIDE_SPEED: f32 = 0.7;

/// One strip: `count` items (cards or columns) of `item_w`, `gap` apart.
#[derive(Debug, Clone)]
pub(crate) struct Strip {
    pub(crate) id: String,
    pub(crate) count: usize,
    pub(crate) item_w: f32,
    pub(crate) gap: f32,
    pub(crate) height: f32,
    /// Width it shows in.
    pub(crate) view_w: f32,
}

impl Strip {
    /// Items do not all fit, so there is somewhere to scroll.
    fn overflows(&self) -> bool {
        self.count as f32 * (self.item_w + self.gap) - self.gap > self.view_w + 1.0
    }
}

/// Where a strip is, as its last viewport reported it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StripPos {
    pub(crate) x: f32,
    /// Furthest `x`.
    pub(crate) max: f32,
    pub(crate) view_w: f32,
    pub(crate) item_w: f32,
    pub(crate) gap: f32,
}

impl StripPos {
    /// Offset one page away from `from`. Pages start every whole
    /// screenful of items, counted from the first, so back retraces
    /// forward; the last page is the end of the strip.
    pub(crate) fn page(&self, from: f32, next: bool) -> f32 {
        let pitch = (self.item_w + self.gap).max(1.0);
        let max = self.max.max(0.0);
        // Half a pixel of slack against rounding.
        let page = ((self.view_w + self.gap + 0.5) / pitch).floor().max(1.0) * pitch;
        // Scrolled by hand to about a page start: move on from there
        // instead of a sliver (never at the end, whose last step back
        // can be a short one).
        let near = if from >= max - 1.0 { 1.0 } else { pitch / 2.0 };
        let to = if next {
            (((from + near) / page).floor() + 1.0) * page
        } else {
            (((from - near) / page).ceil() - 1.0) * page
        };
        to.clamp(0.0, max)
    }
}

/// An arrow press sliding a strip to its next page.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StripGlide {
    from: f32,
    to: f32,
    at: Instant,
}

fn scroll_strip(id: &str, x: f32) -> iced::Task<Message> {
    iced::widget::operation::scroll_to(
        iced::widget::Id::from(id.to_string()),
        iced::advanced::widget::operation::scrollable::AbsoluteOffset {
            x: Some(x),
            y: None,
        },
    )
}

impl AppState {
    /// The strip itself: its items side by side, scrolling sideways.
    pub(crate) fn strip_view<'a>(
        &'a self,
        strip: &Strip,
        items: Vec<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        use iced::widget::{row, scrollable};
        let id = strip.id.clone();
        let opacity = self.scroll_opacity(&strip.id);
        let (item_w, gap) = (strip.item_w, strip.gap);
        let content = scrollable(row(items).spacing(gap))
            .direction(scrollable::Direction::Horizontal(slim_bar()))
            .style(move |t, s| slim_scroll_alpha(t, s, opacity))
            .on_scroll(move |v| Message::StripScrolled {
                id: id.clone(),
                pos: StripPos {
                    x: v.absolute_offset().x,
                    max: (v.content_bounds().width - v.bounds().width).max(0.0),
                    view_w: v.bounds().width,
                    item_w,
                    gap,
                },
            })
            .id(iced::widget::Id::from(strip.id.clone()))
            .width(iced::Fill)
            .height(Length::Fixed(strip.height));
        Element::new(Keyed {
            key: strip.id.clone(),
            content: content.into(),
        })
    }

    /// Right end of a strip's title row: the "More" pill when the shelf
    /// has a full page, then the arrows when there is more to scroll to.
    pub(crate) fn strip_controls(
        &self,
        strip: Option<&Strip>,
        more: Option<Message>,
    ) -> Option<Element<'static, Message>> {
        use iced::widget::{button, row};
        let strip = strip.filter(|s| s.overflows());
        if strip.is_none() && more.is_none() {
            return None;
        }
        let mut line = row![].spacing(8).align_y(iced::alignment::Vertical::Center);
        if let Some(msg) = more {
            line = line.push(
                button(pill_label(self.language.shelf_more()))
                    .style(ghost_button)
                    .on_press(msg)
                    .padding([6, 14]),
            );
        }
        if let Some(strip) = strip {
            let (back, forward) = self.strip_ends(&strip.id);
            line = line
                .push(strip_arrow(&strip.id, false, back))
                .push(strip_arrow(&strip.id, true, forward));
        }
        Some(line.into())
    }

    /// Whether an overflowing strip can move back and forward.
    pub(crate) fn strip_ends(&self, id: &str) -> (bool, bool) {
        // Not reported yet: at its first item.
        self.strips
            .get(id)
            .map_or((false, true), |p| (p.x > 1.0, p.x < p.max - 1.0))
    }

    /// A strip reported where it is; its scrollbar lights only when it
    /// moved (not when it first shows or changes size).
    pub(crate) fn on_strip_scrolled(&mut self, id: String, pos: StripPos) {
        let was = self.strips.get(&id).map_or(0.0, |p| p.x);
        if (pos.x - was).abs() > 0.5 {
            self.lit_scroll(&id);
        }
        self.strips.insert(id, pos);
    }

    /// An arrow press: one page along, from where a slide still running
    /// ends (quick presses add up).
    pub(crate) fn page_strip(&mut self, id: String, next: bool) -> iced::Task<Message> {
        let Some(pos) = self.strips.get_mut(&id) else {
            return iced::Task::none();
        };
        let base = self.strip_glides.get(&id).map_or(pos.x, |g| g.to);
        let to = pos.page(base, next);
        if !self.animations_enabled {
            pos.x = to;
            self.lit_scroll(&id);
            return scroll_strip(&id, to);
        }
        let glide = StripGlide {
            from: pos.x,
            to,
            at: Instant::now(),
        };
        self.strip_glides.insert(id, glide);
        iced::Task::none()
    }

    /// One frame of every sliding strip.
    pub(crate) fn step_strips(&mut self, now: Instant) -> Option<iced::Task<Message>> {
        if self.strip_glides.is_empty() {
            return None;
        }
        let ms = self.anim_ms.max(1) as f32 / SLIDE_SPEED;
        let animated = self.animations_enabled;
        let mut tasks = Vec::new();
        let sliding: Vec<String> = self.strip_glides.keys().cloned().collect();
        for id in &sliding {
            self.lit_scroll(id);
        }
        let strips = &mut self.strips;
        self.strip_glides.retain(|id, g| {
            let t = if animated {
                (now.saturating_duration_since(g.at).as_secs_f32() * 1000.0 / ms).min(1.0)
            } else {
                1.0
            };
            let x = g.from + (g.to - g.from) * (1.0 - (1.0 - t).powi(3));
            if let Some(p) = strips.get_mut(id) {
                p.x = x;
            }
            tasks.push(scroll_strip(id, x));
            t < 1.0
        });
        Some(iced::Task::batch(tasks))
    }

    /// Id of the `index`-th shelf's strip on the page on screen (`ctl
    /// strip`).
    pub(crate) fn page_strip_id(&self, index: usize) -> Option<String> {
        if self.drawer_open {
            return (self.np_tabs.tab == crate::np_tabs::NpTab::Related)
                .then(|| Self::related_strip_id(index));
        }
        match &self.route {
            Route::Home if self.home_feed_showing() => Some(Self::home_strip_id(index)),
            Route::Home => Some(Self::local_home_strip_id(index)),
            Route::Explore(target) => Some(Self::explore_strip_id(target, index)),
            Route::Artist(id) => Some(Self::artist_strip_id(&self.artist_channel_id(id)?, index)),
            _ => None,
        }
    }

    /// Local Home strips, top to bottom.
    pub(crate) fn local_home_strip_id(index: usize) -> String {
        format!("home-local-{index}")
    }

    /// A strip of Home-sized cards across the page.
    pub(crate) fn card_strip_of(&self, id: String, count: usize) -> Strip {
        Strip {
            id,
            count,
            item_w: HOME_CARD_W,
            gap: HOME_CARD_GAP,
            height: HOME_CARD_H + HOME_STRIP_GAP,
            view_w: self.content_width(),
        }
    }
}

/// A shelf title filling its row, at least as tall as the arrows, so
/// the page never shifts when they come or go.
pub(crate) fn strip_title<'a>(title: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    iced::widget::row![
        iced::widget::Space::new().height(Length::Fixed(STRIP_HEAD_H)),
        title.into(),
    ]
    .width(iced::Fill)
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

/// One round arrow, muted and inert at the end it points to.
fn strip_arrow(id: &str, next: bool, on: bool) -> Element<'static, Message> {
    let glyph = if next {
        "chevron-right"
    } else {
        "chevron-left"
    };
    let color = if on { tk().text } else { tk().text_muted };
    iced::widget::button(iced::widget::container(btn_icon(glyph, 16.0, color)).center(iced::Fill))
        .style(ghost_button)
        .on_press_maybe(on.then(|| Message::StripPage {
            id: id.to_string(),
            next,
        }))
        .padding(0)
        .width(Length::Fixed(STRIP_HEAD_H))
        .height(Length::Fixed(STRIP_HEAD_H))
        .into()
}

/// Drops its content's widget state (the scroll offset) when the key
/// changes: iced keeps state by position, so another page's strip at the
/// same spot would open already scrolled.
struct Keyed<'a> {
    key: String,
    content: Element<'a, Message>,
}

impl widget::Widget<Message, iced::Theme, iced::Renderer> for Keyed<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<String>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(self.key.clone())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        let key = tree.state.downcast_mut::<String>();
        if *key == self.key {
            tree.diff_children(&[self.content.as_widget()]);
        } else {
            key.clone_from(&self.key);
            tree.children = self.children();
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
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
        self.content.as_widget_mut().update(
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
        self.content.as_widget().mouse_interaction(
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
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
