//! What a finger does that a pointer doesn't: [`back_swipe`], a drag in
//! from the left edge that slides the page away to go back, as phones have
//! it; [`pull_refresh`], a pull down from the top of a page that asks for
//! what's new; and what carrying a row along a list takes: where the [`finger`]
//! holding it is, or that it's lost, and how fast the list scrolls under it
//! near an edge ([`edge_scroll`]).
//!
//! A swipe is read from the raw pointer rather than from a widget, so
//! whatever is under the finger (a scroll area, a row) still has its press:
//! a tap near the edge is still a tap. Once the finger has clearly gone
//! right, the swipe takes the drag from the list under it, which stops
//! scrolling, and from then on the page follows the finger however it
//! wanders up or down. The app draws the page that far right with the one
//! it goes back to beneath ([`paint_swipe_shade`] darkens that one and casts
//! the page's shadow on it). Let go past [`BACK_COMMIT`] of the way across,
//! or flick right, and the page slides the rest of the way out before the
//! app goes back; short of it, it slides home. A drag that goes up or down
//! first is the list's. Only that last slide animates, and it stops on its
//! own.
//!
//! A pull is read the same way, and starts only while the page is at its top
//! (the page says so with [`note_scroll`]). The page stays put: a disc comes
//! down over it, its arc closing as the finger goes, and letting go once it's
//! closed refreshes. The disc then turns until the work is done.

use egui::{Context, Id, Pos2, Rect, Vec2, vec2};

/// How near the zone's left edge a back swipe starts: inside a phone's
/// 16 pt page margin and a little past it, where the page's own controls
/// start but don't drag sideways.
pub const BACK_EDGE: f32 = 24.0;
/// How far across the zone, as a share of its width, a swipe goes before
/// letting go goes back.
pub const BACK_COMMIT: f32 = 0.3;
/// A flick right at least this fast, in points a second, goes back from
/// shorter, once it's [`BACK_FLING_MIN`] in; one left as fast stays.
const BACK_FLING: f32 = 500.0;
const BACK_FLING_MIN: f32 = 24.0;
/// How far a press moves before it's decided whether it's a swipe, and how
/// much more sideways than up or down it has to have gone to be one.
const DECIDE: f32 = 10.0;
const SIDEWAYS: f32 = 1.2;
/// How long the page takes to slide the whole way across once let go.
const SETTLE_S: f64 = 0.25;
/// How far the page underneath starts to the left, as a share of the width
/// still covered: it comes along a little as the page uncovers it.
const UNDER_SHIFT: f32 = 0.3;

/// Where a back swipe is, this pass.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BackSwipe {
    /// How far right the page is, in points: 0 when no swipe is under way,
    /// the zone's width when it's gone.
    pub offset: f32,
    /// True on the one pass the page has slid all the way out: go back.
    pub back: bool,
}

impl BackSwipe {
    /// Whether the page is off its place, so the one under it shows.
    pub fn moving(&self) -> bool {
        self.offset > 0.0
    }
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    /// Pressed in the edge, not yet far enough to say which way it's going.
    Pressed { start: Pos2 },
    /// Went up, down or left first: the press is the page's until it lifts.
    Refused,
    /// The page follows the finger: `travel` right of where it started,
    /// at `vel` points a second as of `sample`, its last move.
    Held { start_x: f32, travel: f32, sample: (f64, f32), vel: f32 },
    /// Let go: sliding from `from` to `to` (0 home, the width gone).
    Settling { from: f32, to: f32, start: f64 },
}

/// A swipe right from the left edge of `zone`, its progress kept under `id`.
/// `enabled` false (there's nowhere to go back to) starts none and drops one
/// under way. Call it every pass the zone is drawn, before what's in it, so
/// a swipe takes the drag before a list scrolls with it; then draw the page
/// [`BackSwipe::offset`] right, and go back when [`BackSwipe::back`].
pub fn back_swipe(ctx: &Context, id: Id, zone: Rect, enabled: bool) -> BackSwipe {
    use egui::{Event, PointerButton::Primary, TouchPhase};
    let pass = ctx.cumulative_pass_nr();
    let width = zone.width();
    let last = ctx.data(|d| d.get_temp::<(u64, Phase)>(id)).filter(|(next, _)| *next == pass).map(|(_, phase)| phase);
    let mut phase = last.filter(|_| enabled && width > 0.0);
    // A press egui has handed to a control that drags (a slider, a row's
    // handle) stays the control's.
    let control = ctx.dragged_id().filter(|d| *d != id).and_then(|d| ctx.read_response(d)).is_some_and(|r| r.sense.senses_click());
    let now = ctx.input(|i| {
        for event in &i.events {
            phase = match (event, phase) {
                (Event::PointerButton { button: Primary, pressed: true, pos, .. }, None | Some(Phase::Refused)) => {
                    (enabled && zone.contains(*pos) && pos.x - zone.left() < BACK_EDGE).then_some(Phase::Pressed { start: *pos })
                }
                (Event::PointerMoved(at), Some(Phase::Pressed { start })) => {
                    let d = *at - start;
                    if d.length() < DECIDE {
                        phase
                    } else if d.x > 0.0 && d.x >= SIDEWAYS * d.y.abs() && !control {
                        Some(Phase::Held { start_x: start.x, travel: d.x.min(width), sample: (i.time, d.x), vel: 0.0 })
                    } else {
                        Some(Phase::Refused)
                    }
                }
                (Event::PointerMoved(at), Some(Phase::Held { start_x, sample, vel, .. })) => {
                    let travel = (at.x - start_x).clamp(0.0, width);
                    let dt = i.time - sample.0;
                    let (sample, vel) = match dt {
                        dt if dt <= 0.0 => (sample, vel),
                        dt if dt > 0.1 => ((i.time, travel), 0.0),
                        dt => ((i.time, travel), 0.4 * vel + 0.6 * (travel - sample.1) / dt as f32),
                    };
                    Some(Phase::Held { start_x, travel, sample, vel })
                }
                (Event::PointerButton { button: Primary, pressed: false, .. }, Some(Phase::Held { travel, sample, vel, .. })) => {
                    // A finger held still before it lifts isn't flicking.
                    let vel = if i.time - sample.0 > 0.1 { 0.0 } else { vel };
                    let far = travel >= BACK_COMMIT * width || (vel >= BACK_FLING && travel >= BACK_FLING_MIN);
                    let to = if far && vel > -BACK_FLING { width } else { 0.0 };
                    Some(Phase::Settling { from: travel, to, start: i.time })
                }
                (Event::PointerButton { button: Primary, pressed: false, .. }, Some(Phase::Pressed { .. } | Phase::Refused)) => None,
                // winit sends a touch's release and PointerGone in the same
                // frame, in that order; PointerGone alone is a cancel.
                (Event::PointerGone | Event::Touch { phase: TouchPhase::Cancel, .. } | Event::WindowFocused(false), Some(phase)) => match phase {
                    Phase::Held { travel, .. } => Some(Phase::Settling { from: travel, to: 0.0, start: i.time }),
                    Phase::Settling { .. } => Some(phase),
                    Phase::Pressed { .. } | Phase::Refused => None,
                },
                _ => phase,
            };
        }
        i.time
    });
    let mut out = BackSwipe::default();
    match phase {
        Some(Phase::Held { travel, .. }) => {
            // Each pass, before the list under it asks: the list doesn't
            // scroll, and doesn't fling when it's let go.
            ctx.set_dragged_id(id);
            out.offset = travel;
        }
        Some(Phase::Settling { from, to, start }) => {
            let span = SETTLE_S * f64::from(((to - from).abs() / width).clamp(0.3, 1.0));
            let p = ((now - start) / span).clamp(0.0, 1.0) as f32;
            if p < 1.0 {
                out.offset = egui::lerp(from..=to, egui::emath::easing::cubic_out(p));
                ctx.request_repaint();
            } else {
                out = BackSwipe { offset: to, back: to > 0.0 };
                phase = None;
            }
        }
        _ => {}
    }
    ctx.data_mut(|d| match phase {
        Some(phase) => {
            d.insert_temp(id, (pass + 1, phase));
        }
        None => {
            d.remove::<(u64, Phase)>(id);
        }
    });
    out
}

/// Where the page a swipe uncovers is drawn: from a little left of `zone`
/// into its place as the page over it slides `offset` right.
pub fn under_rect(zone: Rect, offset: f32) -> Rect {
    zone.translate(vec2(-UNDER_SHIFT * (zone.width() - offset).max(0.0), 0.0))
}

/// Over the page a swipe uncovers in `zone`, once it's drawn and before the
/// page sliding `offset` right of it is: a shade that lifts as more of it
/// shows, and the sliding page's shadow along its left edge.
pub fn paint_swipe_shade(painter: &egui::Painter, zone: Rect, offset: f32, dark: bool) {
    let covered = (1.0 - offset / zone.width().max(1.0)).clamp(0.0, 1.0);
    let shade = if dark { 110.0 } else { 50.0 };
    painter.rect_filled(zone, 0.0, egui::Color32::from_black_alpha((shade * covered) as u8));
    let page = zone.translate(vec2(offset, 0.0));
    let shadow = egui::Shadow { offset: [0, 0], blur: 18, spread: 0, color: egui::Color32::from_black_alpha(if dark { 120 } else { 48 }) };
    painter.add(shadow.as_shape(page, 0));
}

/// How far down the disc comes before letting go refreshes, and where it waits
/// while the work runs.
const PULL_COMMIT: f32 = 60.0;
/// The furthest it comes, and how much of the finger's travel it follows.
const PULL_MAX: f32 = 84.0;
const PULL_FOLLOW: f32 = 0.5;
const PULL_DISC: f32 = 36.0;
/// The disc turns at least this long, so a quick answer is seen to have
/// happened, and at most this long, so one that never comes doesn't keep the
/// window drawing.
const PULL_SPIN_S: std::ops::Range<f64> = 0.5..20.0;
const PULL_FRAME: std::time::Duration = std::time::Duration::from_millis(33);

/// Where a pull to refresh is, this pass.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pull {
    /// How far down the disc is: 0 when there's none.
    pub offset: f32,
    /// The disc is turning: the refresh is running.
    pub spinning: bool,
    /// True on the one pass the finger let go far enough down: refresh.
    pub refresh: bool,
}

#[derive(Debug, Clone, Copy)]
enum PullPhase {
    Pressed { start: Pos2 },
    Refused,
    Held { start_y: f32, offset: f32 },
    Spinning { from: f32, start: f64 },
    Settling { from: f32, start: f64 },
}

fn scroll_id() -> Id {
    Id::unique("kit-page-scroll")
}

/// Says how far the page's list is scrolled, for [`pull_refresh`]. A page that
/// says nothing doesn't scroll, so it's always at its top.
pub fn note_scroll(ctx: &Context, offset: f32) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(scroll_id(), (pass + 1, offset)));
}

/// A pull down from anywhere in `zone` while the page in it is at its top,
/// its progress kept under `id`. `busy` says the refresh it asked for is
/// still running. Call it every pass, before the page, and [`paint_pull`]
/// after; `enabled` false starts none and drops one under way.
pub fn pull_refresh(ctx: &Context, id: Id, zone: Rect, enabled: bool, busy: bool) -> Pull {
    use egui::{Event, PointerButton::Primary, TouchPhase};
    let pass = ctx.cumulative_pass_nr();
    let at_top = ctx.data(|d| d.get_temp::<(u64, f32)>(scroll_id())).is_none_or(|(next, offset)| next != pass || offset <= 0.5);
    let last = ctx.data(|d| d.get_temp::<(u64, PullPhase)>(id)).filter(|(next, _)| *next == pass).map(|(_, phase)| phase);
    let mut phase = last.filter(|_| enabled);
    let control = ctx.dragged_id().filter(|d| *d != id).and_then(|d| ctx.read_response(d)).is_some_and(|r| r.sense.senses_click());
    let mut out = Pull::default();
    let now = ctx.input(|i| {
        for event in &i.events {
            phase = match (event, phase) {
                (Event::PointerButton { button: Primary, pressed: true, pos, .. }, None | Some(PullPhase::Refused)) => {
                    (enabled && at_top && zone.contains(*pos)).then_some(PullPhase::Pressed { start: *pos })
                }
                (Event::PointerMoved(at), Some(PullPhase::Pressed { start })) => {
                    let d = *at - start;
                    if d.length() < DECIDE {
                        phase
                    } else if d.y > 0.0 && d.y >= SIDEWAYS * d.x.abs() && !control {
                        Some(PullPhase::Held { start_y: start.y, offset: pulled(d.y) })
                    } else {
                        Some(PullPhase::Refused)
                    }
                }
                (Event::PointerMoved(at), Some(PullPhase::Held { start_y, .. })) => Some(PullPhase::Held { start_y, offset: pulled(at.y - start_y) }),
                (Event::PointerButton { button: Primary, pressed: false, .. }, Some(PullPhase::Held { offset, .. })) => {
                    if offset >= PULL_COMMIT {
                        out.refresh = true;
                        Some(PullPhase::Spinning { from: offset, start: i.time })
                    } else {
                        Some(PullPhase::Settling { from: offset, start: i.time })
                    }
                }
                (Event::PointerButton { button: Primary, pressed: false, .. }, Some(PullPhase::Pressed { .. } | PullPhase::Refused)) => None,
                (Event::PointerGone | Event::Touch { phase: TouchPhase::Cancel, .. } | Event::WindowFocused(false), Some(phase)) => match phase {
                    PullPhase::Held { offset, .. } => Some(PullPhase::Settling { from: offset, start: i.time }),
                    PullPhase::Pressed { .. } | PullPhase::Refused => None,
                    phase => Some(phase),
                },
                _ => phase,
            };
        }
        i.time
    });
    if let Some(PullPhase::Spinning { from, start }) = phase {
        let turned = now - start;
        if turned < PULL_SPIN_S.start || (busy && turned < PULL_SPIN_S.end) {
            let p = (turned / SETTLE_S).clamp(0.0, 1.0) as f32;
            out.offset = egui::lerp(from..=PULL_COMMIT, egui::emath::easing::cubic_out(p));
            out.spinning = true;
            ctx.request_repaint_after(PULL_FRAME);
        } else {
            phase = Some(PullPhase::Settling { from: PULL_COMMIT, start: now });
        }
    }
    match phase {
        Some(PullPhase::Held { offset, .. }) => {
            // As a back swipe does: the list under it doesn't scroll or fling.
            ctx.set_dragged_id(id);
            out.offset = offset;
        }
        Some(PullPhase::Settling { from, start }) => {
            let p = ((now - start) / SETTLE_S).clamp(0.0, 1.0) as f32;
            if p < 1.0 {
                out.offset = egui::lerp(from..=0.0, egui::emath::easing::cubic_out(p));
                ctx.request_repaint();
            } else {
                phase = None;
            }
        }
        _ => {}
    }
    ctx.data_mut(|d| match phase {
        Some(phase) => {
            d.insert_temp(id, (pass + 1, phase));
        }
        None => {
            d.remove::<(u64, PullPhase)>(id);
        }
    });
    out
}

/// Where the disc is once the finger has gone `travel` down.
fn pulled(travel: f32) -> f32 {
    (travel * PULL_FOLLOW).clamp(0.0, PULL_MAX)
}

/// The disc a pull brings down over the page in `zone`. Call it after the
/// page is drawn.
pub fn paint_pull(ui: &egui::Ui, zone: Rect, pull: Pull) {
    if pull.offset <= 0.0 {
        return;
    }
    let t = crate::theme::Tokens::of(ui);
    let painter = ui.painter().with_clip_rect(zone.intersect(ui.clip_rect()));
    let r = PULL_DISC / 2.0;
    let disc = Rect::from_center_size(egui::pos2(zone.center().x, zone.top() + pull.offset - r), Vec2::splat(PULL_DISC));
    let shadow = egui::Shadow { offset: [0, 2], blur: 10, spread: 0, color: egui::Color32::from_black_alpha(60) };
    painter.add(shadow.as_shape(disc, r as u8));
    painter.circle(disc.center(), r, t.panel, egui::Stroke::new(1.0, t.hairline));
    if pull.spinning {
        crate::icons::paint(&painter, Rect::from_center_size(disc.center(), Vec2::splat(18.0)), crate::icons::Icon::Spinner, t.accent);
        return;
    }
    let done = (pull.offset / PULL_COMMIT).min(1.0);
    let color = if done >= 1.0 { t.accent } else { t.muted };
    let points = (0..=32)
        .map(|k| {
            let a = std::f32::consts::TAU * (done * k as f32 / 32.0 - 0.25);
            disc.center() + 7.0 * Vec2::angled(a)
        })
        .collect();
    painter.add(egui::Shape::line(points, egui::Stroke::new(2.0, color)));
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;
    use egui_kittest::kittest::Queryable;

    const W: f32 = 360.0;

    /// A window whose whole is one zone: the swipes back it's seen, and
    /// where the page was each pass.
    fn harness() -> egui_kittest::Harness<'static, (u32, f32)> {
        let mut h = egui_kittest::Harness::builder().with_size(vec2(W, 640.0)).with_step_dt(1.0 / 60.0).build_ui_state(
            |ui, (backs, offset): &mut (u32, f32)| {
                if ui.ctx().cumulative_frame_nr() == 0 {
                    crate::theme::install(ui.ctx(), crate::theme::ThemePref::Light);
                    ui.ctx().request_repaint();
                    return;
                }
                let zone = ui.ctx().content_rect();
                let swipe = back_swipe(ui.ctx(), Id::unique("swipe"), zone, true);
                *offset = swipe.offset;
                if swipe.back {
                    *backs += 1;
                }
                egui::ScrollArea::vertical().id_salt("list").show(ui, |ui| {
                    for i in 0..200 {
                        // On a touch screen a label is never dragged; with a mouse it selects.
                        ui.add(egui::Label::new(format!("Row {i}")).selectable(false));
                    }
                });
            },
            (0, 0.0),
        );
        h.run_steps(2);
        h
    }

    fn button(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    /// A press at `from`, moved through `path` a frame a step, held still
    /// for `hold` frames and lifted, then left to settle.
    fn swipe(h: &mut egui_kittest::Harness<'static, (u32, f32)>, from: Pos2, path: &[Pos2], hold: usize) {
        h.event(egui::Event::PointerMoved(from));
        h.event(button(from, true));
        h.step();
        for at in path {
            h.event(egui::Event::PointerMoved(*at));
            h.step();
        }
        h.run_steps(hold);
        h.event(button(*path.last().unwrap_or(&from), false));
        h.run_steps(30);
    }

    /// `n` even steps from `from` to `to`.
    fn line(from: Pos2, to: Pos2, n: usize) -> Vec<Pos2> {
        (1..=n).map(|k| from.lerp(to, k as f32 / n as f32)).collect()
    }

    #[test]
    fn a_swipe_past_its_share_of_the_width_slides_the_page_out_and_goes_back_once() {
        let mut h = harness();
        let from = pos2(4.0, 300.0);
        let to = from + vec2(BACK_COMMIT * W + 10.0, 6.0);
        h.event(egui::Event::PointerMoved(from));
        h.event(button(from, true));
        h.step();
        h.event(egui::Event::PointerMoved(to));
        h.step();
        assert_eq!(h.state().1, to.x - from.x, "the page follows the finger");
        h.run_steps(10);
        h.event(button(to, false));
        h.step();
        assert_eq!(h.state().0, 0, "not before the page has slid out");
        h.run_steps(30);
        assert_eq!(*h.state(), (1, 0.0));
        assert!(!h.ctx.has_requested_repaint(), "settled");
        // The next press starts afresh.
        swipe(&mut h, pos2(200.0, 300.0), &[pos2(200.0, 300.0)], 0);
        assert_eq!(h.state().0, 1);
    }

    #[test]
    fn a_short_swipe_slides_home_but_a_flick_goes_back() {
        let mut h = harness();
        let from = pos2(4.0, 300.0);
        swipe(&mut h, from, &line(from, from + vec2(BACK_COMMIT * W - 20.0, 0.0), 4), 10);
        assert_eq!(*h.state(), (0, 0.0), "held short of the share");
        swipe(&mut h, from, &line(from, from + vec2(60.0, 0.0), 4), 0);
        assert_eq!(h.state().0, 1, "flicked");
    }

    #[test]
    fn a_swipe_that_wanders_up_and_down_once_its_going_still_goes_back() {
        let mut h = harness();
        let from = pos2(6.0, 300.0);
        let path = [from + vec2(14.0, 3.0), from + vec2(40.0, 40.0), from + vec2(80.0, -30.0), from + vec2(BACK_COMMIT * W + 20.0, 60.0)];
        swipe(&mut h, from, &path, 10);
        assert_eq!(h.state().0, 1);
    }

    #[test]
    fn a_list_under_a_swipe_stops_scrolling_with_it() {
        let mut h = harness();
        // A list scrolls by dragging only on a touch screen: make this one.
        let touch = |phase| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(0), phase, pos: pos2(200.0, 600.0), force: None };
        h.input_mut().events.extend([touch(egui::TouchPhase::Start), touch(egui::TouchPhase::End)]);
        h.run_steps(2);
        let from = pos2(6.0, 300.0);
        h.event(egui::Event::PointerMoved(from));
        h.event(button(from, true));
        h.step();
        h.event(egui::Event::PointerMoved(from + vec2(20.0, 0.0)));
        h.step();
        let before = h.get_by_label("Row 0").rect().top();
        for k in 1..8 {
            h.event(egui::Event::PointerMoved(from + vec2(20.0 + 10.0 * k as f32, -12.0 * k as f32)));
            h.step();
        }
        assert_eq!(h.get_by_label("Row 0").rect().top(), before, "the list didn't scroll under the swipe");
        h.event(button(from + vec2(90.0, -84.0), false));
        h.run_steps(30);
    }

    #[test]
    fn a_touch_release_before_pointer_gone_counts_but_a_cancel_does_not() {
        let mut h = harness();
        let (start, end) = (pos2(4.0, 300.0), pos2(4.0 + BACK_COMMIT * W + 20.0, 300.0));
        h.input_mut().events.extend([button(start, true), egui::Event::PointerMoved(end)]);
        h.step();
        h.run_steps(10);
        h.input_mut().events.extend([button(end, false), egui::Event::PointerGone]);
        h.run_steps(30);
        assert_eq!(h.state().0, 1);
        h.input_mut().events.extend([button(start, true), egui::Event::PointerMoved(end), egui::Event::PointerGone]);
        h.step();
        h.event(button(end, false));
        h.run_steps(30);
        assert_eq!(*h.state(), (1, 0.0), "a late release after cancellation");
    }

    #[test]
    fn a_drag_that_starts_inside_the_edge_or_goes_down_first_is_not_a_swipe() {
        let mut h = harness();
        let inside = pos2(BACK_EDGE + 4.0, 300.0);
        swipe(&mut h, inside, &line(inside, inside + vec2(W / 2.0, 0.0), 4), 10);
        assert_eq!(h.state().0, 0, "started too far in");
        let edge = pos2(4.0, 300.0);
        swipe(&mut h, edge, &[edge + vec2(3.0, 14.0), edge + vec2(W / 2.0, 20.0)], 10);
        assert_eq!(h.state().0, 0, "down first");
    }

    /// What [`pull_harness`] keeps: the refreshes asked for, whether one is
    /// running, and the last pass's pull.
    #[derive(Default)]
    struct Pulls {
        asked: u32,
        busy: bool,
        last: Pull,
    }

    fn pull_harness() -> egui_kittest::Harness<'static, Pulls> {
        let mut h = egui_kittest::Harness::builder().with_size(vec2(W, 640.0)).with_step_dt(1.0 / 60.0).build_ui_state(
            |ui, state: &mut Pulls| {
                if ui.ctx().cumulative_frame_nr() == 0 {
                    crate::theme::install(ui.ctx(), crate::theme::ThemePref::Light);
                    ui.ctx().request_repaint();
                    return;
                }
                let zone = ui.ctx().content_rect();
                state.last = pull_refresh(ui.ctx(), Id::unique("pull"), zone, true, state.busy);
                state.asked += u32::from(state.last.refresh);
                let out = egui::ScrollArea::vertical().id_salt("list").auto_shrink(false).show(ui, |ui| {
                    for i in 0..200 {
                        ui.add(egui::Label::new(format!("Row {i}")).selectable(false));
                    }
                });
                note_scroll(ui.ctx(), out.state.clamped_offset().y);
                paint_pull(ui, zone, state.last);
            },
            Pulls::default(),
        );
        h.run_steps(2);
        h
    }

    fn pull(h: &mut egui_kittest::Harness<'static, Pulls>, from: Pos2, to: Pos2) {
        h.event(egui::Event::PointerMoved(from));
        h.event(button(from, true));
        h.step();
        for at in line(from, to, 6) {
            h.event(egui::Event::PointerMoved(at));
            h.step();
        }
        h.event(button(to, false));
        h.step();
    }

    #[test]
    fn a_long_pull_from_the_top_refreshes_once_and_turns_until_the_work_is_done() {
        let mut h = pull_harness();
        h.state_mut().busy = true;
        pull(&mut h, pos2(180.0, 100.0), pos2(190.0, 260.0));
        assert_eq!(h.state().asked, 1);
        h.run_steps(120);
        assert!(h.state().last.spinning, "still running");
        assert_eq!((h.state().asked, h.state().last.offset), (1, PULL_COMMIT));
        h.state_mut().busy = false;
        h.run_steps(30);
        assert_eq!(h.state().last, Pull::default());
        assert!(!h.ctx.has_requested_repaint(), "settled");
    }

    #[test]
    fn a_refresh_that_never_ends_stops_drawing() {
        let mut h = pull_harness();
        h.state_mut().busy = true;
        pull(&mut h, pos2(180.0, 100.0), pos2(180.0, 260.0));
        h.run_steps((PULL_SPIN_S.end * 60.0) as usize + 30);
        assert_eq!(h.state().last, Pull::default());
        assert!(!h.ctx.has_requested_repaint());
    }

    #[test]
    fn a_short_pull_a_sideways_one_and_a_cancelled_one_refresh_nothing() {
        let mut h = pull_harness();
        let from = pos2(180.0, 100.0);
        pull(&mut h, from, from + vec2(0.0, 60.0));
        assert!(h.state().last.offset > 0.0, "sliding back up");
        h.run_steps(30);
        assert_eq!(h.state().last, Pull::default());
        pull(&mut h, from, from + vec2(150.0, 100.0));
        h.run_steps(30);
        h.input_mut().events.extend([button(from, true), egui::Event::PointerMoved(from + vec2(0.0, 200.0)), egui::Event::PointerGone]);
        h.run_steps(30);
        assert_eq!((h.state().asked, h.state().last), (0, Pull::default()));
    }

    #[test]
    fn a_pull_in_a_list_scrolled_down_is_the_lists() {
        let mut h = pull_harness();
        let touch = |phase| egui::Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(0), phase, pos: pos2(200.0, 600.0), force: None };
        h.input_mut().events.extend([touch(egui::TouchPhase::Start), touch(egui::TouchPhase::End)]);
        h.run_steps(2);
        let top = h.get_by_label("Row 0").rect().top();
        pull(&mut h, pos2(180.0, 500.0), pos2(180.0, 200.0));
        h.run_steps(120);
        assert!(h.query_by_label("Row 0").is_none_or(|row| row.rect().top() < top - 100.0), "scrolled down");
        pull(&mut h, pos2(180.0, 100.0), pos2(180.0, 300.0));
        assert_eq!((h.state().asked, h.state().last), (0, Pull::default()));
    }

    #[test]
    fn the_page_under_comes_into_place_as_the_page_over_it_goes() {
        let zone = Rect::from_min_size(pos2(0.0, 50.0), vec2(W, 500.0));
        assert!(under_rect(zone, 0.0).left() < 0.0);
        assert_eq!(under_rect(zone, W), zone);
        assert!(under_rect(zone, W / 2.0).left() > under_rect(zone, 0.0).left());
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
}
