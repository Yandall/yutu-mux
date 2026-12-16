//! yutu-ui pending: feedback for slow actions (start a mix, play a
//! playlist or album whose songs are still being fetched).
//!
//! Rules:
//! - One action at a time: a new one replaces the old.
//! - Nothing shows for the first `PENDING_SHOW_DELAY_MS`, so fast and
//!   cached actions never flash a spinner.
//! - Once shown, the spinner stays at least `PENDING_MIN_SHOWN_MS`, so
//!   it never blinks.
//! - A failure turns the spinner into a cross for `PENDING_FAIL_MS`.
//! - The spinner shows where the action was started (row art, card
//!   art, the pill or button) and, when music is about to change, in
//!   the play button. A loading mix fills the queue's Autoplay list
//!   with placeholder rows.
//! - Visibility moves only on `Animate` ticks (`tick_pending`), so
//!   views read flags and never the clock.

use super::*;

/// Delay before any pending feedback shows.
pub(crate) const PENDING_SHOW_DELAY_MS: u64 = 200;
/// Shortest time a shown spinner stays up.
pub(crate) const PENDING_MIN_SHOWN_MS: u64 = 400;
/// How long a failed action shows its cross.
pub(crate) const PENDING_FAIL_MS: u64 = 1200;
/// Placeholder rows shown in Autoplay while a mix loads.
pub(crate) const MIX_SKELETON_ROWS: usize = 4;

/// What is pending: the target id means a seed track id (`Mix`), a
/// playlist id (`Playlist*`) or an album route (`Album`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingKind {
    Mix,
    Playlist,
    PlaylistShuffled,
    Album,
}

#[derive(Debug, Clone)]
pub(crate) struct PendingAction {
    pub(crate) kind: PendingKind,
    pub(crate) target: String,
    /// The action starts a new song once it lands (play button spins).
    pub(crate) plays: bool,
    pub(crate) since: std::time::Instant,
    /// When the feedback became visible (after the show delay).
    pub(crate) shown_at: Option<std::time::Instant>,
    /// When it ended, and whether it worked.
    pub(crate) outcome: Option<(std::time::Instant, bool)>,
}

/// How a surface shows a pending action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingLook {
    Spin,
    Failed,
}

impl AppState {
    /// Start feedback for a slow action (replaces any earlier one).
    pub(crate) fn begin_pending(&mut self, kind: PendingKind, target: &str, plays: bool) {
        self.pending = Some(PendingAction {
            kind,
            target: target.to_string(),
            plays,
            since: std::time::Instant::now(),
            shown_at: None,
            outcome: None,
        });
    }

    /// End the pending action `kind`/`target`, if it is the live one.
    /// Never shown: a success just drops it, a failure still flashes.
    /// Shown: it stays up until its minimum time has passed.
    pub(crate) fn finish_pending(&mut self, kind: PendingKind, target: &str, ok: bool) {
        let now = std::time::Instant::now();
        let Some(p) = self.pending.as_mut() else {
            return;
        };
        if p.kind != kind || p.target != target || p.outcome.is_some() {
            return;
        }
        if ok && p.shown_at.is_none() {
            self.pending = None;
            return;
        }
        p.shown_at.get_or_insert(now);
        p.outcome = Some((now, ok));
    }

    /// Drop an unfinished pending action of one of `kinds` (its result
    /// will never be used: the queue was replaced meanwhile).
    pub(crate) fn cancel_pending(&mut self, kinds: &[PendingKind]) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.outcome.is_none() && kinds.contains(&p.kind))
        {
            self.pending = None;
        }
    }

    /// Show after the delay, expire after the minimum time or the
    /// failure flash. Run on every `Animate` tick.
    pub(crate) fn tick_pending(&mut self, now: std::time::Instant) {
        use std::time::Duration;
        let Some(p) = self.pending.as_mut() else {
            return;
        };
        if p.shown_at.is_none()
            && now.duration_since(p.since) >= Duration::from_millis(PENDING_SHOW_DELAY_MS)
        {
            p.shown_at = Some(now);
        }
        let expired = match (p.outcome, p.shown_at) {
            (Some((_, true)), Some(shown)) => {
                now.duration_since(shown) >= Duration::from_millis(PENDING_MIN_SHOWN_MS)
            }
            (Some((at, false)), _) => {
                now.duration_since(at) >= Duration::from_millis(PENDING_FAIL_MS)
            }
            _ => false,
        };
        if expired {
            self.pending = None;
        }
    }

    /// How the action `kind`/`target` shows right now, if at all.
    pub(crate) fn pending_look(&self, kind: PendingKind, target: &str) -> Option<PendingLook> {
        let p = self.pending.as_ref()?;
        p.shown_at?;
        if p.kind != kind || p.target != target {
            return None;
        }
        Some(match p.outcome {
            Some((_, false)) => PendingLook::Failed,
            _ => PendingLook::Spin,
        })
    }

    /// How a button sending `msg` shows a pending action it started.
    /// Play buttons for a song also spin while that song loads.
    pub(crate) fn pending_look_for(&self, msg: &Message) -> Option<PendingLook> {
        match msg {
            Message::StartRadio(seed) => self.pending_look(PendingKind::Mix, seed),
            Message::PlaySearchPlaylist(id) => self.pending_look(PendingKind::Playlist, id),
            Message::PlaySearchPlaylistShuffled(id) => {
                self.pending_look(PendingKind::PlaylistShuffled, id)
            }
            Message::PlayNow(id) => {
                (self.loading_track.as_deref() == Some(id.as_str())).then_some(PendingLook::Spin)
            }
            _ => None,
        }
    }

    /// A playlist pending (plain or shuffled) for `id`.
    pub(crate) fn pending_playlist_look(&self, id: &str) -> Option<PendingLook> {
        self.pending_look(PendingKind::Playlist, id)
            .or_else(|| self.pending_look(PendingKind::PlaylistShuffled, id))
    }

    /// A shown pending action that will start a new song: the play
    /// button spins for it.
    pub(crate) fn pending_plays(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| {
            p.plays && p.shown_at.is_some() && !matches!(p.outcome, Some((_, false)))
        })
    }

    /// The pending spinner is visible (it needs the spin frame).
    pub(crate) fn pending_spinning(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.shown_at.is_some() && !matches!(p.outcome, Some((_, false))))
    }

    /// A mix is loading: Autoplay shows placeholder rows.
    pub(crate) fn mix_loading(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| {
            p.kind == PendingKind::Mix && p.shown_at.is_some() && p.outcome.is_none()
        })
    }

    /// The glyph for a pending look: the turning loader or a cross.
    pub(crate) fn pending_glyph(
        &self,
        look: PendingLook,
        size: f32,
        color: iced::Color,
    ) -> iced::Element<'static, Message> {
        match look {
            PendingLook::Spin => Self::spinner_frame(self.spin_frame, size, color),
            PendingLook::Failed => btn_icon("x", size, color),
        }
    }

    /// Square art with the pending overlay on top (dimmed, glyph
    /// centered), or the art as is.
    pub(crate) fn pending_art<'a>(
        &self,
        art: iced::Element<'a, Message>,
        look: Option<PendingLook>,
        size: f32,
        glyph: f32,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{container, stack};
        let Some(look) = look else {
            return art;
        };
        let radius = tk().shape.art;
        stack![
            art,
            container(self.pending_glyph(look, glyph, ART_FG))
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center)
                // Thicker than the hover `art_dim`: the glyph under
                // it (cover or note placeholder) must not compete.
                .style(move |_: &iced::Theme| iced::widget::container::Style {
                    background: Some(iced::Background::Color(PENDING_VEIL)),
                    border: iced::Border {
                        radius: radius.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .width(iced::Length::Fixed(size))
                .height(iced::Length::Fixed(size)),
        ]
        .into()
    }

    /// Placeholder rows for a loading mix: art square plus two text
    /// bars, pulsing gently on the spin frame.
    pub(crate) fn mix_skeleton_rows(&self) -> Vec<iced::Element<'static, Message>> {
        use iced::widget::{column, container, row, Space};
        use iced::Fill;
        let phase = (self.spin_frame as f32) * 0.15;
        let radius = tk().shape.art;
        let bar = move |w: iced::Length, h: f32, i: usize| -> iced::Element<'static, Message> {
            // Each row trails the one above, so the pulse ripples down.
            let a = 0.55 + 0.25 * (phase - i as f32 * 0.6).sin();
            let base = tk().surface_hover;
            container(Space::new().width(w).height(iced::Length::Fixed(h)))
                .style(move |_: &iced::Theme| iced::widget::container::Style {
                    background: Some(iced::Background::Color(iced::Color { a, ..base })),
                    border: iced::Border {
                        radius: radius.min(h / 2.0).into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .into()
        };
        (0..MIX_SKELETON_ROWS)
            .map(|i| {
                container(
                    row![
                        bar(iced::Length::Fixed(ROW_ART), ROW_ART, i),
                        column![
                            bar(iced::Length::FillPortion(3), 10.0, i),
                            row![
                                bar(iced::Length::FillPortion(2), 8.0, i),
                                Space::new().width(iced::Length::FillPortion(1)),
                            ],
                        ]
                        .spacing(6)
                        .width(Fill),
                    ]
                    .spacing(9)
                    .align_y(iced::alignment::Vertical::Center)
                    .padding(8),
                )
                .width(Fill)
                .height(iced::Length::Fixed(TRACK_ROW_H))
                .align_y(iced::alignment::Vertical::Center)
                .into()
            })
            .collect()
    }
}
