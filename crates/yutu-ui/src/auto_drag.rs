//! Dragging autoplay songs (queue panel and Now Playing's Up next).
//!
//! Rules:
//! - An autoplay row arms the shared queue drag (`DragState::auto`):
//!   `GlobalPress` from the hovered row, live past click slop, ghost,
//!   edge auto-scroll and Esc behave exactly like a queue drag.
//! - One row builder for both lists (`drag_list_rows`): autoplay
//!   slots (`Message::AutoDragSlot`) reorder the autoplay list; queue
//!   slots (`Message::DragSlot`) drop the song into the queue at that
//!   spot (it leaves autoplay, nothing plays). The last slot hovered
//!   wins. A queue song (not the one playing, switch on) drops into
//!   autoplay the same way through the autoplay slots.
//! - A clean press and release on the same row plays it, like a click
//!   (`Message::PlayAutoplay`). Presses on the row's own buttons
//!   (`hover_auto_actions`) never arm. Snapshot-guarded: an autoplay
//!   list that changed mid-press never moves anything.

use super::*;

impl AppState {
    /// Autoplay drag released: reorder, drop into the queue, or play.
    pub(crate) fn auto_drag_end(
        &mut self,
        drag: DragState,
        snap: Option<PressSnap>,
    ) -> iced::Task<Message> {
        let snap_ok = snap.as_ref().is_some_and(|s| {
            s.from == drag.from
                && self.autoplay.len() == s.len
                && self.autoplay.get(s.from).is_some_and(|t| t.id == s.id)
        });
        if !snap_ok {
            return iced::Task::none();
        }
        if drag.live {
            if let Some(to) = drag
                .auto_slot
                .and_then(|k| slot_commit(self.autoplay.len(), drag.from, k))
            {
                let t = self.autoplay.remove(drag.from);
                self.autoplay.insert(to, t);
                self.status = self.language.queue_reordered();
                self.just_reordered_at = Some(std::time::Instant::now());
                return iced::Task::none();
            }
            if let Some(k) = drag.slot.filter(|&k| k <= self.queue.len()) {
                let t = self.autoplay.remove(drag.from);
                self.queue.push(t);
                let last = self.queue.len() - 1;
                if k < last {
                    self.queue.move_to(last, k);
                }
                self.status = self.language.queue_reordered();
                self.just_reordered_at = Some(std::time::Instant::now());
                self.publish_mpris();
                return iced::Task::none();
            }
            return iced::Task::none();
        }
        let modal = self.context_menu.is_some()
            || self.pl_menu.is_some()
            || self.coll_menu.is_some()
            || self.sort_menu.is_some()
            || self.show_suggest;
        let click = !modal
            && snap
                .as_ref()
                .is_some_and(|s| release_is_click_at(s.pos, self.cursor))
            && self.hovered_auto == Some(drag.from);
        if click {
            return self.dispatch(Message::PlayAutoplay(drag.from));
        }
        iced::Task::none()
    }

    /// Live drag's autoplay slot: an autoplay song's own spot filtered
    /// out; a queue song can land at any slot.
    pub(crate) fn effective_auto_slot(&self) -> Option<usize> {
        let d = self.drag.filter(|d| d.live)?;
        if !d.auto {
            return d.auto_slot.filter(|&k| k <= self.autoplay.len());
        }
        d.auto_slot
            .filter(|&k| slot_commit(self.autoplay.len(), d.from, k).is_some())
    }

    /// A row split into two invisible hover halves for an autoplay
    /// drag: the top half sends `top`, the bottom half `bottom`. Rows
    /// keep their height (nothing sits between them), so nothing shifts
    /// while the song is held except the gap where it would land.
    fn half_targets<'a>(
        row: iced::Element<'a, Message>,
        row_h: f32,
        top: Message,
        bottom: Message,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, mouse_area, stack, Space};
        let half = |msg: Message| {
            mouse_area(
                Space::new()
                    .width(iced::Fill)
                    .height(iced::Length::Fixed(row_h / 2.0)),
            )
            .on_enter(msg)
        };
        stack![row, column![half(top), half(bottom)]].into()
    }

    /// The rows of one draggable list (queue, autoplay or a playlist
    /// page in Manual order), shared by every place that draws them so
    /// all lists drag the same way:
    /// - At rest, or with the press only armed: the rows as they are.
    /// - Live: every row splits into two invisible hover halves (top =
    ///   before it, bottom = after it, `half_targets`) that send this
    ///   list's slot message. Rows keep their height, so
    ///   only the gap moves.
    /// - The held row (from this list) leaves a `row_h` gap that
    ///   follows the hovered slot; held over the other list, its spot
    ///   here closes.
    /// - A song held over the other list opens a `arrive_h` gap there
    ///   (sized to what its own list gives back, so the rows below
    ///   never move).
    pub(crate) fn drag_list_rows<'a>(
        &'a self,
        list: DragList,
        row_h: f32,
        arrive_h: f32,
        row: impl Fn(usize) -> iced::Element<'a, Message>,
    ) -> Vec<iced::Element<'a, Message>> {
        let (len, slot_msg, target): (usize, fn(usize) -> Message, Option<usize>) = match list {
            DragList::Queue => (
                self.queue.len(),
                Message::DragSlot,
                self.effective_drag_slot(),
            ),
            DragList::Autoplay => (
                self.autoplay.len(),
                Message::AutoDragSlot,
                self.effective_auto_slot(),
            ),
            DragList::Playlist { len, .. } => {
                (len, Message::PlDragSlot, self.pl_effective_slot(len))
            }
        };
        // A playlist page has its own drag (one list, nothing arrives).
        let held = match list {
            DragList::Playlist { held_here, .. } => self.pl_drag.filter(|d| d.live && held_here),
            _ => self.drag.filter(|d| d.live),
        };
        let Some(d) = held else {
            return (0..len).map(row).collect();
        };
        let from_here = match list {
            DragList::Playlist { .. } => true,
            _ => d.auto == (list == DragList::Autoplay),
        };
        let seq: Vec<Option<usize>> = if from_here && d.from < len {
            let to = target
                .and_then(|s| slot_commit(len, d.from, s))
                .unwrap_or(d.from);
            let mut seq = drag_display_order(len, d.from, to);
            // A song held over the other list shows there.
            let elsewhere = match list {
                DragList::Autoplay => d.slot.is_some(),
                DragList::Queue => d.auto_slot.is_some(),
                DragList::Playlist { .. } => false,
            };
            if elsewhere {
                seq.retain(Option::is_some);
            }
            seq
        } else if matches!(list, DragList::Queue | DragList::Autoplay) {
            let mut seq: Vec<Option<usize>> = (0..len).map(Some).collect();
            if let Some(k) = target {
                seq.insert(k.min(len), None);
            }
            seq
        } else {
            return (0..len).map(row).collect();
        };
        let gap_h = if from_here { row_h } else { arrive_h };
        seq.iter()
            .map(|item| match item {
                Some(k) => Self::half_targets(row(*k), row_h, slot_msg(*k), slot_msg(*k + 1)),
                None => drag_gap_box(gap_h),
            })
            .collect()
    }
}

/// The draggable lists ([`AppState::drag_list_rows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragList {
    Queue,
    Autoplay,
    /// A playlist page in Manual order, `len` songs; `held_here` when
    /// the playlist drag belongs to this page.
    Playlist {
        len: usize,
        held_here: bool,
    },
}
