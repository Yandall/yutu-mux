//! Dragging autoplay songs (queue panel and Now Playing's Up next).
//!
//! Rules:
//! - An autoplay row arms the shared queue drag (`DragState::auto`):
//!   `GlobalPress` from the hovered row, live past click slop, ghost,
//!   edge auto-scroll and Esc behave exactly like a queue drag.
//! - Autoplay lanes (`Message::AutoDragSlot`) reorder the autoplay list;
//!   queue lanes (`Message::DragSlot`) drop the song into the queue at
//!   that spot (it leaves autoplay, nothing plays). The last lane
//!   hovered wins.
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

    /// Live autoplay drag's autoplay slot, own spot filtered out.
    pub(crate) fn effective_auto_slot(&self) -> Option<usize> {
        let d = self.drag.filter(|d| d.auto && d.live)?;
        d.auto_slot
            .filter(|&k| slot_commit(self.autoplay.len(), d.from, k).is_some())
    }

    /// A live autoplay drag (the held song rides the ghost).
    pub(crate) fn auto_dragging(&self) -> bool {
        self.drag
            .is_some_and(|d| d.auto && d.live && d.from < self.autoplay.len())
    }

    /// A row split into two invisible hover halves for an autoplay
    /// drag: the top half sends `top`, the bottom half `bottom`. Rows
    /// keep their height (no lanes between them), so nothing shifts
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

    /// Autoplay rows during a live autoplay drag: the held row leaves a
    /// gap that follows the hovered half (`row(i)` draws row `i`); held
    /// over the queue instead, the gap closes (the song shows there).
    pub(crate) fn auto_drag_rows<'a>(
        &'a self,
        row_h: f32,
        row: impl Fn(usize) -> iced::Element<'a, Message>,
    ) -> Vec<iced::Element<'a, Message>> {
        let m = self.autoplay.len();
        let Some(d) = self.drag.filter(|d| d.auto) else {
            return (0..m).map(row).collect();
        };
        let over_queue = d.slot.is_some();
        let to = self
            .effective_auto_slot()
            .and_then(|s| slot_commit(m, d.from, s))
            .unwrap_or(d.from);
        let (seq, _) = drag_display_order(m, d.from, to);
        seq.iter()
            .filter_map(|item| match item {
                Some(k) => Some(Self::half_targets(
                    row(*k),
                    row_h,
                    Message::AutoDragSlot(*k),
                    Message::AutoDragSlot(*k + 1),
                )),
                None if over_queue => None,
                None => Some(drag_gap_box(row_h)),
            })
            .collect()
    }

    /// Queue rows during a live queue drag: the held row leaves a gap
    /// that follows the hovered row half (top = before it, bottom =
    /// after it). Rows keep their height (no lanes), so only the gap
    /// moves: the same feel as the autoplay drag.
    pub(crate) fn queue_drag_rows<'a>(
        &'a self,
        row_h: f32,
        row: impl Fn(usize) -> iced::Element<'a, Message>,
    ) -> Vec<iced::Element<'a, Message>> {
        let n = self.queue.len();
        let Some(d) = self.drag.filter(|d| !d.auto && d.from < n) else {
            return (0..n).map(row).collect();
        };
        let to = self
            .effective_drag_slot()
            .and_then(|s| slot_commit(n, d.from, s))
            .unwrap_or(d.from);
        let (seq, _) = drag_display_order(n, d.from, to);
        seq.iter()
            .map(|item| match item {
                Some(k) => Self::half_targets(
                    row(*k),
                    row_h,
                    Message::DragSlot(*k),
                    Message::DragSlot(*k + 1),
                ),
                None => drag_gap_box(row_h),
            })
            .collect()
    }

    /// Queue rows `start..n` (each `row_h` tall) while an autoplay song
    /// is held: hover halves pick the insertion slot (never before
    /// `first_slot`) and a `gap_h` gap opens there, where the song
    /// would land. `gap_h` matches what the autoplay list gives back
    /// (its own gap closes), so the rows below never move.
    pub(crate) fn queue_drop_rows<'a>(
        &'a self,
        start: usize,
        first_slot: usize,
        row_h: f32,
        gap_h: f32,
        row: impl Fn(usize) -> iced::Element<'a, Message>,
    ) -> Vec<iced::Element<'a, Message>> {
        let n = self.queue.len();
        let at = self
            .drag
            .filter(|d| d.auto && d.live)
            .and_then(|d| d.slot)
            .filter(|&k| k <= n && k >= first_slot);
        let mut out = Vec::new();
        for i in start..n {
            if at == Some(i) {
                out.push(drag_gap_box(gap_h));
            }
            out.push(Self::half_targets(
                row(i),
                row_h,
                Message::DragSlot(i.max(first_slot)),
                Message::DragSlot((i + 1).max(first_slot)),
            ));
        }
        if at == Some(n) || (n == start && at.is_some()) {
            out.push(drag_gap_box(gap_h));
        }
        out
    }
}
