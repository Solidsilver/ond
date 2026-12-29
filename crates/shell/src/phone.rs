//! The frame round a page at a phone's size, for either app: a slim top bar,
//! a tab bar along the foot, a now-playing strip over it, and the Player,
//! which slides up from the strip over the page.
//!
//! A window under [`DESKTOP_MIN`] either way is [`compact`]: a phone held
//! upright is too narrow for a desktop layout, and turned on its side too
//! short. One on its side ([`wide`]) has no height to spare, so its tabs and
//! strip share a bar.
//!
//! What's here is the geometry, the drawing that takes plain data, and
//! [`State`]: whether the Player is up, how far it has slid, and how far a
//! finger has pulled it down. The app owns the rest: which tabs there are,
//! what each press does, and what the page and the Player draw. It calls
//! [`State::begin`] before its body each frame, draws the Player in the
//! page's place once it's settled open, and through [`sliding`] while it
//! moves.

use crate::icons::{self, Icon};
use crate::kit;
use crate::theme::{Tokens, semibold};
use egui::{Align, Context, FontId, Id, Layout, Rect, Response, Sense, Ui, UiBuilder, pos2, vec2};

/// The smallest window a desktop layout is drawn in.
pub const DESKTOP_MIN: [f32; 2] = [640.0, 420.0];
/// The tab bar along the foot, and the now-playing strip over it.
pub const TAB_H: f32 = 56.0;
pub const STRIP_H: f32 = 64.0;
/// The least a touch target is, on either side.
pub const TOUCH: f32 = kit::TOUCH_TARGET;
/// The page's side margins: a desktop's 28 is too much of 360.
pub const MARGIN_X: i8 = 16;
/// The strip's own margins: its cover starts a little outside the page's.
pub const STRIP_MARGIN_X: i8 = MARGIN_X - 4;
/// How long the Player takes to slide up from the strip or back down.
const SLIDE_S: f64 = 0.2;
/// How far a pull down on the Player's cover goes before letting go puts
/// it away, and how far a press may wander up or sideways before it's
/// something else (a scroll, a swipe).
pub const PULL_CLOSE: f32 = 96.0;
const PULL_SLOP: f32 = 12.0;
const STRIP_COVER: f32 = 44.0;
/// A compact window at least this wide, and wider than tall, is a phone on
/// its side: room for the tabs and the strip side by side.
const WIDE_MIN: f32 = 600.0;
/// How far past its contents the top bar reaches to move the window: a title
/// bar's own side margin, which the traffic lights' room is measured with.
const BAR_REACH: f32 = 12.0;
/// Each tab's width when they share the bar with the strip.
const WIDE_TAB_W: f32 = 64.0;

/// Whether a full window `size` big draws the compact layout.
pub fn compact(size: egui::Vec2) -> bool {
    size.x < DESKTOP_MIN[0] || size.y < DESKTOP_MIN[1]
}

/// Whether a compact window `size` big is laid out on its side.
pub fn wide(size: egui::Vec2) -> bool {
    size.x >= WIDE_MIN && size.x > size.y
}

#[derive(Debug, Default, Clone, Copy)]
pub struct State {
    /// This frame draws the compact layout (set before anything is drawn).
    pub compact: bool,
    /// ...laid out on its side (see [`wide`]).
    pub wide: bool,
    /// The Player is open: drawn over the page while the window is compact,
    /// kept while it isn't.
    pub player_open: bool,
    /// The Player's column is scrolled away from its top (a short window),
    /// where a pull down is the column's scroll rather than a close.
    pub player_scrolled: bool,
    /// The Player sliding up from the strip or down to it.
    slide: Option<Slide>,
    /// How far down the Player has come with a pull, in points.
    pull: f32,
    /// The height the Player slides through: the page's and the bars' under
    /// the top bar, as last drawn.
    height: f32,
}

/// The Player on its way between `from` and `to`, each how far up it is (1
/// is open, 0 put away under the strip), since `start` on the input's clock.
#[derive(Debug, Clone, Copy)]
struct Slide {
    from: f32,
    to: f32,
    start: f64,
}

impl State {
    /// The Player is up over the page this frame.
    pub fn player(&self) -> bool {
        self.compact && self.player_open
    }

    /// Opens or closes the Player, up from the strip or back down to it from
    /// wherever it is. With no `strip` to go down to, it's put away at once.
    pub fn set_player(&mut self, ctx: &Context, open: bool, strip: bool) {
        let now = ctx.input(|i| i.time);
        let (was, (at, _)) = (self.player(), self.shown(now));
        self.player_open = open && self.compact;
        match (was, self.player()) {
            (false, true) => self.slide(at, 1.0, now),
            (true, false) if strip => self.slide(at, 0.0, now),
            _ => {}
        }
        ctx.request_repaint();
    }

    /// The start of a frame's body, `height` tall: follows a pull down on the
    /// Player unless something over it is `blocked` from it, and asks for the
    /// next frame while the Player moves. Returns how far up the Player is (1
    /// settled open, 0 away), and whether a pull was let go far enough to
    /// close it.
    pub fn begin(&mut self, ctx: &Context, height: f32, bar_h: f32, blocked: bool) -> (f32, bool) {
        self.height = height;
        // Put away at once (a tab, a page the Player went to): no slide up.
        if self.slide.is_some_and(|s| s.to >= 1.0) && !self.player() {
            self.slide = None;
        }
        let close = if self.player() {
            self.pull_down(ctx, bar_h, blocked)
        } else {
            self.pull = 0.0;
            false
        };
        // Each frame the Player draws says again where a pull may start.
        ctx.data_mut(|d| d.remove::<Rect>(grab_id()));
        let (shown, moving) = self.shown(ctx.input(|i| i.time));
        if moving {
            ctx.request_repaint();
        } else {
            self.slide = None;
        }
        (shown, close)
    }

    /// How far up the Player is at `now` (1 open, 0 away), as a slide eases
    /// out or a pull holds it; and whether a slide is still moving.
    fn shown(&self, now: f64) -> (f32, bool) {
        match self.slide {
            Some(slide) => {
                let p = ((now - slide.start) / SLIDE_S).clamp(0.0, 1.0) as f32;
                (egui::lerp(slide.from..=slide.to, egui::emath::easing::cubic_out(p)), p < 1.0)
            }
            None if self.player_open => (1.0 - (self.pull / self.height.max(1.0)).clamp(0.0, 1.0), false),
            None => (0.0, false),
        }
    }

    /// Slides the Player from `from` to `to` (1 open, 0 away), starting `now`.
    fn slide(&mut self, from: f32, to: f32, now: f64) {
        self.pull = 0.0;
        self.slide = (from != to).then_some(Slide { from, to, start: now });
    }

    /// A press on the Player's cover (or, on a phone, its bar, `bar_h` tall)
    /// dragged down brings the Player down with it; let go past
    /// [`PULL_CLOSE`] and it's to close, short of it and it slides back. Read
    /// from the raw pointer, as a swipe back is; a column scrolled from its
    /// top keeps the drag for its scroll.
    fn pull_down(&mut self, ctx: &Context, bar_h: f32, blocked: bool) -> bool {
        if blocked || egui::Popup::is_any_open(ctx) || self.slide.is_some() {
            self.pull = 0.0;
            return false;
        }
        let screen = ctx.content_rect();
        let bar = Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + bar_h));
        let grab = ctx.data(|d| d.get_temp::<Rect>(grab_id()));
        let maximized = fills_screen(ctx);
        let drag = kit::primary_drag(
            ctx,
            Id::unique("phone-pull"),
            |o| (maximized && bar.contains(o)) || (!self.player_scrolled && grab.is_some_and(|g| g.contains(o))),
            |d| d.y >= -PULL_SLOP && (d.x.abs() <= PULL_SLOP || d.x.abs() <= d.y),
        );
        let Some(drag) = drag else {
            self.pull = 0.0;
            return false;
        };
        self.pull = drag.travel.y.max(0.0);
        if drag.released {
            if self.pull >= PULL_CLOSE {
                return true;
            }
            let now = ctx.input(|i| i.time);
            self.slide(self.shown(now).0, 1.0, now);
        }
        false
    }
}

/// Where a pull down on the Player may start: its cover, set as the Player
/// draws it and read on the next press.
pub fn set_grab(ctx: &Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(grab_id(), rect));
}

fn grab_id() -> Id {
    Id::unique("phone-player-grab")
}

/// The window fills the screen (a phone's shell maximizes every window):
/// its bar can't move it, so a pull down there is the Player's.
pub fn fills_screen(ctx: &Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false))
}

/// A bar in the title bar's place moves the window. On a maximized phone
/// even starting a move can restore the window, so there the bar is left to
/// the Player's pull and to the shell.
pub fn window_drag(ui: &Ui, rect: Rect) {
    if compact(ui.ctx().content_rect().size()) && fills_screen(ui.ctx()) {
        return;
    }
    let bar = ui.interact(rect, ui.scope_id().with("window-drag"), Sense::CLICK | Sense::DRAG);
    if bar.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if bar.double_clicked() {
        crate::chrome::title_double_click(ui.ctx());
    }
}

/// The top bar, in the title bar's place: it moves the window and leaves room for the traffic lights or our
/// own window buttons, as that does. `add` draws in what's left, left to
/// right.
pub fn top_bar(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    use crate::csd::{Side, reserved};
    let mut full = ui.available_rect_before_wrap();
    crate::csd::set_bar(ui.ctx(), full, None);
    let whole = full.expand2(vec2(BAR_REACH, 0.0));
    window_drag(ui, whole);
    full.max.x -= reserved(ui.ctx(), Side::Right);
    full.min.x = if crate::chrome::folded(ui.ctx()) {
        whole.left() + crate::chrome::lights_w(ui.ctx())
    } else {
        (whole.left() + reserved(ui.ctx(), Side::Left)).max(full.left())
    };
    ui.scope_builder(UiBuilder::new().max_rect(full).layout(Layout::left_to_right(Align::Center)), add);
}

/// The top bar's title, over a `subtitle` if there is one, leaving `right`
/// for the buttons after it. Centred on the window where possible, keeping
/// clear of both the actions and any window buttons on a narrow desktop.
pub fn bar_title(ui: &mut Ui, title: &str, subtitle: Option<&str>, right: f32) {
    let t = Tokens::of(ui);
    let room = (ui.available_width() - right - 4.0).max(0.0);
    let (slot, _) = ui.allocate_exact_size(vec2(room, TOUCH), Sense::hover());
    let center = ui.ctx().content_rect().center().x;
    let title = kit::elide(ui, title, FontId::new(16.0, semibold()), t.text, room);
    let sub = subtitle.map(|text| kit::elide(ui, text, FontId::proportional(12.0), t.muted, room));
    let height = title.size().y + sub.as_ref().map_or(0.0, |s| s.size().y);
    let mut y = slot.center().y - height / 2.0;
    for (i, (line, color)) in std::iter::once((title, t.text)).chain(sub.map(|g| (g, t.muted))).enumerate() {
        let x = (center - line.size().x / 2.0).min(slot.right() - line.size().x).max(slot.left());
        let pos = pos2(x, y);
        let text = ui.interact(Rect::from_min_size(pos, line.size()), ui.scope_id().with(("phone-heading", i)), Sense::hover());
        text.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, line.text()));
        y += line.size().y;
        ui.painter().galley(pos, line, color);
    }
}

/// One place on the tab bar; `on` while the page belongs to it.
#[derive(Debug, Clone, Copy)]
pub struct Tab {
    pub icon: Icon,
    pub label: &'static str,
    pub on: bool,
}

/// The places, evenly across the foot: an icon over its name, the one the
/// page belongs to in the accent. Returns the one pressed.
pub fn tabs(ui: &mut Ui, tabs: &[Tab]) -> Option<usize> {
    let t = Tokens::of(ui);
    let full = ui.max_rect();
    ui.painter().hline(full.x_range(), full.top(), egui::Stroke::new(1.0, t.hairline));
    // Centred in a bar taller than their own (beside the strip).
    let drop = ((full.height() - TAB_H) / 2.0).max(0.0);
    let w = full.width() / tabs.len().max(1) as f32;
    let mut pressed = None;
    for (i, &Tab { icon, label, on }) in tabs.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(full.left() + w * i as f32, full.top()), vec2(w, full.height()));
        let resp = ui.interact(rect, ui.scope_id().with(("phone-tab", i)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, label));
        let ink = if on {
            t.accent
        } else if resp.hovered() {
            t.text
        } else {
            t.muted
        };
        icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.center().x, rect.top() + drop + 20.0), vec2(20.0, 20.0)), icon, ink);
        ui.painter().text(pos2(rect.center().x, rect.top() + drop + 40.0), egui::Align2::CENTER_CENTER, label, FontId::proportional(11.0), ink);
        if resp.clicked() {
            pressed = Some(i);
        }
    }
    pressed
}

/// On its side, one bar: room for `n` tabs at their own width at the left and
/// for the strip, on its own color, in the rest. The strip's `Ui` has its own
/// margins, as its panel has them upright, and clips to the whole of it, so
/// its progress line runs from edge to edge.
pub fn wide_bar(ui: &mut Ui, n: usize) -> (Ui, Ui) {
    let t = Tokens::of(ui);
    let full = ui.max_rect();
    let tabs_w = (WIDE_TAB_W * n as f32).min(full.width() / 2.0).floor();
    let tabs = Rect::from_min_max(full.min, pos2(full.left() + tabs_w, full.bottom()));
    let strip = Rect::from_min_max(pos2(tabs.right(), full.top()), full.max);
    ui.painter().rect_filled(strip, 0.0, t.panel);
    ui.painter().vline(strip.left(), full.y_range(), egui::Stroke::new(1.0, t.hairline));
    let mut left = ui.new_child(UiBuilder::new().id_salt("wide-tabs").max_rect(tabs));
    left.set_clip_rect(tabs.intersect(ui.clip_rect()));
    let mut right = ui.new_child(UiBuilder::new().id_salt("wide-strip").max_rect(strip.shrink2(vec2(f32::from(STRIP_MARGIN_X), 0.0))));
    right.set_clip_rect(strip.intersect(ui.clip_rect()));
    (left, right)
}

/// The strip as drawn: the press that opens the Player, and where the cover
/// and the two buttons go.
pub struct Strip {
    pub open: Response,
    pub cover: Rect,
    buttons: Rect,
}

/// What's loaded: how far along it is (`fraction`) as a line along the top,
/// room for the cover, the title over a second line, and room for two
/// buttons. Anywhere but the buttons opens the Player.
pub fn strip(ui: &Ui, title: &str, second: &str, fraction: f32) -> Strip {
    let t = Tokens::of(ui);
    let full = ui.max_rect();
    let open = ui.interact(full, ui.scope_id().with("phone-strip"), Sense::click());
    open.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Open the Player"));
    let line = ui.painter().clip_rect().x_range();
    ui.painter().hline(line, full.top() + 0.5, egui::Stroke::new(1.0, t.hairline));
    let done = egui::Rangef::new(line.min, line.min + line.span() * fraction);
    ui.painter().hline(done, full.top() + 1.0, egui::Stroke::new(2.0, t.accent));

    let cover = Rect::from_min_size(pos2(full.left(), full.center().y - STRIP_COVER / 2.0), vec2(STRIP_COVER, STRIP_COVER));
    let buttons = 2.0 * TOUCH;
    let text_left = cover.right() + 10.0;
    let room = (full.right() - buttons - 8.0 - text_left).max(0.0);
    let title = kit::elide(ui, title, FontId::new(14.0, semibold()), t.text, room);
    let sub = kit::elide(ui, second, FontId::proportional(12.0), t.muted, room);
    let top = full.center().y - (title.size().y + 2.0 + sub.size().y) / 2.0;
    let title_h = title.size().y;
    ui.painter().galley(pos2(text_left, top), title, t.text);
    ui.painter().galley(pos2(text_left, top + title_h + 2.0), sub, t.muted);
    Strip { open, cover, buttons: Rect::from_min_max(pos2(full.right() - buttons, full.top()), full.max) }
}

impl Strip {
    /// Draws the strip's buttons, each [`TOUCH`] wide, left to right.
    pub fn buttons(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
        ui.scope_builder(UiBuilder::new().max_rect(self.buttons).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            add(ui);
        });
    }
}

/// The bar along the top of something that covers the whole window
/// (Settings): one button at the left, named `label`, and the `title` after
/// it. It moves the window and keeps clear of the window's buttons, as
/// [`top_bar`] does. True when the button was pressed.
pub fn cover_bar(ui: &mut Ui, (icon, glyph): (Icon, f32), label: &str, title: &str) -> bool {
    use crate::csd::{Side, reserved};
    let t = Tokens::of(ui);
    let whole = ui.max_rect();
    window_drag(ui, whole);
    let mut row = whole.shrink2(vec2(4.0, 0.0));
    row.max.x -= reserved(ui.ctx(), Side::Right);
    row.min.x = if crate::chrome::folded(ui.ctx()) {
        whole.left() + crate::chrome::lights_w(ui.ctx())
    } else {
        (whole.left() + reserved(ui.ctx(), Side::Left)).max(row.left())
    };
    let build = UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(build, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let pressed = icons::sized_button(ui, icon, label, vec2(TOUCH, TOUCH), glyph, Some(t.text)).clicked();
        let room = (ui.available_width() - TOUCH).max(0.0);
        let galley = kit::elide(ui, title, FontId::new(16.0, semibold()), t.text, room);
        let (slot, resp) = ui.allocate_exact_size(vec2(room, TOUCH), Sense::hover());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, title));
        ui.painter().galley(pos2(slot.left() + 4.0, slot.center().y - galley.size().y / 2.0), galley, t.text);
        pressed
    })
    .inner
}

/// A [`place_row`]'s height.
pub const PLACE_ROW_H: f32 = 60.0;

/// A row that leads somewhere, in a short list of places: its icon, its name
/// over what it holds (`sub`, left out when empty), and a chevron. `rule`
/// draws a line above it, for every row after the first.
pub fn place_row(ui: &mut Ui, icon: Icon, label: &str, sub: &str, rule: bool) -> Response {
    let t = Tokens::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), PLACE_ROW_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if rule {
        ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, t.hairline));
    }
    if resp.hovered() || resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect.shrink2(vec2(-6.0, 2.0)), 8.0, t.selected);
    }
    let glyph = Rect::from_center_size(pos2(rect.left() + 12.0, rect.center().y), vec2(20.0, 20.0));
    icons::paint(ui.painter(), glyph, icon, t.muted);
    let chevron = Rect::from_center_size(pos2(rect.right() - 8.0, rect.center().y), vec2(14.0, 14.0));
    icons::paint(ui.painter(), chevron, Icon::ChevronRight, t.muted);
    let left = glyph.right() + 16.0;
    let room = (chevron.left() - 8.0 - left).max(0.0);
    let name = kit::elide(ui, label, FontId::proportional(15.0), t.text, room);
    if sub.is_empty() {
        ui.painter().galley(pos2(left, rect.center().y - name.size().y / 2.0), name, t.text);
        return resp;
    }
    let sub = kit::elide(ui, sub, FontId::proportional(12.0), t.muted, room);
    let top = rect.center().y - (name.size().y + 3.0 + sub.size().y) / 2.0;
    let name_h = name.size().y;
    ui.painter().galley(pos2(left, top), name, t.text);
    ui.painter().galley(pos2(left, top + name_h + 3.0), sub, t.muted);
    resp
}

/// The Player `shown` of the way up over the page in `body`, drawn by `add`
/// inside `margin` on a layer of its own that takes no presses while it
/// moves. The page it covers is shielded from them too, with the tabs and
/// the strip.
pub fn sliding(ui: &Ui, body: Rect, shown: f32, margin: egui::Margin, add: impl FnOnce(&mut Ui)) {
    ui.interact(body, ui.scope_id().with("phone-transition"), Sense::CLICK | Sense::DRAG);
    let ctx = ui.ctx();
    let t = Tokens::of_ctx(ctx);
    let rect = body.translate(vec2(0.0, ((1.0 - shown) * body.height()).round()));
    egui::Area::new(Id::unique("phone-player-slide")).order(egui::Order::Middle).fixed_pos(rect.min).constrain(false).fade_in(false).interactable(false).show(
        ctx,
        |ui| {
            // Over the page, with a soft edge above it as a sheet has.
            ui.disable();
            ui.set_opacity(1.0);
            ui.set_clip_rect(body);
            let dark = ui.visuals().dark_mode;
            let shadow = egui::Shadow { offset: [0, -2], blur: 16, spread: 0, color: egui::Color32::from_black_alpha(if dark { 110 } else { 36 }) };
            ui.painter().add(shadow.as_shape(rect, 0));
            ui.painter().rect_filled(rect, 0.0, t.bg);
            ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, t.hairline));
            ui.scope_builder(UiBuilder::new().max_rect(rect - margin).layout(Layout::top_down(Align::Min)), add);
        },
    );
}

/// A swipe in from the page's left edge slides it away to go back, as
/// phones do, while there's a page to go back to (`parent`) and no menu is
/// open over it. Call it before drawing the page in `page` (see
/// [`kit::back_swipe`]).
pub fn back_swipe(ctx: &Context, page: Rect, parent: bool) -> kit::BackSwipe {
    let parent = parent && !egui::Popup::is_any_open(ctx);
    kit::back_swipe(ctx, Id::unique("phone-swipe-back"), page, parent)
}

/// A pull down from the page's top refreshes it, while no menu is open over
/// it. `busy` while what it asked for runs. Call it before drawing the page in
/// `page` (see [`kit::pull_refresh`]), and [`kit::paint_pull`] after.
pub fn pull_refresh(ctx: &Context, page: Rect, enabled: bool, busy: bool) -> kit::Pull {
    let enabled = enabled && !egui::Popup::is_any_open(ctx);
    kit::pull_refresh(ctx, Id::unique("phone-pull-refresh"), page, enabled, busy)
}

/// The id both [`under_page`] and [`over_page`] draw in: a page drawn under
/// a swipe has the same ids it had over it, so it shows scrolled where it
/// was left, and a page keeps its scroll as it starts to slide.
const PAGE_SALT: &str = "phone-page";

/// While a back swipe is under way, the page it goes back to, drawn by `add`
/// beneath the one sliding off `ui`'s whole rect: inside `margin` on `bg`,
/// coming in from the left, under a shade, and not taking presses. Nothing
/// otherwise. Call it before [`over_page`], in the same `ui`.
pub fn under_page(ui: &mut Ui, swipe: kit::BackSwipe, margin: egui::Margin, bg: egui::Color32, add: impl FnOnce(&mut Ui)) {
    if !swipe.moving() {
        return;
    }
    let zone = ui.max_rect();
    let rect = kit::under_rect(zone, swipe.offset);
    ui.painter().rect_filled(zone, 0.0, bg);
    // A child that takes no room in `ui`: `ui`'s rect stays the page's.
    let mut under = ui.new_child(UiBuilder::new().id_salt(PAGE_SALT).max_rect(rect - margin).layout(Layout::top_down(Align::Min)));
    under.disable();
    under.set_opacity(1.0);
    under.set_clip_rect(zone);
    without_clash_warnings(&ui.ctx().clone(), true, || add(&mut under));
    kit::paint_swipe_shade(&ui.painter().with_clip_rect(zone), zone, swipe.offset, ui.visuals().dark_mode);
}

/// The page itself in `ui`'s whole rect, drawn by `add` inside `margin` on
/// `bg`, and [`BackSwipe::offset`](kit::BackSwipe::offset) to the right
/// while a swipe takes it away.
pub fn over_page<R>(ui: &mut Ui, swipe: kit::BackSwipe, margin: egui::Margin, bg: egui::Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let zone = ui.max_rect();
    let rect = zone.translate(vec2(swipe.offset, 0.0));
    ui.painter().rect_filled(rect.intersect(zone), 0.0, bg);
    without_clash_warnings(&ui.ctx().clone(), swipe.moving(), || {
        ui.scope_builder(UiBuilder::new().id_salt(PAGE_SALT).max_rect(rect - margin).layout(Layout::top_down(Align::Min)), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(zone).intersect(rect));
            add(ui)
        })
        .inner
    })
}

/// Runs `f` with egui's warning about two widgets sharing an id off, when
/// `quiet`: the pages over and under a swipe share theirs on purpose.
pub fn without_clash_warnings<R>(ctx: &Context, quiet: bool, f: impl FnOnce() -> R) -> R {
    if !quiet {
        return f();
    }
    let was = ctx.options(|o| o.warn_on_id_clash);
    ctx.options_mut(|o| o.warn_on_id_clash = false);
    let out = f();
    ctx.options_mut(|o| o.warn_on_id_clash = was);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_compact_below_either_side_of_the_smallest_desktop() {
        let min = egui::Vec2::from(DESKTOP_MIN);
        assert!(!compact(min));
        assert!(compact(min - vec2(1.0, 0.0)) && compact(min - vec2(0.0, 1.0)));
        // An upright phone with the keyboard up is wider than tall, but narrow.
        assert!(wide(vec2(720.0, 360.0)) && !wide(vec2(360.0, 294.0)) && !wide(vec2(620.0, 700.0)));
    }

    #[test]
    fn the_player_slides_both_ways_and_then_asks_for_nothing() {
        let ctx = Context::default();
        let mut state = State { compact: true, ..State::default() };
        let frame = |state: &mut State, time: f64| {
            let mut shown = 0.0;
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            let mut full = ctx.run_ui(input, |ui| shown = state.begin(ui.ctx(), 600.0, 44.0, false).0);
            full.textures_delta.clear();
            shown
        };
        frame(&mut state, 1.0);
        state.set_player(&ctx, true, true);
        let half = frame(&mut state, 1.1);
        assert!(half > 0.0 && half < 1.0, "{half}");
        assert_eq!(frame(&mut state, 1.5), 1.0);
        assert!(state.slide.is_none());
        state.set_player(&ctx, false, true);
        assert!(frame(&mut state, 1.55) > 0.0);
        assert_eq!(frame(&mut state, 2.0), 0.0);
        // With no strip to slide down to, it's simply gone.
        state.set_player(&ctx, true, true);
        frame(&mut state, 3.0);
        state.set_player(&ctx, false, false);
        assert_eq!(frame(&mut state, 3.01), 0.0);
    }
}
