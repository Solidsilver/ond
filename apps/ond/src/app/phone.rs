//! The compact layout: the full window at a phone's size, made for a thumb.
//!
//! Below [`shell::phone::DESKTOP_MIN`] either way the toolbar's player, the
//! sidebar and the queue column don't fit. The pages stay; what surrounds
//! them becomes what Rede's compact layout has, and both draw it with
//! [`shell::phone`]:
//!
//! - a slim top bar with Back, the page's name, Search and Settings;
//! - four tabs along the foot (Home, Library, Favorites, Playlists), each
//!   shown only for a source that has it. [`Nav::tab`] says which one a page
//!   belongs to;
//! - over the tabs while something is loaded, a strip with the cover, the
//!   song and its artist, play/pause and next. The rest of it opens the
//!   Player;
//! - the Player over the page, with the queue and the lyrics as views of it.
//!   A phone on its side puts the tabs and the strip on one bar, and the
//!   cover (or the queue, or the lyrics) beside the controls;
//! - a pull down from a page's top, which refreshes it
//!   ([`refresh`](OndApp::refresh)).
//!
//! The Player and Mini window modes resize the window, which a phone can't
//! do. So while the layout is compact whatever asks for one of them, for the
//! lyrics drawer or for the queue column gets this Player instead
//! ([`phone_first`](OndApp::phone_first)), and one saved by an earlier run
//! gives way to it when the window fills a phone's screen.
//!
//! The pages draw for touch where [`shell::kit::touch`] says so: no hover
//! actions, rows and targets at least [`TOUCH`] tall, a visible More button
//! for each menu, and no text that names a key. At the desktop's size
//! nothing here draws.
//!
//! In the Player's queue each track up next has a handle that carries it
//! (see `queue_drag`); anywhere else on a row a drag scrolls. In Settings a
//! switch takes its whole row, choices and sliders go under their name where
//! they'd crowd it, and the machine is "this device"
//! ([`shell::kit::machine`]).

use super::view_ctx::ViewCtx;
use super::{Action, OndApp, Overlay, QueueTab, WindowAction, settings_page};
use crate::favorites::StarKind;
use crate::icons::{self, Icon};
use crate::nav::{FilterKind, Nav, Route};
use crate::theme::{self, Tokens, semibold};
use crate::widgets::elide;
use crate::window::WindowMode;
use egui::{Align, Context, FontId, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use library::Track;
use shell::phone::{MARGIN_X, STRIP_H, STRIP_MARGIN_X, TAB_H, TOUCH, Tab};

/// The top bar's height.
pub(super) const BAR_H: f32 = 52.0;
/// The room over a page's content. A page that scrolls from its top scrolls
/// through it, up to the bar (see `layout::into_gutter`).
pub(super) const PAGE_TOP: i8 = 8;
/// How far down the Player its toasts reach: two lines at the top, clear of
/// the controls.
const PLAYER_TOASTS_H: f32 = 92.0;
/// Everything in the upright Player but the cover, and the least the cover
/// gets before the column scrolls.
const BELOW_COVER_H: f32 = 276.0;
const COVER_MIN: f32 = 140.0;
/// The controls' height on a phone's side, where they're beside the cover,
/// and the widest they grow.
const WIDE_MIN_H: f32 = 252.0;
const WIDE_CONTROLS_W: f32 = 400.0;
/// The line that names the output, over the tabs. The cover gives way to it
/// in a window too short for both.
const OUTPUT_H: f32 = 22.0;
const OUTPUT_ICON: f32 = 14.0;
/// The song over the queue and the lyrics.
const HEADER_H: f32 = 64.0;
const HEADER_ART: f32 = 48.0;
/// The least the queue or the lyrics get under that.
const PANE_MIN_H: f32 = 200.0;
const LYRIC: f32 = 21.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneAction {
    OpenPlayer,
    ClosePlayer,
    /// Opens the Player on one of its views.
    Show(PlayerTab),
    /// Settings, at its list of sections.
    Settings,
    /// A section chosen from the list.
    Section(settings_page::Section),
    /// From a section to the list, and from the list out.
    SettingsBack,
}

/// The compact Player's views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerTab {
    #[default]
    Playing,
    Queue,
    Lyrics,
}

impl PlayerTab {
    const ALL: [PlayerTab; 3] = [PlayerTab::Playing, PlayerTab::Queue, PlayerTab::Lyrics];

    fn label(self) -> &'static str {
        match self {
            PlayerTab::Playing => "Playing",
            PlayerTab::Queue => "Queue",
            PlayerTab::Lyrics => "Lyrics",
        }
    }
}

/// What the compact layout keeps between frames.
#[derive(Debug, Default)]
pub struct PhoneUi {
    pub frame: shell::phone::State,
    pub tab: PlayerTab,
    /// Settings shows its list of sections rather than one of them.
    pub settings_menu: bool,
    /// Where toasts go: over the page, clear of the strip and the tabs.
    pub toasts: Option<Rect>,
}

/// The places on the tab bar.
const TABS: [(&str, Route, Icon); 4] = [
    ("Home", Route::Recent, Icon::Home),
    ("Library", Route::Library, Icon::Grid),
    ("Favorites", Route::Favorites, Icon::Heart),
    ("Playlists", Route::Playlists, Icon::List),
];

/// Whether a source that can do `caps` has anything on `route`'s tab.
fn tab_shown(route: &Route, caps: crate::source::Capabilities) -> bool {
    match route {
        Route::Playlists => caps.playlists,
        other => super::sidebar::place_shown(other, caps),
    }
}

/// Switching tabs is lateral: the history is kept in case the window grows,
/// but Back stops at a tab's first page.
fn has_parent(nav: &Nav) -> bool {
    nav.can_back() && !TABS.iter().any(|(_, r, _)| r == nav.current())
}

impl OndApp {
    /// Settles which layout this frame draws, before anything is drawn.
    pub(super) fn phone_frame(&mut self, ctx: &Context) {
        let size = ctx.content_rect().size();
        // A window still on its way between modes passes through a phone's
        // size without being one.
        let settled = self.ui.window.settling.is_none() && self.ui.window.unmaximizing.is_none();
        let small = settled && shell::phone::compact(size);
        if small && self.ui.prefs.mode != WindowMode::Full && shell::phone::fills_screen(ctx) {
            // The Player or Mini, saved on a desktop or before this layout,
            // filling a phone's screen: there's no bigger window to go back to.
            self.edit_windows(|w| w.mode = WindowMode::Full);
            self.ui.prefs.mode = WindowMode::Full;
            self.ui.phone.frame.player_open = true;
        }
        let full = self.ui.prefs.mode == WindowMode::Full;
        let frame = &mut self.ui.phone.frame;
        frame.compact = small && full;
        frame.wide = frame.compact && shell::phone::wide(size);
        if !full || self.player.queue.current.is_none() {
            frame.player_open = false;
        }
        if !frame.compact {
            return;
        }
        shell::csd::hide_when_maximized(ctx);
        shell::kit::set_touch(ctx);
        self.ui.queue_sheet = false;
        // A list of keys is no use to a thumb, and too wide for the window.
        if matches!(self.ui.overlay, Some(Overlay::Shortcuts)) {
            self.ui.overlay = None;
        }
    }

    /// While the layout is compact, takes what would switch or resize the
    /// window and does it inside this one. Gives back what's left to apply.
    pub(super) fn phone_first(&mut self, action: Action) -> Option<Action> {
        if !self.ui.phone.frame.compact {
            return Some(action);
        }
        let open = self.ui.phone.frame.player();
        let toggle = |tab: PlayerTab, shown: bool| if open && shown { PhoneAction::ClosePlayer } else { PhoneAction::Show(tab) };
        let tab = self.ui.phone.tab;
        let phone = match &action {
            Action::Back if open => PhoneAction::ClosePlayer,
            Action::Window(WindowAction::SetMode(WindowMode::Full)) => PhoneAction::ClosePlayer,
            Action::Window(WindowAction::SetMode(_)) => PhoneAction::OpenPlayer,
            Action::Window(WindowAction::ToggleMini | WindowAction::TogglePlayer) => toggle(tab, true),
            Action::Window(WindowAction::SetLyricsDrawer(_)) | Action::Lyrics => toggle(PlayerTab::Lyrics, tab == PlayerTab::Lyrics),
            Action::Window(WindowAction::ToggleQueue) => {
                let shown = tab == PlayerTab::Queue && self.ui.queue_ui.tab != QueueTab::Info;
                self.ui.queue_ui.tab = QueueTab::UpNext;
                toggle(PlayerTab::Queue, shown)
            }
            Action::Info => {
                let shown = tab == PlayerTab::Queue && self.ui.queue_ui.tab == QueueTab::Info;
                self.ui.queue_ui.tab = QueueTab::Info;
                toggle(PlayerTab::Queue, shown)
            }
            Action::ToggleShortcuts => return None,
            Action::OpenSettings(_) => {
                self.ui.phone.settings_menu = false;
                return Some(action);
            }
            // A page opened from the Player is what's wanted on screen.
            Action::Go(_) | Action::Forward | Action::BackBy(_) => {
                self.ui.phone.frame.player_open = false;
                return Some(action);
            }
            _ => return Some(action),
        };
        self.apply_phone(phone);
        None
    }

    pub(super) fn apply_phone(&mut self, action: PhoneAction) {
        let loaded = self.player.queue.current.is_some();
        let ctx = self.ctx.clone();
        match action {
            PhoneAction::OpenPlayer => self.ui.phone.frame.set_player(&ctx, loaded, loaded),
            PhoneAction::ClosePlayer => self.ui.phone.frame.set_player(&ctx, false, loaded),
            PhoneAction::Show(tab) => {
                self.ui.phone.tab = tab;
                self.ui.phone.frame.player_scrolled = false;
                if !self.ui.phone.frame.player() {
                    self.ui.phone.frame.set_player(&ctx, loaded, loaded);
                }
            }
            PhoneAction::Settings => {
                self.ui.phone.settings_menu = true;
                self.ui.overlay = Some(Overlay::Settings);
            }
            PhoneAction::Section(section) => {
                self.ui.phone.settings_menu = false;
                self.ui.settings_section = section;
            }
            PhoneAction::SettingsBack if self.ui.phone.settings_menu => self.ui.overlay = None,
            PhoneAction::SettingsBack => self.ui.phone.settings_menu = true,
        }
        ctx.request_repaint();
    }

    /// The window in the compact layout.
    pub(super) fn phone_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.ui.phone.toasts = None;
        // Each of these has the whole window: the page under it isn't drawn.
        if self.ui.palette.is_some() {
            return self.view().palette_ui(&ctx);
        }
        if matches!(self.ui.overlay, Some(Overlay::Settings)) {
            return self.overlay_ui(&ctx);
        }
        let t = Tokens::of(ui);
        let player = self.ui.phone.frame.player();
        egui::Panel::top("phone-bar").exact_size(BAR_H).resizable(false).frame(egui::Frame::new().fill(t.bg).inner_margin(egui::Margin::symmetric(4, 0))).show(
            ui,
            |ui| {
                let mut view = self.view();
                shell::phone::top_bar(ui, |ui| view.phone_bar(ui, player));
            },
        );
        self.phone_body(ui);
        self.overlay_ui(&ctx);
    }

    /// The page with the tabs and the strip under it, or the Player over all
    /// of it (see Rede's `phone_body`, which this follows).
    fn phone_body(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let body = ui.available_rect_before_wrap();
        let covered = self.ui.overlay.is_some();
        let loaded = self.player.queue.current.is_some();
        if self.ui.phone.frame.player()
            && !covered
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.actions.push(Action::Phone(PhoneAction::ClosePlayer));
        }
        let (shown, pulled) = self.ui.phone.frame.begin(ui.ctx(), body.height(), BAR_H, covered);
        if pulled {
            self.actions.push(Action::Phone(PhoneAction::ClosePlayer));
        }
        let margin = egui::Margin { left: MARGIN_X, right: MARGIN_X, top: 4, bottom: 8 };
        if self.ui.phone.frame.player() && shown >= 1.0 {
            self.ui.phone.toasts = Some(Rect::from_min_size(body.min, vec2(body.width(), PLAYER_TOASTS_H)));
            egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg).inner_margin(margin)).show(ui, |ui| {
                self.ui.phone.frame.player_scrolled = self.view().phone_player(ui) > 0.5;
            });
            return;
        }
        let bar = |id: &'static str, h: f32| egui::Panel::bottom(id).exact_size(h).resizable(false);
        if self.ui.phone.frame.wide && loaded {
            bar("phone-tabs", STRIP_H).frame(egui::Frame::new().fill(t.sidebar)).show(ui, |ui| self.view().phone_wide_bar(ui));
        } else {
            bar("phone-tabs", TAB_H).frame(egui::Frame::new().fill(t.sidebar)).show(ui, |ui| self.view().phone_tabs(ui));
            if loaded {
                let frame = egui::Frame::new().fill(t.panel).inner_margin(egui::Margin::symmetric(STRIP_MARGIN_X, 0));
                bar("phone-strip", STRIP_H).frame(frame).show(ui, |ui| self.view().phone_strip(ui));
            }
        }
        let ctx = ui.ctx().clone();
        let sliding = shown > 0.0 && loaded;
        // Before the page, so a swipe takes the drag before its list does.
        let swipe = shell::phone::back_swipe(&ctx, ui.available_rect_before_wrap(), !sliding && !covered && has_parent(&self.ui.nav));
        let still = !sliding && !covered && !swipe.moving();
        let pull = shell::phone::pull_refresh(&ctx, ui.available_rect_before_wrap(), still && self.can_refresh(), self.refreshing());
        if pull.refresh {
            self.actions.push(Action::Refresh);
        }
        let page_margin = egui::Margin { left: MARGIN_X, right: MARGIN_X, top: PAGE_TOP, bottom: 0 };
        let page = theme::with_tints(&ctx, self.ui.page_tints, || {
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| {
                shell::phone::under_page(ui, swipe, page_margin, t.bg, |ui| self.parent_view(ui));
                shell::phone::over_page(ui, swipe, page_margin, t.bg, |ui| self.main_view(ui));
                shell::kit::paint_pull(ui, ui.max_rect(), pull);
            })
        });
        self.ui.phone.toasts = Some(page.response.rect);
        if sliding {
            let mut view = self.view();
            shell::phone::sliding(ui, body, shown, margin, |ui| {
                view.phone_player(ui);
            });
        } else if swipe.back {
            self.actions.push(Action::Back);
        }
    }

    /// The page Back goes to, as it was left, under the one a swipe is
    /// taking away. Nothing it asks for is done.
    fn parent_view(&mut self, ui: &mut Ui) {
        if !self.ui.nav.back() {
            return;
        }
        let asked = self.actions.len();
        self.main_view(ui);
        self.actions.truncate(asked);
        self.ui.nav.forward();
    }

    /// Settings as the whole window: the list of sections, or the one chosen.
    pub(super) fn phone_settings(&mut self, ctx: &Context) {
        let screen = ctx.content_rect();
        let menu = self.ui.phone.settings_menu;
        let sections = self.sections();
        let section = if sections.contains(&self.ui.settings_section) { self.ui.settings_section } else { sections[0] };
        let popup = egui::Popup::is_any_open(ctx);
        let below_bar = Rect::from_min_max(pos2(screen.left(), screen.top() + BAR_H), screen.max);
        let escape = !popup && ctx.memory(|m| m.focused().is_none()) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let swipe = shell::phone::back_swipe(ctx, below_bar, true);
        if escape || swipe.back {
            self.actions.push(Action::Phone(PhoneAction::SettingsBack));
        }
        // Above the page's panels, below a row's menu.
        egui::Area::new(egui::Id::unique("phone-settings")).order(egui::Order::Middle).fixed_pos(screen.min).constrain(false).fade_in(false).show(ctx, |ui| {
            let t = Tokens::of(ui);
            ui.set_clip_rect(screen);
            let _ = ui.allocate_rect(screen, Sense::hover());
            ui.scope_builder(UiBuilder::new().max_rect(screen), |ui| {
                // A section slides off the list; the list, off the page
                // under Settings, which is already drawn.
                if !menu {
                    shell::phone::under_page(ui, swipe, egui::Margin::ZERO, t.bg, |ui| {
                        let asked = self.actions.len();
                        self.phone_settings_page(ui, true, section, &sections);
                        self.actions.truncate(asked);
                    });
                } else if swipe.moving() {
                    shell::kit::paint_swipe_shade(ui.painter(), screen, swipe.offset, ui.visuals().dark_mode);
                }
                shell::phone::over_page(ui, swipe, egui::Margin::ZERO, t.bg, |ui| self.phone_settings_page(ui, menu, section, &sections));
            });
        });
    }

    /// One page of Settings in `ui`'s rect: its bar, then the list of
    /// sections (`menu`) or `section`.
    fn phone_settings_page(&mut self, ui: &mut Ui, menu: bool, section: settings_page::Section, sections: &[settings_page::Section]) {
        let t = Tokens::of(ui);
        let screen = ui.max_rect();
        let bar = Rect::from_min_size(screen.min, vec2(screen.width(), BAR_H));
        let (icon, label, title) =
            if menu { ((Icon::Close, 12.0), "Close Settings", "Settings") } else { ((Icon::ChevronLeft, 16.0), "Back to Settings", section.label()) };
        if ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| shell::phone::cover_bar(ui, icon, label, title)).inner {
            self.actions.push(Action::Phone(PhoneAction::SettingsBack));
        }
        ui.painter().hline(screen.x_range(), bar.bottom(), egui::Stroke::new(1.0, t.hairline));
        let body = Rect::from_min_max(pos2(screen.left(), bar.bottom() + 1.0), screen.max);
        self.ui.phone.toasts = Some(body);
        ui.scope_builder(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)), |ui| {
            // A scroll position for the list, and one for each section.
            let salt = (!menu).then_some(section);
            egui::ScrollArea::vertical().id_salt(("phone-settings", salt)).auto_shrink(false).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: MARGIN_X, right: MARGIN_X, top: 12, bottom: 24 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if menu {
                        self.phone_settings_menu(ui, sections);
                    } else {
                        self.settings_section(ui, section);
                    }
                });
            });
        });
    }

    /// The sections as rows, under the source in use: what the sidebar's
    /// switcher does (which sources to show, Sync now, Sign out) has its
    /// place here.
    fn phone_settings_menu(&mut self, ui: &mut Ui, sections: &[settings_page::Section]) {
        self.phone_switcher(ui);
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        if let Some(v) = self.update.clone() {
            ui.add_space(8.0);
            if shell::kit::update_notice(ui, "Ond", &v, &self.updates.install).clicked() {
                self.actions.push(Action::Phone(PhoneAction::Section(settings_page::Section::About)));
            }
            ui.add_space(8.0);
        }
        for (i, section) in sections.iter().enumerate() {
            let (icon, sub) = section.summary();
            if shell::phone::place_row(ui, icon, section.label(), sub, i > 0).clicked() {
                self.actions.push(Action::Phone(PhoneAction::Section(*section)));
            }
        }
    }
}

/// The compact bar's name for a page. An album, an artist or a playlist says
/// its own name in the page.
fn title(route: &Route) -> String {
    match route {
        Route::Recent => "Recently added".into(),
        Route::Library => "Library".into(),
        Route::Albums => "Albums".into(),
        Route::Artists => "Artists".into(),
        Route::Songs => "Songs".into(),
        Route::Playlists => "Playlists".into(),
        Route::Favorites => "Favorites".into(),
        Route::Offline => "Offline".into(),
        Route::Artist { .. } => "Artist".into(),
        Route::Album(_) => "Album".into(),
        Route::Playlist { .. } => "Playlist".into(),
        Route::Filter { value, .. } => value.clone(),
    }
}

/// A button's name without what a pointer would do: "Buffering (click to
/// pause)" is only buffering here.
fn plain(label: &str) -> &str {
    label.split(" (").next().unwrap_or(label)
}

impl ViewCtx<'_> {
    fn phone_bar(&mut self, ui: &mut Ui, player: bool) {
        let t = Tokens::of(ui);
        let size = vec2(TOUCH, TOUCH);
        ui.spacing_mut().item_spacing.x = 0.0;
        if player {
            if icons::sized_button(ui, Icon::ChevronDown, "Close the Player", size, 16.0, Some(t.text)).clicked() {
                self.actions.push(Action::Phone(PhoneAction::ClosePlayer));
            }
            shell::phone::bar_title(ui, "Now playing", None, TOUCH);
            let Some(item) = &self.player.queue.current else { return };
            let more = icons::sized_button(ui, Icon::More, "More", size, 16.0, Some(t.muted));
            shell::kit::menu(&more, |ui| self.track_menu(ui, &item.track, &item.source));
            return;
        }
        if has_parent(&self.ui.nav) {
            if icons::sized_button(ui, Icon::ChevronLeft, "Back", size, 16.0, Some(t.text)).clicked() {
                self.actions.push(Action::Back);
            }
        } else {
            ui.add_space(4.0);
        }
        let route = self.ui.nav.current().clone();
        let sub = self.phone_subtitle(&route);
        shell::phone::bar_title(ui, &title(&route), sub.as_deref(), 2.0 * TOUCH);
        if icons::sized_button(ui, Icon::Search, "Search", size, 16.0, Some(t.muted)).clicked() {
            self.actions.push(Action::OpenPalette);
        }
        if icons::sized_button(ui, Icon::Gear, "Settings", size, 16.0, Some(t.muted)).clicked() {
            self.actions.push(Action::Phone(PhoneAction::Settings));
        }
    }

    /// What the desktop's heading says beside a page's name.
    fn phone_subtitle(&mut self, route: &Route) -> Option<String> {
        let n = match route {
            Route::Albums => (self.data.albums.len(), "album"),
            Route::Artists => (self.search.index.as_ref()?.artists.len(), "artist"),
            Route::Songs => (self.data.tracks.all.len(), "song"),
            Route::Playlists => (self.data.playlists.len(), "playlist"),
            Route::Filter { kind, .. } => {
                return Some(
                    match kind {
                        FilterKind::Genre => "Genre",
                        FilterKind::Year => "Year",
                        FilterKind::Label => "Label",
                    }
                    .into(),
                );
            }
            _ => return None,
        };
        (n.0 > 0).then(|| crate::fmt::plural(n.0, n.1))
    }

    fn phone_tabs_shown(&self) -> impl Iterator<Item = (&'static str, Route, Icon)> + use<> {
        let caps = self.session.caps();
        TABS.into_iter().filter(move |(_, r, _)| tab_shown(r, caps))
    }

    fn phone_tabs(&mut self, ui: &mut Ui) {
        let active = self.ui.nav.tab();
        let places: Vec<_> = self.phone_tabs_shown().collect();
        let tabs: Vec<Tab> = places.iter().map(|(label, r, icon)| Tab { icon: *icon, label, on: *r == active }).collect();
        if let Some(i) = shell::phone::tabs(ui, &tabs)
            && self.ui.nav.current() != &places[i].1
        {
            self.actions.push(Action::Go(places[i].1.clone()));
        }
    }

    fn phone_wide_bar(&mut self, ui: &mut Ui) {
        let (mut left, mut right) = shell::phone::wide_bar(ui, self.phone_tabs_shown().count());
        self.phone_tabs(&mut left);
        self.phone_strip(&mut right);
    }

    /// The song loaded, over its artist, with play/pause and next.
    fn phone_strip(&mut self, ui: &mut Ui) {
        let (player, data) = (self.player, self.data);
        let Some(track) = player.queue.current.as_ref().map(|c| &c.track) else { return };
        let fraction = self.duration_secs().filter(|d| *d > 0.0).map_or(0.0, |d| (self.position_secs() / d).clamp(0.0, 1.0) as f32);
        let strip = shell::phone::strip(ui, &track.title, track.artist.as_deref().unwrap_or(""), fraction);
        if strip.open.clicked() {
            self.actions.push(Action::Phone(PhoneAction::OpenPlayer));
        }
        self.art.paint_as(ui, strip.cover, data.cover_for(track), 4.0, &data.stand_in(track));
        strip.buttons(ui, |ui| self.play_and_next(ui));
    }

    /// Play/pause and next, as the strip and the header over the queue have them.
    fn play_and_next(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let (icon, label) = super::playing::play_pause(self.engine.status.state(), self.player);
        let label = plain(label);
        if icons::sized_button(ui, icon, label, vec2(TOUCH, TOUCH), 20.0, Some(t.text)).clicked() {
            self.actions.push(Action::PlayPause);
        }
        if icons::sized_button(ui, Icon::Next, "Next", vec2(TOUCH, TOUCH), 18.0, Some(t.text)).clicked() {
            self.actions.push(Action::Next);
        }
    }

    /// The Player's column (or, on its side, its two) in `ui`. Returns how
    /// far it's scrolled: a window too short for it scrolls it rather than
    /// cut its controls off.
    fn phone_player(&mut self, ui: &mut Ui) -> f32 {
        let player = self.player;
        let Some(track) = player.queue.current.as_ref().map(|c| &c.track) else { return 0.0 };
        let (wide, tab) = (self.ui.phone.frame.wide, self.ui.phone.tab);
        let min_h = match tab {
            _ if wide => WIDE_MIN_H + self.output_extra(),
            PlayerTab::Playing => COVER_MIN + BELOW_COVER_H + self.wave_extra(),
            _ => HEADER_H + PANE_MIN_H + TOUCH,
        };
        let h = ui.available_height().max(min_h);
        let out = egui::ScrollArea::vertical().id_salt(("phone-player", wide, tab as u8)).auto_shrink(false).show(ui, |ui| {
            let rect = Rect::from_min_size(ui.max_rect().min, vec2(ui.available_width(), h));
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if wide { self.player_on_its_side(ui, track, tab) } else { self.player_upright(ui, track, tab) }
            });
        });
        out.state.clamped_offset().y
    }

    fn player_upright(&mut self, ui: &mut Ui, track: &Track, tab: PlayerTab) {
        let full = ui.max_rect();
        let foot = Rect::from_min_max(pos2(full.left(), full.bottom() - TOUCH), full.max);
        if tab == PlayerTab::Playing {
            let below = BELOW_COVER_H + self.wave_extra() + self.output_extra();
            let side = full.width().min(full.height() - below).floor();
            // What's left over sits above the cover and between the parts.
            let spare = (full.height() - side - below).max(0.0);
            ui.add_space((spare * 0.3).min(48.0).round());
            let (row, _) = ui.allocate_exact_size(vec2(full.width(), side), Sense::hover());
            self.phone_cover(ui, Rect::from_center_size(row.center(), vec2(side, side)), track);
            ui.add_space(12.0);
            self.phone_controls(ui, track, (spare * 0.15).min(20.0).round());
            self.phone_output(ui, foot);
        } else {
            let (head, _) = ui.allocate_exact_size(vec2(full.width(), HEADER_H), Sense::hover());
            self.player_header(ui, head, track);
            let pane = Rect::from_min_max(pos2(full.left(), head.bottom() + 4.0), pos2(full.right(), foot.top() - 8.0));
            self.player_pane(ui, pane, tab);
        }
        self.player_tabs(ui, foot);
    }

    /// The cover, or the queue or lyrics in its place, beside the controls.
    fn player_on_its_side(&mut self, ui: &mut Ui, track: &Track, tab: PlayerTab) {
        let full = ui.max_rect();
        let gap = 24.0;
        let left_w = if tab == PlayerTab::Playing { full.height().min(full.width() * 0.45) } else { (full.width() - gap) * 0.5 };
        let room = full.width() - left_w - gap;
        let w = room.min(WIDE_CONTROLS_W);
        // The pair centred, when the controls don't need all the room.
        let left = full.left() + ((room - w) / 2.0).floor();
        let pane = Rect::from_min_size(pos2(left, full.top()), vec2(left_w, full.height()));
        if tab == PlayerTab::Playing {
            self.phone_cover(ui, Rect::from_center_size(pane.center(), vec2(left_w, left_w)), track);
        } else {
            self.player_pane(ui, pane, tab);
        }
        let controls = Rect::from_min_size(pos2(pane.right() + gap, full.top()), vec2(w, full.height()));
        let foot = Rect::from_min_max(pos2(controls.left(), controls.bottom() - TOUCH), controls.max);
        ui.scope_builder(UiBuilder::new().id_salt("phone-controls").max_rect(controls).layout(Layout::top_down(Align::Min)), |ui| {
            ui.add_space(((controls.height() - WIDE_MIN_H - self.wave_extra() - self.output_extra()) / 2.0).max(0.0).floor());
            self.phone_controls(ui, track, 0.0);
            self.phone_output(ui, foot);
        });
        self.player_tabs(ui, foot);
    }

    /// The artwork, which a pull down closes the Player from.
    fn phone_cover(&mut self, ui: &Ui, rect: Rect, track: &Track) {
        let data = self.data;
        let dark = ui.visuals().dark_mode;
        let shadow = egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: egui::Color32::from_black_alpha(if dark { 110 } else { 46 }) };
        ui.painter().add(shadow.as_shape(rect, 10));
        self.art.paint_as(ui, rect, data.cover_for(track), 10.0, &data.stand_in(track));
        shell::phone::set_grab(ui.ctx(), rect);
    }

    /// The room the waveform adds to the seek bar.
    fn wave_extra(&self) -> f32 {
        if self.ui.prefs.waveform { super::now_playing_view::WAVE_EXTRA } else { 0.0 }
    }

    /// The room the output's name takes, when it's known.
    fn output_extra(&self) -> f32 {
        if self.output.playing_on().is_some() { OUTPUT_H } else { 0.0 }
    }

    /// Where the music comes out, between the transport and the tabs at
    /// `foot`: earbuds left in another room take it without a sound here.
    /// Only said, not chosen; nothing when it isn't known.
    fn phone_output(&mut self, ui: &mut Ui, foot: Rect) {
        let Some(on) = self.output.playing_on() else { return };
        const GAP: f32 = 6.0;
        let t = Tokens::of(ui);
        let room = Rect::from_min_max(pos2(foot.left(), ui.cursor().top()), pos2(foot.right(), foot.top()));
        let name = elide(ui, &on.name, FontId::proportional(12.5), t.muted, room.width() - OUTPUT_ICON - GAP);
        let line = Rect::from_center_size(room.center(), vec2(OUTPUT_ICON + GAP + name.size().x, OUTPUT_H));
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(line.left() + OUTPUT_ICON / 2.0, line.center().y), vec2(OUTPUT_ICON, OUTPUT_ICON)),
            crate::output::kind_icon(Some(on.kind)),
            t.muted,
        );
        ui.painter().galley(pos2(line.left() + OUTPUT_ICON + GAP, line.center().y - name.size().y / 2.0), name, t.muted);
        let said = format!("Playing on {}", on.name);
        ui.interact(line, ui.scope_id().with("phone-output"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
    }

    /// Title and heart, artist and album, the seek bar and the transport,
    /// with `gap` more between them than they need.
    fn phone_controls(&mut self, ui: &mut Ui, track: &Track, gap: f32) {
        let t = Tokens::of(ui);
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(vec2(width, TOUCH), Sense::hover());
        let stars = self.session.caps().stars;
        let title_w = width - if stars { TOUCH } else { 0.0 };
        let title = elide(ui, &track.title, FontId::new(21.0, semibold()), t.text, title_w);
        // Low in its row, so it sits close to the artist under it.
        ui.painter().galley(pos2(row.left(), row.bottom() - title.size().y - 2.0), title, t.text);
        if stars {
            let loved = self.favorites.is_on(StarKind::Song, &track.id);
            // Its glyph, not its target, lines up with the seek bar's end.
            let at = Rect::from_min_size(pos2(row.right() - TOUCH + 11.0, row.top() + 6.0), vec2(TOUCH, TOUCH));
            let label = if loved { "Unlove" } else { "Love" };
            if shell::kit::hover_heart(ui, at, ui.scope_id().with("phone-heart"), loved, true, 21.0, label).clicked() {
                self.actions.push(Action::ToggleStar { kind: StarKind::Song, id: track.id.clone(), track: Some(Box::new(track.clone())), name: None });
            }
        }
        self.phone_links(ui, track, title_w);
        ui.add_space(gap);
        self.big_seek(ui, width);
        ui.add_space(4.0 + gap);
        self.phone_transport(ui);
    }

    /// "Artist · Album" in one line, each opening its page. A name's target
    /// is the row's height.
    fn phone_links(&mut self, ui: &mut Ui, track: &Track, width: f32) {
        let t = Tokens::of(ui);
        let (row, _) = ui.allocate_exact_size(vec2(width, TOUCH), Sense::hover());
        let font = FontId::proportional(14.5);
        let album = self.data.album(&track.album_id);
        let natural = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), t.text).size().x;
        let sep = "  ·  ";
        let dot = self.playing_dot(track);
        let sep_w = if track.artist.is_some() && album.is_some() { natural(sep) } else { 0.0 } + if dot.is_some() { shell::kit::DOT_TRAIL } else { 0.0 };
        let room = width - sep_w;
        let (artist_w, album_w) = (track.artist.as_deref().map_or(0.0, natural), album.map_or(0.0, |a| natural(&a.name)));
        // The album gives way first; the artist keeps at least half.
        let artist_max = if artist_w + album_w <= room { artist_w } else { artist_w.min((room - album_w).max(room * 0.5)) };
        let mut x = row.left();
        let name = |ui: &Ui, x: &mut f32, text: &str, color, max: f32, what: &str| {
            let g = elide(ui, text, font.clone(), color, max);
            let w = g.size().x;
            ui.painter().galley(pos2(*x, row.top() + 4.0), g, color);
            let hit = Rect::from_min_max(pos2(*x, row.top()), pos2(*x + w.max(TOUCH), row.bottom()));
            let resp = ui.interact(hit, ui.scope_id().with(("phone-link", what)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, text));
            *x += w;
            resp.clicked()
        };
        if let Some(artist) = &track.artist {
            let go = name(ui, &mut x, artist, t.accent, artist_max, "artist");
            if go && let Some(route) = Route::artist_of(track) {
                self.actions.push(Action::Go(route));
            }
        }
        if let Some(color) = dot {
            shell::kit::source_dot_after(ui, x, row.top() + 13.0, color);
            x += shell::kit::DOT_TRAIL;
        }
        if let Some(al) = album {
            if track.artist.is_some() {
                ui.painter().text(pos2(x, row.top() + 4.0), egui::Align2::LEFT_TOP, sep, font.clone(), t.muted);
                x += natural(sep);
            }
            let left = (row.right() - x).max(24.0);
            if name(ui, &mut x, &al.name, t.muted, left, "album") {
                self.ui.reveal = Some(track.id.clone());
                self.actions.push(Action::Go(Route::Album(al.id.clone())));
            }
        }
    }

    /// Previous, play/pause and next, centred.
    fn phone_transport(&mut self, ui: &mut Ui) {
        const PLAY: f32 = 64.0;
        const SIDE: f32 = 56.0;
        const GAP: f32 = 24.0;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), PLAY), Sense::hover());
        let play = Rect::from_center_size(row.center(), vec2(PLAY, PLAY));
        let side = |x: f32| Rect::from_center_size(pos2(x, row.center().y), vec2(SIDE, SIDE));
        let t = Tokens::of(ui);
        for (icon, label, rect) in
            [(Icon::Previous, "Previous", side(play.left() - GAP - SIDE / 2.0)), (Icon::Next, "Next", side(play.right() + GAP + SIDE / 2.0))]
        {
            let clicked = ui.scope_builder(UiBuilder::new().id_salt(label).max_rect(rect), |ui| {
                icons::sized_button(ui, icon, label, rect.size(), 22.0, Some(t.text)).clicked()
            });
            if clicked.inner {
                self.actions.push(if label == "Next" { Action::Next } else { Action::Previous });
            }
        }
        let (icon, label) = super::playing::play_pause(self.engine.status.state(), self.player);
        let label = plain(label);
        let resp = ui.interact(play, ui.scope_id().with("phone-play"), Sense::click());
        ui.painter().circle_filled(play.center(), PLAY / 2.0, if resp.is_pointer_button_down_on() { t.text.gamma_multiply(0.85) } else { t.text });
        // A triangle's middle is left of its box's.
        let nudge = if matches!(icon, Icon::Play) { 1.5 } else { 0.0 };
        icons::paint(ui.painter(), Rect::from_center_size(play.center() + vec2(nudge, 0.0), vec2(24.0, 24.0)), icon, t.bg);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        if resp.clicked() {
            self.actions.push(Action::PlayPause);
        }
    }

    /// The song over its queue or lyrics, with play/pause and next.
    fn player_header(&mut self, ui: &mut Ui, rect: Rect, track: &Track) {
        let t = Tokens::of(ui);
        let data = self.data;
        let art = Rect::from_min_size(pos2(rect.left(), rect.center().y - HEADER_ART / 2.0), vec2(HEADER_ART, HEADER_ART));
        self.art.paint_as(ui, art, data.cover_for(track), 5.0, &data.stand_in(track));
        // Their glyphs, not their targets, end at the margin.
        let buttons = Rect::from_min_max(pos2(rect.right() - 2.0 * TOUCH + 10.0, rect.top()), pos2(rect.right() + 10.0, rect.bottom()));
        let x = art.right() + 12.0;
        let room = buttons.left() - 4.0 - x;
        let title = elide(ui, &track.title, FontId::new(15.0, semibold()), t.text, room);
        let artist = elide(ui, track.artist.as_deref().unwrap_or(""), FontId::proportional(13.0), t.muted, room);
        let top = rect.center().y - (title.size().y + 2.0 + artist.size().y) / 2.0;
        let title_h = title.size().y;
        ui.painter().galley(pos2(x, top), title, t.text);
        ui.painter().galley(pos2(x, top + title_h + 2.0), artist, t.muted);
        ui.scope_builder(UiBuilder::new().id_salt("phone-header").max_rect(buttons).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            self.play_and_next(ui);
        });
        shell::phone::set_grab(ui.ctx(), Rect::from_min_max(rect.min, pos2(buttons.left(), rect.bottom())));
    }

    /// The queue or the lyrics in `rect`.
    fn player_pane(&mut self, ui: &mut Ui, rect: Rect, tab: PlayerTab) {
        ui.scope_builder(UiBuilder::new().id_salt("phone-pane").max_rect(rect).layout(Layout::top_down(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 3.0);
            ui.set_clip_rect(rect.expand2(vec2(8.0, 0.0)).intersect(ui.clip_rect()));
            match tab {
                PlayerTab::Lyrics => self.lyrics_pane(ui, LYRIC),
                _ => self.queue_panel(ui, false),
            }
        });
    }

    fn player_tabs(&mut self, ui: &mut Ui, rect: Rect) {
        let labels = PlayerTab::ALL.map(PlayerTab::label);
        let at = PlayerTab::ALL.iter().position(|p| *p == self.ui.phone.tab).unwrap_or(0);
        let picked = ui.scope_builder(UiBuilder::new().id_salt("phone-player-tabs").max_rect(rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            shell::kit::segmented_wide_touch(ui, &labels, at, rect.width())
        });
        if let Some(i) = picked.inner {
            self.actions.push(Action::Phone(PhoneAction::Show(PlayerTab::ALL[i])));
        }
    }
}
