//! yutu-ui widgets: split from lib.rs (no behavior change).

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use pointing_slider::pointing_slider;
#[allow(unused_imports)]
use row_button::row_button;
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use yutu_core::{
    forgotten_favorites, history_section, should_scrobble, weekly_mix, Album, Artist, HistoryEntry,
    HistorySection, LibraryStore, LyricsProvider, LyricsResult, Playlist, PlaylistHit,
    QueueSnapshot, SearchAll, SearchResults, TopKind, Track,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

/// Button label: one step bolder than body text (Medium), so labels
/// hold up at small sizes on pills and rows. Returns the `Text`
/// widget (not an element), so per-site chains like color, width,
/// and wrapping keep working after the call.
pub(crate) fn btn_text<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    size: impl Into<iced::Pixels>,
) -> iced::widget::Text<'a, iced::Theme, iced::Renderer> {
    use iced::widget::text;
    text(label).size(size).font(medium_font())
}

/// Pill button label: never breaks onto a second line. A translation
/// longer than the room moves the whole pill instead: rows of side by
/// side pills `.wrap()`, so the last pill drops to a second line.
pub(crate) fn pill_label<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
) -> iced::widget::Text<'a, iced::Theme, iced::Renderer> {
    btn_text(label, ICON_PILL_TEXT).wrapping(iced::widget::text::Wrapping::None)
}

type ButtonLook = fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style;

/// Text pill on a page: `PILL_H` tall, the same look as
/// [`icon_pill_button`] without the icon. Add `on_press` after it.
pub(crate) fn pill_button<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    style: ButtonLook,
) -> iced::widget::Button<'a, Message> {
    button_sized(pill_label(label), style, PILL_H)
}

/// Height of the buttons inside dialogs, Settings included.
pub(crate) const DIALOG_BUTTON_H: f32 = 33.0;

/// Button anywhere in a dialog, Settings included: `accent_button` for
/// the dialog's main action, `ghost_button` for the others.
pub(crate) fn dialog_button<'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    style: ButtonLook,
) -> iced::widget::Button<'a, Message> {
    dialog_button_with(pill_label(label), style)
}

/// [`dialog_button`] around any label (one with a spinner beside it).
pub(crate) fn dialog_button_with<'a>(
    label: impl Into<iced::Element<'a, Message>>,
    style: ButtonLook,
) -> iced::widget::Button<'a, Message> {
    button_sized(label, style, DIALOG_BUTTON_H)
}

/// Secondary [`dialog_button`] with a leading icon.
pub(crate) fn dialog_icon_button<'a>(
    icon: &str,
    label: String,
) -> iced::widget::Button<'a, Message> {
    dialog_button_with(
        iced::widget::row![btn_icon(icon, ICON_PILL_ICON, tk().text), pill_label(label)]
            .spacing(ICON_PILL_GAP)
            .align_y(iced::alignment::Vertical::Center),
        ghost_button,
    )
}

fn button_sized<'a>(
    label: impl Into<iced::Element<'a, Message>>,
    style: ButtonLook,
    height: f32,
) -> iced::widget::Button<'a, Message> {
    iced::widget::button(
        iced::widget::container(label)
            .height(iced::Fill)
            .align_y(iced::alignment::Vertical::Center),
    )
    .style(style)
    .padding([0.0, ICON_PILL_PAD_X])
    .height(iced::Length::Fixed(height))
}

/// The buttons that end a dialog: right-aligned, the main action last.
/// A row too narrow for them wraps, still on the right.
pub(crate) fn dialog_actions<'a>(
    buttons: Vec<iced::widget::Button<'a, Message>>,
) -> iced::Element<'a, Message> {
    // `Wrapping` aligns its lines to the widest one only, so the
    // container pins the block to the card's right edge.
    iced::widget::container(
        iced::widget::Row::with_children(buttons.into_iter().map(Into::into))
            .spacing(8)
            .wrap()
            .vertical_spacing(8)
            .align_x(iced::alignment::Horizontal::Right),
    )
    .align_right(iced::Fill)
    .into()
}

/// Small quiet action beside a heading (Show all, More).
pub(crate) fn heading_button<'a>(label: String, on_press: Message) -> iced::Element<'a, Message> {
    iced::widget::button(pill_label(label))
        .style(quiet_button)
        .on_press(on_press)
        .padding([6, 14])
        .into()
}

/// The X in a dialog's top-right corner.
pub(crate) fn dialog_close<'a>(on_press: Message) -> iced::Element<'a, Message> {
    iced::widget::button(btn_icon("x", 16.0, tk().text_muted))
        .style(icon_hover)
        .on_press(on_press)
        .padding(6)
        .into()
}

/// Context-menu rows: card padding, row padding, icon and gap around
/// a 14px label (`menu_item` and the inline menu rows).
pub(crate) const MENU_CHROME_W: f32 = 2.0 * 14.0 + 2.0 * 8.0 + 14.0 + 8.0;
/// Narrowest context menu (the width every English menu fits).
pub(crate) const MENU_MIN_W: f32 = 300.0;

/// Context-menu width for these row labels: 300px, or wider when a
/// label would not fit on one line (longer translations), measured
/// in the button font. `window_w` caps it so the menu stays on screen.
pub(crate) fn menu_width<S: AsRef<str>>(labels: &[S], window_w: Option<f32>) -> f32 {
    let widest = labels
        .iter()
        .map(|l| crate::fonts::button_text_width(l.as_ref(), 14.0))
        .fold(0.0_f32, f32::max);
    let w = MENU_MIN_W.max((widest + MENU_CHROME_W + 2.0).ceil());
    match window_w {
        Some(ww) => w.min((ww - 16.0).max(MENU_MIN_W.min(ww))),
        None => w,
    }
}

/// Context-menu header: 56px art beside the title (two lines at most,
/// then "…") and a muted subtitle. `menu_w` is the menu card's width.
pub(crate) fn menu_header<'a>(
    art: iced::Element<'a, Message>,
    title: &str,
    sub: String,
    menu_w: f32,
) -> iced::Element<'a, Message> {
    use iced::widget::{column, row, text};
    use iced::Length::Fill;
    // Card padding on both sides, the art and the gap beside it.
    let title_w = menu_w - 2.0 * 16.0 - 56.0 - 10.0;
    row![
        art,
        column![
            text(fit_lines(title, title_w, 16.0, 2)).size(16),
            text(sub).size(12).color(tk().text_muted),
        ]
        .spacing(2)
        .width(Fill),
    ]
    .spacing(10)
    .align_y(iced::alignment::Vertical::Center)
    .width(Fill)
    .into()
}

/// Underlined release link: accent text plus a 1px accent rule
/// pinned to the text width (Iced 0.14 text has no underline style,
/// so the rule draws it). Shrinks to the label, so it reads as a
/// link rather than a divider. No background in any state (unlike
/// `hover_row`): the accent text plus the rule is the whole
/// affordance. Points the cursor like every other press target
/// (see [`row_button`]).
pub(crate) fn link_row(label: String, size: f32, url: String) -> iced::Element<'static, Message> {
    use iced::widget::{column, rule};
    use iced::Length;
    let plain = |_: &iced::Theme, _: iced::widget::button::Status| iced::widget::button::Style {
        background: None,
        ..Default::default()
    };
    // The rule fills the shrink-wrapped column, so it lands exactly
    // under the label (link underline, not a full-width divider).
    column![
        row_button(btn_text(label, size).color(tk().accent))
            .style(plain)
            .on_press(Message::OpenUrl(url))
            .padding(2),
        rule::horizontal(1).style(|_: &iced::Theme| rule::Style {
            color: tk().accent,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        }),
    ]
    .spacing(1)
    .width(Length::Shrink)
    .into()
}

/// Heart with hollow/filled states: outline when inactive, solid when
/// active. The filled glyph is the verbatim Lucide heart with its
/// `fill="none"` flipped at runtime (Lucide ships no filled heart), so
/// no custom drawing and no new asset file. Both states use the
/// button-weight stroke (see [`btn_icon`]).
pub(crate) fn heart_icon(
    liked: bool,
    size: f32,
    color: iced::Color,
) -> iced::Element<'static, Message> {
    heart_icon_alpha(liked, size, color, 1.0)
}

/// [`heart_icon`] at `alpha` opacity (see [`btn_icon_alpha`]).
pub(crate) fn heart_icon_alpha(
    liked: bool,
    size: f32,
    color: iced::Color,
    alpha: f32,
) -> iced::Element<'static, Message> {
    use iced::widget::svg;
    let alpha = alpha.clamp(0.0, 1.0);
    if !liked {
        return btn_icon_alpha("heart", size, color, alpha);
    }
    if let Some(themed) = icon_override("heart-filled") {
        return svg(themed)
            .width(size)
            .height(size)
            .opacity(alpha)
            .style(move |_: &iced::Theme, _| svg::Style { color: Some(color) })
            .into();
    }
    pub(crate) const HEART: &str = include_str!("../assets/icons/heart.svg");
    // Parsed once: every liked row shares the handle.
    pub(crate) static FILLED_HEART: std::sync::LazyLock<svg::Handle> =
        std::sync::LazyLock::new(|| {
            let filled: Vec<u8> = HEART
                .replace("fill=\"none\"", "fill=\"currentColor\"")
                .replace("stroke-width=\"2\"", "stroke-width=\"2.5\"")
                .into_bytes();
            svg::Handle::from_memory(filled)
        });
    svg(FILLED_HEART.clone())
        .width(size)
        .height(size)
        .opacity(alpha)
        .style(move |_: &iced::Theme, _| svg::Style { color: Some(color) })
        .into()
}

/// Thumbs-down with hollow/filled states (same fill-flip as
/// [`heart_icon`]): outline when the track is not disliked, solid when
/// "don't recommend" is active.
pub(crate) fn thumbs_down_icon(
    disliked: bool,
    size: f32,
    color: iced::Color,
) -> iced::Element<'static, Message> {
    use iced::widget::svg;
    if !disliked {
        return btn_icon("thumbs-down", size, color);
    }
    pub(crate) const THUMBS_DOWN: &str = include_str!("../assets/icons/thumbs-down.svg");
    pub(crate) static FILLED_THUMBS_DOWN: std::sync::LazyLock<svg::Handle> =
        std::sync::LazyLock::new(|| {
            let filled: Vec<u8> = THUMBS_DOWN
                .replace("fill=\"none\"", "fill=\"currentColor\"")
                .replace("stroke-width=\"2\"", "stroke-width=\"2.5\"")
                .into_bytes();
            svg::Handle::from_memory(filled)
        });
    svg(FILLED_THUMBS_DOWN.clone())
        .width(size)
        .height(size)
        .style(move |_: &iced::Theme, _| svg::Style { color: Some(color) })
        .into()
}

/// Cloud with hollow/filled states (same fill-flip as [`heart_icon`]):
/// solid while a playlist is synced with YouTube Music (active),
/// outline otherwise.
#[cfg(feature = "innertube")]
pub(crate) fn cloud_icon(
    synced: bool,
    size: f32,
    color: iced::Color,
) -> iced::Element<'static, Message> {
    use iced::widget::svg;
    if !synced {
        return btn_icon("cloud", size, color);
    }
    pub(crate) const CLOUD: &str = include_str!("../assets/icons/cloud.svg");
    pub(crate) static FILLED_CLOUD: std::sync::LazyLock<svg::Handle> =
        std::sync::LazyLock::new(|| {
            let filled: Vec<u8> = CLOUD
                .replace("fill=\"none\"", "fill=\"currentColor\"")
                .replace("stroke-width=\"2\"", "stroke-width=\"2.5\"")
                .into_bytes();
            svg::Handle::from_memory(filled)
        });
    svg(FILLED_CLOUD.clone())
        .width(size)
        .height(size)
        .style(move |_: &iced::Theme, _| svg::Style { color: Some(color) })
        .into()
}

/// Saved-on-this-device mark: a filled disc with the arrow cut out
/// once everything is saved (active), the outline while songs are
/// still on their way.
pub(crate) fn saved_icon(
    saved: bool,
    size: f32,
    color: iced::Color,
) -> iced::Element<'static, Message> {
    use iced::widget::svg;
    if !saved {
        return btn_icon("circle-arrow-down", size, color);
    }
    const DISC: &str = concat!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">"#,
        r#"<path fill-rule="evenodd" d="M12 1a11 11 0 1 0 0 22 11 11 0 0 0 0-22z"#,
        r#"M11 7h2v6.2l2.3-2.3 1.4 1.4L12 17l-4.7-4.7 1.4-1.4L11 13.2z"/></svg>"#,
    );
    static FILLED: std::sync::LazyLock<svg::Handle> =
        std::sync::LazyLock::new(|| svg::Handle::from_memory(DISC.as_bytes()));
    svg(FILLED.clone())
        .width(size)
        .height(size)
        .style(move |_: &iced::Theme, _| svg::Style { color: Some(color) })
        .into()
}

/// Rounded text input (search bar pill, filter fields): dark fill, soft
/// border, comfortable radius. One style for every input in the app.
pub(crate) fn rounded_input(
    theme: &iced::Theme,
    status: iced::widget::text_input::Status,
) -> iced::widget::text_input::Style {
    // One field look app-wide (see `field_look`).
    pill_input(theme, status)
}

/// Round icon button, exactly `PILL_H` wide and tall (a true circle
/// with the 20px-radius button styles), icon centered.
pub(crate) fn round_button<'a>(
    icon: impl Into<iced::Element<'a, Message>>,
    style: impl Fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style + 'a,
    on_press: Message,
) -> iced::Element<'a, Message> {
    iced::widget::button(
        iced::widget::container(icon)
            .width(iced::Fill)
            .height(iced::Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center),
    )
    .style(style)
    .on_press(on_press)
    .padding(0)
    .width(iced::Length::Fixed(PILL_H))
    .height(iced::Length::Fixed(PILL_H))
    .into()
}

/// The "more" button of a page header (artist, album, playlist): a
/// vertical ellipsis in a `PILL_H` outlined circle, so it reads as one
/// more pill beside Shuffle / Start mix / Subscribe. Every header menu
/// uses it, so the pages never drift apart.
pub(crate) fn header_menu_button<'a>(on_press: Message) -> iced::Element<'a, Message> {
    round_button(
        btn_icon("ellipsis-vertical", 16.0, tk().text),
        ghost_button,
        on_press,
    )
}

/// Grey pill with a leading glyph (Shuffle, Start mix): same height and
/// look as `pill_button`.
/// Icon pill geometry (see [`icon_pill_button`]): horizontal padding,
/// icon edge, icon-to-label gap and label text size.
pub(crate) const ICON_PILL_PAD_X: f32 = 16.0;
pub(crate) const ICON_PILL_ICON: f32 = 14.0;
pub(crate) const ICON_PILL_GAP: f32 = 8.0;
pub(crate) const ICON_PILL_TEXT: f32 = 13.0;

/// Rendered width of an [`icon_pill_button`] with `label`: what row
/// budgets must reserve so neighbours never wrap. `text_line_width`
/// measures at 16px, scaled here to the pill's 13px label.
pub(crate) fn icon_pill_width(label: &str) -> f32 {
    2.0 * ICON_PILL_PAD_X
        + ICON_PILL_ICON
        + ICON_PILL_GAP
        + text_line_width(label) * ICON_PILL_TEXT / 16.0
}

pub(crate) fn icon_pill_button<'a>(
    icon: &str,
    label: String,
    on_press: Message,
) -> iced::Element<'a, Message> {
    icon_pill_button_with(btn_icon(icon, ICON_PILL_ICON, tk().text), label, on_press)
}

/// [`icon_pill_button`] with any glyph of `ICON_PILL_ICON` size (the
/// pending spinner swaps in for the icon, the width never changes).
pub(crate) fn icon_pill_button_with<'a>(
    glyph: iced::Element<'a, Message>,
    label: String,
    on_press: Message,
) -> iced::Element<'a, Message> {
    iced::widget::button(
        iced::widget::container(
            iced::widget::row![glyph, btn_text(label, ICON_PILL_TEXT)]
                .spacing(ICON_PILL_GAP)
                .align_y(iced::alignment::Vertical::Center),
        )
        .height(iced::Fill)
        .align_y(iced::alignment::Vertical::Center),
    )
    .style(ghost_button)
    .on_press(on_press)
    .padding([0.0, ICON_PILL_PAD_X])
    .height(iced::Length::Fixed(PILL_H))
    .into()
}

/// Icon-only button: transparent at rest, a round soft hover (the
/// square icon plus even padding makes it a circle).
pub(crate) fn icon_hover(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: hovered.then(|| or_fill(tk().controls.button_hover, tk().surface_hover).into()),
        text_color: tk().text,
        border: iced::Border::default().rounded(button_r()),
        ..Default::default()
    }
}

/// In-page search pill (playlist and history searches): `pill_input`
/// look, `PILL_H` tall, sized by the caller (compact at rest, grows
/// while focused). Shares one widget id: the two never share a page,
/// and the focus probe drives the grow animation through it. `lead`
/// replaces the left text padding (room for a keycap).
pub(crate) fn pill_search_input<'a>(
    placeholder: &str,
    value: &str,
    on_input: fn(String) -> Message,
    width: f32,
    lead: Option<f32>,
) -> iced::Element<'a, Message> {
    iced::widget::text_input(placeholder, value)
        .style(pill_input)
        .id(PL_SEARCH_INPUT_ID)
        .on_input(on_input)
        .size(13)
        .line_height(iced::widget::text::LineHeight::Absolute(iced::Pixels(
            PILL_H - 2.0 * PILL_INPUT_PAD_Y,
        )))
        .width(iced::Length::Fixed(width))
        .padding(iced::Padding {
            top: PILL_INPUT_PAD_Y,
            bottom: PILL_INPUT_PAD_Y,
            left: lead.unwrap_or(16.0),
            right: 16.0,
        })
        .into()
}

/// Pill input that reads as a quiet button at rest (same fill, border
/// and radius as `ghost_button`, light placeholder), so the playlist
/// search sits in the action row next to Shuffle and grows on focus.
pub(crate) fn pill_input(
    _: &iced::Theme,
    status: iced::widget::text_input::Status,
) -> iced::widget::text_input::Style {
    let active = matches!(
        status,
        iced::widget::text_input::Status::Hovered
            | iced::widget::text_input::Status::Focused { .. }
    );
    let (background, border) = field_look(active);
    iced::widget::text_input::Style {
        background,
        border,
        icon: tk().text_muted,
        placeholder: tk().placeholder,
        value: tk().text,
        selection: tk().accent,
    }
}

/// Selector face: input-like bordered button (dark fill, soft border)
/// so closed pickers never read as plain text. Hover lightens the
/// border for feedback.
pub(crate) fn select_face(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let active = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    let (background, border) = field_look(active);
    iced::widget::button::Style {
        background: Some(background),
        text_color: tk().text,
        border,
        ..Default::default()
    }
}

/// Shared cap for Settings inputs (text fields, pickers, sliders, the
/// cookie picker row): full width on narrow windows, aligned cap on wide
/// ones so no field stretches across the whole pane.
pub(crate) const SETTINGS_INPUT_W: f32 = 560.0;

/// Cap a Settings input at the shared width (pass-through element).
pub(crate) fn settings_input(content: iced::Element<'_, Message>) -> iced::Element<'_, Message> {
    iced::widget::container(content)
        .width(iced::Fill)
        .max_width(SETTINGS_INPUT_W)
        .into()
}

/// Centered fixed box for control glyphs: iced buttons hug content
/// (top-left placed, never centered), so uneven glyphs and badge text
/// read as off-center hover frames. Every box is the same size, so a
/// control row lines up instead of hugging each glyph.
pub(crate) fn ctrl_box(content: iced::Element<'_, Message>) -> iced::Element<'_, Message> {
    use iced::widget::container;
    container(content)
        .width(iced::Length::Fixed(18.0))
        .height(iced::Length::Fixed(18.0))
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center)
        .into()
}

/// Style of a button, as iced asks for it.
type ButtonStyle = fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style;

/// Glyph color and style of a player bar switch: on is a filled accent
/// button, or only an accent glyph on a bar of bare symbols (`plain`).
pub(crate) fn bar_toggle(on: bool, plain: bool) -> (iced::Color, ButtonStyle) {
    match (on, plain) {
        (true, false) => (tk().on_accent, accent_button),
        (true, true) => (tk().accent, icon_hover),
        (false, _) => (tk().text_muted, icon_hover),
    }
}

/// Repeat transport button: icon only, never a text badge. Repeat Off
/// renders the muted glyph on the round `icon_hover`; All renders
/// the white repeat glyph on the red CTA (active); One renders the
/// white `repeat-1` glyph (the 1 lives inside the icon) on the red CTA.
/// Keeping every transport button the same 18px content width keeps
/// Play truly centered (a badge box widened the row and pushed Play
/// left of center).
pub(crate) fn repeat_button<'a>(
    repeat_icon: &'a str,
    active: bool,
    plain: bool,
    pad: impl Into<iced::Padding>,
) -> iced::Element<'a, Message> {
    use iced::widget::button;
    let (color, style) = bar_toggle(active, plain);
    button(ctrl_box(btn_icon(repeat_icon, 14.0, color)))
        .style(style)
        .on_press(Message::CycleRepeat)
        .padding(pad)
        .into()
}

/// Flow preset names into rows that fit `body_w` (like flex-wrap):
/// greedy fill per row, so a short preset joins the first row even when
/// the full strip cannot. Every row holds at least one segment, and an
/// empty input yields no rows. The page scrolls vertically only, so a
/// strip must never clip.
pub(crate) fn eq_flow_rows(names: &[String], body_w: f32) -> Vec<Vec<String>> {
    let inner = (body_w - 2.0 * SEG_GROUP_PAD).max(0.0);
    let mut rows: Vec<Vec<String>> = vec![Vec::new()];
    let mut used = 0.0;
    for n in names {
        let w = crate::fonts::button_text_width(n, ICON_PILL_TEXT).ceil() + 2.0 * SEG_PAD[1];
        let cur_empty = rows.last().is_none_or(|r| r.is_empty());
        if !cur_empty && used + w > inner {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += w + SEG_GAP;
        rows.last_mut().expect("at least one row").push(n.clone());
    }
    rows.into_iter().filter(|r| !r.is_empty()).collect()
}

/// Knob outline width: 1px only when the theme's knob needs an edge
/// to stand out from the panel (light themes), 0 otherwise.
pub(crate) fn knob_edge_width() -> f32 {
    if tk().handle_edge.a > 0.0 {
        1.0
    } else {
        0.0
    }
}

/// Slider in theme red: red filled rail, pale track, white round handle.
pub(crate) fn themed_slider(
    _: &iced::Theme,
    _: iced::widget::slider::Status,
) -> iced::widget::slider::Style {
    iced::widget::slider::Style {
        rail: iced::widget::slider::Rail {
            backgrounds: (
                iced::Background::Color(tk().accent),
                iced::Background::Color(tk().outline),
            ),
            width: 4.0,
            border: iced::Border::default().rounded(2),
        },
        handle: iced::widget::slider::Handle {
            shape: iced::widget::slider::HandleShape::Circle { radius: 8.0 },
            background: iced::Background::Color(tk().handle),
            border_width: knob_edge_width(),
            border_color: tk().handle_edge,
        },
    }
}

/// EQ bypass toggle in theme red: red track when on, dark track when
/// off, white knob either way (glyphs on red are always white).
pub(crate) fn red_toggle(
    _: &iced::Theme,
    status: iced::widget::toggler::Status,
) -> iced::widget::toggler::Style {
    use iced::widget::toggler::Status;
    let on = match status {
        Status::Active { is_toggled }
        | Status::Hovered { is_toggled }
        | Status::Disabled { is_toggled } => is_toggled,
    };
    // A knob in the accent's own color (a white accent) would vanish on
    // it: it takes the accent's glyph color.
    let t = tk();
    let near = |a: f32, b: f32| (a - b).abs() < 0.1;
    let lost = near(t.handle.r, t.accent.r)
        && near(t.handle.g, t.accent.g)
        && near(t.handle.b, t.accent.b);
    let knob = if on && lost { t.on_accent } else { t.handle };
    iced::widget::toggler::Style {
        background: iced::Background::Color(if on { tk().accent } else { tk().outline }),
        background_border_width: 0.0,
        background_border_color: iced::Color::TRANSPARENT,
        foreground: iced::Background::Color(knob),
        foreground_border_width: knob_edge_width(),
        foreground_border_color: tk().handle_edge,
        text_color: None,
        border_radius: None,
        padding_ratio: 0.1,
    }
}

/// Import/update progress bar in theme red: red fill on a dark track.
/// Shared by the import banner and the self-update modal (ungated: a
/// pure style with no backend behind it).
pub(crate) fn import_bar(_: &iced::Theme) -> iced::widget::progress_bar::Style {
    iced::widget::progress_bar::Style {
        background: iced::Background::Color(tk().outline),
        bar: iced::Background::Color(tk().accent),
        border: iced::Border::default().rounded(4),
    }
}

/// Row action button: transparent at rest, soft card hover with rounded
/// corners (every clickable row/item gets hover feedback).
/// Browser arrows: always transparent, softly rounded; the icon (not a
/// background) carries the enabled state.
pub(crate) fn nav_arrow(
    _: &iced::Theme,
    _: iced::widget::button::Status,
) -> iced::widget::button::Style {
    iced::widget::button::Style {
        background: None,
        text_color: tk().text,
        border: iced::Border::default().rounded(button_r()),
        ..Default::default()
    }
}

pub(crate) fn hover_row(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: hovered.then(|| or_fill(tk().controls.row_hover, tk().surface_hover).into()),
        text_color: tk().text,
        border: iced::Border::default().rounded(card_r(8.0)),
        ..Default::default()
    }
}

/// Quiet text button for an action beside a heading: muted label, a
/// surface only under the pointer.
pub(crate) fn quiet_button(
    theme: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        text_color: if hovered { tk().text } else { tk().text_muted },
        border: iced::Border::default().rounded(pill_r()),
        ..hover_row(theme, status)
    }
}

/// Secondary button: visible dark fill + border at rest, so standalone
/// text actions never read as plain text. The red `accent_button` stays
/// the CTA; menus and rows keep `hover_row` (hover feedback only).
pub(crate) fn ghost_button(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: Some(iced::Background::Color(if hovered {
            tk().field_hover
        } else {
            tk().field
        })),
        text_color: tk().text,
        border: iced::Border {
            color: if hovered {
                tk().outline_strong
            } else {
                tk().outline
            },
            width: 1.0,
            radius: pill_r().into(),
        },
        ..Default::default()
    }
}

/// Subscribe button before subscribing (YouTube Music look): accent
/// outline and label on the quiet pill fill; once subscribed the
/// button turns into a plain [`ghost_button`].
pub(crate) fn subscribe_button(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: Some(iced::Background::Color(if hovered {
            tk().field_hover
        } else {
            tk().field
        })),
        text_color: if hovered {
            tk().accent_hover
        } else {
            tk().accent
        },
        border: iced::Border {
            color: if hovered {
                tk().accent_hover
            } else {
                tk().accent
            },
            width: 1.0,
            radius: pill_r().into(),
        },
        ..Default::default()
    }
}

/// Padding of one segment, the group's around them and the gap between.
pub(crate) const SEG_PAD: [f32; 2] = [6.0, 10.0];
pub(crate) const SEG_GROUP_PAD: f32 = 4.0;
pub(crate) const SEG_GAP: f32 = 2.0;

/// Corners of a segment: fully round inside the pill-shaped group, and
/// nested in it when a theme squares its buttons off.
pub(crate) fn seg_r() -> f32 {
    (pill_r() - SEG_GROUP_PAD).max(pill_r().min(4.0))
}

/// One choice of a segmented picker. Every picker uses it with a
/// [`pill_label`], inside a [`segment_group`].
pub(crate) fn segment<'a>(
    label: impl Into<iced::Element<'a, Message>>,
    active: bool,
) -> iced::widget::Button<'a, Message> {
    iced::widget::button(label)
        .style(seg_button(active))
        .padding(SEG_PAD)
}

/// The box around the [`segment`]s of a picker (`SEG_GAP` apart).
pub(crate) fn segment_group<'a>(
    segments: impl Into<iced::Element<'a, Message>>,
) -> iced::widget::Container<'a, Message> {
    iced::widget::container(segments)
        .style(seg_group)
        .padding(SEG_GROUP_PAD)
}

/// Segmented group box: one bordered shell holding the EQ preset
/// segments, so the presets read as a single picker.
pub(crate) fn seg_group(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().inset)),
        border: iced::Border {
            color: tk().outline,
            width: 1.0,
            radius: pill_r().into(),
        },
        ..Default::default()
    }
}

/// One segment of a picker: inverted when active like [`search_chip`],
/// transparent otherwise (hover lifts inactive segments).
pub(crate) fn seg_button(
    active: bool,
) -> impl Fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    move |_: &iced::Theme, status: iced::widget::button::Status| {
        let hovered = matches!(
            status,
            iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
        );
        iced::widget::button::Style {
            background: if active {
                Some(iced::Background::Color(tk().text))
            } else if hovered {
                Some(iced::Background::Color(tk().surface_hover))
            } else {
                None
            },
            text_color: if active { tk().window } else { tk().text },
            border: iced::Border::default().rounded(seg_r()),
            ..Default::default()
        }
    }
}

/// Text tab (dialog mode switch): no fill, white when active, muted
/// otherwise (hover brightens); the underline bar marks the active one.
pub(crate) fn tab_button(
    active: bool,
) -> impl Fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    move |_: &iced::Theme, status: iced::widget::button::Status| {
        let hovered = matches!(
            status,
            iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
        );
        iced::widget::button::Style {
            background: None,
            text_color: if active || hovered {
                tk().text
            } else {
                tk().text_muted
            },
            ..Default::default()
        }
    }
}

/// Underline under a text tab: accent when active, invisible otherwise.
pub(crate) fn tab_underline(
    active: bool,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |_| iced::widget::container::Style {
        background: active.then_some(iced::Background::Color(tk().accent)),
        border: iced::Border::default().rounded(1),
        ..Default::default()
    }
}

/// Latched-selected row (a row whose submenu or pick is open).
pub(crate) fn selected_row(
    _: &iced::Theme,
    _: iced::widget::button::Status,
) -> iced::widget::button::Style {
    iced::widget::button::Style {
        background: Some(iced::Background::Color(tk().surface_hover)),
        text_color: tk().text,
        border: iced::Border::default().rounded(card_r(8.0)),
        ..Default::default()
    }
}

/// Card-as-button (playlist / mix tiles).
pub(crate) fn card_button(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let bg = match status {
        iced::widget::button::Status::Hovered => {
            or_fill(tk().controls.card_hover, tk().surface_hover)
        }
        _ => or_fill(tk().controls.card, tk().surface),
    };
    iced::widget::button::Style {
        background: Some(iced::Background::Color(bg)),
        text_color: tk().text,
        border: iced::Border::default().rounded(card_r(8.0)),
        ..Default::default()
    }
}

/// [`card_button`] with see-through fills, for cards over the Now
/// Playing backdrop (the cover's glow shows through).
pub(crate) fn glass_card_button(
    theme: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let mut style = card_button(theme, status);
    if let Some(iced::Background::Color(c)) = style.background {
        style.background = Some(iced::Background::Color(c.scale_alpha(GLASS_ALPHA)));
    }
    style
}

/// Alpha of the see-through fills over the Now Playing backdrop.
pub(crate) const GLASS_ALPHA: f32 = 0.55;

/// [`row_bg`] with a see-through hover fill (Now Playing tabs).
pub(crate) fn glass_row_bg(
    hovered: bool,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |t: &iced::Theme| {
        let mut style = row_bg(hovered)(t);
        if let Some(iced::Background::Color(c)) = style.background {
            style.background = Some(iced::Background::Color(c.scale_alpha(GLASS_ALPHA)));
        }
        style
    }
}

/// Drop-target gap: the open room a live drag will land in (YouTube-style
/// reorder). Tinted card with a faint accent edge so the target reads even
/// when the floating ghost is elsewhere; full row height so siblings shift
/// by exactly one row to make room.
pub(crate) fn drop_gap(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().text.scale_alpha(0.05))),
        border: iced::Border {
            color: tk().accent.scale_alpha(0.35),
            width: 1.0,
            radius: card_r(8.0).into(),
        },
        ..Default::default()
    }
}

/// Open room at the drop target while live-dragging: the gap (not a bar)
/// marks the landing spot while the floating ghost carries the song.
pub(crate) fn drag_gap_box(h: f32) -> iced::Element<'static, Message> {
    use iced::Fill;
    iced::widget::container(
        iced::widget::Space::new()
            .height(iced::Length::Fixed(h.max(0.0)))
            .width(Fill),
    )
    .style(drop_gap)
    .width(Fill)
    .into()
}

/// Hairline divider between queue rows (visible on dark and hover).
pub(crate) fn hairline(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().surface_active)),
        ..Default::default()
    }
}

/// Row divider, [`DIVIDER_PX`] tall (1px line plus 2px either side).
pub(crate) fn hairline_rule() -> iced::Element<'static, Message> {
    iced::widget::container(
        iced::widget::container(
            iced::widget::Space::new()
                .height(iced::Length::Fixed(1.0))
                .width(iced::Length::Fill),
        )
        .style(hairline),
    )
    // Total layout 1 plus 2 top plus 2 bottom (5px); only the inner
    // 1px paints, the rest is transparent breathing room.
    .padding(iced::Padding {
        top: 2.0,
        bottom: 2.0,
        left: 0.0,
        right: 0.0,
    })
    .into()
}

/// Interleave hairline dividers between rows (never trailing).
pub(crate) fn with_dividers<'a>(
    rows: Vec<iced::Element<'a, Message>>,
) -> Vec<iced::Element<'a, Message>> {
    let mut out = Vec::with_capacity(rows.len() * 2);
    let mut first = true;
    for row in rows {
        if !first {
            out.push(hairline_rule());
        }
        first = false;
        out.push(row);
    }
    out
}
/// Row click target: transparent in every state (the row container owns
/// the hover highlight, so fast moves never leave a title-only pill).
pub(crate) fn row_click(
    _: &iced::Theme,
    _: iced::widget::button::Status,
) -> iced::widget::button::Style {
    iced::widget::button::Style {
        background: None,
        text_color: tk().text,
        border: iced::Border::default().rounded(card_r(8.0)),
        ..Default::default()
    }
}
/// The pieces of `line` around the first `name` inside it, cut to
/// `budget` chars like [`truncate_title`]: `(before, name, after)`.
/// `None` when the name is empty, absent or starts past the budget.
pub(crate) fn split_link(
    line: &str,
    name: &str,
    budget: usize,
) -> Option<(String, String, String)> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let at = line.find(name)?;
    let (before, after) = (&line[..at], &line[at + name.len()..]);
    let left = budget
        .checked_sub(before.chars().count())
        .filter(|n| *n > 0)?;
    let name_n = name.chars().count();
    let after = match name_n.cmp(&left) {
        std::cmp::Ordering::Less => truncate_title(after, left - name_n),
        std::cmp::Ordering::Equal if !after.is_empty() => "…".to_string(),
        _ => String::new(),
    };
    Some((before.to_string(), truncate_title(name, left), after))
}

/// Muted line with a name inside it as a link (artist on song rows,
/// cards, album lines): one rich-text paragraph, so the link is
/// underlined on hover, shows the pointer, and its press never
/// reaches the row or card around it (that still plays or opens on
/// the rest of its area). `budget` cuts the whole line like
/// [`truncate_title`]; without the name in reach, a plain line.
pub(crate) fn linked_line<'a>(
    line: &str,
    name: &str,
    link: Message,
    budget: usize,
) -> crate::select_text::RichLine<'a> {
    use iced::widget::span;
    let muted = tk().text_muted;
    let spans: Vec<iced::widget::text::Span<'a, Message>> = match split_link(line, name, budget) {
        Some((before, name, after)) => vec![
            span(before).color(muted),
            span(name).color(muted).link(link),
            span(after).color(muted),
        ],
        None => vec![span(truncate_title(line, budget)).color(muted)],
    };
    crate::select_text::RichLine::new(spans).on_link_click(|m| m)
}

/// [`linked_line`] for an artist: the link opens the artist page.
pub(crate) fn artist_line<'a>(
    line: &str,
    artist: &str,
    budget: usize,
) -> crate::select_text::RichLine<'a> {
    linked_line(
        line,
        artist,
        Message::OpenArtist(artist.trim().to_string()),
        budget,
    )
}
/// Card subtitle (11px, button weight, one line): `artist`, when
/// the line holds it, opens the artist page ([`artist_line`]).
pub(crate) fn card_sub<'a>(sub: &str, artist: Option<&str>) -> iced::Element<'a, Message> {
    artist_line(sub, artist.unwrap_or_default(), CARD_SUB_CHARS)
        .size(11)
        .font(medium_font())
        .width(iced::Fill)
        .wrapping(iced::widget::text::Wrapping::None)
        .into()
}
/// Full-row hover background: transparent at rest, soft card highlight when
/// the cursor is anywhere over the row (the row container owns this; the
/// inner buttons keep their own `hover_row` press targets).
pub(crate) fn row_bg(hovered: bool) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |_: &iced::Theme| iced::widget::container::Style {
        background: Some(iced::Background::Color(if hovered {
            or_fill(tk().controls.row_hover, tk().surface_hover)
        } else {
            iced::Color::TRANSPARENT
        })),
        border: iced::Border::default().rounded(card_r(8.0)),
        ..Default::default()
    }
}
/// One context-menu row: icon + label, full-width hover press target.
pub(crate) fn menu_item(
    icon_name: &'static str,
    label: impl Into<String>,
    msg: Message,
) -> iced::Element<'static, Message> {
    menu_row(btn_icon(icon_name, 14.0, tk().text), label, msg)
}

/// Context-menu row with a custom icon (heart, thumbs-down): fixed
/// `MENU_ROW_H` tall so every menu keeps one row height.
pub(crate) fn menu_row<'a>(
    icon: impl Into<iced::Element<'a, Message>>,
    label: impl Into<String>,
    msg: Message,
) -> iced::Element<'a, Message> {
    use iced::widget::row;
    use iced::Fill;
    row_button(
        row![icon.into(), btn_text(label.into(), 14)]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .width(Fill)
            .height(Fill),
    )
    .style(hover_row)
    .on_press(msg)
    .padding(8)
    .width(Fill)
    .height(iced::Length::Fixed(MENU_ROW_H))
    .into()
}

/// Thin line between context-menu groups, `MENU_DIVIDER_H` tall.
pub(crate) fn menu_divider() -> iced::Element<'static, Message> {
    let air = (MENU_DIVIDER_H - 1.0) / 2.0;
    iced::widget::container(
        iced::widget::container(
            iced::widget::Space::new()
                .height(iced::Length::Fixed(1.0))
                .width(iced::Length::Fill),
        )
        .style(hairline),
    )
    .padding(iced::Padding {
        top: air,
        bottom: air,
        left: 8.0,
        right: 8.0,
    })
    .width(iced::Length::Fill)
    .into()
}

/// Context-menu body: the groups in order, a divider between each
/// pair, empty groups skipped (never two dividers in a row).
pub(crate) fn menu_groups<'a>(
    groups: Vec<Vec<iced::Element<'a, Message>>>,
) -> iced::Element<'a, Message> {
    let mut rows: Vec<iced::Element<'a, Message>> = Vec::new();
    for group in groups.into_iter().filter(|g| !g.is_empty()) {
        if !rows.is_empty() {
            rows.push(menu_divider());
        }
        rows.extend(group);
    }
    iced::widget::Column::with_children(rows)
        .spacing(0)
        .width(iced::Length::Fill)
        .into()
}

/// Dim backdrop over art for the hover play overlay: darkens the
/// image so the white play icon reads on top.
pub(crate) fn art_dim(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(iced::Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.45,
        })),
        ..Default::default()
    }
}

/// Round dim disc behind the Now Playing cover's play / pause glyph,
/// faded with it (`alpha` 0..1), like [`art_dim`] over art.
pub(crate) fn art_glyph_disc(
    alpha: f32,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |_| iced::widget::container::Style {
        background: Some(iced::Background::Color(iced::Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.45 * alpha,
        })),
        border: iced::Border::default().rounded(32.0),
        ..Default::default()
    }
}

/// Row art size (matches `thumb`) + hidden action width (icon 15 +
/// padding 6 each side): spacers keep rows steady when actions hide.
pub(crate) const ROW_ART: f32 = 40.0;

/// A floating card (context menu, dropdown, dialog) that eats its own
/// clicks: blank card areas (padding, labels, gaps) have no widget to
/// claim a press, so without this it falls through to the dismiss
/// scrim underneath and closes the card. Buttons inside still win
/// (they capture first).
pub(crate) fn click_shield<'a>(
    card: impl Into<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    iced::widget::mouse_area(iced::widget::container(card).id(crate::select_text::COVER))
        .on_press(Message::NoOp)
        .on_right_press(Message::NoOp)
        .into()
}
pub(crate) const ROW_ACTION_W: f32 = 27.0;
