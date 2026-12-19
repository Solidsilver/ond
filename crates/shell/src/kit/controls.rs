//! Controls that set a value: the segmented pill ([`segmented`],
//! [`segmented_wide`], [`choice`], [`choice_touch`] and
//! [`segmented_wide_touch`] at a thumb's size, and
//! [`icon_choice`] for icons), the [`thin_slider`]
//! (and [`step_slider`], a whole number on one beside its [`readout`]), the [`switch`], the
//! [`stepper`] and its [`step_button`], the [`choice_chip`], the
//! [`stepper_chip`] (a chip whose value it steps), and the accent
//! swatches. The `_sized` and `_touch` forms are the same controls at a
//! thumb's size, for the compact layout; their defaults are the desktop's.

use super::focus_ring;
use super::text::elide;
use crate::icons::Icon;
use crate::theme::{Tokens, semibold};
use egui::{Color32, FontId, Rect, Response, Sense, Ui, vec2};

/// Mutually exclusive choices in a pill (Up Next / History, sort order).
/// Returns the index clicked, if any.
pub fn segmented(ui: &mut Ui, options: &[&str], selected: usize) -> Option<usize> {
    let font = FontId::proportional(12.0);
    let natural: Vec<f32> = options.iter().map(|o| ui.painter().layout_no_wrap((*o).to_owned(), font.clone(), Color32::WHITE).size().x).collect();
    segments(ui, options, &fit_segments(&natural, ui.available_width()), selected, SEGMENTED_H, 12.0, 0.0)
}

/// The segmented pill's height, and its height at a phone's size.
pub const SEGMENTED_H: f32 = 26.0;
pub const SEGMENTED_TOUCH_H: f32 = 36.0;

/// [`choice`] at a thumb's size: equal segments filling `width`,
/// [`SEGMENTED_TOUCH_H`] tall, with larger labels.
pub fn choice_touch<T: Copy + PartialEq>(ui: &mut Ui, all: &[T], current: &mut T, width: f32, label: impl Fn(T) -> String) -> bool {
    let labels: Vec<String> = all.iter().map(|v| label(*v)).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let at = all.iter().position(|v| v == current).unwrap_or(0);
    let each = (width - 4.0) / labels.len().max(1) as f32;
    match segments(ui, &labels, &vec![each; labels.len()], at, SEGMENTED_TOUCH_H, 13.5, 0.0).map(|i| all[i]) {
        Some(v) if v != *current => {
            *current = v;
            true
        }
        _ => false,
    }
}

/// How wide [`choice_fitted_touch`] draws `labels` when it has the room: each
/// segment fits its label, and a thumb.
pub fn pill_touch_width(ui: &Ui, labels: &[String]) -> f32 {
    natural_touch(ui, labels).iter().map(|w| (w + 24.0).max(super::TOUCH_TARGET)).sum::<f32>() + 4.0
}

fn natural_touch(ui: &Ui, labels: &[String]) -> Vec<f32> {
    labels.iter().map(|l| ui.painter().layout_no_wrap(l.clone(), FontId::proportional(13.5), Color32::WHITE).size().x).collect()
}

/// One of `all` (named `labels`) in a pill `width` wide, at a thumb's size:
/// equal segments where every label fits one, else each as wide as its label
/// needs, with the rest shared out. Its targets reach above and below the
/// pill, as [`segmented_wide_touch`]'s do.
pub fn choice_fitted_touch<T: Copy + PartialEq>(ui: &mut Ui, all: &[T], current: &mut T, labels: &[String], width: f32) -> bool {
    let natural = natural_touch(ui, labels);
    let n = labels.len().max(1) as f32;
    let room = width - 4.0;
    let widths = if natural.iter().all(|w| w + 20.0 <= room / n) {
        vec![room / n; labels.len()]
    } else {
        // The room each one's label and a thumb need, where that's there to give.
        let padded: Vec<f32> = natural.iter().map(|w| (w + 24.0).max(super::TOUCH_TARGET)).collect();
        let least = if padded.iter().sum::<f32>() <= room + 0.5 { &padded } else { &natural };
        let spare = (room - least.iter().sum::<f32>()) / n;
        least.iter().map(|w| w + spare).collect()
    };
    let names: Vec<&str> = labels.iter().map(String::as_str).collect();
    let at = all.iter().position(|v| v == current).unwrap_or(0);
    let reach = (super::TOUCH_TARGET - SEGMENTED_TOUCH_H) / 2.0;
    match segments(ui, &names, &widths, at, SEGMENTED_TOUCH_H, 13.5, reach).map(|i| all[i]) {
        Some(v) if v != *current => {
            *current = v;
            true
        }
        _ => false,
    }
}

/// One of `all` in a segmented control, each labelled by `label`. With a
/// `width`, equal segments fill it; otherwise each fits its label. Writes the
/// pick into `current` and says whether it changed.
pub fn choice<T: Copy + PartialEq>(ui: &mut Ui, all: &[T], current: &mut T, width: Option<f32>, label: impl Fn(T) -> String) -> bool {
    let labels: Vec<String> = all.iter().map(|v| label(*v)).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let at = all.iter().position(|v| v == current).unwrap_or(0);
    let picked = match width {
        Some(w) => segmented_wide(ui, &labels, at, w),
        None => segmented(ui, &labels, at),
    };
    match picked.map(|i| all[i]) {
        Some(v) if v != *current => {
            *current = v;
            true
        }
        _ => false,
    }
}

/// Segment widths for labels of `natural` width: comfortable padding when it
/// fits in `room`, tighter padding next, and finally the room shared out (the
/// labels then elide) — the control never grows past its column.
pub fn fit_segments(natural: &[f32], room: f32) -> Vec<f32> {
    let room = (room - 4.0).max(0.0);
    for pad in [22.0, 14.0, 8.0] {
        let w: Vec<f32> = natural.iter().map(|n| n + pad).collect();
        if w.iter().sum::<f32>() <= room {
            return w;
        }
    }
    vec![room / natural.len().max(1) as f32; natural.len()]
}

/// [`segmented`] with equal segments filling `width`.
pub fn segmented_wide(ui: &mut Ui, options: &[&str], selected: usize, width: f32) -> Option<usize> {
    let each = (width - 4.0) / options.len().max(1) as f32;
    segments(ui, options, &vec![each; options.len()], selected, SEGMENTED_H, 12.0, 0.0)
}

/// [`segmented_wide`] for a touch screen: the pill [`SEGMENTED_TOUCH_H`]
/// tall with larger labels, each segment's target reaching above and below
/// it to a thumb's [`super::TOUCH_TARGET`].
pub fn segmented_wide_touch(ui: &mut Ui, options: &[&str], selected: usize, width: f32) -> Option<usize> {
    let each = (width - 4.0) / options.len().max(1) as f32;
    let reach = ((super::TOUCH_TARGET - SEGMENTED_TOUCH_H) / 2.0).max(0.0);
    segments(ui, options, &vec![each; options.len()], selected, SEGMENTED_TOUCH_H, 13.5, reach)
}

/// The pill `height` tall, its segments' targets `reach` past it above and
/// below (it takes that room too).
fn segments(ui: &mut Ui, options: &[&str], widths: &[f32], selected: usize, height: f32, text: f32, reach: f32) -> Option<usize> {
    let t = Tokens::of(ui);
    let font = FontId::proportional(text);
    let widths = widths.to_vec();
    let size = vec2(widths.iter().sum::<f32>() + 4.0, height + 2.0 * reach);
    // Segments take their ids from the pill's own: two controls in one scope
    // can share a label (ReplayGain and Streaming both have "Auto").
    let (rect, pill) = ui.allocate_exact_size(size, Sense::hover());
    let rect = if reach > 0.0 { rect.shrink2(vec2(0.0, reach)) } else { rect };
    // The corners grow with the pill, so a touch-sized one keeps its shape.
    let (outer, inner) = (height * 7.0 / SEGMENTED_H, height * 5.0 / SEGMENTED_H);
    ui.painter().rect_filled(rect, outer, t.field);
    let mut x = rect.left() + 2.0;
    let mut clicked = None;
    for (i, (opt, w)) in options.iter().zip(widths).enumerate() {
        let r = Rect::from_min_size(egui::pos2(x, rect.top() + 2.0), vec2(w, rect.height() - 4.0));
        // A reaching target takes in the pill's own rim as well.
        let target = if reach > 0.0 { r.expand2(vec2(0.0, reach + 2.0)) } else { r };
        let resp = ui.interact(target, pill.id.with(("seg", i)), Sense::click());
        if i == selected {
            ui.painter().rect_filled(r, inner, t.bg);
        } else if resp.hovered() || (reach > 0.0 && resp.is_pointer_button_down_on()) {
            ui.painter().rect_filled(r, inner, t.hover);
        }
        focus_ring(ui, &resp, r.shrink(2.0), 3.0);
        let color = if i == selected { t.text } else { t.muted };
        let g = elide(ui, opt, font.clone(), color, w - 6.0);
        ui.painter().galley(r.center() - g.size() / 2.0, g, color);
        let label = (*opt).to_owned();
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, i == selected, &label));
        if resp.clicked() {
            clicked = Some(i);
        }
        x += w;
    }
    clicked
}

/// Mutually exclusive choices drawn as icons in the segmented pill (grid or
/// list), each named by its label for a tooltip and a screen reader.
/// Returns the index clicked, unless it was the one already chosen.
pub fn icon_choice(ui: &mut Ui, options: &[(Icon, &str)], selected: usize) -> Option<usize> {
    let t = Tokens::of(ui);
    let seg = vec2(30.0, 22.0);
    let (rect, pill) = ui.allocate_exact_size(vec2(seg.x * options.len() as f32 + 4.0, 26.0), Sense::hover());
    ui.painter().rect_filled(rect, 7.0, t.field);
    let mut picked = None;
    for (i, (icon, label)) in options.iter().enumerate() {
        let r = Rect::from_min_size(egui::pos2(rect.left() + 2.0 + seg.x * i as f32, rect.top() + 2.0), seg);
        let resp = ui.interact(r, pill.id.with(("seg", i)), Sense::click());
        let on = i == selected;
        if on {
            ui.painter().rect_filled(r, 5.0, t.bg);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 5.0, t.hover);
        }
        crate::icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(13.0, 13.0)), *icon, if on { t.text } else { t.muted });
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *label));
        if resp.on_hover_text(*label).clicked() && !on {
            picked = Some(i);
        }
    }
    picked
}

/// A thin horizontal slider for `value` in 0..=1 (volume): a 3 px track, the
/// filled part in the accent, a small round knob that grows on hover.
/// Dragging, clicking, the scroll wheel and ←/→ (when focused) all adjust it.
pub fn thin_slider(ui: &mut Ui, value: &mut f32, width: f32, label: &str) -> Response {
    thin_slider_marked(ui, value, width, label, None)
}

/// [`thin_slider`] with a small dot of `mark` in its knob (it says what the
/// slider sets, e.g. a device's own volume).
pub fn thin_slider_marked(ui: &mut Ui, value: &mut f32, width: f32, label: &str, mark: Option<Color32>) -> Response {
    slider(ui, value, width, label, mark, 18.0, false)
}

/// [`thin_slider`] drawn the same in a target `height` tall: a thumb's, on
/// a touch screen.
pub fn thin_slider_sized(ui: &mut Ui, value: &mut f32, width: f32, label: &str, height: f32) -> Response {
    slider(ui, value, width, label, None, height.max(18.0), false)
}

/// [`thin_slider_sized`] among a scrolling page's rows. On a [`touch`]
/// screen, where it's as big as the rows round it, a scroll is bound to pass
/// over it or start on it, and mustn't change a setting on its way: a drag
/// has to go sideways to move the knob, one up or down moves the page, and
/// the wheel is the page's alone. A tap still sets it.
///
/// [`touch`]: super::touch
pub fn thin_slider_in_page(ui: &mut Ui, value: &mut f32, width: f32, label: &str, height: f32) -> Response {
    let touch = super::touch(ui.ctx());
    slider(ui, value, width, label, None, height.max(18.0), touch)
}

/// Whether the drag on `resp` goes sideways, settled once it has gone far
/// enough to tell and kept until the finger lifts. One that goes up or down
/// scrolls the page it's in.
fn goes_sideways(ui: &Ui, resp: &Response) -> bool {
    /// How far a finger goes before its direction counts.
    const TELLS: f32 = 6.0;
    let id = resp.id.with("sideways");
    if resp.drag_started() {
        ui.data_mut(|d| d.remove_temp::<bool>(id));
    }
    let gone = ui.input(|i| Some(i.pointer.interact_pos()? - i.pointer.press_origin()?)).unwrap_or_default();
    let settled = ui.data(|d| d.get_temp::<bool>(id));
    let Some(sideways) = settled.or_else(|| (gone.length() >= TELLS).then(|| gone.x.abs() > gone.y.abs())) else {
        return false;
    };
    ui.data_mut(|d| d.insert_temp(id, sideways));
    if !sideways {
        ui.scroll_with_delta_animation(vec2(0.0, resp.drag_delta().y), egui::style::ScrollAnimation::none());
    }
    sideways
}

fn slider(ui: &mut Ui, value: &mut f32, width: f32, label: &str, mark: Option<Color32>, height: f32, in_page: bool) -> Response {
    let t = Tokens::of(ui);
    let fill = t.accent;
    let enabled = ui.is_enabled();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
    let knob_r = 6.0;
    let track = Rect::from_min_max(egui::pos2(rect.left() + knob_r, rect.center().y - 1.5), egui::pos2(rect.right() - knob_r, rect.center().y + 1.5));
    let before = *value;
    if enabled {
        if let Some(p) = resp.interact_pointer_pos()
            && (resp.clicked() || ((resp.dragged() || resp.drag_started()) && (!in_page || goes_sideways(ui, &resp))))
        {
            *value = ((p.x - track.left()) / track.width()).clamp(0.0, 1.0);
        }
        if resp.hovered() && !in_page {
            let scroll = ui.input(|i| i.smooth_scroll_delta);
            let d = if scroll.x.abs() > scroll.y.abs() { scroll.x } else { scroll.y };
            if d != 0.0 {
                *value = (*value + d / 400.0).clamp(0.0, 1.0);
            }
        }
        if resp.has_focus() {
            let step = ui.input(|i| {
                let mut s = 0.0;
                if i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp) {
                    s += 0.05;
                }
                if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown) {
                    s -= 0.05;
                }
                s
            });
            *value = (*value + step).clamp(0.0, 1.0);
        }
    }
    if *value != before {
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let fill = if enabled { fill } else { t.muted.gamma_multiply(0.5) };
        ui.painter().rect_filled(track, 1.5, t.hairline);
        let x = track.left() + track.width() * value.clamp(0.0, 1.0);
        ui.painter().rect_filled(Rect::from_min_max(track.min, egui::pos2(x, track.bottom())), 1.5, fill);
        if enabled {
            let hot = resp.hovered() || resp.dragged() || resp.has_focus();
            let r = if hot { knob_r + 1.0 } else { knob_r };
            let c = egui::pos2(x, track.center().y);
            let knob = if ui.visuals().dark_mode { t.text } else { Color32::WHITE };
            ui.painter().circle_filled(c + vec2(0.0, 0.5), r + 0.5, Color32::from_black_alpha(40));
            ui.painter().circle(c, r, knob, egui::Stroke::new(1.0, t.hairline));
            if let Some(mark) = mark {
                ui.painter().circle_filled(c, r * 0.45, mark);
            }
        }
    }
    let v = f64::from(*value);
    let label = label.to_owned();
    resp.widget_info(|| egui::WidgetInfo::slider(enabled, v, &label));
    resp
}

/// A [`readout`]'s width.
pub const READOUT_W: f32 = 52.0;

/// A slider's value, right-aligned in a fixed width so the slider beside it
/// doesn't shift as the value changes.
pub fn readout(ui: &mut Ui, text: &str) {
    let t = Tokens::of(ui);
    let (r, _) = ui.allocate_exact_size(vec2(READOUT_W, 18.0), Sense::hover());
    ui.painter().text(r.right_center(), egui::Align2::RIGHT_CENTER, text, FontId::proportional(12.0), t.muted);
}

/// A whole number in `range` on a [`thin_slider`] `width` wide, with its
/// value read out as `text` writes it, for a settings row's control (laid
/// out right to left). The slider's own position is kept between frames, so
/// the wheel and the arrow keys, which move it a little at a time, add up to
/// a step.
pub fn step_slider(ui: &mut Ui, label: &str, value: &mut u8, range: std::ops::RangeInclusive<u8>, width: f32, text: impl Fn(u8) -> String) {
    step_slider_sized(ui, label, value, range, vec2(width, 18.0), text);
}

/// [`step_slider`] in a target `size` big: a thumb's, on a touch screen,
/// where it's a [`thin_slider_in_page`].
pub fn step_slider_sized(ui: &mut Ui, label: &str, value: &mut u8, range: std::ops::RangeInclusive<u8>, size: egui::Vec2, text: impl Fn(u8) -> String) {
    let (lo, hi) = (*range.start(), *range.end());
    let span = f32::from(hi - lo);
    let at = (*value).clamp(lo, hi);
    let snapped = |v: f32| lo + (v * span).round() as u8;
    readout(ui, &text(at));
    let id = ui.scope_id().with(("step", label));
    let mut v = ui.data(|d| d.get_temp::<f32>(id)).filter(|&v| snapped(v) == at).unwrap_or(f32::from(at - lo) / span);
    if thin_slider_in_page(ui, &mut v, size.x, label, size.y).changed() {
        ui.data_mut(|d| d.insert_temp(id, v));
        *value = snapped(v);
    }
}

/// An on/off switch on its own; `label` names it for accessibility (the
/// row it sits in shows the name).
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let accent = Tokens::of(ui).accent;
    switch_tinted(ui, on, label, accent)
}

/// [`switch`] whose track is `on_color` when on (bit-perfect's green).
pub fn switch_tinted(ui: &mut Ui, on: &mut bool, label: &str, on_color: Color32) -> Response {
    switch_with(ui, on, label, on_color, vec2(SWITCH_W, 26.0))
}

/// [`switch`] drawn the same size in a target `size` big: a thumb's, on a
/// touch screen.
pub fn switch_sized(ui: &mut Ui, on: &mut bool, label: &str, size: egui::Vec2) -> Response {
    let accent = Tokens::of(ui).accent;
    switch_with(ui, on, label, accent, size.max(vec2(SWITCH_W, 26.0)))
}

/// A switch's track's width: the least room one takes across.
pub const SWITCH_W: f32 = 30.0;

fn switch_with(ui: &mut Ui, on: &mut bool, label: &str, on_color: Color32, size: egui::Vec2) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    paint_switch(ui, &resp, rect.center(), *on, on_color);
    let (on, label) = (*on, label.to_owned());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, on, &label));
    resp
}

/// A switch's track and knob centred on `center`, eased by `resp`'s id
/// between off and on, for a control whose target is larger than the
/// switch (a whole settings row).
pub fn paint_switch(ui: &Ui, resp: &Response, center: egui::Pos2, on: bool, on_color: Color32) {
    let t = Tokens::of(ui);
    let sw = Rect::from_center_size(center, vec2(SWITCH_W, 18.0));
    if !ui.is_rect_visible(sw) {
        return;
    }
    let how_on = ui.ctx().animate_bool_responsive(resp.id, on);
    let track = if on { on_color } else { t.selected };
    ui.painter().rect_filled(sw, 9.0, track);
    let x = egui::lerp(sw.left() + 9.0..=sw.right() - 9.0, how_on);
    ui.painter().circle_filled(egui::pos2(x, sw.center().y), 7.0, Color32::WHITE);
    focus_ring(ui, resp, sw, 9.0);
}

/// A choice shown as a chip: a rounded cell in the field's fill, lit with
/// the accent when `on`, deeper on hover. `width` sets its width (a grid of
/// them lines up); `None` fits the text.
pub fn choice_chip(ui: &mut Ui, text: &str, on: bool, width: Option<f32>) -> Response {
    choice_chip_sized(ui, text, on, width, CHIP_H)
}

/// [`choice_chip`] `height` tall: a thumb's, on a touch screen.
pub fn choice_chip_sized(ui: &mut Ui, text: &str, on: bool, width: Option<f32>, height: f32) -> Response {
    let t = Tokens::of(ui);
    let font = if on { FontId::new(12.5, semibold()) } else { FontId::proportional(12.5) };
    let ink = if on { t.accent } else { t.text };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let w = width.unwrap_or(galley.size().x + 20.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = match (on, resp.hovered()) {
            (true, hot) => t.accent.gamma_multiply(if hot { 0.24 } else { 0.16 }),
            (false, true) => t.selected,
            (false, false) => t.field,
        };
        ui.painter().rect_filled(rect, 6.0, fill);
        focus_ring(ui, &resp, rect, 6.0);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
    }
    let label = text.to_owned();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, &label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A [`choice_chip`]'s height.
pub const CHIP_H: f32 = 28.0;

/// What a [`stepper_chip`] was asked to do this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepperChip {
    /// The chip itself was clicked: choose its value.
    pub chosen: bool,
    /// Its − or + moved the value.
    pub stepped: bool,
}

/// A [`choice_chip`] whose value is the user's own: `value` as `text`
/// writes it, with a small − and + inside its ends that step it through
/// `steps` (ascending) without choosing it, so one cell both sets a length
/// and starts it. `label` names it for a screen reader: the chip is
/// "`label`, `text`", the ends "Less `label`" and "More `label`".
pub fn stepper_chip<T: Copy + PartialOrd>(ui: &mut Ui, value: &mut T, steps: &[T], width: f32, label: &str, text: impl Fn(T) -> String) -> StepperChip {
    stepper_chip_sized(ui, value, steps, vec2(width, CHIP_H), label, text)
}

/// [`stepper_chip`] `size` big, its ends as wide as it is tall: a thumb's,
/// on a touch screen.
pub fn stepper_chip_sized<T: Copy + PartialOrd>(
    ui: &mut Ui,
    value: &mut T,
    steps: &[T],
    size: egui::Vec2,
    label: &str,
    text: impl Fn(T) -> String,
) -> StepperChip {
    let t = Tokens::of(ui);
    let mut out = StepperChip::default();
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let id = ui.scope_id().with(("stepper-chip", label));
    // The desktop's ends sit just inside the chip's corners; a thumb's are square.
    let end_w = if size.y > CHIP_H { size.y } else { CHIP_H - 4.0 };
    let less = Rect::from_min_size(rect.min, vec2(end_w, size.y));
    let more = Rect::from_min_size(egui::pos2(rect.right() - end_w, rect.top()), vec2(end_w, size.y));
    let middle = Rect::from_min_max(egui::pos2(less.right(), rect.top()), egui::pos2(more.left(), rect.bottom()));
    let chip = ui.interact(middle, id, Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 6.0, if chip.hovered() { t.selected } else { t.field });
        focus_ring(ui, &chip, rect, 6.0);
        ui.painter().text(middle.center(), egui::Align2::CENTER_CENTER, text(*value), FontId::proportional(12.5), t.text);
    }
    let shown = text(*value);
    let enabled = ui.is_enabled();
    chip.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, format!("{label}, {shown}")));
    if chip.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        out.chosen = true;
    }
    let down = steps.iter().rev().find(|s| **s < *value).copied();
    let up = steps.iter().find(|s| **s > *value).copied();
    for (r, icon, name, to, key) in [(less, Icon::Minus, "Less", down, "less"), (more, Icon::Plus, "More", up, "more")] {
        let resp = ui.interact(r, id.with(key), if to.is_some() { Sense::click() } else { Sense::hover() });
        if ui.is_rect_visible(r) {
            if to.is_some() && resp.hovered() {
                ui.painter().rect_filled(r.shrink(3.0), 5.0, t.hover);
            }
            focus_ring(ui, &resp, r.shrink(3.0), 5.0);
            let ink = if to.is_some() { t.muted } else { t.muted.gamma_multiply(0.4) };
            crate::icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(8.0, 8.0)), icon, ink);
        }
        let (name, on) = (format!("{name} {label}"), to.is_some() && enabled);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, &name));
        if resp.clicked()
            && let Some(to) = to
        {
            *value = to;
            out.stepped = true;
        }
    }
    out
}

/// One of `steps` (ascending) with a − and a + either side of its value as
/// `text` writes it, the value in a fixed width so the buttons stay put. A
/// value between steps (an old setting) moves to its neighbour. `label`
/// names it for a screen reader. True when it changed.
pub fn stepper<T: Copy + PartialOrd>(ui: &mut Ui, value: &mut T, steps: &[T], label: &str, text: impl Fn(T) -> String) -> bool {
    stepper_sized(ui, value, steps, label, STEP_BUTTON, text)
}

/// [`stepper`] with − and + `side` square: a thumb's, on a touch screen.
/// The field behind them stays no taller than [`STEP_FIELD_MAX`], so the
/// targets reach past it rather than the control growing into a slab.
pub fn stepper_sized<T: Copy + PartialOrd>(ui: &mut Ui, value: &mut T, steps: &[T], label: &str, side: f32, text: impl Fn(T) -> String) -> bool {
    let t = Tokens::of(ui);
    if steps.is_empty() {
        return false;
    }
    let down = steps.iter().rev().find(|s| **s < *value).copied();
    let up = steps.iter().find(|s| **s > *value).copied();
    let mut changed = false;
    // Laid out left to right whatever the row's direction, so − comes first.
    let size = vec2(2.0 * side + STEP_VALUE_W, side);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let field = Rect::from_min_size(ui.cursor().min, size);
        let field = Rect::from_center_size(field.center(), vec2(size.x, size.y.min(STEP_FIELD_MAX)));
        ui.painter().rect_filled(field, 7.0, t.field);
        if step_button_sized(ui, Icon::Minus, &format!("Less {label}"), down.is_some(), side).clicked()
            && let Some(v) = down
        {
            *value = v;
            changed = true;
        }
        let (r, resp) = ui.allocate_exact_size(vec2(STEP_VALUE_W, side), Sense::hover());
        let shown = text(*value);
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, &shown, FontId::proportional(12.5), t.text);
        let enabled = ui.is_enabled();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, enabled, format!("{label}, {shown}")));
        if step_button_sized(ui, Icon::Plus, &format!("More {label}"), up.is_some(), side).clicked()
            && let Some(v) = up
        {
            *value = v;
            changed = true;
        }
    });
    changed
}

const STEP_BUTTON: f32 = 26.0;
const STEP_VALUE_W: f32 = 56.0;
/// The tallest a [`stepper_sized`]'s field is drawn, whatever its targets.
pub const STEP_FIELD_MAX: f32 = 36.0;

/// A − or + as a [`stepper`] draws it: quiet, filled on hover, faded when
/// `enabled` is false (the end of the range). For a control that steps
/// something else, as the speed slider's ends do.
pub fn step_button(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> Response {
    step_button_sized(ui, icon, label, enabled, STEP_BUTTON)
}

/// [`step_button`] `side` square: a thumb's, on a touch screen. Its fill on
/// hover and its glyph keep to the field a [`stepper_sized`] draws.
pub fn step_button_sized(ui: &mut Ui, icon: Icon, label: &str, enabled: bool, side: f32) -> Response {
    let t = Tokens::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(side, side), if enabled { Sense::click() } else { Sense::hover() });
    if ui.is_rect_visible(rect) {
        let lit = Rect::from_center_size(rect.center(), vec2(side.min(STEP_FIELD_MAX) - 4.0, side.min(STEP_FIELD_MAX) - 4.0));
        if enabled && (resp.hovered() || resp.is_pointer_button_down_on()) {
            ui.painter().rect_filled(lit, 5.0, t.selected);
        }
        focus_ring(ui, &resp, lit, 5.0);
        let ink = if enabled { t.text } else { t.muted.gamma_multiply(0.5) };
        let glyph = if side > STEP_BUTTON { 11.0 } else { 9.0 };
        crate::icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(glyph, glyph)), icon, ink);
    }
    let (label, on) = (label.to_owned(), enabled && ui.is_enabled());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, &label));
    resp
}

/// Accent color swatches: the preset palette plus a custom color wheel popover.
/// Shared by both apps' Appearance settings tabs.
pub fn accent_swatches(ui: &mut Ui, accent: &mut crate::theme::Accent) -> bool {
    // In order, left to right, though the row adds its control right to left.
    // Packed closer when the pane is narrow.
    let n = crate::theme::Accent::PRESETS.len() as f32 + 1.0;
    let (cell, gap) = if ui.available_width() >= n * 30.0 - 4.0 { (26.0, 4.0) } else { (24.0, 2.0) };
    let size = vec2(n * cell + (n - 1.0) * gap, cell);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| swatches(ui, accent, cell, gap, 8.5, |_| None)).inner
}

/// [`accent_swatches`] for a touch screen: each swatch larger, in a target
/// `cell` square, in as few even rows as fit the room (a phone's column
/// holds five a row).
pub fn accent_swatches_touch(ui: &mut Ui, accent: &mut crate::theme::Accent, cell: f32) -> bool {
    let n = crate::theme::Accent::PRESETS.len() + 1;
    let fit = ((ui.available_width() / cell).floor() as usize).clamp(1, n);
    let rows = n.div_ceil(fit);
    let cols = n.div_ceil(rows);
    let (grid, _) = ui.allocate_exact_size(vec2(cols as f32 * cell, rows as f32 * cell), Sense::hover());
    let at = |i: usize| Some(Rect::from_min_size(grid.min + vec2((i % cols) as f32, (i / cols) as f32) * cell, vec2(cell, cell)));
    swatches(ui, accent, cell, 0.0, 11.0, at)
}

/// The presets and the custom color, each in its own place when `at` gives
/// one for its index, or else next in `ui`'s row.
fn swatches(ui: &mut Ui, accent: &mut crate::theme::Accent, cell: f32, gap: f32, r: f32, at: impl Fn(usize) -> Option<Rect>) -> bool {
    use crate::theme::Accent;
    let dark = ui.visuals().dark_mode;
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = gap;
    let place = |ui: &mut Ui, i: usize, color, chosen, label: &str| match at(i) {
        Some(rect) => swatch(&mut ui.new_child(egui::UiBuilder::new().max_rect(rect)), cell, r, color, chosen, label),
        None => swatch(ui, cell, r, color, chosen, label),
    };
    for (i, preset) in Accent::PRESETS.into_iter().enumerate() {
        if place(ui, i, Some(preset.colors(dark).0), *accent == preset, preset.label()).clicked() && *accent != preset {
            *accent = preset;
            changed = true;
        }
    }
    let own = matches!(accent, Accent::Custom(_));
    let resp = place(ui, Accent::PRESETS.len(), own.then(|| accent.colors(dark).0), own, "Custom color…");
    let picker = egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).layout(egui::Layout::top_down(egui::Align::Min));
    picker.show(|ui| {
        ui.spacing_mut().slider_width = 240.0;
        let mut c = match *accent {
            Accent::Custom([r, g, b]) => egui::Color32::from_rgb(r, g, b),
            other => other.colors(dark).0,
        };
        if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
            *accent = Accent::Custom([c.r(), c.g(), c.b()]);
            changed = true;
        }
        ui.add_space(4.0);
        ui.set_max_width(240.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new("Made lighter or darker where needed, so text and controls stay readable in both themes.")
                    .size(11.5)
                    .color(Tokens::of(ui).muted),
            )
            .wrap(),
        );
    });
    changed
}

/// One swatch, `r` round, in a target `cell` square; the ring that marks
/// the chosen one (or a hovered one) sits 3 outside it.
fn swatch(ui: &mut Ui, cell: f32, r: f32, color: Option<egui::Color32>, chosen: bool, label: &str) -> Response {
    let t = Tokens::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(cell, cell), Sense::click());
    if ui.is_rect_visible(rect) {
        let c = rect.center();
        let p = ui.painter();
        match color {
            Some(color) => {
                p.circle_filled(c, r, color);
            }
            None => {
                let mut mesh = egui::Mesh::default();
                mesh.colored_vertex(c, egui::Color32::from_gray(if ui.visuals().dark_mode { 200 } else { 245 }));
                for k in 0..=24 {
                    let a = std::f32::consts::TAU * k as f32 / 24.0;
                    let hue = egui::ecolor::Hsva::new(k as f32 / 24.0, 0.65, 0.85, 1.0);
                    mesh.colored_vertex(c + r * vec2(a.cos(), a.sin()), hue.into());
                    if k > 0 {
                        mesh.add_triangle(0, k, k + 1);
                    }
                }
                p.add(egui::Shape::mesh(mesh));
            }
        }
        if chosen {
            p.circle_stroke(c, r + 3.0, egui::Stroke::new(1.5, t.text));
        } else if resp.hovered() {
            p.circle_stroke(c, r + 3.0, egui::Stroke::new(1.0, t.muted));
        }
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, label));
    resp.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::themed;

    #[test]
    fn two_controls_with_the_same_label_click_separately() {
        use egui_kittest::kittest::Queryable;
        let mut h = themed((0, 0), |ui, picks: &mut (usize, usize)| {
            choice(ui, &[0, 1, 2], &mut picks.0, Some(300.0), |i| ["Off", "Auto", "Album"][i].into());
            choice(ui, &[0, 1, 2], &mut picks.1, Some(300.0), |i| ["Original", "Auto", "Transcoded"][i].into());
        });
        h.run();
        h.get_all_by_label("Auto").next().expect("the first control's Auto").click();
        h.run();
        assert_eq!(h.state().1, (1, 0));
        h.get_all_by_label("Auto").nth(1).expect("the second control's Auto").click();
        h.run();
        assert_eq!(h.state().1, (1, 1));
    }

    #[test]
    fn a_touch_stepper_has_a_thumbs_ends_and_still_steps() {
        use egui_kittest::kittest::Queryable;
        let mut h = themed(15u32, |ui, v| {
            stepper_sized(ui, v, &[5, 10, 15, 30], "skip", 44.0, |v| format!("{v} s"));
        });
        h.run();
        for end in ["Less skip", "More skip"] {
            let r = h.get_by_label(end).rect();
            assert!(r.width() >= 44.0 && r.height() >= 44.0, "{end}: {r:?}");
        }
        h.get_by_label("Less skip").click();
        h.run();
        assert_eq!(h.state().1, 10);
    }

    #[test]
    fn a_touch_segmented_pill_reaches_a_thumbs_height_and_picks() {
        use egui_kittest::kittest::Queryable;
        let mut h = themed(None, |ui, picked: &mut Option<usize>| {
            if let Some(i) = segmented_wide_touch(ui, &["1×", "1.5×", "2×"], 0, 240.0) {
                *picked = Some(i);
            }
        });
        h.run();
        let seg = h.get_by_label("1.5×").rect();
        assert!(seg.height() >= super::super::TOUCH_TARGET, "{seg:?}");
        h.get_by_label("2×").click();
        h.run();
        assert_eq!(h.state().1, Some(2));
    }

    #[test]
    fn a_stepper_moves_to_the_next_step_and_stops_at_the_ends() {
        use egui_kittest::kittest::Queryable;
        let mut h = themed(15u32, |ui, v| {
            stepper(ui, v, &[5, 10, 15, 30], "skip", |v| format!("{v} s"));
        });
        h.run();
        h.get_by_label("skip, 15 s");
        h.get_by_label("More skip").click();
        h.run();
        assert_eq!(h.state().1, 30);
        h.get_by_label("More skip").click();
        h.run();
        assert_eq!(h.state().1, 30, "the last step is the most");
        for _ in 0..5 {
            h.get_by_label("Less skip").click();
            h.run();
        }
        assert_eq!(h.state().1, 5, "and the first the least");
    }

    #[test]
    fn a_value_between_steps_moves_to_its_neighbour() {
        use egui_kittest::kittest::Queryable;
        let mut h = themed(7u32, |ui, v| {
            stepper(ui, v, &[5, 10, 15], "skip", |v| format!("{v} s"));
        });
        h.run();
        h.get_by_label("skip, 7 s");
        h.get_by_label("More skip").click();
        h.run();
        assert_eq!(h.state().1, 10);
        h.state_mut().1 = 7;
        h.run();
        h.get_by_label("Less skip").click();
        h.run();
        assert_eq!(h.state().1, 5);
    }

    #[test]
    fn a_stepper_chip_steps_without_choosing_and_chooses_from_its_middle() {
        use egui_kittest::kittest::Queryable;
        let mut h = themed((40u32, 0u32), |ui, (minutes, chosen): &mut (u32, u32)| {
            if stepper_chip(ui, minutes, &[30, 40, 45], 120.0, "custom timer", |m| format!("{m} min")).chosen {
                *chosen += 1;
            }
        });
        h.run();
        h.get_by_label("More custom timer").click();
        h.run();
        assert_eq!(h.state().1, (45, 0), "a step isn't a choice");
        h.get_by_label("More custom timer").click();
        h.run();
        assert_eq!(h.state().1, (45, 0), "the last step is the most");
        h.get_by_label("Less custom timer").click();
        h.run();
        h.get_by_label("custom timer, 40 min").click();
        h.run();
        assert_eq!(h.state().1, (40, 1));
    }

    #[test]
    fn a_chip_says_whether_it_is_the_one_chosen() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = themed(None::<usize>, |ui, picked| {
            for (i, text) in ["5 min", "15 min"].into_iter().enumerate() {
                if choice_chip(ui, text, i == 1, Some(60.0)).clicked() {
                    *picked = Some(i);
                }
            }
        });
        h.run();
        let toggled = |h: &egui_kittest::Harness<'_, _>, label| h.get_by_label(label).accesskit_node().toggled();
        assert_eq!(toggled(&h, "15 min"), Some(egui::accesskit::Toggled::True));
        assert_eq!(toggled(&h, "5 min"), Some(egui::accesskit::Toggled::False));
        h.get_by_label("5 min").click();
        h.run();
        assert_eq!(h.state().1, Some(0));
    }
}
