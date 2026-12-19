//! The full window's columns: how wide the sidebar and the queue column are
//! (the user drags their inner edges), and which of them fit at a given
//! window width. The content between them always keeps room to breathe.

use super::phone::{BAR_H, PAGE_TOP};
use crate::theme::Tokens;
use egui::{CursorIcon, Id, Rect, Sense, Stroke, Ui, pos2};

pub const LEFT_DEFAULT: f32 = 216.0;
pub const LEFT_MIN: f32 = 180.0;
pub const LEFT_MAX: f32 = 360.0;
pub const RIGHT_DEFAULT: f32 = 320.0;
pub const RIGHT_MIN: f32 = 280.0;
pub const RIGHT_MAX: f32 = 520.0;
/// The content keeps at least this much with the queue docked beside it…
const DOCKED_CONTENT_MIN: f32 = 564.0;
/// …and this much before the sidebar gives way to the icon rail.
const RAIL_CONTENT_MIN: f32 = 604.0;

/// The column widths the user chose (clamped to their ranges).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    pub left: f32,
    pub right: f32,
}

impl Default for Columns {
    fn default() -> Self {
        Self { left: LEFT_DEFAULT, right: RIGHT_DEFAULT }
    }
}

impl Columns {
    /// From saved widths; anything missing or out of range is mended.
    pub fn restore(left: Option<f32>, right: Option<f32>) -> Self {
        Self { left: clamp_left(left.unwrap_or(LEFT_DEFAULT)), right: clamp_right(right.unwrap_or(RIGHT_DEFAULT)) }
    }

    /// What fits in a window `width` wide.
    pub fn plan(&self, width: f32) -> Plan {
        let rail = width < self.left + RAIL_CONTENT_MIN;
        let left = if rail { None } else { Some(self.left) };
        let queue_docked = width >= self.left + self.right + DOCKED_CONTENT_MIN;
        Plan { left, queue_docked }
    }

    /// The widest the sidebar may get by dragging in a window `width` wide,
    /// keeping a docked queue docked.
    pub fn left_limit(&self, width: f32, queue_docked: bool) -> f32 {
        let others = if queue_docked { self.right + DOCKED_CONTENT_MIN } else { RAIL_CONTENT_MIN };
        clamp_left((width - others).max(LEFT_MIN))
    }

    /// The widest the queue column may get by dragging, staying docked.
    pub fn right_limit(&self, width: f32) -> f32 {
        clamp_right((width - self.left - DOCKED_CONTENT_MIN).max(RIGHT_MIN))
    }
}

/// The columns shown at one window width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    /// The full sidebar's width, or `None` for the icon rail.
    pub left: Option<f32>,
    /// The queue sits beside the content (else it's a sheet over it).
    pub queue_docked: bool,
}

pub fn clamp_left(w: f32) -> f32 {
    w.clamp(LEFT_MIN, LEFT_MAX)
}

pub fn clamp_right(w: f32) -> f32 {
    w.clamp(RIGHT_MIN, RIGHT_MAX)
}

/// What happened at a column edge this frame.
#[derive(Debug, Default, Clone, Copy)]
pub struct Drag {
    /// Horizontal pointer movement while dragging.
    pub dx: f32,
    /// Double-clicked: back to the default width.
    pub reset: bool,
}

/// A draggable column edge at `x`, from `top` to `bottom`: a few points wide,
/// a resize cursor, and a hairline that lights up on hover.
pub fn edge_handle(ui: &Ui, id: Id, x: f32, top: f32, bottom: f32) -> Drag {
    let rect = Rect::from_x_y_ranges(x - 3.0..=x + 3.0, top..=bottom);
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let active = resp.hovered() || resp.dragged();
    if active {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        let t = Tokens::of(ui);
        let color = if resp.dragged() { t.accent.gamma_multiply(0.8) } else { t.muted.gamma_multiply(0.6) };
        // Painted after the columns, so it lies over their edge.
        ui.painter().line_segment([pos2(x, top), pos2(x, bottom)], Stroke::new(2.0, color));
    }
    Drag { dx: if resp.dragged() { resp.drag_delta().x } else { 0.0 }, reset: resp.double_clicked() }
}

/// How far a page's scroll area reaches into the content column's right
/// margin. The scroll bar sits in that gutter, between the content and the
/// next column, and the content keeps the right edge the headings have.
pub const GUTTER: f32 = 20.0;

/// Runs `add` in a ui that reaches [`GUTTER`] into the right margin. Give the
/// scroll area inside `.content_margin(gutter())` so its content stays put.
pub fn into_gutter<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut rect = ui.available_rect_before_wrap();
    rect.max.x += gutter_w(ui);
    if shell::kit::touch(ui.ctx()) && starts_at(rect.top(), PAGE_TOP) {
        rect.min.y -= f32::from(PAGE_TOP);
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), add).inner
}

/// Draws `add` in `rect` without growing `ui` by it, for a touch target that
/// reaches past the content's edge so its glyph lines up with it.
pub fn hang(ui: &mut Ui, salt: &str, rect: egui::Rect, add: impl FnOnce(&mut Ui)) {
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    add(&mut ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(rect).layout(layout)));
}

/// [`GUTTER`], or as much of it as the compact layout's margins have.
pub fn gutter_w(ui: &Ui) -> f32 {
    if shell::kit::touch(ui.ctx()) { f32::from(shell::phone::MARGIN_X) } else { GUTTER }
}

/// A scroll area's content margin that keeps its content out of the gutter.
pub fn gutter(ui: &Ui) -> egui::Margin {
    let top = if shell::kit::touch(ui.ctx()) && starts_at(ui.cursor().top(), 0) { PAGE_TOP } else { 0 };
    egui::Margin { right: gutter_w(ui) as i8, top, ..Default::default() }
}

/// Whether `y` is `below` under the compact layout's bar: the top of a page.
fn starts_at(y: f32, below: i8) -> bool {
    (y - BAR_H - f32::from(below)).abs() < 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_widths_are_mended() {
        assert_eq!(Columns::restore(None, None), Columns::default());
        let c = Columns::restore(Some(50.0), Some(9_000.0));
        assert_eq!((c.left, c.right), (LEFT_MIN, RIGHT_MAX));
        let c = Columns::restore(Some(250.0), Some(400.0));
        assert_eq!((c.left, c.right), (250.0, 400.0));
    }

    #[test]
    fn default_widths_keep_the_old_breakpoints() {
        let c = Columns::default();
        assert!(c.plan(1100.0).queue_docked);
        assert!(!c.plan(1099.0).queue_docked);
        assert_eq!(c.plan(820.0).left, Some(LEFT_DEFAULT));
        assert_eq!(c.plan(819.0).left, None);
    }

    #[test]
    fn wider_columns_give_way_sooner() {
        let c = Columns { left: 300.0, right: 480.0 };
        assert!(!c.plan(1300.0).queue_docked);
        assert!(c.plan(1344.0).queue_docked);
        assert_eq!(c.plan(903.0).left, None);
    }

    #[test]
    fn dragging_never_squeezes_the_content() {
        let c = Columns::default();
        // 1200 wide: the queue may only grow until the content hits its minimum.
        assert_eq!(c.right_limit(1200.0), 1200.0 - LEFT_DEFAULT - DOCKED_CONTENT_MIN);
        assert_eq!(c.right_limit(3000.0), RIGHT_MAX);
        assert_eq!(c.right_limit(900.0), RIGHT_MIN);
        assert_eq!(c.left_limit(1200.0, true), LEFT_MIN.max(1200.0 - RIGHT_DEFAULT - DOCKED_CONTENT_MIN));
        assert_eq!(c.left_limit(3000.0, false), LEFT_MAX);
    }
}
