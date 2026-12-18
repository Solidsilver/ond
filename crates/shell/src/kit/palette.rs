//! The command palette both apps search with (⌘K): a sheet anchored near
//! the top of a dimmed window, the query field with its "esc" hint, the
//! results in titled groups, each a picture over two lines with the
//! selected one's keys at its right, and a strip of key hints along the
//! foot. And the [`search_field`] in a sidebar that opens it.
//!
//! The app supplies the rows ([`PaletteRows`]): it searches when the query
//! changes, says what groups there are, and paints each row's picture. Keys
//! other than ↑ and ↓ (⏎ and whatever goes with it) are the app's, read
//! before [`palette`] is drawn, since what they do is the app's. An app
//! that searches less than everything can say so under the results
//! ([`PaletteRows::more`]), as a line that widens the search when clicked.
//!
//! In a window a phone's width the sheet becomes the whole window
//! ([`PaletteLayout::Full`]): rows a thumb can hit, a close button for
//! the "esc" hint, and no keys shown, since there may be no keyboard but
//! the one on screen. That keyboard resizes the window as it comes and
//! goes, so this layout is laid out afresh from the window every frame,
//! on a layer of its own rather than in an area that remembers last
//! frame's size (and spends its first frame measuring, invisible).

use crate::icons::{self, Icon};
use crate::theme::{Tokens, semibold};
use egui::{FontId, Rect, Sense, UiBuilder, pos2, vec2};

use super::elide;

/// The sheet's width, in a window with room for it.
const WIDTH: f32 = 640.0;
const ROW_H: f32 = 44.0;
const QUERY_H: f32 = 52.0;
const HINTS_H: f32 = 34.0;
/// A group's title line.
const GROUP_H: f32 = 24.0;
/// Room left either side in a window narrower than the sheet.
const MARGIN: f32 = 16.0;
/// The least a touch target is, on either side.
const TOUCH: f32 = 44.0;
/// The field across the top of the full-window layout.
const FULL_QUERY_H: f32 = 56.0;

/// How the palette sits in the window.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PaletteLayout {
    /// A sheet near the top of a dimmed window, with key hints: a desktop.
    #[default]
    Sheet,
    /// The whole window, made for touch: taller rows, a close button, and
    /// no keys shown.
    Full,
}

/// The sizes a layout draws its results at.
struct Metrics {
    row_h: f32,
    group_h: f32,
    tile: f32,
    title: f32,
    detail: f32,
    /// The selected row shows its keys at its right.
    keys: bool,
}

impl Metrics {
    fn of(layout: PaletteLayout) -> Self {
        match layout {
            PaletteLayout::Sheet => Metrics { row_h: ROW_H, group_h: GROUP_H, tile: 30.0, title: 13.0, detail: 12.0, keys: true },
            PaletteLayout::Full => Metrics { row_h: 60.0, group_h: 30.0, tile: 42.0, title: 15.0, detail: 13.0, keys: false },
        }
    }
}

/// What a palette keeps between frames: what's typed and which row is
/// selected.
#[derive(Debug, Default, Clone)]
pub struct PaletteState {
    pub query: String,
    /// The row selected, counted down through the groups.
    pub selected: usize,
    /// The selection moved by keyboard: scroll it into view once.
    follow: bool,
    /// The query was replaced: the cursor goes to its end.
    to_end: bool,
}

impl PaletteState {
    /// Puts `query` in the field, as if typed, with the cursor at its end
    /// and the first row selected. The app searches for it itself.
    pub fn replace_query(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
        self.follow = true;
        self.to_end = true;
    }
}

/// What a palette says: the field's placeholder, the keys along its foot,
/// and the line shown when a query finds nothing.
pub struct PaletteText<'a> {
    pub placeholder: &'a str,
    /// Written with the Mac glyphs; shown as the platform writes them.
    pub footer: &'a str,
    pub no_matches: &'a str,
}

/// One result's two lines, and the keys shown at its right while it's
/// selected (Mac glyphs, as the footer).
pub struct PaletteRow {
    pub title: String,
    pub detail: String,
    pub keys: &'static str,
    /// The dots of the sources it comes from (one, or one per copy of
    /// something more than one holds), after the detail, when the app
    /// shows more than one source at once.
    pub dots: Vec<accounts::SourceColor>,
}

/// The results an app shows in its palette.
pub trait PaletteRows {
    /// Searches again: the query changed.
    fn search(&mut self, query: &str);
    /// Each group's title and how many rows it has, in the order drawn.
    /// Groups with none are skipped.
    fn groups(&self) -> Vec<(&'static str, usize)>;
    /// Paints the `n`th row's picture (counted through the groups) in
    /// `tile`, and says what the row reads.
    fn row(&mut self, ui: &mut egui::Ui, tile: Rect, n: usize) -> PaletteRow;
    /// A muted line under the results about matches the search left out
    /// ("3 more in other libraries"); clicking it is
    /// [`PaletteOutcome::more`]. None by default.
    fn more(&self) -> Option<String> {
        None
    }
}

/// What happened in the palette this frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PaletteOutcome {
    /// A row was clicked: which, and whether ⌘ was held. It's selected.
    pub clicked: Option<(usize, bool)>,
    /// Esc, or a click outside: the palette should close.
    pub close: bool,
    /// The [`PaletteRows::more`] line was clicked.
    pub more: bool,
}

/// The palette over the window, under `id`, as a sheet. ↑ and ↓ move the
/// selection; typing searches through `rows`.
pub fn palette(ctx: &egui::Context, id: &str, text: &PaletteText, state: &mut PaletteState, rows: &mut impl PaletteRows) -> PaletteOutcome {
    palette_in(ctx, id, text, state, rows, PaletteLayout::Sheet)
}

/// The palette laid out as `layout` says; otherwise as [`palette`].
pub fn palette_in(
    ctx: &egui::Context,
    id: &str,
    text: &PaletteText,
    state: &mut PaletteState,
    rows: &mut impl PaletteRows,
    layout: PaletteLayout,
) -> PaletteOutcome {
    use egui::{Key, Modifiers};
    let (up, down) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown)));
    let n: usize = rows.groups().iter().map(|(_, n)| n).sum();
    if n > 0 {
        if down {
            state.selected = (state.selected + 1) % n;
            state.follow = true;
        }
        if up {
            state.selected = (state.selected + n - 1) % n;
            state.follow = true;
        }
    }
    match layout {
        PaletteLayout::Sheet => sheet(ctx, id, text, state, rows),
        PaletteLayout::Full => full(ctx, id, text, state, rows),
    }
}

/// The desktop's sheet.
fn sheet(ctx: &egui::Context, id: &str, text: &PaletteText, state: &mut PaletteState, rows: &mut impl PaletteRows) -> PaletteOutcome {
    // Anchored near the top so the field stays put while results grow and
    // shrink, as in Spotlight.
    let screen = ctx.content_rect();
    let top = (screen.height() * 0.12).clamp(24.0, 120.0);
    let list_max = (screen.height() * 0.72 - QUERY_H - HINTS_H).max(ROW_H * 3.0);
    // A narrow window keeps a margin either side.
    let width = WIDTH.min(screen.width() - 2.0 * MARGIN).max(240.0);
    let id = egui::Id::unique(id);
    let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top));
    let modal = egui::Modal::new(id).area(area).frame(egui::Frame::popup(&ctx.global_style()).inner_margin(0).corner_radius(12)).show(ctx, |ui| {
        let t = Tokens::of(ui);
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        let esc_clicked = query_field(ui, &t, text.placeholder, width, state, rows);
        ui.painter().hline(ui.min_rect().x_range(), ui.min_rect().bottom(), egui::Stroke::new(1.0, t.hairline));
        let groups = rows.groups();
        let clicked = if groups.iter().all(|(_, n)| *n == 0) {
            if !state.query.trim().is_empty() {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    ui.label(egui::RichText::new(text.no_matches).color(t.muted));
                });
                ui.add_space(14.0);
            }
            None
        } else {
            results_list(ui, &t, &Metrics::of(PaletteLayout::Sheet), width, &groups, rows, state, list_max)
        };
        let more = rows.more().is_some_and(|more| more_line(ui, &t, width, &more));
        hints_bar(ui, &t, width, text.footer);
        (clicked, more, esc_clicked)
    });
    let (clicked, more, esc_clicked) = modal.inner;
    if let Some((n, _)) = clicked {
        // A click acts on what was clicked, not on the keyboard selection.
        state.selected = n;
    }
    PaletteOutcome { clicked, close: modal.should_close() || esc_clicked, more }
}

/// The whole window, for touch: the field and a close button across the
/// top, the results under it filling the rest, and the line about other
/// matches at their foot, so it scrolls with them when the on-screen
/// keyboard leaves little room.
fn full(ctx: &egui::Context, id: &str, text: &PaletteText, state: &mut PaletteState, rows: &mut impl PaletteRows) -> PaletteOutcome {
    let screen = ctx.content_rect();
    let id = egui::Id::unique(id);
    let layer = egui::LayerId::new(egui::Order::Foreground, id);
    // Modal as a Modal is: what's under it gets neither touches nor keys.
    let on_top = ctx.memory_mut(|m| {
        m.set_modal_layer(layer);
        m.top_modal_layer() == Some(layer)
    });
    let mut ui = egui::Ui::new(ctx.clone(), id, UiBuilder::new().layer_id(layer).max_rect(screen));
    // Takes the touches the rows and field don't, so none reach the page.
    let _ = ui.interact(screen, id.with("ground"), Sense::click_and_drag());
    let t = Tokens::of(&ui);
    ui.painter().rect_filled(screen, 0.0, t.bg);
    ui.set_width(screen.width());
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let width = screen.width();
    let close = full_query_field(&mut ui, &t, text.placeholder, width, state, rows);
    ui.painter().hline(screen.x_range(), ui.min_rect().bottom(), egui::Stroke::new(1.0, t.hairline));
    let groups = rows.groups();
    let more_text = rows.more();
    let list_max = (screen.bottom() - ui.cursor().top()).max(0.0);
    let (clicked, more) = egui::ScrollArea::vertical()
        .id_salt(id.with("results"))
        .max_height(list_max)
        .auto_shrink([false, true])
        .show(&mut ui, |ui| {
            let clicked = if groups.iter().all(|(_, n)| *n == 0) {
                if !state.query.trim().is_empty() {
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        ui.label(egui::RichText::new(text.no_matches).size(15.0).color(t.muted));
                    });
                    ui.add_space(12.0);
                }
                None
            } else {
                result_rows(ui, &t, &Metrics::of(PaletteLayout::Full), width, &groups, rows, state)
            };
            let more = more_text.is_some_and(|more| touch_more_line(ui, &t, width, &more));
            (clicked, more)
        })
        .inner;
    if let Some((n, _)) = clicked {
        state.selected = n;
    }
    let esc = on_top && !egui::Popup::is_any_open(ctx) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    PaletteOutcome { clicked, close: close || esc, more }
}

/// The field, which keeps the keyboard and searches as it changes. Shared
/// by both layouts; `font` is the field's size, `w` its width. With
/// `fill`, the field is that tall and its capitals are centred in it.
fn edit_query(ui: &mut egui::Ui, font: f32, placeholder: &str, w: f32, fill: Option<f32>, state: &mut PaletteState, rows: &mut impl PaletteRows) {
    let font = FontId::proportional(font);
    let edit = egui::TextEdit::singleline(&mut state.query).font(font.clone()).desired_width(w);
    let edit = match fill {
        // The hint is drawn in the body font, top-aligned, unless told
        // otherwise; a frame's margins are the only ones a framed field
        // keeps.
        Some(h) => edit
            .hint_text(egui::RichText::new(placeholder).font(font.clone()))
            .frame(egui::Frame::NONE.inner_margin(cap_centred(ui, font, h)))
            .min_size(vec2(w, h)),
        None => edit.hint_text(placeholder).frame(egui::Frame::NONE),
    };
    let mut out = edit.show(ui);
    if std::mem::take(&mut state.to_end) {
        let end = egui::text::CCursor::new(state.query.chars().count());
        out.state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
        out.state.store(ui.ctx(), out.response.id);
    }
    let edit = out.response;
    // Only when it's lost: egui interrupts the IME on every request, and
    // winit turns that into turning text input off and on again, which on a
    // phone restarts the on-screen keyboard's slide every frame it resizes.
    if !edit.has_focus() {
        edit.request_focus();
    }
    if edit.changed() {
        rows.search(&state.query);
        state.selected = 0;
        state.follow = true;
    }
}

/// Margins that put a line of `font` in a field `h` tall with its capitals'
/// middle at the field's: a font's line has room above the capitals for
/// accents and below them for descenders and the line gap, unevenly and
/// differently in every font, so centring the line leaves the letters
/// high of the glyphs beside them.
fn cap_centred(ui: &egui::Ui, font: FontId, h: f32) -> egui::Margin {
    let cap = ui.painter().layout_no_wrap("H".into(), font, egui::Color32::PLACEHOLDER);
    let line = cap.size().y;
    let top = (h / 2.0 - cap.mesh_bounds.center().y).clamp(0.0, (h - line).max(0.0));
    let bottom = (h - line - top).max(0.0);
    egui::Margin { left: 0, right: 0, top: top.round() as i8, bottom: bottom.round() as i8 }
}

/// The full layout's top line: the search glyph, the field, and a close
/// button a thumb can hit. True when it was tapped.
fn full_query_field(ui: &mut egui::Ui, t: &Tokens, placeholder: &str, width: f32, state: &mut PaletteState, rows: &mut impl PaletteRows) -> bool {
    ui.horizontal(|ui| {
        ui.set_height(FULL_QUERY_H);
        ui.add_space(16.0);
        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        icons::paint(ui.painter(), r, Icon::Search, t.muted);
        ui.add_space(10.0);
        edit_query(ui, 17.0, placeholder, (width - 16.0 - 18.0 - 10.0 - 8.0 - TOUCH - 6.0).max(60.0), Some(FULL_QUERY_H), state, rows);
        ui.add_space(8.0);
        let close = icons::sized_button(ui, Icon::Close, "Close search", vec2(TOUCH, TOUCH), 18.0, Some(t.muted));
        ui.add_space(6.0);
        close.clicked()
    })
    .inner
}

/// The search field, which keeps the keyboard; searches as it changes. Returns
/// true when the clickable "esc" pill at the right was clicked.
fn query_field(ui: &mut egui::Ui, t: &Tokens, placeholder: &str, width: f32, state: &mut PaletteState, rows: &mut impl PaletteRows) -> bool {
    let mut esc_clicked = false;
    ui.horizontal(|ui| {
        ui.set_height(QUERY_H);
        ui.add_space(16.0);
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        icons::paint(ui.painter(), r, Icon::Search, t.muted);
        ui.add_space(4.0);
        edit_query(ui, 17.0, placeholder, width - 96.0, None, state, rows);
        let esc_text = ui.painter().layout_no_wrap("esc".into(), FontId::proportional(11.0), t.muted);
        let (esc_rect, esc_resp) = ui.allocate_exact_size(vec2(esc_text.size().x + 12.0, 22.0), Sense::click());
        if ui.is_rect_visible(esc_rect) {
            let ink = if esc_resp.hovered() { t.text } else { t.muted };
            if esc_resp.hovered() {
                ui.painter().rect_filled(esc_rect, 5.0, t.hover);
            }
            super::focus_ring(ui, &esc_resp, esc_rect, 5.0);
            let galley = ui.painter().layout_no_wrap("esc".into(), FontId::proportional(11.0), ink);
            ui.painter().galley(esc_rect.center() - galley.size() / 2.0, galley, ink);
        }
        esc_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close (esc)"));
        esc_clicked = esc_resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Close (esc)").clicked();
    });
    esc_clicked
}

/// The results, grouped, in a scroll area tall enough for all of them up
/// to `list_max`. Returns a clicked row, and whether ⌘ was held.
#[allow(clippy::too_many_arguments)]
fn results_list(
    ui: &mut egui::Ui,
    t: &Tokens,
    m: &Metrics,
    width: f32,
    groups: &[(&str, usize)],
    rows: &mut impl PaletteRows,
    state: &mut PaletteState,
    list_max: f32,
) -> Option<(usize, bool)> {
    // Tall enough for everything when it fits, so groups aren't
    // hidden behind a scroll; scrolls only past ~70% of the window.
    let shown = groups.iter().filter(|(_, n)| *n > 0);
    let content_h = 6.0 + shown.map(|(_, n)| m.group_h + m.row_h * *n as f32 + 6.0).sum::<f32>();
    egui::ScrollArea::vertical()
        .min_scrolled_height(content_h.min(list_max))
        .max_height(list_max)
        .show(ui, |ui| result_rows(ui, t, m, width, groups, rows, state))
        .inner
}

/// The groups and their rows, inside whatever scrolls them. Returns a
/// clicked row, and whether ⌘ was held.
fn result_rows(
    ui: &mut egui::Ui,
    t: &Tokens,
    m: &Metrics,
    width: f32,
    groups: &[(&str, usize)],
    rows: &mut impl PaletteRows,
    state: &mut PaletteState,
) -> Option<(usize, bool)> {
    let follow = std::mem::take(&mut state.follow);
    let mut clicked = None;
    ui.add_space(6.0);
    let mut row = 0;
    for &(title, n) in groups {
        if n == 0 {
            continue;
        }
        let (head, _) = ui.allocate_exact_size(vec2(width, m.group_h), Sense::hover());
        let size = if m.keys { 11.0 } else { 12.0 };
        ui.painter().text(pos2(head.left() + 18.0, head.bottom() - 4.0), egui::Align2::LEFT_BOTTOM, title, FontId::new(size, semibold()), t.muted);
        for _ in 0..n {
            let selected = row == state.selected;
            let resp = result_row(ui, t, m, width, rows, row, selected);
            if selected && follow {
                resp.scroll_to_me(None);
            }
            if resp.clicked() {
                clicked = Some((row, ui.input(|i| i.modifiers.command)));
            }
            row += 1;
        }
        ui.add_space(6.0);
    }
    clicked
}

/// One result: its picture, its name over what it is, and its keys while
/// it's selected.
fn result_row(ui: &mut egui::Ui, t: &Tokens, m: &Metrics, width: f32, rows: &mut impl PaletteRows, n: usize, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, m.row_h), Sense::click());
    let inner = rect.shrink2(vec2(8.0, 1.0));
    if selected {
        ui.painter().rect_filled(inner, 8.0, t.selected);
    } else if resp.hovered() {
        ui.painter().rect_filled(inner, 8.0, t.hover);
    }
    let tile = Rect::from_center_size(pos2(inner.left() + 7.0 + m.tile / 2.0, inner.center().y), vec2(m.tile, m.tile));
    let PaletteRow { title, detail, keys, dots } = rows.row(ui, tile, n);
    let x = tile.right() + 12.0;
    let hint = crate::keys::shown(keys);
    let show_keys = selected && m.keys;
    let hint_w = if show_keys { ui.painter().layout_no_wrap(hint.to_string(), FontId::proportional(11.0), t.muted).size().x + 16.0 } else { 0.0 };
    let w = inner.right() - x - hint_w - 12.0;
    let g = elide(ui, &title, FontId::proportional(m.title), t.text, w);
    ui.painter().galley(pos2(x, inner.center().y - g.size().y), g, t.text);
    // The source's dot follows the detail, so both lines start together.
    let ground = if selected {
        t.selected
    } else if resp.hovered() {
        t.hover
    } else {
        ui.visuals().window_fill
    };
    super::text_then_dots(ui, pos2(x, inner.center().y + 1.0), (&detail, FontId::proportional(m.detail), t.muted), w, &dots, ground);
    if show_keys {
        ui.painter().text(pos2(inner.right() - 12.0, inner.center().y), egui::Align2::RIGHT_CENTER, hint, FontId::proportional(11.0), t.muted);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, &title));
    resp
}

/// The line under the results about what the search left out: muted, and
/// underlined on hover as a link is. True when clicked.
fn more_line(ui: &mut egui::Ui, t: &Tokens, width: f32, text: &str) -> bool {
    ui.add_space(2.0);
    let clicked = ui
        .horizontal(|ui| {
            ui.add_space(18.0);
            super::link_line(ui, text, FontId::proportional(12.0), t.muted, width - 36.0).clicked()
        })
        .inner;
    ui.add_space(10.0);
    clicked
}

/// [`more_line`] for touch: the whole width is the target, a thumb's
/// height tall.
fn touch_more_line(ui: &mut egui::Ui, t: &Tokens, width: f32, text: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, TOUCH), Sense::click());
    let ink = if resp.hovered() || resp.is_pointer_button_down_on() { t.text } else { t.muted };
    ui.painter().text(pos2(rect.left() + 18.0, rect.center().y), egui::Align2::LEFT_CENTER, text, FontId::proportional(13.0), ink);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, text));
    resp.clicked()
}

/// A row's picture when it's a name rather than something with a cover (a
/// person, a series): `icon` in a quiet circle.
pub fn palette_icon_tile(ui: &egui::Ui, tile: Rect, icon: Icon) {
    let t = Tokens::of(ui);
    // Drawn to the tile's size, which the full layout makes larger.
    ui.painter().circle_filled(tile.center(), tile.width() / 2.0, t.field);
    icons::paint(ui.painter(), tile.shrink(tile.width() * 8.0 / 30.0), icon, t.muted);
}

/// The strip of key hints along the bottom.
fn hints_bar(ui: &mut egui::Ui, t: &Tokens, width: f32, footer: &str) {
    let (bar, _) = ui.allocate_exact_size(vec2(width, HINTS_H), Sense::hover());
    ui.painter().rect_filled(bar, egui::CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 }, t.sidebar);
    ui.painter().hline(bar.x_range(), bar.top(), egui::Stroke::new(1.0, t.hairline));
    let footer = crate::keys::shown(footer);
    let at = pos2(bar.left() + 18.0, bar.center().y);
    let room = width - 36.0;
    let whole = ui.painter().layout_no_wrap(footer.to_string(), FontId::proportional(11.0), t.muted);
    if whole.size().x <= room {
        ui.painter().text(at, egui::Align2::LEFT_CENTER, footer, FontId::proportional(11.0), t.muted);
    } else {
        // In a narrow window the hints that don't fit trail off.
        let g = elide(ui, &footer, FontId::proportional(11.0), t.muted, room);
        ui.painter().galley(pos2(at.x, at.y - g.size().y / 2.0), g, t.muted);
    }
}

/// The field at the top of a sidebar that opens the palette: "Search", with
/// the shortcut at its right. The palette is the real search; this only
/// says where it is.
pub fn search_field(ui: &mut egui::Ui, shortcut: &str) -> egui::Response {
    let t = Tokens::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    ui.painter().rect_filled(rect, 6.0, if resp.hovered() { t.selected } else { t.field });
    icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(11.0, 11.0)), Icon::Search, t.muted);
    ui.painter().text(pos2(rect.left() + 26.0, rect.center().y), egui::Align2::LEFT_CENTER, "Search", FontId::proportional(13.0), t.muted);
    ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, crate::keys::shown(shortcut), FontId::proportional(11.0), t.muted);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, crate::keys::shown(&format!("Search ({shortcut})"))));
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    struct NoRows;

    impl PaletteRows for NoRows {
        fn search(&mut self, _: &str) {}
        fn groups(&self) -> Vec<(&'static str, usize)> {
            Vec::new()
        }
        fn row(&mut self, _: &mut egui::Ui, _: Rect, _: usize) -> PaletteRow {
            unreachable!("there are no rows")
        }
    }

    /// A phone-sized window with the palette open in `layout`. The
    /// placeholder is all capitals, so its ink is exactly the cap height.
    fn open(layout: PaletteLayout) -> egui_kittest::Harness<'static, bool> {
        let mut state = PaletteState::default();
        let text = PaletteText { placeholder: "SEARCH", footer: "", no_matches: "" };
        let mut h = super::super::canvas(vec2(360.0, 720.0), crate::theme::ThemePref::Light, move |ui| {
            palette_in(ui.ctx(), "palette", &text, &mut state, &mut NoRows, layout);
        });
        h.run_steps(4);
        h
    }

    /// Where `text`'s ink is drawn, top to bottom.
    fn ink(h: &egui_kittest::Harness<'static, bool>, text: &str) -> egui::Rangef {
        fn find(shape: &egui::Shape, text: &str) -> Option<egui::Rangef> {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == text => Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()).y_range()),
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, text)),
                _ => None,
            }
        }
        h.output().shapes.iter().find_map(|c| find(&c.shape, text)).unwrap_or_else(|| panic!("{text:?} isn't drawn"))
    }

    #[test]
    fn a_full_palettes_placeholder_and_typed_text_sit_level_with_its_buttons() {
        let mut h = open(PaletteLayout::Full);
        let middle = h.get_by_label("Close search").rect().center().y;
        let hint = ink(&h, "SEARCH");
        assert!((hint.center() - middle).abs() <= 1.0, "the placeholder's capitals {hint:?} centre on {middle}");
        assert!(hint.span() >= 11.0, "the placeholder is in the field's size: {hint:?}");
        h.event(egui::Event::Text("HELLO".into()));
        h.run_steps(2);
        let typed = ink(&h, "HELLO");
        assert!((typed.center() - middle).abs() <= 1.0, "the typed capitals {typed:?} centre on {middle}");
        assert!((typed.span() - hint.span()).abs() < 0.5, "typed {typed:?} and placeholder {hint:?} are one size");
    }

    #[test]
    fn a_palette_keeps_the_keyboard_without_restarting_it_as_the_window_resizes() {
        for layout in [PaletteLayout::Full, PaletteLayout::Sheet] {
            let mut h = open(layout);
            // An on-screen keyboard sliding in: the window shrinks a little
            // every frame. Interrupting the IME is turning text input off
            // and on, which restarts the keyboard.
            for height in (360..720).rev().step_by(40) {
                h.set_size(vec2(360.0, height as f32));
                h.step();
                let ime = h.output().platform_output.ime.as_ref();
                assert!(ime.is_some_and(|ime| !ime.should_interrupt_composition), "{layout:?} at {height}: {ime:?}");
            }
        }
    }
}
