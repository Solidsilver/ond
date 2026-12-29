//! Carrying a track along Up Next with a finger, in the compact Player: a
//! press on a row's handle picks it up at once, it follows the finger, the
//! rows under it close up and open a gap where it would land, and letting go
//! moves it there with the desktop drag's own [`QueueEdit::Move`].
//!
//! The finger is read from the raw pointer rather than from the handle
//! ([`shell::kit::finger`]): the row may scroll out of the list it was drawn
//! in, and a touch the system cancels sends no release. What's carried is
//! held by the item's uid and looked up in the queue afresh each frame, so a
//! track ending or a Next under the finger moves the rows, not the wrong
//! track; the item itself leaving Up Next (it's playing now) ends the carry.
//! A frame that doesn't draw Up Next ends it too, so nothing is left held.
//!
//! The gap is found in the list as it stands without the carried row
//! ([`land`]): where it lands never changes what it's measured against, so
//! it can't flicker between two places. The headings stay as they are until
//! it's let go, and only then regroup.
//!
//! [`QueueEdit::Move`]: super::QueueEdit::Move

use super::queue_panel::Line;
use crate::queue::{Queue, Source};
use egui::{Context, Rangef, Rect};
use shell::kit::{self, Finger};

/// How far a finger goes towards an edge it was pressed beside before the
/// list scrolls: picking up the last row in view isn't asking for more.
const SET_OFF: f32 = 8.0;

/// A track being carried.
#[derive(Debug, Clone, Copy)]
pub(super) struct Lift {
    pub uid: u64,
    /// The finger's height now, how far under the row's top it holds it, and
    /// where it was pressed.
    y: f32,
    grip: f32,
    pressed: f32,
    /// It was let go this frame.
    pub dropped: bool,
    /// The finger has been clear of the list's edges since it was pressed.
    clear: bool,
    /// The pass it was last followed in.
    pass: u64,
    list: Option<ListView>,
}

/// The list as it was last drawn: how far it's scrolled, how far it can be,
/// and where it is.
#[derive(Debug, Clone, Copy)]
pub(super) struct ListView {
    pub offset: f32,
    pub max: f32,
    pub rect: Rect,
}

impl Lift {
    /// Picks up the row whose top is at `top`, pressed at height `y`.
    pub fn new(ctx: &Context, uid: u64, y: f32, top: f32) -> Self {
        Self { uid, y, grip: y - top, pressed: y, dropped: false, clear: false, pass: ctx.cumulative_pass_nr(), list: None }
    }

    /// The carry this pass: where the finger has got to, or `None` when it's
    /// over (the touch was lost, the track left Up Next, or Up Next wasn't
    /// drawn for a while).
    pub fn follow(mut self, ctx: &Context, queue: &Queue) -> Option<Self> {
        let pass = ctx.cumulative_pass_nr();
        if self.dropped || pass > self.pass + 1 || queue.position(self.uid).is_none() {
            return None;
        }
        self.pass = pass;
        match kit::finger(ctx) {
            Finger::Down(at) => self.y = at.y,
            Finger::Up(at) => (self.y, self.dropped) = (at.y, true),
            Finger::Lost => return None,
        }
        Some(self)
    }

    /// The offset to draw the list at when the finger is near one of its
    /// edges and there's more that way. Asks for the next frame only then,
    /// so a still finger elsewhere, or a list at its end, costs nothing.
    pub fn scroll(&mut self, ctx: &Context) -> Option<f32> {
        let list = self.list.filter(|_| !self.dropped)?;
        let speed = kit::edge_scroll(self.y, list.rect.y_range());
        self.clear |= speed == 0.0;
        let set_off = (self.y - self.pressed) * speed.signum() > SET_OFF;
        if speed == 0.0 || !(self.clear || set_off) {
            return None;
        }
        // A frame after a long pause counts as an ordinary one.
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let to = (list.offset + speed * dt).clamp(0.0, list.max);
        if to == list.offset {
            return None;
        }
        ctx.request_repaint();
        Some(to)
    }

    pub fn drawn_in(&mut self, list: ListView) {
        self.list = Some(list);
    }

    /// The carried row's top, under the finger.
    pub fn top(&self) -> f32 {
        self.y - self.grip
    }

    /// The same kept inside `list`, for drawing it.
    pub fn shown_top(&self, list: Rangef, row_h: f32) -> f32 {
        self.top().min(list.max - row_h).max(list.min)
    }
}

/// Where a carried track lands.
#[derive(Debug, PartialEq)]
pub(super) struct Landing {
    /// The lines in the order to draw them, the carried one in its new place,
    /// and that place.
    pub order: Vec<usize>,
    pub at: usize,
    /// Its place in Up Next once moved, as [`Queue::move_to`] counts.
    pub to: usize,
}

/// Where the track at `from` in Up Next (line `home` of `lines`) lands with
/// its top at `top` of the list's content: the nearest of its own place, the
/// place after each other track, and the place under each group's heading.
/// Between two groups the same place in the queue is both the end of one and
/// the start of the next; the gap opens in the one the track would join. A
/// folded group is passed whole.
pub(super) fn land(lines: &[Line<'_>], heights: &[f32], home: usize, from: usize, source: &Source, top: f32) -> Landing {
    // How many of the other tracks come before place `i`.
    let others = |i: usize| i - usize::from(from < i);
    // Each place: how many lines are over it, where its top is, and its `to`.
    let mut places: Vec<(usize, f32, usize)> = Vec::new();
    let (mut over, mut y) = (0, 0.0);
    for (k, line) in lines.iter().enumerate() {
        if k == home {
            places.push((over, y, from));
            continue;
        }
        over += 1;
        y += heights[k];
        let (to, heading) = match line {
            Line::Track(i) => (others(i + 1), None),
            Line::Group(g, false) => (others(g.start + g.len), None),
            Line::Group(g, true) => (others(g.start), Some(g.source)),
            Line::Gap | Line::More(_) => continue,
        };
        // Beside its own place nothing would move.
        if to == from {
            continue;
        }
        match places.last_mut().filter(|p| p.2 == to) {
            Some(end) if heading == Some(source) => *end = (over, y, to),
            Some(_) => {}
            None => places.push((over, y, to)),
        }
    }
    let (at, _, to) = places.into_iter().min_by(|a, b| (a.1 - top).abs().total_cmp(&(b.1 - top).abs())).unwrap_or((home, 0.0, from));
    let mut order: Vec<usize> = (0..lines.len()).filter(|k| *k != home).collect();
    order.insert(at, home);
    Landing { order, at, to }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::Group;

    const ROW: f32 = 56.0;
    const HEAD: f32 = 44.0;

    fn album() -> Source {
        Source::Album { id: "a".into(), name: "Album".into() }
    }

    /// Two tracks added, then an open album of three, then a folded list of ten.
    fn lines<'q>(added: &'q Source, album: &'q Source, list: &'q Source) -> (Vec<Line<'q>>, Vec<f32>) {
        let lines = vec![
            Line::Group(Group { source: added, start: 0, len: 2 }, true),
            Line::Track(0),
            Line::Track(1),
            Line::Gap,
            Line::Group(Group { source: album, start: 2, len: 3 }, true),
            Line::Track(2),
            Line::Track(3),
            Line::Track(4),
            Line::Gap,
            Line::Group(Group { source: list, start: 5, len: 10 }, false),
        ];
        let heights = lines
            .iter()
            .map(|l| match l {
                Line::Track(_) => ROW,
                Line::Gap => 4.0,
                _ => HEAD,
            })
            .collect();
        (lines, heights)
    }

    /// Where the track at `from` lands when it's `by` from its own place,
    /// and the line over it there.
    fn carried(from: usize, by: f32) -> (usize, Option<usize>) {
        let (added, album, list) = (Source::Added, album(), Source::Playlist { id: "p".into(), name: "List".into() });
        let (lines, heights) = lines(&added, &album, &list);
        let home = lines.iter().position(|l| matches!(l, Line::Track(i) if *i == from)).unwrap();
        let top: f32 = heights[..home].iter().sum();
        let source = if from < 2 { &added } else { &album };
        let l = land(&lines, &heights, home, from, source, top + by);
        assert_eq!(l.order[l.at], home);
        assert_eq!(
            {
                let mut o = l.order.clone();
                o.sort_unstable();
                o
            },
            (0..lines.len()).collect::<Vec<_>>()
        );
        (l.to, l.at.checked_sub(1).map(|k| l.order[k]))
    }

    #[test]
    fn a_row_stays_until_it_is_past_half_its_neighbour() {
        assert_eq!(carried(3, 0.0), (3, Some(5)));
        assert_eq!(carried(3, ROW * 0.45), (3, Some(5)));
        assert_eq!(carried(3, ROW * 0.55), (4, Some(7)));
        assert_eq!(carried(3, -ROW * 0.55), (2, Some(4)), "first in its album, under the heading");
    }

    #[test]
    fn between_two_groups_it_lands_in_the_one_it_belongs_to() {
        // The last of the album, up to the album's start: the place is the
        // end of "You added" as well, but it's the album's it joins.
        assert_eq!(carried(4, -2.0 * ROW), (2, Some(4)));
        // The first added, down to the same place: the end of its own group.
        assert_eq!(carried(0, ROW), (1, Some(2)));
        assert_eq!(carried(0, ROW + HEAD + 4.0), (1, Some(2)), "the album's heading is no other place");
        assert_eq!(carried(0, 2.0 * ROW + HEAD + 4.0), (2, Some(5)), "then into the album");
    }

    #[test]
    fn a_folded_group_is_passed_whole() {
        assert_eq!(carried(4, HEAD + 4.0), (14, Some(9)));
        assert_eq!(carried(4, 5000.0), (14, Some(9)));
        assert_eq!(carried(4, -5000.0), (0, Some(0)));
    }
}
