//! What a finger does that a pointer doesn't: [`back_swipe`], a drag in
//! from the left edge that goes back, as phones have it; and what carrying
//! a row along a list takes: where the [`finger`] holding it is, or that it's
//! lost, and how fast the list scrolls under it near an edge
//! ([`edge_scroll`]).
//!
//! A swipe is read from the raw pointer rather than from a widget, so
//! whatever is under the finger (a scroll area, a row) still has its press
//! and its drag: a tap near the edge is still a tap, and a page still
//! scrolls. While a swipe is under way a round chevron follows the finger
//! in from the edge, filling with the accent once letting go would go back;
//! let go short of that, or drag up or down instead, and nothing happens.
//! Nothing here animates on its own: the chevron moves only as the finger
//! does, so a swipe asks for no repaints of its own.

use crate::icons::Icon;
use crate::theme::Tokens;
use egui::{Context, Id, Pos2, Rect, Vec2, pos2, vec2};

/// How near the zone's left edge a back swipe starts: inside a phone's
/// 16 pt page margin and a little past it, where the page's own controls
/// start but don't drag sideways.
pub const BACK_EDGE: f32 = 20.0;
/// How far right a back swipe travels before letting go goes back.
pub const BACK_TRAVEL: f32 = 72.0;
/// How far up or down a press may wander before it's the page's scroll and
/// not a swipe.
const SLOP: f32 = 12.0;
/// The chevron's circle, and how far in from the edge it rests once a swipe
/// would go back.
const KNOB_R: f32 = 18.0;
const KNOB_IN: f32 = 10.0;

/// A primary-button drag that doesn't take the press from a widget.
pub struct Drag {
    pub at: Pos2,
    pub travel: Vec2,
    pub released: bool,
}

/// Follow one finger from a press accepted by `starts` until release, or
/// until `continues` rejects its travel. Call once per pass while enabled.
/// The predicates run inside the input read lock.
pub fn primary_drag(ctx: &Context, id: Id, starts: impl Fn(Pos2) -> bool, continues: impl Fn(Vec2) -> bool) -> Option<Drag> {
    use egui::{Event, PointerButton::Primary, TouchPhase};
    let pass = ctx.cumulative_pass_nr();
    let mut from = ctx.data(|d| d.get_temp::<(u64, Pos2)>(id)).filter(|(next, _)| *next == pass).map(|(_, pos)| pos);
    // winit sends release and PointerGone in the same frame on touch.
    // The release still has the position, while latest_pos is already
    // empty. PointerGone alone (a cancelled touch) must forget the press.
    let drag = ctx.input(|i| {
        for event in &i.events {
            match *event {
                Event::PointerButton { button: Primary, pressed: true, pos, .. } => from = starts(pos).then_some(pos),
                Event::PointerButton { button: Primary, pressed: false, pos, .. } => {
                    if let Some(start) = from.take().filter(|start| continues(pos - *start)) {
                        return Some(Drag { at: pos, travel: pos - start, released: true });
                    }
                }
                Event::PointerMoved(at) => from = from.filter(|start| continues(at - *start)),
                Event::PointerGone | Event::Touch { phase: TouchPhase::Cancel, .. } | Event::WindowFocused(false) => from = None,
                _ => {}
            }
        }
        let at = i.pointer.latest_pos()?;
        Some(Drag { at, travel: at - from?, released: false })
    });
    ctx.data_mut(|d| {
        if let Some(start) = from {
            d.insert_temp(id, (pass + 1, start));
        } else {
            d.remove::<(u64, Pos2)>(id);
        }
    });
    drag
}

/// Where the finger holding something is, this pass (see [`finger`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Finger {
    Down(Pos2),
    /// Lifted here: let go of what it holds.
    Up(Pos2),
    /// The touch was cancelled, the window lost the focus, or the release
    /// was never seen: put back what it holds.
    Lost,
}

/// The finger (or the primary button) that already holds something. Read
/// from the raw events: a cancelled touch sends no release, so egui goes on
/// calling the widget under it dragged.
pub fn finger(ctx: &Context) -> Finger {
    use egui::{Event, PointerButton::Primary, TouchPhase};
    ctx.input(|i| {
        for event in &i.events {
            match *event {
                // A touch's release and its PointerGone come together, in that order.
                Event::PointerButton { button: Primary, pressed: false, pos, .. } => return Finger::Up(pos),
                Event::PointerGone | Event::Touch { phase: TouchPhase::Cancel, .. } | Event::WindowFocused(false) => return Finger::Lost,
                _ => {}
            }
        }
        i.pointer.latest_pos().filter(|_| i.pointer.primary_down()).map_or(Finger::Lost, Finger::Down)
    })
}

/// How near a list's top or bottom edge a carried row scrolls it, at most,
/// and the speeds it scrolls at from there to the edge, in points a second.
const EDGE: f32 = 56.0;
const EDGE_SPEED: std::ops::RangeInclusive<f32> = 60.0..=720.0;

/// How fast a list drawn over `list` scrolls while a finger at `y` carries
/// one of its rows, in points a second: 0 away from its edges, faster the
/// nearer one (and past it), negative towards the top.
pub fn edge_scroll(y: f32, list: egui::Rangef) -> f32 {
    // A list on a phone's side keeps most of its height still.
    let edge = EDGE.min(list.span() * 0.22).max(1.0);
    let (above, below) = (list.min + edge - y, y - (list.max - edge));
    let depth = above.max(below);
    if depth <= 0.0 {
        return 0.0;
    }
    egui::lerp(EDGE_SPEED, (depth / edge).min(1.0)) * if above > below { -1.0 } else { 1.0 }
}

/// A swipe right from the left edge of `zone`, its progress kept under `id`.
/// True on the frame the finger lifts past [`BACK_TRAVEL`], mostly sideways;
/// the app goes back. `enabled` false (there's nowhere to go back to) starts
/// none. Call it every frame the zone is drawn, after what's in it.
pub fn back_swipe(ctx: &Context, id: Id, zone: Rect, enabled: bool) -> bool {
    if !enabled || zone.height() < 2.0 * KNOB_R {
        return false;
    }
    let Some(drag) = primary_drag(ctx, id, |o| zone.contains(o) && o.x - zone.left() < BACK_EDGE, |d| d.y.abs() <= SLOP || d.y.abs() <= d.x) else {
        return false;
    };
    let ready = drag.travel.x >= BACK_TRAVEL && drag.travel.x > 2.0 * drag.travel.y.abs();
    if drag.released {
        return ready;
    }
    paint_chevron(ctx, id, zone, drag.at.y, drag.travel.x, ready);
    false
}

/// How far along a back swipe `travel` across is: 0 at the edge, 1 where
/// letting go goes back.
fn progress(travel: f32) -> f32 {
    (travel / BACK_TRAVEL).clamp(0.0, 1.0)
}

/// The round chevron at height `y`, slid in from the left of `zone` as far
/// as the swipe has come; lit once it would go back.
fn paint_chevron(ctx: &Context, id: Id, zone: Rect, y: f32, travel: f32, ready: bool) {
    if travel <= 0.0 {
        return;
    }
    let t = Tokens::of_ctx(ctx);
    let p = progress(travel);
    let x = egui::lerp(zone.left() - KNOB_R..=zone.left() + KNOB_IN + KNOB_R, p);
    let center = pos2(x, y.clamp(zone.top() + KNOB_R, zone.bottom() - KNOB_R));
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, id)).with_clip_rect(zone);
    let fade = (p * 2.0).min(1.0);
    let (fill, ink) = if ready { (t.accent, t.on_accent) } else { (t.panel, t.muted) };
    let shadow = egui::Shadow { offset: [0, 2], blur: 10, spread: 0, color: egui::Color32::from_black_alpha((60.0 * fade) as u8) };
    let knob = Rect::from_center_size(center, vec2(2.0 * KNOB_R, 2.0 * KNOB_R));
    painter.add(shadow.as_shape(knob, KNOB_R));
    painter.circle(center, KNOB_R, fill.gamma_multiply(fade), egui::Stroke::new(1.0, t.hairline.gamma_multiply(fade)));
    crate::icons::paint(&painter, Rect::from_center_size(center, vec2(14.0, 14.0)), Icon::ChevronLeft, ink.gamma_multiply(fade));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window whose whole is one zone, counting the swipes back.
    fn harness() -> egui_kittest::Harness<'static, u32> {
        egui_kittest::Harness::builder().with_size(vec2(360.0, 640.0)).build_ui_state(
            |ui, backs: &mut u32| {
                let zone = ui.ctx().content_rect();
                if back_swipe(ui.ctx(), Id::unique("swipe"), zone, true) {
                    *backs += 1;
                }
            },
            0,
        )
    }

    fn swipe(h: &mut egui_kittest::Harness<'static, u32>, from: Pos2, to: Pos2) {
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
        h.run_steps(1);
        h.event(egui::Event::PointerMoved(to));
        h.run_steps(1);
        h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
        h.run_steps(1);
    }

    #[test]
    fn a_swipe_in_from_the_edge_goes_back_once() {
        let mut h = harness();
        swipe(&mut h, pos2(4.0, 300.0), pos2(4.0 + BACK_TRAVEL + 10.0, 306.0));
        assert_eq!(*h.state(), 1);
        // The next press starts afresh.
        swipe(&mut h, pos2(200.0, 300.0), pos2(200.0, 300.0));
        assert_eq!(*h.state(), 1);
    }

    #[test]
    fn a_touch_release_before_pointer_gone_counts_but_a_cancel_does_not() {
        let mut h = harness();
        let button = |pos, pressed| egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: Default::default() };
        let (start, end) = (pos2(4.0, 300.0), pos2(104.0, 300.0));
        h.input_mut().events.extend([button(start, true), egui::Event::PointerMoved(end)]);
        h.step();
        h.input_mut().events.extend([button(end, false), egui::Event::PointerGone]);
        h.step();
        assert_eq!(*h.state(), 1);
        h.input_mut().events.extend([button(start, true), egui::Event::PointerMoved(end), egui::Event::PointerGone]);
        h.step();
        h.event(button(end, false));
        h.step();
        assert_eq!(*h.state(), 1, "a late release after cancellation");
    }

    #[test]
    fn a_short_swipe_cancels() {
        let mut h = harness();
        swipe(&mut h, pos2(4.0, 300.0), pos2(4.0 + BACK_TRAVEL - 10.0, 300.0));
        assert_eq!(*h.state(), 0);
    }

    #[test]
    fn a_drag_that_starts_inside_the_edge_or_scrolls_is_not_a_swipe() {
        let mut h = harness();
        swipe(&mut h, pos2(BACK_EDGE + 4.0, 300.0), pos2(BACK_EDGE + 4.0 + 2.0 * BACK_TRAVEL, 300.0));
        assert_eq!(*h.state(), 0, "started too far in");
        swipe(&mut h, pos2(4.0, 300.0), pos2(4.0 + BACK_TRAVEL + 10.0, 400.0));
        assert_eq!(*h.state(), 0, "mostly down");
    }

    #[test]
    fn a_carried_row_scrolls_the_list_only_near_its_edges_and_faster_towards_them() {
        let list = egui::Rangef::new(100.0, 500.0);
        assert_eq!(edge_scroll(300.0, list), 0.0);
        assert!(edge_scroll(120.0, list) < 0.0 && edge_scroll(480.0, list) > 0.0);
        assert!(edge_scroll(498.0, list) > edge_scroll(460.0, list));
        assert_eq!(edge_scroll(900.0, list), *EDGE_SPEED.end(), "no faster past the edge");
        assert_eq!(edge_scroll(50.0, egui::Rangef::new(0.0, 100.0)), 0.0, "a short list has a still middle");
    }

    #[test]
    fn the_chevron_lights_only_once_letting_go_would_go_back() {
        assert!(progress(BACK_TRAVEL - 1.0) < 1.0);
        assert_eq!(progress(BACK_TRAVEL), 1.0);
        assert_eq!(progress(-5.0), 0.0);
    }
}
