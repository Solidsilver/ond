//! Settings' tabs (⌘,), in the kit's Settings window over the app, Ond's:
//! its tabs down the grey side and one calm pane beside them. Esc or a click
//! outside closes it (see `sheets`).
//!
//! Appearance has the zoom (⌘+, ⌘−, ⌘0 do the same).
//!
//! Downloads has the storage used and its limit, the account's folder,
//! pausing them, removing a finished book's download, and removing them all
//! (after asking).
//!
//! Playback holds the preferences that used to be a sheet: the skips, the
//! rewinds, the sleep timer's length, and the two speech switches. The speed
//! isn't here: the one saved is the one playing, and the Playback popover
//! sets it. Sources lists every account with the kit's source rows, each
//! with its menu (rename, colour, Sync now for the one in view, Sign out…,
//! Remove…; see `manage`), and Add source…, which opens the first-run
//! sheet as the switcher's does; the switcher's Manage sources… opens it.
//! Under them, the account in view has its own group: its full address,
//! who's signed in and how, and the last sync with Sync now (the account
//! menu keeps Sync now and Sign out… too, a click from the sidebar). Its
//! state is on its row. About is Ond's: the version, then the kit's
//! Updates group (Check for updates and Install updates automatically, the
//! channel, Check now with how the last look went, or a newer version with
//! Download and Skip, its download, Restart to Update or Retry, and its
//! release notes), then the links. A copy from a package manager, or one
//! built from source, says so instead.
//!
//! In the compact layout (see `phone`) Settings isn't a window but the whole
//! window, as a phone's settings are: a list of the tabs, each a row a thumb
//! can hit, and a tab's page under a bar with Back. Back, Escape or a swipe
//! from the left edge go from a tab to the list and from the list out. Its
//! Appearance page adds the Tab bar group: the places along the foot, each
//! moved up or down and shown or hidden ([`crate::settings::PhoneTabs`];
//! the last one shown stays). The desktop window never shows that group.

use super::manage::SourceAction;
use super::phone::TOUCH;
use super::view_ctx::ViewCtx;
use super::{Action, PrefsAction, RedeApp, Route};
use crate::settings::Place;
use egui::{Align, FontId, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use shell::icons::{self, Icon};
use shell::kit;
use shell::theme::{Tokens, semibold};

/// Settings' tabs, in the order they're listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tab {
    #[default]
    Playback,
    Downloads,
    Appearance,
    Sources,
    About,
}

impl Tab {
    pub const ALL: [Tab; 5] = [Tab::Playback, Tab::Downloads, Tab::Appearance, Tab::Sources, Tab::About];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Playback => "Playback",
            Tab::Downloads => "Downloads",
            Tab::Appearance => "Appearance",
            Tab::Sources => "Sources",
            Tab::About => "About",
        }
    }

    /// What the tab holds, under its name in the compact layout's list.
    fn summary(self) -> &'static str {
        match self {
            Tab::Playback => "Skips, rewinds and the sleep timer",
            Tab::Downloads => "Storage, and what's kept",
            Tab::Appearance => "Size, colors and the tab bar",
            Tab::Sources => "Your Audiobookshelf accounts",
            Tab::About => "Version and updates",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Tab::Playback => Icon::Play,
            Tab::Downloads => Icon::Download,
            Tab::Appearance => Icon::Display,
            Tab::Sources => Icon::Person,
            Tab::About => Icon::Help,
        }
    }
}

impl Place {
    /// The page the place's tab goes to.
    pub fn route(self) -> Route {
        match self {
            Place::Home => Route::Home,
            Place::Library => Route::Library,
            Place::Series => Route::AllSeries,
            Place::Downloads => Route::Downloads,
            Place::Stats => Route::Stats,
        }
    }

    /// Its icon, as the sidebar and the tab bar draw it.
    pub fn icon(self) -> Icon {
        match self {
            Place::Home => Icon::Home,
            Place::Library => Icon::Grid,
            Place::Series => Icon::List,
            Place::Downloads => Icon::Download,
            Place::Stats => Icon::Chart,
        }
    }
}

/// A move in the compact layout's full-screen Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    /// Settings opened on its list of tabs (the phone bar's gear).
    Menu,
    /// A tab chosen from the list.
    Show(Tab),
    /// From a tab to the list, and from the list out.
    Back,
}

/// The compact Settings' rows: a tab in the list, a place in the Tab bar.
const MENU_ROW_H: f32 = 60.0;
const PLACE_ROW_H: f32 = 52.0;
/// The Theme choice's width in the compact layout: room for its three
/// names at a thumb's size.
const THEME_TOUCH_W: f32 = 216.0;
/// The page's side margins, the phone layout's.
const MARGIN_X: f32 = 16.0;
/// A swipe back starts this near the left edge and travels this far right.
const EDGE: f32 = 16.0;
const SWIPE: f32 = 72.0;

/// The skips' lengths, and the rewinds' (0 is off), in seconds; a new
/// timer's, in minutes.
const SKIPS: [u32; 11] = [5, 10, 15, 20, 30, 45, 60, 90, 120, 180, 300];
const REWINDS: [u32; 10] = [0, 1, 2, 3, 5, 10, 15, 20, 30, 60];
const TIMER: [u32; 10] = [5, 10, 15, 20, 30, 45, 60, 75, 90, 120];
/// The storage limits offered, in GB; past the last, no limit.
const LIMITS_GB: [u64; 9] = [1, 2, 5, 10, 25, 50, 100, 250, 500];
const GB: u64 = 1_000_000_000;

impl ViewCtx<'_> {
    /// What's on `tab`, in the window's pane.
    pub(super) fn settings_tab(&mut self, ui: &mut Ui, tab: Tab) {
        match tab {
            Tab::Playback => self.playback_settings(ui),
            Tab::Downloads => self.download_settings(ui),
            Tab::Appearance => self.appearance_settings(ui),
            Tab::Sources => self.source_settings(ui),
            Tab::About => self.about(ui),
        }
    }

    /// The rows the Playback settings sheet had, each a stepper, then voice
    /// boost and skip silence.
    fn playback_settings(&mut self, ui: &mut Ui) {
        let mut prefs = self.playback;
        let seconds = |s: u32| format!("{s} s");
        let or_off = |s: u32| if s == 0 { "Off".to_owned() } else { format!("{s} s") };
        kit::group(ui, "Skipping", |ui| {
            self.stepper_row(ui, "Skip back", "", &mut prefs.skip_back, &SKIPS, "skip back", seconds);
            self.stepper_row(ui, "Skip forward", "", &mut prefs.skip_forward, &SKIPS, "skip forward", seconds);
        });
        kit::group(ui, "Resuming", |ui| {
            let hint = "After a pause of 5 minutes or more, so you hear where you left off.";
            self.stepper_row(ui, "Rewind after a pause", hint, &mut prefs.rewind, &REWINDS, "rewind after a pause", or_off);
            let hint = "When the sleep timer stops playback.";
            self.stepper_row(ui, "Rewind after sleep", hint, &mut prefs.sleep_rewind, &REWINDS, "rewind after sleep", or_off);
        });
        kit::group(ui, "Sleep timer", |ui| {
            let hint = "What Custom starts with; starting a timer remembers its length.";
            self.stepper_row(ui, "Timer length", hint, &mut prefs.sleep_minutes, &TIMER, "timer length", |m| format!("{m} min"));
        });
        if prefs != self.playback {
            self.actions.push(Action::Prefs(PrefsAction::Playback(prefs)));
        }
        kit::group(ui, "Voice", |ui| {
            let mut on = self.playback.voice_boost;
            let hint = "Brings voices forward and evens out loud and quiet passages.";
            if self.switch_row(ui, "Voice boost", hint, &mut on) {
                self.actions.push(Action::Prefs(PrefsAction::VoiceBoost(on)));
            }
            let mut on = self.playback.skip_silence;
            let hint = "Shortens long pauses. Your place in the book stays exact.";
            if self.switch_row(ui, "Skip silence", hint, &mut on) {
                self.actions.push(Action::Prefs(PrefsAction::SkipSilence(on)));
            }
        });
    }

    /// What the downloads take and where, and how they behave.
    fn download_settings(&mut self, ui: &mut Ui) {
        let snapshot = self.downloads.snapshot.clone();
        kit::group(ui, "Storage", |ui| {
            let used = super::downloads_page::storage_line(&snapshot);
            // No limit is the step past the largest.
            let mut steps: Vec<u64> = LIMITS_GB.iter().map(|gb| gb * GB).collect();
            steps.push(u64::MAX);
            let mut limit = self.download_settings.limit.unwrap_or(u64::MAX);
            let text = |bytes: u64| if bytes == u64::MAX { "No limit".to_owned() } else { crate::fmt::bytes(bytes) };
            let hint = format!("{used}. Books wait to download once the limit is reached.");
            if self.stepper_row(ui, "Storage limit", &hint, &mut limit, &steps, "storage limit", text) {
                self.actions.push(Action::Prefs(PrefsAction::DownloadLimit((limit != u64::MAX).then_some(limit))));
            }
            let folder = self.downloads.dir.as_ref().map_or_else(|| "Opens when you sign in".to_owned(), |d| d.display().to_string());
            kit::row_with(ui, kit::Head { label: "Folder", hint: &folder, path: self.downloads.dir.is_some(), ..Default::default() }, |_| ());
        });
        kit::group(ui, "Downloading", |ui| {
            let mut paused = snapshot.paused;
            let hint = "Books on their way wait until you resume.";
            if self.switch_row(ui, "Pause downloads", hint, &mut paused) {
                self.actions.push(Action::PauseDownloads(paused));
            }
            let mut on = self.download_settings.remove_when_finished;
            let hint = "When you finish a book, its download goes. Your place and bookmarks stay.";
            if self.switch_row(ui, "Remove downloads when finished", hint, &mut on) {
                self.actions.push(Action::Prefs(PrefsAction::RemoveDownloadsWhenFinished(on)));
            }
        });
        kit::group(ui, "Remove", |ui| {
            let hint = "Frees the space. Books stay in your library, and can be downloaded again.";
            let any = !snapshot.pins.is_empty() || !self.downloads.preparing.is_empty();
            if self.button_row(ui, "Remove all downloads", hint, "Remove all…", any, true) {
                self.actions.push(Action::AskRemoveDownloads);
            }
        });
    }

    /// How Rede looks: its size, theme and accent color.
    fn appearance_settings(&mut self, ui: &mut Ui) {
        kit::group(ui, "Size", |ui| {
            let mut zoom = self.zoom;
            // A phone has no keys to zoom with.
            let hint = if self.phone.compact { "" } else { "⌘+ and ⌘− also zoom; ⌘0 goes back to 100%." };
            if self.stepper_row(ui, "Zoom", hint, &mut zoom, &shell::zoom::STEPS, "zoom", shell::zoom::label) {
                self.actions.push(Action::Prefs(PrefsAction::Zoom(zoom)));
            }
        });
        kit::group(ui, "Colors", |ui| {
            let mut theme = self.theme;
            let all = &shell::theme::ThemePref::ALL;
            let label = |p: shell::theme::ThemePref| p.label().into();
            let changed = if self.phone.compact {
                let head = kit::Head { label: "Theme", ..Default::default() };
                kit::row_sized(ui, head, kit::SEGMENTED_TOUCH_H, |ui| kit::choice_touch(ui, all, &mut theme, THEME_TOUCH_W, label))
            } else {
                kit::setting(ui, "Theme", "", |ui| kit::choice(ui, all, &mut theme, None, label))
            };
            if changed {
                self.actions.push(Action::Prefs(PrefsAction::Theme(theme)));
            }
            let mut accent = self.accent;
            let changed = if self.phone.compact {
                // Two rows of a thumb's swatches.
                let head = kit::Head { label: "Accent color", ..Default::default() };
                kit::row_sized(ui, head, 2.0 * TOUCH, |ui| kit::accent_swatches_touch(ui, &mut accent, TOUCH))
            } else {
                kit::setting(ui, "Accent color", "", |ui| kit::accent_swatches(ui, &mut accent))
            };
            if changed {
                self.actions.push(Action::Prefs(PrefsAction::Accent(accent)));
            }
        });
    }

    /// Every account, each with its menu, then Add source…, then the
    /// account in view.
    fn source_settings(&mut self, ui: &mut Ui) {
        let can_sync = self.session.source.is_some() && !self.sync.running;
        kit::group(ui, "Sources", |ui| {
            let entries = self.source_entries();
            if entries.is_empty() {
                kit::setting(ui, "Not signed in", "", |_| ());
            }
            for entry in &entries {
                let menu = kit::SourceRowMenu {
                    rename: true,
                    color: true,
                    sync: (entry.live && can_sync).then_some("Sync now"),
                    // Only the account in view's rights are known.
                    manage: (entry.live && self.server.admin.is_some()).then_some("Manage server…"),
                    sign_out: !entry.signed_out,
                    remove: true,
                };
                let id = entry.id;
                let action = match kit::source_row(ui, &kit::SourceRow { source: entry.info(), menu, locked: None }) {
                    Some(kit::SourceRowEvent::Rename(name)) => SourceAction::Rename(id, name).into(),
                    Some(kit::SourceRowEvent::Color(color)) => SourceAction::Color(id, color).into(),
                    Some(kit::SourceRowEvent::Sync) => Action::SyncNow,
                    Some(kit::SourceRowEvent::Manage) => Action::ManageServer,
                    Some(kit::SourceRowEvent::SignOut) if entry.live => Action::AskSignOut,
                    Some(kit::SourceRowEvent::SignOut) => SourceAction::AskSignOut(id).into(),
                    Some(kit::SourceRowEvent::Remove) => SourceAction::AskRemove(id).into(),
                    None => continue,
                };
                self.actions.push(action);
            }
        });
        // Another account is added beside the one in view, so only once
        // it's in.
        let hint = if self.phone.compact {
            "Sign in to another Audiobookshelf account. Rede shows one account at a time."
        } else {
            "Sign in to another Audiobookshelf account. Rede shows one at a time; the switcher at the foot of the sidebar moves between them."
        };
        if self.button_row(ui, "Add a source", hint, "Add source…", self.session.signed_in(), false) {
            self.actions.push(Action::AddSource);
        }
        ui.add_space(20.0);
        self.account_settings(ui);
    }

    /// The account in view, under its name: its full address, who's signed
    /// in and how, and the last sync with Sync now. Its state is on its
    /// row, and Sign out… in the row's menu.
    fn account_settings(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let Some(account) = self.session.account.clone() else { return };
        let state = self.account_state();
        kit::group(ui, account.display_name(), |ui| {
            kit::setting(ui, "Address", "", |ui| value(ui, &account.server, t.muted));
            let how = account.sign_in.map(|m| format!("With {}.", m.phrase())).unwrap_or_default();
            kit::setting(ui, "Signed in as", &how, |ui| value(ui, &account.username, t.muted));
            let label = match (&state, self.sync.synced) {
                (super::sidebar::AccountState::Syncing(line), _) => line.clone(),
                (_, Some(at)) => format!("Synced {}", crate::fmt::ago(at)),
                (_, None) => "Not synced yet".to_owned(),
            };
            let hint = "Rede looks for new books and changes when it starts and when you come back to it.";
            let can_sync = self.session.source.is_some() && !self.sync.running;
            if self.button_row(ui, &label, hint, "Sync now", can_sync, false) {
                self.actions.push(Action::SyncNow);
            }
        });
    }
}

impl ViewCtx<'_> {
    /// A setting stepped through `steps`: the kit's row, its − and + a
    /// thumb's size in the compact layout. True when it changed.
    #[allow(clippy::too_many_arguments)]
    fn stepper_row<T: Copy + PartialOrd>(
        &self,
        ui: &mut Ui,
        label: &str,
        hint: &str,
        value: &mut T,
        steps: &[T],
        name: &str,
        text: impl Fn(T) -> String,
    ) -> bool {
        if self.phone.compact {
            let head = kit::Head { label, hint, ..Default::default() };
            kit::row_sized(ui, head, TOUCH, |ui| kit::stepper_sized(ui, value, steps, name, TOUCH, text))
        } else {
            kit::setting(ui, label, hint, |ui| kit::stepper(ui, value, steps, name, text))
        }
    }

    /// A setting that's done with a quiet button saying `text` (red when
    /// `danger`), a thumb's height in the compact layout. True when clicked.
    fn button_row(&self, ui: &mut Ui, label: &str, hint: &str, text: &str, enabled: bool, danger: bool) -> bool {
        let compact = self.phone.compact;
        let button = |ui: &mut Ui| match (compact, danger) {
            (true, true) => kit::secondary_danger_sized(ui, text, vec2(0.0, TOUCH)),
            (true, false) => kit::secondary_sized(ui, text, vec2(0.0, TOUCH)),
            (false, true) => kit::secondary_danger(ui, text),
            (false, false) => kit::secondary(ui, text),
        };
        let head = kit::Head { label, hint, ..Default::default() };
        let control_h = if compact { TOUCH } else { kit::BUTTON_H };
        kit::row_sized(ui, head, control_h, |ui| ui.add_enabled_ui(enabled, button).inner.clicked())
    }

    /// A setting that's on or off: the kit's row with its switch, or in the
    /// compact layout a row that is the switch, so a thumb can't miss it.
    /// True when it changed.
    fn switch_row(&self, ui: &mut Ui, label: &str, hint: &str, on: &mut bool) -> bool {
        if self.phone.compact {
            kit::switch_setting(ui, label, hint, on, label).changed()
        } else {
            kit::setting(ui, label, hint, |ui| kit::switch(ui, on, label)).changed()
        }
    }
}

impl ViewCtx<'_> {
    /// The app and its version, whether Rede looks for newer ones and on
    /// which channel, a newer release's notes, and where it's made.
    fn about(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let current = crate::updates::current();
        let icon = kit::app_icon(ui.ctx(), "rede", include_bytes!("../../../../packaging/rede/linux/hicolor/256x256/apps/dev.solidsilver.rede.png"));
        kit::about_header(ui, &icon, "Rede", &format!("Version {current}"));
        ui.add_space(20.0);
        let about = kit::AboutUpdates {
            app: "Rede",
            current: &current,
            distribution: crate::updates::channel(),
            updates: self.updates,
            check: self.update_check,
            channel: self.update_channel,
            skipped: self.skipped_update,
            hint: "Once a day, Rede looks on GitHub for a newer version and tells you when there is one.",
            check_locked: None,
            channel_locked: None,
        };
        let asked = kit::about_updates(ui, &about);
        self.actions.extend(asked.into_iter().map(Action::Update));
        kit::group(ui, "Links", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                for (text, url) in [("Source code", crate::updates::REPO.to_owned()), ("Report a problem", format!("{}/issues", crate::updates::REPO))] {
                    if crate::widgets::link(ui, text, FontId::proportional(13.0), t.accent).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                }
            });
        });
        kit::group(ui, "Credits", kit::logo_credit);
    }
}

impl RedeApp {
    pub(super) fn apply_settings(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::Menu => {
                self.ui.palette = None;
                self.ui.settings_menu = true;
                self.set_mode(crate::window::Mode::Full);
                self.sheet = Some(super::sheets::Sheet::Settings);
            }
            SettingsAction::Show(tab) => {
                self.ui.settings = tab;
                self.ui.settings_menu = false;
            }
            SettingsAction::Back if self.ui.settings_menu || !self.phone.compact => self.sheet = None,
            SettingsAction::Back => self.ui.settings_menu = true,
        }
        self.ctx.request_repaint();
    }

    /// Settings as the whole window, in the compact layout: the list of tabs,
    /// or the one chosen, under a bar with Back. `active` is false while a
    /// question asked from Settings is over it, which has the pointer.
    pub(super) fn phone_settings(&mut self, ctx: &egui::Context, active: bool) {
        let screen = ctx.content_rect();
        let menu = self.ui.settings_menu;
        let tab = self.ui.settings;
        // Escape is the window's keys' (see `shortcuts`).
        if active {
            self.settings_swipe(ctx, screen);
        }
        // Above the page's panels, below popups (a row's menu, the accent
        // picker) and the questions asked from here.
        egui::Area::new(egui::Id::unique("rede-phone-settings")).order(egui::Order::Middle).fixed_pos(screen.min).constrain(false).show(ctx, |ui| {
            let t = Tokens::of(ui);
            ui.set_clip_rect(screen);
            // Takes every press the rows don't, so none reaches the page.
            let _ = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(screen, 0.0, t.bg);
            let bar = Rect::from_min_size(screen.min, vec2(screen.width(), super::BAR_H));
            let title = if menu { "Settings" } else { tab.label() };
            ui.scope_builder(UiBuilder::new().max_rect(bar), |ui| self.view().phone_settings_bar(ui, title, menu));
            ui.painter().hline(screen.x_range(), bar.bottom(), egui::Stroke::new(1.0, t.hairline));
            let body = Rect::from_min_max(pos2(screen.left(), bar.bottom() + 1.0), screen.max);
            ui.scope_builder(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)), |ui| {
                // One scroll position for the list and one for each tab.
                let salt = if menu { None } else { Some(tab) };
                egui::ScrollArea::vertical().id_salt(("phone-settings", salt)).auto_shrink([false; 2]).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin { left: MARGIN_X as i8, right: MARGIN_X as i8, top: 12, bottom: 24 }).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let mut view = self.view();
                        if menu {
                            view.settings_menu(ui);
                        } else {
                            view.settings_tab(ui, tab);
                            if tab == Tab::Appearance {
                                view.tab_bar_settings(ui);
                            }
                        }
                    });
                });
            });
        });
    }

    /// A press near the left edge dragged right goes back, as in the rest
    /// of the compact layout. Read from the raw pointer, so the page's own
    /// scrolling keeps the drag.
    fn settings_swipe(&mut self, ctx: &egui::Context, screen: Rect) {
        let id = egui::Id::unique("rede-phone-settings-swipe");
        let (pressed, released, origin, at) =
            ctx.input(|i| (i.pointer.any_pressed(), i.pointer.any_released(), i.pointer.press_origin(), i.pointer.latest_pos()));
        if pressed {
            let from = origin.filter(|o| o.y > screen.top() + super::BAR_H && o.x - screen.left() < EDGE);
            ctx.data_mut(|d| d.insert_temp(id, from));
        }
        if released && let Some(from) = ctx.data_mut(|d| d.remove_temp::<Option<egui::Pos2>>(id)).flatten() {
            let travel = at.map_or(Default::default(), |at| at - from);
            if travel.x >= SWIPE && travel.x > 2.0 * travel.y.abs() {
                self.actions.push(Action::Settings(SettingsAction::Back));
            }
        }
    }
}

impl ViewCtx<'_> {
    /// Back (or, on the list, Close) and the page's name, along the top. It
    /// moves the window and keeps clear of the window's buttons, as the
    /// phone bar does.
    fn phone_settings_bar(&mut self, ui: &mut Ui, title: &str, menu: bool) {
        let t = Tokens::of(ui);
        let whole = ui.max_rect();
        let bar = ui.interact(whole, ui.scope_id().with("phone-settings-bar"), Sense::click_and_drag());
        if bar.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if bar.double_clicked() {
            shell::chrome::title_double_click(ui.ctx());
        }
        use shell::csd::{Side, reserved};
        let mut row = whole.shrink2(vec2(4.0, 0.0));
        row.max.x -= reserved(ui.ctx(), Side::Right);
        row.min.x = if shell::chrome::folded(ui.ctx()) {
            whole.left() + shell::chrome::lights_w(ui.ctx())
        } else {
            (whole.left() + reserved(ui.ctx(), Side::Left)).max(row.left())
        };
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (icon, label) = if menu { (Icon::Close, "Close Settings") } else { (Icon::ChevronLeft, "Back to Settings") };
            if icons::sized_button(ui, icon, label, vec2(TOUCH, TOUCH), if menu { 12.0 } else { 16.0 }, Some(t.text)).clicked() {
                self.actions.push(Action::Settings(SettingsAction::Back));
            }
            let room = (ui.available_width() - TOUCH).max(0.0);
            let galley = crate::widgets::elide(ui, title, FontId::new(16.0, semibold()), t.text, room);
            let (slot, resp) = ui.allocate_exact_size(vec2(room, TOUCH), Sense::hover());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, title));
            ui.painter().galley(pos2(slot.left() + 4.0, slot.center().y - galley.size().y / 2.0), galley, t.text);
        });
    }

    /// Each tab as a row: its icon, its name over what it holds, and a
    /// chevron. A tap opens it.
    fn settings_menu(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, tab) in Tab::ALL.into_iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), MENU_ROW_H), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tab.label()));
            if i > 0 {
                ui.painter().hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, t.hairline));
            }
            if resp.hovered() || resp.is_pointer_button_down_on() {
                ui.painter().rect_filled(rect.shrink2(vec2(-6.0, 2.0)), 8.0, t.selected);
            }
            let icon = Rect::from_center_size(pos2(rect.left() + 12.0, rect.center().y), vec2(20.0, 20.0));
            icons::paint(ui.painter(), icon, tab.icon(), t.muted);
            let chevron = Rect::from_center_size(pos2(rect.right() - 8.0, rect.center().y), vec2(14.0, 14.0));
            icons::paint(ui.painter(), chevron, Icon::ChevronRight, t.muted);
            let left = icon.right() + 16.0;
            let room = (chevron.left() - 8.0 - left).max(0.0);
            let name = crate::widgets::elide(ui, tab.label(), FontId::proportional(15.0), t.text, room);
            let sub = crate::widgets::elide(ui, tab.summary(), FontId::proportional(12.0), t.muted, room);
            let top = rect.center().y - (name.size().y + 3.0 + sub.size().y) / 2.0;
            let name_h = name.size().y;
            ui.painter().galley(pos2(left, top), name, t.text);
            ui.painter().galley(pos2(left, top + name_h + 3.0), sub, t.muted);
            if resp.clicked() {
                self.actions.push(Action::Settings(SettingsAction::Show(tab)));
            }
        }
    }

    /// The places along the foot of the compact layout, in their order: each
    /// with Move up, Move down and a switch to show it. The last one shown
    /// can't be hidden.
    pub(super) fn tab_bar_settings(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let tabs = self.phone_tabs;
        let mut changed = tabs;
        kit::group(ui, "Tab bar", |ui| {
            ui.add(egui::Label::new(egui::RichText::new("The places along the foot of the window, in this order.").size(12.0).color(t.muted)).wrap());
            ui.add_space(4.0);
            let last = tabs.all().len() - 1;
            let lone = tabs.shown().count() == 1;
            for (i, tab) in tabs.all().iter().enumerate() {
                let place = tab.place;
                kit::divider(ui);
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), PLACE_ROW_H), Sense::hover());
                let ink = if tab.shown { t.text } else { t.muted };
                let icon = Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(18.0, 18.0));
                icons::paint(ui.painter(), icon, place.icon(), ink);
                let mut controls = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
                controls.spacing_mut().item_spacing.x = 0.0;
                let mut on = tab.shown;
                let label = format!("Show {} in the tab bar", place.label());
                if controls.add_enabled_ui(!(lone && tab.shown), |ui| kit::switch_sized(ui, &mut on, &label, vec2(TOUCH, TOUCH))).inner.changed() {
                    changed = changed.with_shown(place, on);
                }
                controls.add_space(8.0);
                if move_button(&mut controls, false, &format!("Move {} down", place.label()), i < last, t.text).clicked() {
                    changed = changed.moved(place, 1);
                }
                if move_button(&mut controls, true, &format!("Move {} up", place.label()), i > 0, t.text).clicked() {
                    changed = changed.moved(place, -1);
                }
                let left = icon.right() + 14.0;
                let room = (controls.min_rect().left() - 8.0 - left).max(0.0);
                let name = crate::widgets::elide(ui, place.label(), FontId::proportional(14.0), ink, room);
                ui.painter().galley(pos2(left, rect.center().y - name.size().y / 2.0), name, ink);
            }
        });
        if changed != tabs {
            self.actions.push(Action::Prefs(PrefsAction::PhoneTabs(changed)));
        }
    }
}

/// A touch-sized button with a chevron pointing `up` or down, faded and
/// inert when `enabled` is false (the place is at that end).
fn move_button(ui: &mut Ui, up: bool, label: &str, enabled: bool, color: egui::Color32) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| chevron_button(ui, up, label, color)).inner
}

fn chevron_button(ui: &mut Ui, up: bool, label: &str, color: egui::Color32) -> egui::Response {
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(vec2(TOUCH, TOUCH), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let t = Tokens::of(ui);
        if enabled && resp.hovered() {
            ui.painter().rect_filled(rect.shrink(6.0), 8.0, t.selected);
        }
        let ink = if enabled { color } else { color.gamma_multiply(0.3) };
        let (c, w, h) = (rect.center(), 5.0, if up { -2.5 } else { 2.5 });
        let stroke = egui::Stroke::new(1.6, ink);
        ui.painter().line_segment([pos2(c.x - w, c.y - h), pos2(c.x, c.y + h)], stroke);
        ui.painter().line_segment([pos2(c.x, c.y + h), pos2(c.x + w, c.y - h)], stroke);
    }
    resp
}

/// A value read out on the right of a row.
fn value(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.label(egui::RichText::new(text).size(13.0).color(color));
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::*;
    use crate::settings::{PhoneTab, PhoneTabs};
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::path::Path;

    /// A phone's window, and the shortest Rede opens.
    const PHONE: [f32; 2] = [360.0, 730.0];
    const SHORT: [f32; 2] = crate::COMPACT_MIN;

    fn window(dir: &Path, size: [f32; 2], setup: impl FnOnce(&mut RedeApp)) -> Harness<'static, Option<RedeApp>> {
        let mut h = Harness::builder().with_size(egui::vec2(size[0], size[1])).with_os(egui::os::OperatingSystem::Mac).build_ui_state(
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

    fn apply(h: &mut Harness<'static, Option<RedeApp>>, action: Action) {
        if let Some(app) = h.state_mut() {
            app.apply(action);
        }
        h.run_steps(3);
    }

    fn saved_tabs(h: &Harness<'static, Option<RedeApp>>) -> PhoneTabsSaved {
        let tabs = state(h).prefs.get(|s| s.phone_tabs);
        PhoneTabsSaved { order: tabs.all().iter().map(|t| t.place).collect(), shown: tabs.shown().collect() }
    }

    #[derive(Debug, PartialEq)]
    struct PhoneTabsSaved {
        order: Vec<Place>,
        shown: Vec<Place>,
    }

    #[test]
    fn phone_settings_fill_the_window_with_a_list_of_tabs_and_back_goes_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |_| {});
        let page = state(&h).ui.nav.current().clone();
        apply(&mut h, Action::Settings(SettingsAction::Menu));
        assert_eq!(state(&h).sheet, Some(super::super::sheets::Sheet::Settings));
        assert!(h.query_by_label(&shell::keys::shown("Close (esc)")).is_none(), "not the desktop's window");
        for tab in Tab::ALL {
            let row = h.get_by_role_and_label(Role::Button, tab.label()).rect();
            assert!(row.height() >= TOUCH && row.width() >= PHONE[0] - 2.0 * MARGIN_X - 1.0, "{tab:?} {row:?}");
        }
        h.get_by_role_and_label(Role::Button, "Downloads").click();
        h.run_steps(3);
        assert_eq!((state(&h).ui.settings, state(&h).ui.settings_menu), (Tab::Downloads, false));
        h.get_by_role_and_label(Role::Switch, "Pause downloads");
        h.get_by_label("Back to Settings").click();
        h.run_steps(3);
        assert!(state(&h).ui.settings_menu);
        h.get_by_role_and_label(Role::Button, "Playback").click();
        h.run_steps(3);
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(state(&h).ui.settings_menu, "Escape goes from a tab to the list");
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert_eq!(state(&h).sheet, None, "and from the list out");
        assert_eq!(state(&h).ui.nav.current(), &page, "the page under it stays put");
    }

    #[test]
    fn settings_opened_on_a_tab_shows_that_tab_and_back_lists_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |_| {});
        apply(&mut h, Action::OpenSettings(Tab::Sources));
        h.get_by_label("Back to Settings");
        assert!(h.query_by_label("Close Settings").is_none());
        h.get_by_label("Back to Settings").click();
        h.run_steps(3);
        h.get_by_label("Close Settings").click();
        h.run_steps(3);
        assert_eq!(state(&h).sheet, None);
    }

    /// A finger's tap at `at`: down, then up, with nothing between.
    fn tap(h: &mut Harness<'static, Option<RedeApp>>, at: egui::Pos2) {
        h.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        }
        h.run_steps(3);
    }

    fn thumb_sized(what: &str, rect: Rect) {
        assert!(rect.width() >= TOUCH - 0.5 && rect.height() >= TOUCH - 0.5, "{what} is under a thumb's size: {rect:?}");
    }

    #[test]
    fn a_phones_steppers_and_switches_are_a_thumbs_size_and_a_tap_on_its_row_flips_a_switch() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |_| {});
        apply(&mut h, Action::OpenSettings(Tab::Playback));
        for name in ["skip back", "skip forward", "rewind after a pause", "rewind after sleep", "timer length"] {
            for end in ["Less", "More"] {
                let label = format!("{end} {name}");
                thumb_sized(&label, h.get_by_label(&label).rect());
            }
        }
        let row = h.get_by_role_and_label(Role::Switch, "Voice boost").rect();
        assert!(row.height() >= TOUCH && row.width() >= PHONE[0] - 2.0 * MARGIN_X - 1.0, "the whole row is the switch: {row:?}");
        assert!(!state(&h).prefs.get(|s| s.playback.voice_boost));
        // On its name, well clear of the switch's own place.
        tap(&mut h, pos2(row.left() + 20.0, row.center().y));
        assert!(state(&h).prefs.get(|s| s.playback.voice_boost), "a tap on the row's name flips it");
        let row = h.get_by_role_and_label(Role::Switch, "Voice boost").rect();
        tap(&mut h, pos2(row.right() - 15.0, row.center().y));
        assert!(!state(&h).prefs.get(|s| s.playback.voice_boost), "and so does one on the switch");
        h.get_by_label("More skip back").click();
        h.run_steps(3);
        let next = SKIPS.iter().copied().find(|s| *s > 15);
        assert_eq!(Some(state(&h).prefs.get(|s| s.playback.skip_back)), next);
    }

    #[test]
    fn a_phones_appearance_has_a_thumbs_targets_and_no_keys_to_press() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |_| {});
        apply(&mut h, Action::OpenSettings(Tab::Appearance));
        thumb_sized("Less zoom", h.get_by_label("Less zoom").rect());
        assert!(h.query_by_label_contains("also zoom").is_none(), "no keyboard shortcuts on a phone");
        let names = shell::theme::Accent::PRESETS.iter().map(|a| a.label()).chain(["Custom color…"]);
        let mut swatches = names.map(|name| h.get_by_role_and_label(Role::RadioButton, name).rect()).collect::<Vec<_>>();
        for swatch in &swatches {
            thumb_sized("an accent swatch", *swatch);
            assert!(swatch.right() <= PHONE[0] - MARGIN_X + 0.5, "{swatch:?}");
        }
        swatches.dedup_by(|a, b| (a.top() - b.top()).abs() < 0.5);
        assert_eq!(swatches.len(), 2, "two rows of them");
        thumb_sized("a tab bar switch", h.get_by_label("Show Home in the tab bar").rect());
        // The desktop's window keeps its hint.
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), FULL, |_| {});
        apply(&mut h, Action::OpenSettings(Tab::Appearance));
        h.get_by_label_contains("also zoom");
    }

    #[test]
    fn a_swipe_from_the_left_edge_goes_back_in_phone_settings() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |_| {});
        apply(&mut h, Action::OpenSettings(Tab::Playback));
        let (from, to) = (pos2(4.0, 300.0), pos2(140.0, 306.0));
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
        h.run_steps(1);
        h.event(egui::Event::PointerMoved(to));
        h.run_steps(1);
        h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
        h.run_steps(3);
        assert!(state(&h).ui.settings_menu);
        assert_eq!(state(&h).sheet, Some(super::super::sheets::Sheet::Settings));
    }

    #[test]
    fn the_tab_bar_is_reordered_and_hidden_from_phone_appearance() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |_| {});
        apply(&mut h, Action::OpenSettings(Tab::Appearance));
        assert!(
            h.get_by_label("Move Home up").accesskit_node().is_disabled() && h.get_by_label("Move Stats down").accesskit_node().is_disabled(),
            "the ends don't move further"
        );
        h.get_by_label("Move Stats up").scroll_to_me();
        h.run_steps(3);
        let up = h.get_by_label("Move Stats up").rect();
        assert!(up.width() >= TOUCH && up.height() >= TOUCH, "{up:?}");
        h.get_by_label("Move Stats up").click();
        h.run_steps(3);
        h.get_by_label("Move Home down").click();
        h.run_steps(3);
        h.get_by_label("Show Series in the tab bar").click();
        h.run_steps(3);
        let order = vec![Place::Library, Place::Home, Place::Series, Place::Stats, Place::Downloads];
        assert_eq!(saved_tabs(&h), PhoneTabsSaved { order, shown: vec![Place::Library, Place::Home, Place::Stats, Place::Downloads] });
        assert_eq!(state(&h).shown.phone_tabs, state(&h).prefs.get(|s| s.phone_tabs), "this frame's copy follows");
    }

    #[test]
    fn the_last_tab_shown_cant_be_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        let only_home = PhoneTabs::new(Place::ALL.map(|place| PhoneTab { place, shown: place == Place::Home }));
        let mut h = window(dir.path(), PHONE, |app| {
            app.prefs.edit(|s| s.phone_tabs = only_home);
            app.apply(Action::OpenSettings(Tab::Appearance));
        });
        h.get_by_label("Show Home in the tab bar").scroll_to_me();
        h.run_steps(3);
        h.get_by_label("Show Home in the tab bar").click();
        h.run_steps(3);
        assert_eq!(saved_tabs(&h).shown, [Place::Home]);
        h.get_by_label("Show Stats in the tab bar").click();
        h.run_steps(3);
        assert_eq!(saved_tabs(&h).shown, [Place::Home, Place::Stats]);
    }

    #[test]
    fn a_short_phone_window_scrolls_settings_to_its_last_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), SHORT, |app| app.apply(Action::OpenSettings(Tab::Appearance)));
        let last = "Show Downloads in the tab bar";
        h.get_by_label(last).scroll_to_me();
        h.run_steps(6);
        let rect = h.get_by_label(last).rect();
        assert!(rect.top() >= crate::app::BAR_H && rect.bottom() <= SHORT[1], "{rect:?}");
        // The list's last tab, too.
        apply(&mut h, Action::Settings(SettingsAction::Back));
        h.get_by_role_and_label(Role::Button, "About").scroll_to_me();
        h.run_steps(6);
        let about = h.get_by_role_and_label(Role::Button, "About").rect();
        assert!(about.top() >= crate::app::BAR_H && about.bottom() <= SHORT[1], "{about:?}");
    }

    #[test]
    fn a_question_asked_from_phone_settings_goes_back_to_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE, |_| {});
        apply(&mut h, Action::OpenSettings(Tab::Downloads));
        apply(&mut h, Action::AskRemoveDownloads);
        h.get_by_label("Back to Settings");
        apply(&mut h, Action::CloseSheet);
        assert_eq!(state(&h).sheet, Some(super::super::sheets::Sheet::Settings));
        assert!(!state(&h).ui.settings_menu, "on the tab it was asked from");
    }

    #[test]
    fn the_desktop_window_keeps_its_settings_and_has_no_tab_bar_group() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), FULL, |_| {});
        apply(&mut h, Action::OpenSettings(Tab::Appearance));
        h.get_by_label(&shell::keys::shown("Close (esc)"));
        assert!(h.query_by_label("Back to Settings").is_none() && h.query_by_label("Move Home down").is_none());
        // Back from the desktop window closes it: it has no list to go to.
        apply(&mut h, Action::Settings(SettingsAction::Back));
        assert_eq!(state(&h).sheet, None);
    }

    #[test]
    fn each_place_goes_to_its_page() {
        let routes: Vec<Route> = Place::ALL.iter().map(|p| p.route()).collect();
        assert_eq!(routes, [Route::Home, Route::Library, Route::AllSeries, Route::Downloads, Route::Stats]);
    }
}
