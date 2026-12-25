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

    /// Autoplay insertion lane `k` (transparent hover strip; the armed
    /// one collapses since the gap marks the spot).
    fn auto_lane(&self, k: usize, edge: bool) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, Space};
        let h = if self.effective_auto_slot() == Some(k) {
            0.0
        } else if edge {
            10.0
        } else {
            4.0
        };
        mouse_area(container(
            Space::new()
                .height(iced::Length::Fixed(h))
                .width(iced::Fill),
        ))
        .on_enter(Message::AutoDragSlot(k))
        .into()
    }

    /// Autoplay rows during a live autoplay drag: the held row leaves a
    /// gap that follows the hovered lane (`row(i)` draws row `i`).
    pub(crate) fn auto_drag_rows<'a>(
        &'a self,
        row_h: f32,
        row: impl Fn(usize) -> iced::Element<'a, Message>,
    ) -> Vec<iced::Element<'a, Message>> {
        let m = self.autoplay.len();
        let from = self.drag.map(|d| d.from).unwrap_or(0);
        let to = self
            .effective_auto_slot()
            .and_then(|s| slot_commit(m, from, s))
            .unwrap_or(from);
        let (seq, lanes) = drag_display_order(m, from, to);
        let mut out = vec![self.auto_lane(lanes[0], true)];
        for (p, item) in seq.iter().enumerate() {
            out.push(match item {
                Some(k) => row(*k),
                None => drag_gap_box(row_h),
            });
            out.push(self.auto_lane(lanes[p + 1], p + 1 >= m));
        }
        out
    }

    /// Queue rows `start..n` while an autoplay song is held: lanes
    /// between them (from slot `first_slot` on) and a gap at the
    /// hovered slot, where the song would land.
    pub(crate) fn queue_drop_rows<'a>(
        &'a self,
        start: usize,
        first_slot: usize,
        row_h: f32,
        row: impl Fn(usize) -> iced::Element<'a, Message>,
    ) -> Vec<iced::Element<'a, Message>> {
        let n = self.queue.len();
        let at = self
            .drag
            .filter(|d| d.auto && d.live)
            .and_then(|d| d.slot)
            .filter(|&k| k <= n && k >= first_slot);
        let lane = |k: usize| {
            if k == 0 || k == n {
                self.drop_slot(k)
            } else {
                self.drop_divider(k)
            }
        };
        let mut out = Vec::new();
        if first_slot <= start {
            out.push(lane(start));
            if at == Some(start) {
                out.push(drag_gap_box(row_h));
            }
        }
        for i in start..n {
            out.push(row(i));
            let k = i + 1;
            if k >= first_slot {
                out.push(lane(k));
                if at == Some(k) {
                    out.push(drag_gap_box(row_h));
                }
            }
        }
        out
    }
}
