//! Sheets over the window: the [`sheet_frame`] they're drawn in, the
//! [`sheet_header`] with its ×, a [`confirm`] that asks before something
//! that can't be taken back, and the one [`shortcuts_sheet`] both apps fill
//! with their own keys (and the [`fade_below`] it scrolls with). The × and
//! a question's answers are a thumb's size in a pass the app draws for a
//! touch screen ([`super::set_touch`]).

use crate::icons::Icon;
use crate::theme::{Tokens, semibold};
use egui::{FontId, Ui, vec2};

/// The frame every sheet over the window is drawn in (a dialog, the
/// keyboard shortcuts): the popup's fill, stroke and shadow, rounder, with
/// room inside.
pub fn sheet_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin::same(20)).corner_radius(12)
}

/// A sheet's heading: its title at 15 pt, and a × at the right end that
/// closes it (as Esc does). True when the × was clicked.
pub fn sheet_header(ui: &mut Ui, title: &str) -> bool {
    let t = Tokens::of(ui);
    let mut close = false;
    // A thumb's × on a touch screen; the heading's line grows to hold it.
    let side = if super::touch(ui.ctx()) { super::TOUCH_TARGET } else { 24.0 };
    ui.horizontal(|ui| {
        ui.set_height(side);
        ui.label(egui::RichText::new(title).font(FontId::new(15.0, semibold())).color(t.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = crate::icons::sized_button(ui, Icon::Close, &crate::keys::shown("Close (esc)"), vec2(side, side), 10.0, Some(t.muted)).clicked();
        });
    });
    close
}

/// A dialog's width.
pub const DIALOG_W: f32 = 340.0;

/// How wide a question is this pass, for [`confirm_in`] and [`ask_in`]:
/// [`DIALOG_W`], or on a touch screen ([`super::touch`]) what a phone's
/// window leaves inside the sheet's frame with the page showing either side.
pub fn dialog_w(ctx: &egui::Context) -> f32 {
    if super::touch(ctx) { DIALOG_W.min(ctx.content_rect().width() - 72.0) } else { DIALOG_W }
}

/// A question in a sheet: `title`, what happens in `body`, and Cancel beside
/// the red `verb`, which ⏎ answers too. `Some(true)` for `verb`,
/// `Some(false)` for Cancel.
pub fn confirm(ui: &mut Ui, title: &str, body: &str, verb: &str) -> Option<bool> {
    confirm_in(ui, DIALOG_W, title, body, verb)
}

/// [`confirm`] in a dialog `width` wide, for a window narrower than [`DIALOG_W`].
pub fn confirm_in(ui: &mut Ui, width: f32, title: &str, body: &str, verb: &str) -> Option<bool> {
    question(ui, width, title, body, verb, true)
}

/// An offer in a sheet: as [`confirm`], but `verb` is the filled
/// [`primary`](super::primary), for a question whose yes loses nothing
/// (making a copy, carrying on).
pub fn ask(ui: &mut Ui, title: &str, body: &str, verb: &str) -> Option<bool> {
    ask_in(ui, DIALOG_W, title, body, verb)
}

/// [`ask`] in a dialog `width` wide, as [`confirm_in`].
pub fn ask_in(ui: &mut Ui, width: f32, title: &str, body: &str, verb: &str) -> Option<bool> {
    question(ui, width, title, body, verb, false)
}

/// [`confirm`] and [`ask`]: the verb in red when it can't be undone.
fn question(ui: &mut Ui, width: f32, title: &str, body: &str, verb: &str, danger: bool) -> Option<bool> {
    let t = Tokens::of(ui);
    ui.set_width(width);
    ui.label(egui::RichText::new(title).font(FontId::new(15.0, semibold())).color(t.text));
    ui.add_space(6.0);
    ui.add(egui::Label::new(egui::RichText::new(body).size(12.0).color(t.muted)).wrap());
    ui.add_space(18.0);
    let enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let mut answer = None;
    // The answers at a thumb's height on a touch screen, as wide as their words.
    let size = super::touch(ui.ctx()).then_some(vec2(0.0, super::TOUCH_TARGET));
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let yes = match (danger, size) {
                (true, None) => super::danger(ui, verb),
                (true, Some(size)) => super::danger_sized(ui, verb, size),
                (false, None) => super::primary(ui, None, verb),
                (false, Some(size)) => super::primary_sized(ui, None, verb, size),
            };
            if yes.clicked() || enter {
                answer = Some(true);
            }
            ui.add_space(4.0);
            let cancel = match size {
                None => super::secondary(ui, "Cancel"),
                Some(size) => super::secondary_sized(ui, "Cancel", size),
            };
            if cancel.clicked() {
                answer = Some(false);
            }
        });
    });
    answer
}

/// One group in the [`shortcuts_sheet`]: its name, and each row's
/// description and the keys that do it, as the platform's keys are written
/// before [`crate::keys::shown`].
pub struct ShortcutGroup<'a> {
    pub name: &'a str,
    pub rows: Vec<(&'a str, &'a [&'a str])>,
}

/// A shortcuts column's width, and the room between columns.
const SHORTCUT_COL_W: f32 = 260.0;
const SHORTCUT_GAP: f32 = 32.0;
/// A shortcut row's height.
const SHORTCUT_ROW_H: f32 = 22.0;

/// The keyboard shortcuts (⌘/): `groups` in balanced columns, as many as
/// the window has room for within `columns`. It's sized to fit; only a
/// really short window scrolls, with a soft fade at the bottom. Its heading
/// carries a clickable × (as [`sheet_header`]); true when it was clicked.
pub fn shortcuts_sheet(ui: &mut Ui, groups: &[ShortcutGroup<'_>], columns: std::ops::RangeInclusive<usize>) -> bool {
    let t = Tokens::of(ui);
    let screen = ui.ctx().content_rect();
    let fits = |n: usize| screen.width() >= SHORTCUT_COL_W * n as f32 + SHORTCUT_GAP * (n - 1) as f32 + 120.0;
    let cols = columns.clone().rev().find(|&n| n > 0 && fits(n)).unwrap_or(*columns.start()).max(1);
    let width = SHORTCUT_COL_W * cols as f32 + SHORTCUT_GAP * (cols - 1) as f32;
    ui.set_width(width);
    let close = sheet_header(ui, "Keyboard shortcuts");
    ui.add_space(16.0);
    let split = balance(groups, cols);
    let column = |ui: &mut Ui, groups: &[&ShortcutGroup<'_>]| {
        ui.vertical(|ui| {
            ui.set_width(SHORTCUT_COL_W);
            for (gi, group) in groups.iter().enumerate() {
                if gi > 0 {
                    ui.add_space(16.0);
                }
                super::section(ui, group.name);
                ui.add_space(6.0);
                for (label, keys) in &group.rows {
                    ui.horizontal(|ui| {
                        ui.set_height(SHORTCUT_ROW_H);
                        ui.label(egui::RichText::new(*label).size(13.0).color(t.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for k in keys.iter().rev() {
                                super::key_cap(ui, &crate::keys::shown(k));
                            }
                        });
                    });
                }
            }
        });
    };
    // Up to ~85% of the window (less the title and the frame's padding).
    let max_h = (screen.height() * 0.85 - 80.0).max(200.0);
    // The modal's area only offers the height it had last frame, so ask for
    // the columns' full height outright (capped), or it never grows to fit.
    let tallest = split.iter().map(|c| c.iter().map(|g| group_height(g)).sum::<f32>()).fold(0.0, f32::max);
    let out = egui::ScrollArea::vertical().max_height(max_h).min_scrolled_height(tallest.min(max_h)).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            for (k, groups) in split.iter().enumerate() {
                if k > 0 {
                    ui.add_space(SHORTCUT_GAP);
                }
                column(ui, groups);
            }
        });
    });
    fade_below(ui, &out);
    close
}

/// When a scroll area has more below, its last rows fade into the sheet, so
/// it's plain there's more.
pub fn fade_below<R>(ui: &Ui, out: &egui::scroll_area::ScrollAreaOutput<R>) {
    fade_below_into(ui, out, ui.visuals().window_fill);
}

/// Like [`fade_below`], fading into a specific surface color `bg` (such as a
/// sidebar or panel background that differs from `window_fill`).
pub fn fade_below_into<R>(ui: &Ui, out: &egui::scroll_area::ScrollAreaOutput<R>, bg: egui::Color32) {
    let inner = out.inner_rect;
    let hidden_below = out.content_size.y - (out.state.clamped_offset().y + inner.height());
    if hidden_below > 1.0 {
        let fade = egui::Rect::from_min_max(egui::pos2(inner.left(), inner.bottom() - 28.0), inner.max);
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(fade.left_top(), bg.gamma_multiply(0.0));
        mesh.colored_vertex(fade.right_top(), bg.gamma_multiply(0.0));
        mesh.colored_vertex(fade.left_bottom(), bg);
        mesh.colored_vertex(fade.right_bottom(), bg);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        ui.painter().add(mesh);
    }
}

/// A group's height in the sheet: its rows plus header and gap.
fn group_height(group: &ShortcutGroup<'_>) -> f32 {
    group.rows.len() as f32 * (SHORTCUT_ROW_H + 8.0) + 44.0
}

/// Splits `groups` (in order) into `cols` columns of roughly equal height.
fn balance<'g, 'a>(groups: &'g [ShortcutGroup<'a>], cols: usize) -> Vec<Vec<&'g ShortcutGroup<'a>>> {
    let total: f32 = groups.iter().map(group_height).sum();
    let target = total / cols as f32;
    let mut out: Vec<Vec<&ShortcutGroup<'a>>> = vec![Vec::new()];
    let mut acc = 0.0;
    for (i, g) in groups.iter().enumerate() {
        let h = group_height(g);
        let left = groups.len() - i;
        let open = cols - out.len();
        // Start a new column when this one is full, or when every remaining
        // group needs a column of its own.
        if !out.last().is_some_and(Vec::is_empty) && open > 0 && (acc + h / 2.0 > target || left <= open) {
            out.push(Vec::new());
            acc = 0.0;
        }
        out.last_mut().expect("starts with a column").push(g);
        acc += h;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(sizes: &[usize]) -> Vec<ShortcutGroup<'static>> {
        const KEYS: &[&str] = &["⌘K"];
        sizes.iter().map(|&n| ShortcutGroup { name: "Group", rows: vec![("Row", KEYS); n] }).collect()
    }

    #[test]
    fn columns_keep_every_group_in_order() {
        let all = groups(&[5, 3, 6, 2, 4, 3, 7]);
        for cols in [1, 2, 3] {
            let split = balance(&all, cols);
            assert!(split.len() <= cols && split.iter().all(|c| !c.is_empty()));
            let flat: Vec<*const ShortcutGroup<'_>> = split.into_iter().flatten().map(|g| g as *const _).collect();
            let order: Vec<*const ShortcutGroup<'_>> = all.iter().map(|g| g as *const _).collect();
            assert_eq!(flat, order);
        }
    }

    #[test]
    fn an_offer_answers_yes_for_its_verb_and_no_for_cancel() {
        use egui_kittest::kittest::Queryable;
        let mut h = crate::kit::themed(None, |ui, answer: &mut Option<bool>| {
            if let Some(a) = ask(ui, "Make an Ond playlist instead?", "Ond can keep a copy.", "Make Ond playlist") {
                *answer = Some(a);
            }
        });
        h.run();
        h.get_by_label("Make Ond playlist").click();
        h.run();
        assert_eq!(h.state().1, Some(true));
        h.get_by_label("Cancel").click();
        h.run();
        assert_eq!(h.state().1, Some(false));
    }

    #[test]
    fn a_column_each_when_there_are_as_many_columns_as_groups() {
        let all = groups(&[9, 1, 1]);
        assert_eq!(balance(&all, 3).iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 1]);
    }
}
