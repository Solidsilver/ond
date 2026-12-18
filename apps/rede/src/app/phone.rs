//! The compact layout: the full window at a phone's size, made for a thumb.
//!
//! Narrower or shorter than the smallest window the desktop layout was built
//! for ([`crate::MIN_SIZE`]), the title bar's player, the sidebar and the
//! breadcrumb don't fit: a phone held upright is too narrow, and turned on
//! its side too short. The full window keeps its pages but rearranges what
//! surrounds them, as a phone app would:
//!
//! - a slim top bar with Back (or, over the Player, a chevron that puts it
//!   away), the page's name, and Search and Settings at its right;
//! - a tab bar along the foot with the sidebar's places, each a target a
//!   thumb can hit;
//! - over the tabs while a book is loaded, a strip with the cover, the book
//!   and its chapter, skip back and play/pause; the rest of the strip opens
//!   the Player.
//!
//! The Player here is drawn inside the window, over the page, rather than as
//! the Player mode: switching modes resizes the window, which a phone can't
//! do and a narrow desktop window shouldn't. [`Action::Mode`] asking for the
//! Player opens this one instead, and Back, Escape, the chevron or a pull
//! down on its cover put it away. It slides up from the strip as it opens
//! and back down as it goes, drawn over the page only while it moves;
//! settled, it's in the page's place, as it always was. A swipe right from
//! the page's left edge goes back, as phones do (the kit's `back_swipe`,
//! with a chevron that follows the finger). The Player stays open while the window is briefly the desktop's size (a
//! rotation, a resize); it just isn't drawn until the window is compact again.
//!
//! A phone on its side ([`wide`]) has height to spare for nothing: the tabs
//! and the strip share one bar, and the Player puts the cover beside its
//! controls rather than over them.
//!
//! The window buttons stay off a maximized compact window (Phosh maximizes
//! every window and closes apps from its overview); a floating narrow window
//! keeps them.
//!
//! The pages read `phone.compact` for the rest: every target is at least
//! [`TOUCH`] on a side (the kit's `_sized` and `_touch` controls, the
//! Player's pills with targets larger than they're drawn, a settings
//! switch's whole row), text the desktop would elide with a tooltip has
//! somewhere else to go, and nothing names a key to press.
//!
//! At [`crate::MIN_SIZE`] and larger nothing here draws, so the desktop
//! layout is the same at every size it had before.

use super::controls;
use super::nav::Nav;
use super::view_ctx::ViewCtx;
use super::{Action, RedeApp, Route};
use crate::player::Control;
use crate::settings::Place;
use egui::{Align, FontId, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use shell::icons::{self, Icon};
use shell::theme::{Tokens, semibold};

/// The tab bar along the foot, and the now-playing strip over it.
pub(super) const TAB_H: f32 = 56.0;
pub(super) const STRIP_H: f32 = 64.0;
/// The least a touch target is, on either side.
pub(super) const TOUCH: f32 = shell::kit::TOUCH_TARGET;
/// The page's side margins: the desktop's 28 is too much of 360.
const MARGIN_X: i8 = 16;
/// How long the Player takes to slide up from the strip or back down.
const SLIDE_S: f64 = 0.2;
/// How far a pull down on the Player's cover goes before letting go puts
/// it away, and how far a press may wander up or sideways before it's
/// something else (a scroll, a swipe).
const PULL_CLOSE: f32 = 96.0;
const PULL_SLOP: f32 = 12.0;
const STRIP_COVER: f32 = 44.0;
const STRIP_PLAY: f32 = 40.0;
/// A compact window at least this wide, and wider than tall, is a phone on
/// its side: room for the tabs and the strip side by side.
const WIDE_MIN: f32 = 600.0;
/// Each tab's width when they share the bar with the strip.
const WIDE_TAB_W: f32 = 64.0;

/// Whether a full window `size` big draws the compact layout.
pub fn compact(size: egui::Vec2) -> bool {
    size.x < crate::MIN_SIZE[0] || size.y < crate::MIN_SIZE[1]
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
    /// The Player sliding up from the strip or down to it.
    slide: Option<Slide>,
    /// How far down the Player has come with a pull, in points.
    pull: f32,
    /// The height the Player slides through: the page's and the bars' under
    /// the top bar, as last drawn.
    height: f32,
    /// The Player's column is scrolled away from its top (a short window),
    /// where a pull down is the column's scroll rather than a close.
    player_scrolled: bool,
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
}

/// Where a pull down on the Player may start: its cover, set as the Player
/// draws it and read on the next press.
pub(super) fn set_grab(ctx: &egui::Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(grab_id(), rect));
}

fn grab_id() -> egui::Id {
    egui::Id::unique("rede-phone-player-grab")
}

/// The window fills the screen (a phone's shell maximizes every window):
/// its bar can't move it, so a pull down there is the Player's.
fn fills_screen(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false))
}

/// On a maximized phone even starting a move can restore the window.
/// Leave the bar to the Player's pull and to the shell in that case.
pub(super) fn window_drag(ui: &Ui, rect: Rect) {
    if compact(ui.ctx().content_rect().size()) && fills_screen(ui.ctx()) {
        return;
    }
    let bar = ui.interact(rect, ui.scope_id().with("window-drag"), Sense::CLICK | Sense::DRAG);
    if bar.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if bar.double_clicked() {
        shell::chrome::title_double_click(ui.ctx());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneAction {
    OpenPlayer,
    ClosePlayer,
}

/// Switching tabs is lateral. Keep desktop history intact if the window
/// grows, but stop the phone's back button and gesture at the tab root.
fn has_parent(nav: &Nav, tabs: crate::settings::PhoneTabs) -> bool {
    nav.can_back() && !Place::ALL.iter().any(|place| tabs.is_shown(*place) && &place.route() == nav.current())
}

impl RedeApp {
    pub(super) fn apply_phone(&mut self, action: PhoneAction) {
        let now = self.ctx.input(|i| i.time);
        let (was, (at, _)) = (self.phone.player(), self.phone.shown(now));
        self.phone.player_open = match action {
            PhoneAction::OpenPlayer => self.phone.compact,
            PhoneAction::ClosePlayer => false,
        };
        // Up from the strip, or back down to it, from wherever it is.
        match (was, self.phone.player()) {
            (false, true) => self.phone.slide(at, 1.0, now),
            (true, false) if self.player.book.is_some() => self.phone.slide(at, 0.0, now),
            _ => {}
        }
        self.ctx.request_repaint();
    }

    /// The top bar, in the title bar's place: it moves the window and leaves
    /// room for the traffic lights or our own window buttons, as that does.
    pub(super) fn phone_bar(&mut self, ui: &mut Ui) {
        let mut full = ui.available_rect_before_wrap();
        shell::csd::set_bar(ui.ctx(), full, None);
        let whole = full.expand2(vec2(12.0, 0.0));
        window_drag(ui, whole);
        use shell::csd::{Side, reserved};
        full.max.x -= reserved(ui.ctx(), Side::Right);
        full.min.x = if shell::chrome::folded(ui.ctx()) {
            whole.left() + shell::chrome::lights_w(ui.ctx())
        } else {
            (whole.left() + reserved(ui.ctx(), Side::Left)).max(full.left())
        };
        let player = self.phone.player();
        let chapters = self.panel_shown();
        let mut view = self.view();
        ui.scope_builder(UiBuilder::new().max_rect(full).layout(Layout::left_to_right(Align::Center)), |ui| view.phone_bar(ui, player, chapters));
    }

    /// The page with the tabs and the strip under it, or the Player over all
    /// of it. Returns the rect the page (or the Player) has, for the toasts
    /// and the chapters sheet.
    ///
    /// The Player slides up from the strip as it opens and back down as it
    /// closes, and follows a pull down from its cover. While it moves it is
    /// drawn over the page, which shows as it uncovers; settled open, it's
    /// drawn in the page's place, as it always was.
    pub(super) fn phone_body(&mut self, ui: &mut Ui) -> Rect {
        let t = Tokens::of(ui);
        let body = ui.available_rect_before_wrap();
        self.phone.height = body.height();
        // Put away at once (a tab, a page the Player went to): no slide up.
        if self.phone.slide.is_some_and(|s| s.to >= 1.0) && !self.phone.player() {
            self.phone.slide = None;
        }
        if self.phone.player() {
            if self.sheet.is_none()
                && self.ui.palette.is_none()
                && !self.ui.panel.sheet
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.actions.push(Action::Phone(PhoneAction::ClosePlayer));
            }
            self.pull_down(ui.ctx());
        } else {
            self.phone.pull = 0.0;
        }
        // Each frame the Player draws says again where a pull may start.
        ui.ctx().data_mut(|d| d.remove::<Rect>(grab_id()));
        let (shown, moving) = self.phone.shown(ui.input(|i| i.time));
        if moving {
            ui.ctx().request_repaint();
        } else {
            self.phone.slide = None;
        }
        let column = self.player_column_layout();
        if self.phone.player() && shown >= 1.0 {
            return egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(t.bg).inner_margin(column.0))
                .show(ui, |ui| {
                    let within = ui.max_rect();
                    self.phone.player_scrolled = self.player_column(ui, column.1) > 0.5;
                    within
                })
                .inner;
        }
        if self.phone.wide && self.player.book.is_some() {
            egui::Panel::bottom("phone-tabs")
                .exact_size(STRIP_H)
                .resizable(false)
                .frame(egui::Frame::new().fill(t.sidebar))
                .show(ui, |ui| self.view().wide_bar(ui));
        } else {
            egui::Panel::bottom("phone-tabs")
                .exact_size(TAB_H)
                .resizable(false)
                .frame(egui::Frame::new().fill(t.sidebar))
                .show(ui, |ui| self.view().phone_tabs(ui));
        }
        if self.player.book.is_some() && !self.phone.wide {
            egui::Panel::bottom("phone-strip")
                .exact_size(STRIP_H)
                .resizable(false)
                .frame(egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(MARGIN_X - 4, 0)))
                .show(ui, |ui| self.view().phone_strip(ui));
        }
        let page = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(t.bg).inner_margin(egui::Margin { left: MARGIN_X, right: MARGIN_X, top: 8, bottom: 0 }))
            .show(ui, |ui| {
                let within = ui.max_rect();
                self.notice_bar(ui);
                self.page(ui);
                if shown == 0.0 {
                    self.view().sleep_notice(ui, within);
                }
                within
            });
        if shown > 0.0 && self.player.book.is_some() {
            // The moving picture takes no input. Shield the controls it
            // covers too, including the tabs and the strip.
            ui.interact(body, ui.scope_id().with("phone-transition"), Sense::CLICK | Sense::DRAG);
            self.sliding_player(ui.ctx(), body, shown, column);
        } else {
            // A swipe in from the page's left edge goes back, as phones do.
            let parent = self.sheet.is_none()
                && self.ui.palette.is_none()
                && !self.ui.panel.sheet
                && !egui::Popup::is_any_open(ui.ctx())
                && has_parent(&self.ui.nav, self.shown.phone_tabs);
            if shell::kit::back_swipe(ui.ctx(), egui::Id::unique("rede-phone-swipe-back"), page.response.rect, parent) {
                self.actions.push(Action::Back);
            }
        }
        page.inner
    }

    /// The Player's margins round its column, and the least height the
    /// column is given before it scrolls.
    fn player_column_layout(&self) -> (egui::Margin, f32) {
        // On its side the window is short: the column fits only if the
        // margins give it what they can.
        // The pills' targets reach into the bottom margin (see
        // `player_view::PILL_PAD`), so it gives that up.
        let pad = super::player_view::PILL_PAD as i8;
        let (top, bottom, min_h) = if self.phone.wide { (4, 8 - pad, super::player_view::WIDE_MIN_H) } else { (8, 16 - pad, super::player_view::LARGE_MIN_H) };
        (egui::Margin { left: MARGIN_X, right: MARGIN_X, top, bottom }, min_h)
    }

    /// The Player's column in `ui`, at least `min_h` tall. Returns how far
    /// it's scrolled.
    fn player_column(&mut self, ui: &mut Ui, min_h: f32) -> f32 {
        // A short window scrolls the column rather than cut its controls
        // off: the window can't grow to fit it. The column is given its
        // height, since the Player shares out what it has and a scroll
        // area's is unbounded.
        let h = ui.available_height().max(min_h);
        let out = egui::ScrollArea::vertical().id_salt("phone-player").auto_shrink([false; 2]).show(ui, |ui| {
            let rect = Rect::from_min_size(ui.max_rect().min, vec2(ui.available_width(), h));
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| self.view().large_player(ui));
        });
        out.state.clamped_offset().y
    }

    /// The Player `shown` of the way up over the page in `body`, on a layer
    /// of its own that takes no presses while it moves.
    fn sliding_player(&mut self, ctx: &egui::Context, body: Rect, shown: f32, (margin, min_h): (egui::Margin, f32)) {
        let t = Tokens::of_ctx(ctx);
        let rect = body.translate(vec2(0.0, ((1.0 - shown) * body.height()).round()));
        egui::Area::new(egui::Id::unique("rede-phone-player-slide"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.min)
            .constrain(false)
            .fade_in(false)
            .interactable(false)
            .show(ctx, |ui| {
                // Over the page, with a soft edge above it as a sheet has.
                ui.disable();
                ui.set_opacity(1.0);
                ui.set_clip_rect(body);
                let dark = ui.visuals().dark_mode;
                let shadow = egui::Shadow { offset: [0, -2], blur: 16, spread: 0, color: egui::Color32::from_black_alpha(if dark { 110 } else { 36 }) };
                ui.painter().add(shadow.as_shape(rect, 0));
                ui.painter().rect_filled(rect, 0.0, t.bg);
                ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, t.hairline));
                let inner = rect - margin;
                ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)), |ui| self.player_column(ui, min_h));
            });
    }

    /// A press on the Player's cover (or, on a phone, its bar) dragged down
    /// brings the Player down with it; let go past [`PULL_CLOSE`] and it
    /// slides away, short of it and it slides back. Read from the raw
    /// pointer, as a swipe back is; a column scrolled from its top keeps
    /// the drag for its scroll.
    fn pull_down(&mut self, ctx: &egui::Context) {
        if self.sheet.is_some() || self.ui.palette.is_some() || egui::Popup::is_any_open(ctx) || self.phone.slide.is_some() {
            self.phone.pull = 0.0;
            return;
        }
        let screen = ctx.content_rect();
        let bar = Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + super::BAR_H));
        let grab = ctx.data(|d| d.get_temp::<Rect>(grab_id()));
        let maximized = fills_screen(ctx);
        let drag = shell::kit::primary_drag(
            ctx,
            egui::Id::unique("rede-phone-pull"),
            |o| (maximized && bar.contains(o)) || (!self.phone.player_scrolled && grab.is_some_and(|g| g.contains(o))),
            |d| d.y >= -PULL_SLOP && (d.x.abs() <= PULL_SLOP || d.x.abs() <= d.y),
        );
        let Some(drag) = drag else {
            self.phone.pull = 0.0;
            return;
        };
        self.phone.pull = drag.travel.y.max(0.0);
        if drag.released {
            if self.phone.pull >= PULL_CLOSE {
                self.actions.push(Action::Phone(PhoneAction::ClosePlayer));
            } else {
                let now = ctx.input(|i| i.time);
                self.phone.slide(self.phone.shown(now).0, 1.0, now);
            }
        }
    }
}

impl ViewCtx<'_> {
    fn phone_bar(&mut self, ui: &mut Ui, player: bool, chapters: bool) {
        let t = Tokens::of(ui);
        let size = vec2(TOUCH, TOUCH);
        ui.spacing_mut().item_spacing.x = 0.0;
        if player {
            if icons::sized_button(ui, Icon::ChevronDown, "Close the Player", size, 16.0, Some(t.text)).clicked() {
                self.actions.push(Action::Phone(PhoneAction::ClosePlayer));
            }
        } else if has_parent(self.nav, self.phone_tabs) {
            if icons::sized_button(ui, Icon::ChevronLeft, "Back", size, 16.0, Some(t.text)).clicked() {
                self.actions.push(Action::Back);
            }
        } else {
            ui.add_space(4.0);
        }
        let right = if player { TOUCH } else { 2.0 * TOUCH };
        let room = (ui.available_width() - right - 4.0).max(0.0);
        let title = if player { "Now playing".to_owned() } else { self.phone_title(self.nav.current()) };
        let subtitle = if player {
            None
        } else {
            match self.nav.current() {
                Route::Library => Some(match self.visible_books().len() {
                    1 => "1 book".into(),
                    n => format!("{n} books"),
                }),
                Route::AllSeries => Some(format!("{} series", self.books.all_series(self.effective_library).len())),
                _ => None,
            }
        };
        let (slot, _) = ui.allocate_exact_size(vec2(room, TOUCH), Sense::hover());
        // Center on the window where possible, keeping clear of both the
        // actions and any window buttons on a narrow desktop.
        let center = ui.ctx().content_rect().center().x;
        let title = crate::widgets::elide(ui, &title, FontId::new(16.0, semibold()), t.text, room);
        let sub = subtitle.as_ref().map(|text| crate::widgets::elide(ui, text, FontId::proportional(12.0), t.muted, room));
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
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if player {
                let label = if chapters { "Hide chapters" } else { "Show chapters" };
                let toggle = icons::sized_button(ui, Icon::Queue, label, size, 16.0, Some(if chapters { t.accent } else { t.muted }));
                if toggle.clicked() {
                    self.actions.push(Action::Panel(super::panel::PanelAction::Toggle));
                }
            } else {
                if icons::sized_button(ui, Icon::Gear, "Settings", size, 16.0, Some(t.muted)).clicked() {
                    self.actions.push(Action::Settings(super::settings_page::SettingsAction::Menu));
                }
                if icons::sized_button(ui, Icon::Search, "Search", size, 16.0, Some(t.muted)).clicked() {
                    self.actions.push(Action::OpenPalette);
                }
            }
        });
    }

    /// Detail pages already show the full book or series name in the content.
    fn phone_title(&self, route: &Route) -> String {
        match route {
            Route::Book(_) => "Book".into(),
            Route::Series(_) => "Series".into(),
            Route::Server(_) => self.server.label().to_owned(),
            other => Place::ALL.into_iter().find(|p| &p.route() == other).map_or("", Place::label).to_owned(),
        }
    }

    /// The places, evenly across the foot: an icon over its name, the one
    /// the page belongs to in the accent.
    fn phone_tabs(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        ui.painter().hline(full.x_range(), full.top(), egui::Stroke::new(1.0, t.hairline));
        // Centred in a bar taller than their own (beside the strip).
        let drop = ((full.height() - TAB_H) / 2.0).max(0.0);
        let w = full.width() / self.phone_tabs.shown().count() as f32;
        let active = self.nav.place();
        for (i, place) in self.phone_tabs.shown().enumerate() {
            let (route, icon) = (place.route(), place.icon());
            let name = place.label();
            let rect = Rect::from_min_size(pos2(full.left() + w * i as f32, full.top()), vec2(w, full.height()));
            let on = active == &route;
            let resp = ui.interact(rect, ui.scope_id().with(("phone-tab", place)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
            let ink = if on {
                t.accent
            } else if resp.hovered() {
                t.text
            } else {
                t.muted
            };
            icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.center().x, rect.top() + drop + 20.0), vec2(20.0, 20.0)), icon, ink);
            ui.painter().text(pos2(rect.center().x, rect.top() + drop + 40.0), egui::Align2::CENTER_CENTER, name, FontId::proportional(11.0), ink);
            if resp.clicked() && self.nav.current() != &route {
                self.actions.push(Action::Go(route));
            }
        }
    }

    /// On its side, one bar: the tabs at their own width at the left and the
    /// strip, on its own color, in the rest.
    fn wide_bar(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        let tabs_w = (WIDE_TAB_W * self.phone_tabs.shown().count() as f32).min(full.width() / 2.0).floor();
        let tabs = Rect::from_min_max(full.min, pos2(full.left() + tabs_w, full.bottom()));
        let strip = Rect::from_min_max(pos2(tabs.right(), full.top()), full.max);
        ui.painter().rect_filled(strip, 0.0, t.panel);
        ui.painter().vline(strip.left(), full.y_range(), egui::Stroke::new(1.0, t.hairline));
        let mut left = ui.new_child(UiBuilder::new().id_salt("wide-tabs").max_rect(tabs));
        left.set_clip_rect(tabs.intersect(ui.clip_rect()));
        self.phone_tabs(&mut left);
        // The strip's own margins, as its panel has them in portrait; its
        // progress line runs the whole of it.
        let inner = strip.shrink2(vec2(f32::from(MARGIN_X - 4), 0.0));
        let mut right = ui.new_child(UiBuilder::new().id_salt("wide-strip").max_rect(inner));
        right.set_clip_rect(strip.intersect(ui.clip_rect()));
        self.phone_strip(&mut right);
    }

    /// The book loaded: where the chapter is as a line along the top, the
    /// cover, the book over the chapter, skip back and play/pause. Anywhere
    /// but the buttons opens the Player.
    fn phone_strip(&mut self, ui: &mut Ui) {
        let Some(book) = &self.player.book else { return };
        let t = Tokens::of(ui);
        let full = ui.max_rect();
        let open = ui.interact(full, ui.scope_id().with("phone-strip"), Sense::click());
        open.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Open the Player"));
        if open.clicked() {
            self.actions.push(Action::Phone(PhoneAction::OpenPlayer));
        }
        let at = self.player.position;
        let (start, end) = book.timeline.chapter_range(at);
        let fraction = ((at - start) / (end - start).max(1.0)).clamp(0.0, 1.0) as f32;
        let line = ui.painter().clip_rect().x_range();
        ui.painter().hline(line, full.top() + 0.5, egui::Stroke::new(1.0, t.hairline));
        let done = egui::Rangef::new(line.min, line.min + line.span() * fraction);
        ui.painter().hline(done, full.top() + 1.0, egui::Stroke::new(2.0, t.accent));

        let cover = Rect::from_min_size(pos2(full.left(), full.center().y - STRIP_COVER / 2.0), vec2(STRIP_COVER, STRIP_COVER));
        self.art.paint(ui, cover, book.item.summary.cover.as_deref(), 4, &super::library::stand_in(&book.item.summary));
        let buttons = 2.0 * TOUCH;
        let text_left = cover.right() + 10.0;
        let room = (full.right() - buttons - 8.0 - text_left).max(0.0);
        let chapter = book.timeline.chapter(at).map(|i| book.timeline.chapters[i].title.as_str()).unwrap_or("Audiobook");
        let title = crate::widgets::elide(ui, &book.item.summary.title, FontId::new(14.0, semibold()), t.text, room);
        let sub = crate::widgets::elide(ui, chapter, FontId::proportional(12.0), t.muted, room);
        let top = full.center().y - (title.size().y + 2.0 + sub.size().y) / 2.0;
        let title_h = title.size().y;
        ui.painter().galley(pos2(text_left, top), title, t.text);
        ui.painter().galley(pos2(text_left, top + title_h + 2.0), sub, t.muted);

        let row = Rect::from_min_max(pos2(full.right() - buttons, full.top()), full.max);
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let back = self.playback.skip_back;
            if icons::sized_button(ui, Icon::SkipBack(back), &format!("Back {back} seconds"), vec2(TOUCH, TOUCH), 26.0, Some(t.text)).clicked() {
                self.actions.push(Action::Playback(Control::Skip(-f64::from(back))));
            }
            let (slot, _) = ui.allocate_exact_size(vec2(TOUCH, TOUCH), Sense::hover());
            let mut play = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(slot.center(), vec2(STRIP_PLAY, STRIP_PLAY))));
            if controls::round_play(&mut play, STRIP_PLAY, t.text, t.panel, self.player.paused || !self.player.active).clicked() {
                self.actions.push(Action::Playback(Control::Toggle));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::path::Path;

    /// A phone-sized window, as small as Rede opens.
    const PHONE: [f32; 2] = [360.0, 720.0];

    /// A window `size` big with the fixture library in it, `setup` done to it.
    fn window(dir: &Path, size: [f32; 2], setup: impl FnOnce(&mut RedeApp)) -> Harness<'static, Option<RedeApp>> {
        window_stepped(dir, size, 0.25, setup)
    }

    /// [`window`] whose frames are `step` seconds apart: a 60th, to watch
    /// something move.
    fn window_stepped(dir: &Path, size: [f32; 2], step: f32, setup: impl FnOnce(&mut RedeApp)) -> Harness<'static, Option<RedeApp>> {
        let builder = Harness::builder().with_size(egui::vec2(size[0], size[1])).with_os(egui::os::OperatingSystem::Mac).with_step_dt(step);
        let mut h = builder.build_ui_state(
            |ui, app: &mut Option<RedeApp>| {
                if let Some(app) = app {
                    whole_window(ui, |ui| app.main_ui(ui));
                }
            },
            None,
        );
        let ctx = h.ctx.clone();
        let mut app = app(&ctx, dir, BOOKS.len());
        setup(&mut app);
        *h.state_mut() = Some(app);
        h.run_steps(3);
        h
    }

    fn state<'a>(h: &'a Harness<'static, Option<RedeApp>>) -> &'a RedeApp {
        h.state().as_ref().expect("the fixture app")
    }

    /// A phone on its side, and a shorter one.
    const SIDEWAYS: [f32; 2] = [720.0, 330.0];
    const SIDEWAYS_SHORT: [f32; 2] = [760.0, 300.0];

    #[test]
    fn the_compact_layout_takes_over_only_below_the_desktops_smallest_window() {
        let (min, v) = (egui::Vec2::from(crate::MIN_SIZE), egui::vec2);
        assert!(compact(egui::Vec2::from(crate::COMPACT_MIN)));
        assert!(compact(min - v(1.0, 0.0)));
        assert!(compact(min - v(0.0, 1.0)), "too short for the desktop layout");
        assert!(compact(egui::Vec2::from(SIDEWAYS)) && compact(v(FULL[0], 300.0)));
        assert!(!compact(min));
        assert!(!compact(egui::Vec2::from(FULL)));
        // On its side only when there's room for the tabs beside the strip:
        // an upright phone with the keyboard up is wider than tall, but narrow.
        assert!(wide(egui::Vec2::from(SIDEWAYS)) && wide(egui::Vec2::from(SIDEWAYS_SHORT)));
        assert!(!wide(egui::Vec2::from(crate::COMPACT_MIN)) && !wide(egui::Vec2::from(PHONE)) && !wide(v(620.0, 700.0)));
    }

    #[test]
    fn a_phone_on_its_side_has_the_tabs_and_the_strip_on_one_bar() {
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), SIDEWAYS, |app| playing(app, true));
        assert!(state(&h).phone.compact && state(&h).phone.wide);
        assert!(h.query_by_label_contains("Show chapters (").is_none(), "no desktop title bar");
        let strip = h.get_by_label("Open the Player").rect();
        let stats = h.get_by_role_and_label(Role::Tab, "Stats").rect();
        assert!((strip.top() - stats.top()).abs() < 1.0 && stats.right() <= strip.left() + 1.0, "{stats:?} {strip:?}");
        assert!((strip.bottom() - SIDEWAYS[1]).abs() < 1.0 && strip.height() >= STRIP_H - 1.0, "{strip:?}");
        h.get_by_label("Back 15 seconds");
        assert!(h.get_by_label("Play").rect().right() <= SIDEWAYS[0], "the strip's buttons inside the window");
    }

    #[test]
    fn the_player_on_its_side_puts_the_cover_beside_its_controls_and_fits() {
        for size in [SIDEWAYS, SIDEWAYS_SHORT] {
            let dir = tempfile::tempdir().unwrap();
            let h = window(dir.path(), size, |app| {
                playing(app, true);
                app.phone.player_open = true;
            });
            h.get_by_label("Close the Player");
            let play = h.get_by_label("Play").rect();
            assert!(play.center().x > size[0] / 2.0, "the controls beside the cover: {play:?}");
            for control in
                ["Play", &shell::keys::shown("Previous chapter (⇧←)"), &shell::keys::shown("Next chapter (⇧→)"), &shell::keys::shown("Add bookmark (⌘B)")]
            {
                let rect = h.get_by_label(control).rect();
                assert!(rect.top() >= super::super::BAR_H && rect.bottom() <= size[1] && rect.right() <= size[0], "{size:?} {control}: {rect:?}");
            }
            let prev = h.get_by_label(&shell::keys::shown("Previous chapter (⇧←)")).rect();
            let next = h.get_by_label(&shell::keys::shown("Next chapter (⇧→)")).rect();
            assert!(next.right() - prev.left() < 420.0, "a column, not the window's width: {prev:?} {next:?}");
        }
    }

    #[test]
    fn the_chapters_on_its_side_take_the_covers_place_beside_the_controls() {
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), SIDEWAYS, |app| {
            playing(app, true);
            app.phone.player_open = true;
            app.ui.panel.sheet = true;
        });
        let row = h.get_by_label_contains(", playing").rect();
        let play = h.get_by_label("Play").rect();
        assert!(row.right() < play.left() && row.height() >= super::super::panel::TOUCH_ROW_H - 0.5, "{row:?} {play:?}");
        assert!(play.bottom() <= SIDEWAYS[1]);
    }

    #[test]
    fn turning_the_phone_or_widening_the_window_keeps_the_player_open() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| playing(app, true));
        h.get_by_label("Open the Player").click();
        h.run_steps(3);
        h.set_size(egui::Vec2::from(SIDEWAYS));
        h.run_steps(3);
        h.get_by_label("Close the Player");
        // A frame or two at the desktop's size: the desktop layout, without
        // the Player over it, and Back is the desktop's own.
        h.set_size(egui::vec2(crate::MIN_SIZE[0], 560.0));
        h.run_steps(3);
        assert!(!state(&h).phone.compact && h.query_by_label("Close the Player").is_none());
        h.get_by_label_contains("Show chapters (");
        h.set_size(egui::Vec2::from(PHONE));
        h.run_steps(3);
        h.get_by_label("Close the Player");
    }

    /// A Linux window with our own window buttons, `maximized` or floating.
    fn linux_window(dir: &Path, size: [f32; 2], maximized: bool) -> Harness<'static, Option<RedeApp>> {
        let mut h = Harness::builder().with_size(egui::vec2(size[0], size[1])).with_os(egui::os::OperatingSystem::Nix).build_ui_state(
            |ui, app: &mut Option<RedeApp>| {
                if let Some(app) = app {
                    whole_window(ui, |ui| app.main_ui(ui));
                }
                shell::csd::overlay(ui.ctx(), Some(super::super::BAR_H));
            },
            None,
        );
        shell::csd::preview(&h.ctx, true);
        shell::csd::set_window(&h.ctx, true, true);
        shell::chrome::preview_unfolded(&h.ctx, true);
        h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(maximized);
        let app = app(&h.ctx.clone(), dir, BOOKS.len());
        *h.state_mut() = Some(app);
        h.run_steps(3);
        h
    }

    #[test]
    fn a_drag_on_the_bar_moves_a_floating_window_or_closes_a_maximized_player() {
        for maximized in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let mut h = linux_window(dir.path(), PHONE, maximized);
            let app = h.state_mut().as_mut().unwrap();
            playing(app, true);
            app.phone.player_open = true;
            h.run_steps(3);
            let from = pos2(150.0, 25.0);
            let to = from + vec2(0.0, PULL_CLOSE + 20.0);
            h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
            h.step();
            h.event(egui::Event::PointerMoved(to));
            h.step();
            let commands = &h.output().viewport_output[&egui::ViewportId::ROOT].commands;
            assert_eq!(commands.contains(&egui::ViewportCommand::StartDrag), !maximized);
            lift(&mut h, to);
            settle(&mut h);
            assert_eq!(state(&h).phone.player_open, !maximized);
        }
    }

    #[test]
    fn a_maximized_phone_window_has_no_window_buttons_and_a_floating_one_keeps_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = linux_window(dir.path(), PHONE, true);
        assert!(h.query_by_role_and_label(Role::Button, "Close").is_none());
        let settings = h.get_by_role_and_label(Role::Button, "Settings").rect();
        assert!(settings.right() >= PHONE[0] - 8.0, "the gear keeps the corner: {settings:?}");
        // Settings' own bar, too.
        h.get_by_role_and_label(Role::Button, "Settings").click();
        h.run_steps(3);
        h.get_by_label("Close Settings");
        assert!(h.query_by_role_and_label(Role::Button, "Close").is_none());
        drop(h);
        let h = linux_window(dir.path(), PHONE, false);
        let close = h.get_by_role_and_label(Role::Button, "Close").rect();
        let settings = h.get_by_role_and_label(Role::Button, "Settings").rect();
        assert!(settings.right() <= close.left(), "{settings:?} {close:?}");
    }

    #[test]
    fn a_phone_window_has_tabs_search_and_settings_and_no_sidebar() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |_| {});
        assert!(state(&h).phone.compact);
        for name in ["Home", "Library", "Series", "Downloads", "Stats"] {
            h.get_by_role_and_label(Role::Tab, name);
        }
        h.get_by_role_and_label(Role::Button, "Search");
        h.get_by_role_and_label(Role::Button, "Settings");
        assert!(h.query_by_label("Open the Player").is_none(), "no strip while nothing is loaded");
        assert!(h.query_by_label_contains("sidebar (").is_none());
        h.get_by_role_and_label(Role::Tab, "Series").click();
        h.run_steps(2);
        assert_eq!(state(&h).ui.nav.current(), &Route::AllSeries);
        assert!(h.query_by_role_and_label(Role::Button, "Back").is_none());
    }

    #[test]
    fn a_long_series_and_resume_title_keep_both_columns_inside_the_phone() {
        let dir = tempfile::tempdir().unwrap();
        let name = "A Hercule Poirot Mystery";
        let h = window(dir.path(), PHONE, |app| {
            let mut books = summaries();
            books[0].title = "The Early Cases of Hercule Poirot and Other Mysteries".into();
            for i in [0, 3] {
                books[i].series[0].name = name.into();
            }
            app.books.set(books);
            let item = accounts::ItemKey::new(account().id, "book-0");
            app.positions.insert("book-0".into(), sources::Progress { item, position: sources::Position::from_secs(100.0), finished: false, at: None });
            app.go(Route::Series(name.into()));
        });
        h.get_by_role_and_label(Role::Button, "Resume");
        let second = h.get_by_label_contains("The Dispossessed by").rect();
        assert!(second.left() > PHONE[0] / 2.0 && second.right() <= PHONE[0] - f32::from(MARGIN_X), "{second:?}");
    }

    #[test]
    fn a_series_book_count_sits_below_a_wrapped_title_inside_the_phone() {
        let dir = tempfile::tempdir().unwrap();
        let name = "The Complete Chronicles of Hercule Poirot and Miss Marple";
        let h = window(dir.path(), PHONE, |app| {
            let mut books = summaries();
            for i in [0, 3] {
                books[i].series[0].name = name.into();
            }
            app.books.set(books);
            app.go(Route::Series(name.into()));
        });
        let title = h.get_by_label(name).rect();
        let count = h.get_by_label("2 books").rect();
        assert!(title.height() > 30.0, "expected a multi-line wrapped title: {title:?}");
        assert!(title.right() <= PHONE[0] - f32::from(MARGIN_X), "{title:?}");
        assert!(count.top() >= title.bottom(), "count should sit below the wrapped title: title={title:?}, count={count:?}");
        assert!(count.left() >= f32::from(MARGIN_X) - 1.0 && count.right() <= PHONE[0] - f32::from(MARGIN_X), "{count:?}");
    }

    #[test]
    fn the_book_title_is_centered_in_the_phone() {
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), PHONE, |app| app.go(book_route(1)));
        let title = h.get_by_label("Dune").rect();
        assert!((title.center().x - PHONE[0] / 2.0).abs() <= 1.0, "{title:?}");
    }

    #[test]
    fn the_book_header_is_centred_with_play_across_its_column() {
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), PHONE, |app| {
            playing(app, true);
            app.go(book_route(0));
        });
        let middle = PHONE[0] / 2.0;
        let centred = |rect: egui::Rect, what: &str| assert!((rect.center().x - middle).abs() <= 1.5, "{what} off centre: {rect:?}");
        let play = h.get_by_role_and_label(Role::Button, "Resume · 4h 57m left at 1.5×").rect();
        centred(play, "Resume");
        assert!(play.width() >= 300.0 && play.height() >= TOUCH, "a thumb's Play: {play:?}");
        let download = h.get_by_role_and_label(Role::Button, "Download").rect();
        let more = h.get_by_label_contains("More for").rect();
        assert!(download.top() >= play.bottom() && (download.top() - more.top()).abs() < 1.0, "under Play, side by side: {download:?} {more:?}");
        assert!((download.left() - play.left()).abs() < 1.0 && (more.right() - play.right()).abs() < 1.0, "across Play's width: {download:?} {more:?}");
        // The facts, on one line here: its first and last ends equally far in.
        let first = h.get_by_label("Read by George Guidall").rect();
        let last = h.get_by_label("11 hr 22 min").rect();
        assert!(((first.left() - f32::from(MARGIN_X)) - (PHONE[0] - f32::from(MARGIN_X) - last.right())).abs() <= 2.0, "{first:?} {last:?}");
        centred(h.get_by_role_and_label(Role::ProgressIndicator, "3h 56m of 11h 22m · 34%").rect(), "the bar");
        centred(h.get_by_role_and_label(Role::Label, "3h 56m of 11h 22m · 34%").rect(), "how far along");
    }

    #[test]
    fn recently_added_follows_continue_listening_without_a_hole() {
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), PHONE, |app| {
            in_progress(app);
            app.go(Route::Home);
        });
        // Its card, over its tile in Recently added.
        let card = h.query_all_by_label_contains("Piranesi by").map(|n| n.rect()).min_by(|a, b| a.top().total_cmp(&b.top())).expect("Piranesi's card");
        let heading = h.get_by_label("Recently added").rect();
        let gap = heading.top() - card.bottom();
        assert!((16.0..=36.0).contains(&gap), "{gap} between {card:?} and {heading:?}");
    }

    #[test]
    fn the_stats_keep_inside_the_phone_with_the_tiles_two_by_two() {
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), PHONE, |app| {
            listening_history(app);
            app.go(Route::Stats);
        });
        let right = PHONE[0] - f32::from(MARGIN_X);
        let listened = h.get_by_label_contains("Listened: ").rect();
        let streak = h.get_by_label_contains("Streak: ").rect();
        let finished = h.get_by_label_contains("Finished: ").rect();
        assert!((listened.top() - streak.top()).abs() < 1.0 && streak.left() > listened.right(), "{listened:?} {streak:?}");
        assert!(finished.top() > listened.bottom() && (finished.left() - listened.left()).abs() < 1.0, "{finished:?}");
        assert!(streak.right() <= right + 0.5, "{streak:?}");
        let pill = h.get_by_role_and_label(Role::Label, "Night owl").rect();
        let why = h.get_by_label_contains("of your listening is after").rect();
        assert!(why.top() >= pill.bottom() && why.right() <= right, "under the pill, inside the page: {pill:?} {why:?}");
    }

    #[test]
    fn each_tab_has_just_one_heading_and_the_library_count_follows_the_filter() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| app.go(Route::Library));
        for name in ["Library", "Home", "Series", "Downloads", "Stats"] {
            h.get_by_role_and_label(Role::Tab, name).click();
            h.run_steps(3);
            let heading = h.get_by_role_and_label(Role::Label, name);
            assert!(heading.rect().bottom() <= super::super::BAR_H);
            if name == "Library" {
                assert!(h.query_by_label("Books").is_none());
                h.get_by_label(&format!("{} books", BOOKS.len()));
                h.get_by_label("Show: All").click();
                h.run_steps(2);
                h.get_by_label("Downloaded").click();
                h.run_steps(3);
                h.get_by_label("0 books");
            }
        }
    }

    #[test]
    fn a_custom_tab_order_changes_the_visible_buttons_and_their_destinations() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| {
            let tabs = app.shown.phone_tabs.moved(Place::Stats, -4).with_shown(Place::Series, false);
            app.apply_prefs(super::super::PrefsAction::PhoneTabs(tabs));
        });
        assert!(h.query_by_role_and_label(Role::Tab, "Series").is_none());
        let stats = h.get_by_role_and_label(Role::Tab, "Stats");
        assert!(stats.rect().left() < h.get_by_role_and_label(Role::Tab, "Home").rect().left());
        stats.click();
        h.run_steps(2);
        assert_eq!(state(&h).ui.nav.current(), &Route::Stats);
    }

    #[test]
    fn tapping_the_active_tab_returns_from_a_book_to_its_root() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| {
            app.go(Route::Home);
            app.go(book_route(0));
        });
        h.get_by_role_and_label(Role::Button, "Back");
        h.get_by_role_and_label(Role::Tab, "Home").click();
        h.run_steps(2);
        assert_eq!(state(&h).ui.nav.current(), &Route::Home);
        assert!(h.query_by_role_and_label(Role::Button, "Back").is_none());
    }

    #[test]
    fn the_last_player_controls_can_scroll_into_a_short_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), crate::COMPACT_MIN, |app| {
            playing(app, true);
            app.phone.player_open = true;
        });
        let bookmark = &shell::keys::shown("Add bookmark (⌘B)");
        h.get_by_label(bookmark).scroll_to_me();
        h.run_steps(6);
        let rect = h.get_by_label(bookmark).rect();
        assert!(rect.top() >= TOUCH && rect.bottom() <= crate::COMPACT_MIN[1], "{rect:?}");
    }

    #[test]
    fn a_wide_window_keeps_the_desktop_layout() {
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), [crate::MIN_SIZE[0], 560.0], |app| playing(app, true));
        assert!(!state(&h).phone.compact);
        assert!(h.query_by_label("Close the Player").is_none() && h.query_by_label("Search").is_none());
        h.get_by_label_contains("Show chapters (");
    }

    #[test]
    fn the_strip_opens_the_player_in_the_window_and_back_puts_it_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| playing(app, true));
        h.get_by_label("Back 15 seconds");
        h.get_by_label("Play");
        h.get_by_label("Open the Player").click();
        h.run_steps(3);
        assert!(state(&h).phone.player_open);
        assert_eq!(state(&h).mode, crate::window::Mode::Full, "the window keeps its size");
        h.get_by_label(&shell::keys::shown("Previous chapter (⇧←)"));
        h.get_by_label(&shell::keys::shown("Add bookmark (⌘B)"));
        h.get_by_label("Close the Player").click();
        h.run_steps(2);
        assert!(!state(&h).phone.player_open);
        // The desktop's Player shortcut opens this Player too, and Escape
        // puts it away.
        if let Some(app) = h.state_mut() {
            app.apply(Action::Mode(crate::window::Mode::Player));
        }
        h.run_steps(2);
        assert!(state(&h).phone.player_open);
        assert_eq!(state(&h).mode, crate::window::Mode::Full);
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
        assert!(!state(&h).phone.player_open);
    }

    #[test]
    fn the_strips_play_button_plays_without_opening_the_player() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| playing(app, true));
        h.get_by_label("Play").click();
        h.run_steps(2);
        assert!(!state(&h).phone.player_open);
    }

    /// A finger pressed at `from`, dragged to `to` over a frame, and lifted.
    fn swipe(h: &mut Harness<'static, Option<RedeApp>>, from: egui::Pos2, to: egui::Pos2) {
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
        h.run_steps(1);
        h.event(egui::Event::PointerMoved(to));
        h.run_steps(1);
        h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
        h.run_steps(2);
    }

    #[test]
    fn a_swipe_from_the_left_edge_goes_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| {
            app.go(Route::Library);
            app.go(book_route(0));
        });
        swipe(&mut h, pos2(4.0, 300.0), pos2(140.0, 306.0));
        assert_eq!(state(&h).ui.nav.current(), &Route::Library);
    }

    const FRAME: f32 = 1.0 / 60.0;
    const PREVIOUS: &str = "Previous chapter (⇧←)";

    /// Where the Player's Previous chapter is, if it's drawn.
    fn previous(h: &Harness<'static, Option<RedeApp>>) -> Option<Rect> {
        h.query_by_label(&shell::keys::shown(PREVIOUS)).map(|n| n.rect())
    }

    /// Steps until nothing moves, and says so: no frame is asked for.
    fn settle(h: &mut Harness<'static, Option<RedeApp>>) {
        h.run_steps(30);
        h.step();
        assert!(!h.ctx.has_requested_repaint(), "still asking for frames once settled");
    }

    #[test]
    fn the_player_slides_up_from_the_strip_and_down_to_it_and_then_rests() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window_stepped(dir.path(), PHONE, FRAME, |app| playing(app, true));
        h.get_by_label("Open the Player").click();
        h.run_steps(6);
        let rising = previous(&h).expect("drawn as it rises");
        assert!(h.ctx.has_requested_repaint(), "moving");
        settle(&mut h);
        let open = previous(&h).unwrap();
        assert!(rising.top() > open.top() + 20.0, "it came up from below: {rising:?} {open:?}");
        assert!(h.query_by_label("Open the Player").is_none(), "settled, it has the page's place");
        h.get_by_label("Close the Player").click();
        h.run_steps(3);
        let falling = previous(&h).expect("drawn as it falls");
        assert!(falling.top() > open.top() && h.ctx.has_requested_repaint(), "{falling:?}");
        assert!(!state(&h).phone.player_open, "closed at once; only the picture lags");
        settle(&mut h);
        assert!(previous(&h).is_none());
        h.get_by_label("Open the Player");
        // Up again, it comes to rest where it was.
        h.get_by_label("Open the Player").click();
        settle(&mut h);
        assert_eq!(previous(&h), Some(open));
    }

    /// A finger pressed at `from` and dragged to `to`, still down.
    fn press_and_drag(h: &mut Harness<'static, Option<RedeApp>>, from: egui::Pos2, to: egui::Pos2) {
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
        h.run_steps(1);
        for k in 1..=4 {
            h.event(egui::Event::PointerMoved(from + (to - from) * k as f32 / 4.0));
            h.run_steps(1);
        }
    }

    fn lift(h: &mut Harness<'static, Option<RedeApp>>, at: egui::Pos2) {
        h.input_mut().events.extend([
            egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() },
            egui::Event::PointerGone,
        ]);
    }

    #[test]
    fn a_pull_down_on_the_cover_brings_the_player_down_and_puts_it_away() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window_stepped(dir.path(), PHONE, FRAME, |app| {
            playing(app, true);
            app.phone.player_open = true;
        });
        settle(&mut h);
        let open = previous(&h).unwrap();
        let (from, to) = (pos2(180.0, 200.0), pos2(184.0, 360.0));
        press_and_drag(&mut h, from, to);
        let pulled = previous(&h).expect("the Player follows the finger");
        assert!((pulled.top() - open.top() - 160.0).abs() < 2.0, "{pulled:?} {open:?}");
        lift(&mut h, to);
        settle(&mut h);
        assert!(!state(&h).phone.player_open && previous(&h).is_none());
    }

    #[test]
    fn a_cancelled_pull_cannot_close_the_player_on_a_later_release() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window_stepped(dir.path(), PHONE, FRAME, |app| {
            playing(app, true);
            app.phone.player_open = true;
        });
        let open = previous(&h).unwrap();
        let to = pos2(180.0, 360.0);
        press_and_drag(&mut h, pos2(180.0, 200.0), to);
        h.remove_cursor();
        h.step();
        lift(&mut h, to);
        settle(&mut h);
        assert_eq!(previous(&h), Some(open));
    }

    #[test]
    fn a_drag_in_the_speed_menu_does_not_pull_down_the_player() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window_stepped(dir.path(), PHONE, FRAME, |app| {
            playing(app, true);
            app.phone.player_open = true;
        });
        h.get_by_label("Playback speed, 1.5×").click();
        h.run_steps(4);
        let start = h.get_by_label("0.8×").rect().center();
        swipe(&mut h, start, start + vec2(0.0, PULL_CLOSE + 20.0));
        assert!(state(&h).phone.player_open);
    }

    #[test]
    fn a_sideways_phone_can_reach_the_bottom_of_the_playback_menu() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), SIDEWAYS_SHORT, |app| {
            playing(app, true);
            app.phone.player_open = true;
        });
        h.get_by_label("Playback speed, 1.5×").click();
        h.run_steps(3);
        h.get_by_label("Settings…").scroll_to_me();
        h.run_steps(6);
        let settings = h.get_by_label("Settings…").rect();
        assert!(settings.top() >= 0.0 && settings.bottom() <= SIDEWAYS_SHORT[1], "{settings:?}");
        h.get_by_label("Settings…").click();
        h.run_steps(3);
        assert_eq!(state(&h).sheet, Some(super::super::sheets::Sheet::Settings));
    }

    #[test]
    fn a_tap_during_the_slide_cannot_switch_tabs_behind_the_player() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window_stepped(dir.path(), PHONE, FRAME, |app| {
            playing(app, true);
            app.go(Route::Library);
        });
        h.get_by_label("Open the Player").click();
        h.run_steps(4);
        h.get_by_role_and_label(Role::Tab, "Stats").click();
        settle(&mut h);
        assert!(state(&h).phone.player_open);
        assert_eq!(state(&h).ui.nav.current(), &Route::Library);
    }

    #[test]
    fn a_short_pull_springs_back_and_one_from_the_scrubber_seeks_instead() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window_stepped(dir.path(), PHONE, FRAME, |app| {
            playing(app, true);
            app.phone.player_open = true;
        });
        settle(&mut h);
        let open = previous(&h).unwrap();
        let (from, to) = (pos2(180.0, 200.0), pos2(180.0, 200.0 + PULL_CLOSE - 30.0));
        press_and_drag(&mut h, from, to);
        lift(&mut h, to);
        settle(&mut h);
        assert!(state(&h).phone.player_open);
        assert_eq!(previous(&h), Some(open), "back where it was");
        // The scrubber keeps its drag: a pull down from it moves nothing.
        let scrub = h.get_by_label("Chapter position").rect().center();
        press_and_drag(&mut h, scrub, scrub + egui::vec2(0.0, 200.0));
        assert_eq!(previous(&h), Some(open));
        lift(&mut h, scrub + egui::vec2(0.0, 200.0));
        settle(&mut h);
        assert!(state(&h).phone.player_open);
        // Nor does one up from the cover, or one along it.
        for to in [pos2(180.0, 60.0), pos2(340.0, 230.0)] {
            press_and_drag(&mut h, from, to);
            assert_eq!(previous(&h), Some(open), "{to:?}");
            lift(&mut h, to);
            settle(&mut h);
            assert!(state(&h).phone.player_open);
        }
    }

    #[test]
    fn a_short_window_scrolled_down_keeps_a_pull_for_its_scroll() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window_stepped(dir.path(), crate::COMPACT_MIN, FRAME, |app| {
            playing(app, true);
            app.phone.player_open = true;
        });
        let bookmark = shell::keys::shown("Add bookmark (⌘B)");
        h.get_by_label(&bookmark).scroll_to_me();
        settle(&mut h);
        assert!(state(&h).phone.player_scrolled);
        let from = pos2(crate::COMPACT_MIN[0] / 2.0, 120.0);
        press_and_drag(&mut h, from, from + egui::vec2(0.0, 2.0 * PULL_CLOSE));
        lift(&mut h, from + egui::vec2(0.0, 2.0 * PULL_CLOSE));
        settle(&mut h);
        assert!(state(&h).phone.player_open, "the column scrolled back instead");
    }

    #[test]
    fn a_short_swipe_back_or_one_from_inside_the_page_stays() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| {
            app.go(Route::Library);
            app.go(book_route(0));
        });
        swipe(&mut h, pos2(4.0, 300.0), pos2(4.0 + shell::kit::BACK_TRAVEL - 12.0, 300.0));
        assert_eq!(state(&h).ui.nav.current(), &book_route(0), "short of the travel");
        swipe(&mut h, pos2(40.0, 300.0), pos2(200.0, 300.0));
        assert_eq!(state(&h).ui.nav.current(), &book_route(0), "from inside the page");
        // Anywhere in the edge, a little past the page's margin.
        swipe(&mut h, pos2(shell::kit::BACK_EDGE - 2.0, 300.0), pos2(160.0, 300.0));
        assert_eq!(state(&h).ui.nav.current(), &Route::Library);
    }

    fn thumb_sized(what: &str, rect: Rect) {
        assert!(rect.width() >= TOUCH - 0.5 && rect.height() >= TOUCH - 0.5, "{what} is under a thumb's size: {rect:?}");
    }

    #[test]
    fn a_phones_downloads_have_a_thumbs_buttons_and_a_failure_says_why_in_full() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| {
            downloaded(app);
            app.go(Route::Downloads);
        });
        for label in ["Retry failed", "Pause all"] {
            assert!(h.get_by_label(label).rect().height() >= TOUCH - 0.5, "{label}");
        }
        let mores: Vec<Rect> = h.query_all_by_label_contains("More for ").map(|n| n.rect()).collect();
        assert!(!mores.is_empty());
        for more in mores {
            thumb_sized("a row's …", more);
            assert!(more.right() <= PHONE[0], "{more:?}");
        }
        // The row may cut the reason short; its menu has all of it.
        let failed = h.get_by_label_contains(", Download failed · Can't reach the server.").rect();
        let more = h.query_all_by_label_contains("More for ").find(|n| n.rect().center().y > failed.top() && n.rect().center().y < failed.bottom()).unwrap();
        more.click();
        h.run_steps(3);
        h.get_by_label("Can't reach the server.");
        h.get_by_label("Retry download");
    }

    /// Each menu row's rect, by its label.
    fn menu_rows(h: &Harness<'static, Option<RedeApp>>) -> Vec<(String, Rect)> {
        h.query_all_by_role(Role::MenuItem).map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect())).collect()
    }

    fn rows_are(what: &str, rows: &[(String, Rect)], height: f32) {
        assert!(!rows.is_empty(), "{what}: no menu rows");
        for (label, rect) in rows {
            assert!((rect.height() - height).abs() < 0.5, "{what}: {label} is {rect:?}, not {height} tall");
        }
    }

    /// A right click, as a long touch is: the same context menu.
    fn context_click(h: &mut Harness<'static, Option<RedeApp>>, at: egui::Pos2) {
        h.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() });
        }
        h.run_steps(3);
    }

    #[test]
    fn a_phones_menus_have_a_thumbs_rows_and_the_desktops_keep_theirs() {
        for (size, height) in [(PHONE, TOUCH), (FULL, shell::kit::MENU_ROW_H)] {
            let dir = tempfile::tempdir().unwrap();
            let mut h = window(dir.path(), size, |app| {
                app.go(Route::Library);
                app.go(book_route(1));
            });
            h.get_by_label_contains("More for ").click();
            h.run_steps(3);
            rows_are("the book's …", &menu_rows(&h), height);
            drop(h);
            let dir = tempfile::tempdir().unwrap();
            let mut h = window(dir.path(), size, |app| app.go(Route::Library));
            h.get_by_label_contains("Sort: ").click();
            h.run_steps(3);
            rows_are("Sort", &menu_rows(&h), height);
            egui::Popup::close_all(&h.ctx);
            h.run_steps(2);
            let tile = h.get_by_label_contains("Dune by").rect().center();
            context_click(&mut h, tile);
            rows_are("a book's context menu", &menu_rows(&h), height);
        }
    }

    #[test]
    fn a_sources_menu_in_a_phones_settings_has_a_thumbs_rows_and_swatches() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |app| app.apply(Action::OpenSettings(super::super::settings_page::Tab::Sources)));
        h.query_all_by_label_contains("sam, ").find(|n| n.accesskit_node().role() == Role::Button).expect("the source row").click();
        h.run_steps(3);
        rows_are("a source's menu", &menu_rows(&h), TOUCH);
        let swatches: Vec<Rect> = h.query_all_by_role(Role::RadioButton).map(|n| n.rect()).collect();
        assert_eq!(swatches.len(), 8);
        for swatch in swatches {
            thumb_sized("a colour", swatch);
            assert!(swatch.right() <= PHONE[0], "{swatch:?}");
        }
    }

    #[test]
    fn a_phones_sign_in_has_a_thumbs_cancel_link_and_the_desktops_keeps_its_line() {
        for (size, touch) in [(PHONE, true), (FULL, false)] {
            let dir = tempfile::tempdir().unwrap();
            let mut h = Harness::builder().with_size(egui::vec2(size[0], size[1])).build_ui_state(
                |ui, app: &mut Option<RedeApp>| {
                    if let Some(app) = app {
                        whole_window(ui, |ui| app.login_ui(ui));
                        shell::csd::overlay(ui.ctx(), Some(super::super::BAR_H));
                    }
                },
                None,
            );
            shell::csd::preview(&h.ctx, true);
            shell::csd::set_window(&h.ctx, true, true);
            h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(true);
            let mut app = signed_out(&h.ctx.clone(), dir.path());
            if let Some(form) = app.login.as_mut() {
                form.busy = true;
            }
            *h.state_mut() = Some(app);
            h.run_steps(3);
            assert_eq!(h.query_by_role_and_label(Role::Button, "Close").is_none(), touch);
            let cancel = h.get_by_role_and_label(Role::Link, "Cancel").rect();
            assert_eq!(cancel.height() >= TOUCH - 0.5, touch, "{cancel:?}");
        }
    }

    #[test]
    fn a_phones_book_page_and_library_pickers_are_a_thumbs_size() {
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), PHONE, |app| {
            app.go(Route::Library);
            app.go(book_route(1));
        });
        thumb_sized("the book's …", h.get_by_label_contains("More for ").rect());
        assert!(h.get_by_role_and_label(Role::Button, "Download").rect().height() >= TOUCH - 0.5);
        let dir = tempfile::tempdir().unwrap();
        let h = window(dir.path(), PHONE, |app| app.go(Route::Library));
        for picker in ["Show: ", "Sort: "] {
            assert!(h.get_by_label_contains(picker).rect().height() >= TOUCH - 0.5, "{picker}");
        }
    }
}
