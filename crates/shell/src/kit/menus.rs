//! Popovers and what goes in them: [`popover`] (or [`popover_at`]) opens one
//! in the theme's frame; [`padded`] lines a block up with its rows;
//! [`popover_title`], [`popover_rule`], [`menu_row`] (a command),
//! [`check_row`] (one of a set of choices, checked when it's the one, or
//! [`nested_check_row`], one nested under the row above it with a count at
//! its end), [`info_row`] (a fact) and [`switch_row`] (a setting that's on or
//! off; [`switch_row_sized`] at a thumb's height); and the [`menu_label`]
//! (or [`menu_label_sized`]) and [`menu_heading`] that open a menu. The
//! command and choice rows are a thumb's height in a pass the app draws
//! for a touch screen ([`super::set_touch`]), wherever the menu is opened;
//! so are the plain buttons of a [`menu`] or a [`context_menu`] (and of a
//! submenu whose contents go through [`menu_body`]).

use super::controls::switch;
use super::focus_ring;
use crate::theme::{Tokens, semibold};
use egui::{Color32, FontId, Rect, Response, Sense, Ui, vec2};

/// A row in a popover menu, hovered as a sidebar row is. True when chosen,
/// and the menu closes.
pub fn menu_row(ui: &mut Ui, label: &str) -> bool {
    let t = Tokens::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), menu_row_h(ui)), Sense::click());
    if ui.is_rect_visible(rect) {
        if lit(ui, &resp) {
            ui.painter().rect_filled(rect, 5.0, t.hover);
        }
        focus_ring(ui, &resp, rect.shrink(2.0), 3.0);
        ui.painter().text(egui::pos2(rect.left() + 8.0, rect.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(13.0), t.text);
    }
    let label = label.to_owned();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, &label));
    if resp.clicked() {
        ui.close();
        return true;
    }
    false
}

/// One of a set of choices in a popover menu (an order, a mode): a check in
/// a gutter at its left when it's the current one, so the labels line up
/// whichever is. True when chosen, and the menu closes.
pub fn check_row(ui: &mut Ui, label: &str, checked: bool) -> bool {
    check_row_with(ui, label, checked, 0.0, None)
}

/// A [`check_row`] for a choice that belongs to the row above it (an
/// account's libraries under the account): the check and label moved in by
/// `indent`, and `count` (how many things the choice holds) muted at the
/// right end. The label gives way to the count.
pub fn nested_check_row(ui: &mut Ui, label: &str, count: Option<&str>, checked: bool, indent: f32) -> bool {
    check_row_with(ui, label, checked, indent, Some(count.unwrap_or_default()))
}

fn check_row_with(ui: &mut Ui, label: &str, checked: bool, indent: f32, count: Option<&str>) -> bool {
    let t = Tokens::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), menu_row_h(ui)), Sense::click());
    if ui.is_rect_visible(rect) {
        if lit(ui, &resp) {
            ui.painter().rect_filled(rect, 5.0, t.hover);
        }
        focus_ring(ui, &resp, rect.shrink(2.0), 3.0);
        let left = rect.left() + indent;
        if checked {
            let mark = Rect::from_center_size(egui::pos2(left + POPOVER_PAD + 6.0, rect.center().y), vec2(11.0, 11.0));
            crate::icons::paint(ui.painter(), mark, crate::icons::Icon::Check, t.text);
        }
        let at = egui::pos2(left + POPOVER_PAD + CHECK_GUTTER, rect.center().y);
        match count {
            None => {
                ui.painter().text(at, egui::Align2::LEFT_CENTER, label, FontId::proportional(13.0), t.text);
            }
            Some(count) => {
                let right = rect.right() - POPOVER_PAD;
                let n = ui.painter().layout_no_wrap(count.to_owned(), FontId::proportional(12.0), t.muted);
                let room = right - at.x - if count.is_empty() { 0.0 } else { n.size().x + 12.0 };
                let g = super::text::elide(ui, label, FontId::proportional(13.0), t.text, room.max(0.0));
                ui.painter().galley(egui::pos2(at.x, at.y - g.size().y / 2.0), g, t.text);
                ui.painter().galley(egui::pos2(right - n.size().x, at.y - n.size().y / 2.0), n, t.muted);
            }
        }
    }
    let label = label.to_owned();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::MenuItem, true, checked, &label));
    if resp.clicked() {
        ui.close();
        return true;
    }
    false
}

/// A [`menu_row`]'s and a [`check_row`]'s height on the desktop.
pub const MENU_ROW_H: f32 = 24.0;

/// A menu row's height this pass: the desktop's, or a thumb's while the
/// app draws for a touch screen ([`super::set_touch`]).
fn menu_row_h(ui: &Ui) -> f32 {
    if super::touch(ui.ctx()) { super::TOUCH_TARGET } else { MENU_ROW_H }
}

/// Whether a menu row is lit: hovered, or on a touch screen (where nothing
/// hovers) held down.
fn lit(ui: &Ui, resp: &Response) -> bool {
    resp.hovered() || (super::touch(ui.ctx()) && resp.is_pointer_button_down_on())
}

/// The room a [`check_row`] keeps at its left for the check.
const CHECK_GUTTER: f32 = 20.0;

/// How far a popover's text sits in from its frame's edge, on top of the
/// frame's own margin: Ond's popovers line their text up 8 in, and their menu
/// rows run the full width with their labels 8 in.
pub const POPOVER_PAD: f32 = 8.0;

/// A popover under `anchor`, `width` wide: the frame the theme gives every
/// menu, closed by a click outside it, its rows set tight (they space
/// themselves). Rows ([`menu_row`], [`info_row`], [`popover_title`]) inset
/// their own text; anything else goes in [`padded`].
pub fn popover<R>(anchor: &Response, width: f32, body: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    popover_at(anchor, width, egui::RectAlign::BOTTOM_START, body)
}

/// [`popover`] placed by `align`: `TOP_START` opens up from a control at the
/// foot of the window.
pub fn popover_at<R>(anchor: &Response, width: f32, align: egui::RectAlign, body: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    egui::Popup::menu(anchor)
        .align(align)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(width)
        .show(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            let content = |ui: &mut Ui| {
                ui.add_space(6.0);
                let out = body(ui);
                ui.add_space(4.0);
                out
            };
            if super::touch(ui.ctx()) {
                // Thumb-sized rows can run past the foot of a phone on its side.
                let height = ui.ctx().content_rect().height() - egui::Frame::menu(ui.style()).total_margin().sum().y;
                // The popup initially guesses a smaller height. Let it
                // grow to its contents before imposing the screen limit.
                ui.set_max_height(height.max(1.0));
                egui::ScrollArea::vertical().show(ui, content).inner
            } else {
                content(ui)
            }
        })
        .map(|r| r.inner)
}

/// A touch menu's width: the same for each, with room for a song's title.
const TOUCH_MENU_W: f32 = 248.0;

/// The menu of plain buttons under `anchor`, opened by a click on it. In a
/// pass drawn for a touch screen its buttons are a thumb's height and it
/// scrolls if the window is too short for them (see [`menu_body`]).
pub fn menu(anchor: &Response, body: impl FnOnce(&mut Ui)) {
    egui::Popup::menu(anchor).show(|ui| menu_body(ui, body));
}

/// [`menu`] opened by a right-click (a long press) on `anchor`.
pub fn context_menu(anchor: &Response, body: impl FnOnce(&mut Ui)) {
    egui::Popup::context_menu(anchor).show(|ui| menu_body(ui, body));
}

/// What goes in an egui menu (or a submenu) of plain buttons: drawn as it is
/// with a pointer, and with targets a thumb can hit on a touch screen.
pub fn menu_body(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    if !super::touch(ui.ctx()) {
        return body(ui);
    }
    let screen = ui.ctx().content_rect();
    ui.set_width(TOUCH_MENU_W.min(screen.width() - 48.0));
    ui.set_max_height((screen.height() - egui::Frame::menu(ui.style()).total_margin().sum().y).max(1.0));
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.spacing_mut().interact_size.y = super::TOUCH_TARGET;
        ui.spacing_mut().button_padding.x = 10.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        body(ui);
    });
}

/// `body` in a column inset by [`POPOVER_PAD`] on both sides, so it lines up
/// with a popover's rows.
pub fn padded<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width() - 2.0 * POPOVER_PAD;
    ui.horizontal(|ui| {
        ui.add_space(POPOVER_PAD);
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            body(ui)
        })
        .inner
    })
    .inner
}

/// A popover's title: 13 pt semibold, inset as its rows are, with
/// `trailing` (a status, a value) muted at the right end when there is one.
pub fn popover_title(ui: &mut Ui, title: &str, trailing: Option<&str>) {
    let t = Tokens::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let rect = rect.shrink2(vec2(POPOVER_PAD, 0.0));
    let p = ui.painter();
    p.text(rect.left_center(), egui::Align2::LEFT_CENTER, title, FontId::new(13.0, semibold()), t.text);
    if let Some(trailing) = trailing {
        p.text(rect.right_center(), egui::Align2::RIGHT_CENTER, trailing, FontId::proportional(12.0), t.muted);
    }
}

/// A hairline across a popover, with `space` above and below it.
pub fn popover_rule(ui: &mut Ui, space: f32) {
    let t = Tokens::of(ui);
    ui.add_space(space);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, t.hairline));
    ui.add_space(space);
}

/// A label and value in a popover (the server's): the label muted in a
/// fixed column, so values line up.
pub fn info_row(ui: &mut Ui, label: &str, value: &str, color: egui::Color32) {
    let t = Tokens::of(ui);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 20.0), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, label, FontId::proportional(12.0), t.muted);
        ui.add(egui::Label::new(egui::RichText::new(value).size(12.0).color(color)).truncate());
    });
}

/// A row in a popover with `label` at the left and a [`switch`] at the right,
/// both inset as the popover's rows are, the whole row a target. True when it changed.
pub fn switch_row(ui: &mut Ui, label: &str, on: &mut bool) -> bool {
    switch_row_sized(ui, label, on, SWITCH_ROW_H)
}

/// A [`switch_row`]'s height.
pub const SWITCH_ROW_H: f32 = 30.0;

/// [`switch_row`] `height` tall, lit while pressed: a thumb's, on a touch
/// screen.
pub fn switch_row_sized(ui: &mut Ui, label: &str, on: &mut bool, height: f32) -> bool {
    let t = Tokens::of(ui);
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    if row.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 5.0, t.hover);
    }
    let rect = rect.shrink2(vec2(POPOVER_PAD, 0.0));
    ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, label, FontId::proportional(13.0), t.text);
    let mut sw = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
    let flipped = switch(&mut sw, on, label).changed();
    if row.clicked() {
        *on = !*on;
        return true;
    }
    flipped
}

/// A section heading that opens a menu (a sidebar's heading that picks
/// what the sidebar shows): the heading's small semibold muted text, cut to
/// fit `width`, then a small chevron, hovered as a row is and held lit
/// while its menu is open. `height` is the heading line's.
pub fn menu_heading(ui: &mut Ui, text: &str, width: f32, height: f32) -> Response {
    let t = Tokens::of(ui);
    let font = FontId::new(11.0, semibold());
    let g = super::text::elide(ui, text, font, t.muted, (width - HEADING_CHEVRON_ROOM - 8.0).max(0.0));
    let (rect, resp) = ui.allocate_exact_size(vec2((g.size().x + 8.0 + HEADING_CHEVRON_ROOM).min(width), height), Sense::click());
    if ui.is_rect_visible(rect) {
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
        let fill = if resp.is_pointer_button_down_on() || open {
            t.selected
        } else if resp.hovered() {
            t.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 5.0, fill);
        focus_ring(ui, &resp, rect, 5.0);
        let text_w = g.size().x;
        ui.painter().galley(egui::pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), g, t.muted);
        let chev = Rect::from_center_size(egui::pos2(rect.left() + 8.0 + text_w + 4.0 + 4.0, rect.center().y + 0.5), vec2(8.0, 8.0));
        crate::icons::paint(ui.painter(), chev, crate::icons::Icon::ChevronDown, t.muted);
    }
    let label = text.to_owned();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    resp
}

/// What a [`menu_heading`]'s chevron takes after its text: the gap, the
/// chevron, and the room after it.
const HEADING_CHEVRON_ROOM: f32 = 18.0;

/// A quiet button that opens a menu: its text and a small chevron, hugging
/// its content.
pub fn menu_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    menu_label_sized(ui, text, color, 24.0)
}

/// [`menu_label`] `height` tall, lit while pressed: a thumb's, on a touch
/// screen. The text and chevron stay their size.
pub fn menu_label_sized(ui: &mut Ui, text: &str, color: Color32, height: f32) -> Response {
    let t = Tokens::of(ui);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(12.0), color);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, height), Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() || resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, 6.0, t.hover);
        }
        ui.painter().galley(egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, color);
        let chev = Rect::from_center_size(egui::pos2(rect.right() - 10.0, rect.center().y + 1.0), vec2(8.0, 8.0));
        crate::icons::paint(ui.painter(), chev, crate::icons::Icon::ChevronDown, t.muted);
    }
    let label = text.to_owned();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::themed;

    #[test]
    fn a_check_row_says_whether_it_is_the_current_choice_and_reports_a_click() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = themed(None, |ui, picked: &mut Option<usize>| {
            for (i, label) in ["Title", "Author"].into_iter().enumerate() {
                if check_row(ui, label, i == 1) {
                    *picked = Some(i);
                }
            }
        });
        h.run();
        let checked = |label: &str| h.get_by_label(label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        assert!(checked("Author") && !checked("Title"));
        h.get_by_label("Title").click();
        h.run();
        assert_eq!(h.state().1, Some(0));
    }

    #[test]
    fn a_nested_check_row_names_its_choice_and_reports_a_click() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = themed(None, |ui, picked: &mut Option<usize>| {
            for (i, (label, count)) in [("All libraries", None), ("Kids", Some("3"))].into_iter().enumerate() {
                if nested_check_row(ui, label, count, i == 0, 18.0) {
                    *picked = Some(i);
                }
            }
        });
        h.run();
        let checked = |label: &str| h.get_by_label(label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        assert!(checked("All libraries") && !checked("Kids"));
        h.get_by_label("Kids").click();
        h.run();
        assert_eq!(h.state().1, Some(1));
    }

    #[test]
    fn menu_rows_are_a_thumbs_height_in_a_touch_pass_and_the_desktops_otherwise() {
        use egui_kittest::kittest::Queryable;
        for touch in [false, true] {
            let mut h = themed((), move |ui, _| {
                if touch {
                    crate::kit::set_touch(ui.ctx());
                }
                menu_row(ui, "Start over");
                check_row(ui, "Title", true);
                nested_check_row(ui, "Kids", Some("3"), false, 18.0);
            });
            h.run();
            let want = if touch { crate::kit::TOUCH_TARGET } else { MENU_ROW_H };
            for label in ["Start over", "Title", "Kids"] {
                assert_eq!(h.get_by_label(label).rect().height(), want, "{label}, touch {touch}");
            }
        }
    }

    #[test]
    fn a_touch_pass_lasts_the_one_pass() {
        let mut h = themed(Vec::new(), |ui, seen: &mut Vec<bool>| {
            if seen.is_empty() {
                crate::kit::set_touch(ui.ctx());
            }
            seen.push(crate::kit::touch(ui.ctx()));
        });
        h.run_steps(2);
        let seen = &h.state().1;
        assert!(seen.first() == Some(&true) && seen.last() == Some(&false), "{seen:?}");
    }

    #[test]
    fn a_menu_heading_is_a_named_button_no_wider_than_its_room() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = themed(0.0, |ui, w: &mut f32| *w = menu_heading(ui, "A library with a very long name indeed", 120.0, 22.0).rect.width());
        h.run();
        assert_eq!(h.get_by_label("A library with a very long name indeed").accesskit_node().role(), egui::accesskit::Role::Button);
        assert!(h.state().1 <= 120.0);
    }

    #[test]
    fn a_switch_row_flips_from_its_label_as_well_as_its_switch() {
        use egui_kittest::kittest::Queryable;
        let mut h = themed((false, 0), |ui, (on, changes): &mut (bool, u32)| {
            if switch_row(ui, "Skip silence", on) {
                *changes += 1;
            }
        });
        h.run();
        h.get_by_label("Skip silence").click();
        h.run();
        assert_eq!(h.state().1, (true, 1), "the switch flips once");
        let row = h.get_by_label("Skip silence").rect();
        let at = egui::pos2(row.left() - 120.0, row.center().y);
        h.hover_at(at);
        h.drag_at(at);
        h.drop_at(at);
        h.run();
        assert_eq!(h.state().1, (false, 2), "and so does the row's text");
    }
}
