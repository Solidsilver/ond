//! What a finger does that a pointer doesn't: [`back_swipe`], a drag in
//! from the left edge that goes back, as phones have it.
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

/// A swipe right from the left edge of `zone`, its progress kept under `id`.
/// True on the frame the finger lifts past [`BACK_TRAVEL`], mostly sideways;
/// the app goes back. `enabled` false (there's nowhere to go back to) starts
/// none. Call it every frame the zone is drawn, after what's in it.
pub fn back_swipe(ctx: &Context, id: Id, zone: Rect, enabled: bool) -> bool {
    let (pressed, down, released, origin, at) =
        ctx.input(|i| (i.pointer.any_pressed(), i.pointer.any_down(), i.pointer.any_released(), i.pointer.press_origin(), i.pointer.latest_pos()));
    let mut from: Option<Pos2> = ctx.data(|d| d.get_temp(id)).flatten();
    if pressed {
        from = origin.filter(|o| enabled && zone.contains(*o) && o.x - zone.left() < BACK_EDGE);
    }
    let travel = match (from, at) {
        (Some(from), Some(at)) => at - from,
        _ => Vec2::ZERO,
    };
    // Mostly up or down: the page's scroll, and the swipe is over.
    if travel.y.abs() > SLOP && travel.y.abs() > travel.x {
        from = None;
    }
    let mut back = false;
    if released {
        back = from.take().is_some() && travel.x >= BACK_TRAVEL && travel.x > 2.0 * travel.y.abs();
    } else if down
        && from.is_some()
        && let Some(at) = at
    {
        paint_chevron(ctx, id, zone, at.y, travel.x);
    }
    ctx.data_mut(|d| d.insert_temp(id, from));
    back
}

/// How far along a back swipe `travel` across is: 0 at the edge, 1 where
/// letting go goes back.
fn progress(travel: f32) -> f32 {
    (travel / BACK_TRAVEL).clamp(0.0, 1.0)
}

/// The round chevron at height `y`, slid in from the left of `zone` as far
/// as the swipe has come; lit once it would go back.
fn paint_chevron(ctx: &Context, id: Id, zone: Rect, y: f32, travel: f32) {
    if travel <= 0.0 {
        return;
    }
    let t = Tokens::of_ctx(ctx);
    let p = progress(travel);
    let ready = p >= 1.0;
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
    fn the_chevron_lights_only_once_letting_go_would_go_back() {
        assert!(progress(BACK_TRAVEL - 1.0) < 1.0);
        assert_eq!(progress(BACK_TRAVEL), 1.0);
        assert_eq!(progress(-5.0), 0.0);
    }
}
