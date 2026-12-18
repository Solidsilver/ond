//! The preferences a frame draws with, copied out once at its start instead
//! of locking the preferences for each one as it's needed.

use super::{Action, OndApp, layout};
use crate::prefs::Prefs;
use crate::theme::{Accent, ThemePref};
use crate::visuals::Experimental;
use crate::visuals::waveform::Bars;
use crate::window::WindowMode;

/// The preferences the app reads, copied out under one lock. A frame reads
/// them from [`UiState::prefs`](super::UiState::prefs), taken as it starts
/// (in `logic` and `main_ui`): views ask for changes as actions, which apply
/// after the frame, so the copy holds for the whole frame. Code that applies
/// actions reads them as they are now, with [`OndApp::prefs_now`], since an
/// action just applied may have changed them.
#[derive(Debug, Clone, PartialEq)]
pub struct PrefsView {
    pub updates: crate::settings::UpdateCheck,
    pub update_channel: Option<crate::settings::UpdateChannel>,
    pub skipped_update: Option<String>,
    pub scope: accounts::Scope,
    pub combine_copies: bool,
    pub prefer_copy: crate::settings::PreferCopy,
    /// Each source's name and colour, once there's more than one.
    pub sources: super::source_look::SourceMarks,
    /// Full, Player or Mini.
    pub mode: WindowMode,
    /// The Player's lyrics drawer is open.
    pub lyrics_open: bool,
    /// The system's title bar instead of our own window buttons (Linux).
    pub system_title_bar: bool,
    /// Whether the queue column is open (in windows wide enough to dock it).
    pub show_queue: bool,
    /// The sidebar is folded to the icon rail by choice (⌥⌘S).
    pub sidebar_collapsed: bool,
    /// Sidebar and queue column widths, as saved (dragged by their inner edges).
    pub columns: layout::Columns,
    pub theme: ThemePref,
    /// How large the interface is drawn, in percent.
    pub zoom: u16,
    /// The accent color the user chose.
    pub accent: Accent,
    /// Whether colors adapt to the album art.
    pub adapt_colors: bool,
    /// The blurred cover behind the Player and Mini.
    pub backdrop: bool,
    /// The waveform seek bar, and how its bars look.
    pub waveform: bool,
    pub waveform_bars: Bars,
    /// The alphabet rail beside long lists.
    pub alpha_rail: bool,
    /// Artists' photos in the Artists list.
    pub artist_photos: bool,
    /// Grid or list, for the pages of albums and for Artists.
    pub album_view: crate::settings::ViewMode,
    pub artist_view: crate::settings::ViewMode,
    pub scrobble: bool,
    /// The diagnostics bar is shown.
    pub diagnostics_bar: bool,
    /// Which experimental visuals are on.
    pub experimental: Experimental,
    /// Software volume, 0..=1.
    pub volume: f32,
    /// Software mute; `volume` keeps the level to restore.
    pub muted: bool,
    /// When the device's level shows in dB beside its slider.
    pub device_volume_db: crate::settings::DbReadout,
    /// The green dot on the device slider's knob in bit-perfect.
    pub device_volume_green: bool,
    /// Analyse each track as it plays (it's in the playback cache by then).
    pub analyze_playing: bool,
    /// A library-wide analysis should be running (resumed after a restart).
    pub analysis_resume: bool,
    /// The login form's server and username are set in managed.json.
    pub server_managed: bool,
    pub username_managed: bool,
}

impl PrefsView {
    /// What the output control draws with this frame.
    pub fn output_control(&self) -> crate::output::ControlIn {
        crate::output::ControlIn { volume: self.volume, muted: self.muted, readout: self.device_volume_db, green: self.device_volume_green }
    }

    pub fn read(prefs: &Prefs) -> Self {
        let (server_managed, username_managed) = (prefs.managed("server") || prefs.managed("sources"), prefs.managed("username") || prefs.managed("sources"));
        prefs.get(|s| Self {
            updates: s.updates,
            update_channel: s.update_channel,
            skipped_update: s.skipped_update.clone(),
            scope: s.scope.clone(),
            combine_copies: s.combine_copies,
            prefer_copy: s.prefer_copy,
            sources: super::source_look::SourceMarks::read(s),
            mode: s.window.mode,
            lyrics_open: s.window.lyrics_open,
            system_title_bar: s.window.system_title_bar,
            show_queue: s.show_queue,
            sidebar_collapsed: s.sidebar_collapsed,
            columns: layout::Columns::restore(s.sidebar_width, s.queue_width),
            theme: s.theme,
            zoom: s.zoom,
            accent: s.accent,
            adapt_colors: s.adapt_colors,
            backdrop: s.backdrop,
            waveform: s.waveform,
            waveform_bars: s.waveform_bars,
            alpha_rail: s.alpha_rail,
            artist_photos: s.artist_photos,
            album_view: s.album_view,
            artist_view: s.artist_view,
            scrobble: s.scrobble,
            diagnostics_bar: s.diagnostics_bar,
            experimental: s.experimental,
            volume: s.volume,
            muted: s.muted,
            device_volume_db: s.device_volume_db,
            device_volume_green: s.device_volume_green,
            analyze_playing: s.analyze_playing,
            analysis_resume: s.analysis_resume,
            server_managed,
            username_managed,
        })
    }
}

/// A change to an appearance or behaviour preference.
pub enum PrefsAction {
    Updates(crate::settings::UpdateCheck),
    UpdateChannel(Option<crate::settings::UpdateChannel>),
    Scope(super::all_sources::ScopeAction),
    Theme(ThemePref),
    /// The interface's size, in percent.
    Zoom(u16),
    /// The accent color used without (or instead of) the album art's.
    Accent(Accent),
    /// Whether colors adapt to the album art.
    AdaptColors(bool),
    /// The blurred cover behind the Player and Mini.
    Backdrop(bool),
    /// The waveform seek bar, and how its bars look.
    Waveform(bool),
    WaveformBars(Bars),
    /// The alphabet rail beside long lists.
    AlphaRail(bool),
    ArtistPhotos(bool),
    /// Show an album more than one source holds once, with every song
    /// from each.
    CombineCopies(bool),
    /// Which copy of a combined song plays, is rated and is downloaded.
    PreferCopy(crate::settings::PreferCopy),
    AlbumView(crate::settings::ViewMode),
    ArtistView(crate::settings::ViewMode),
    Scrobble(bool),
    /// Show or hide the diagnostics bar.
    Diagnostics(bool),
    /// Turn experimental visuals on or off.
    Experimental(Experimental),
    /// How the queue behaves.
    Queue(crate::queue::QueuePrefs),
    /// Fold or expand the sidebar in wide windows (⌥⌘S).
    CollapseSidebar(bool),
    /// A source's name in the Sources tab and the switcher; empty, or its
    /// default name (a server's host, a folder's name), goes back to that.
    SourceName(accounts::AccountId, String),
    /// A source's dot colour.
    SourceColor(accounts::AccountId, accounts::SourceColor),
}

impl OndApp {
    /// Whether `action` would change a setting set in managed.json. Settings
    /// shows those controls locked; this stops menus and shortcuts too.
    pub(super) fn locked(&self, action: &Action) -> bool {
        use super::{AnalysisAction, OfflineAction, WindowAction};
        let path = match action {
            Action::Prefs(p) => match p {
                PrefsAction::Updates(_) => "updates",
                PrefsAction::UpdateChannel(_) => "update_channel",
                PrefsAction::Scope(_) => return false,
                PrefsAction::Theme(_) => "theme",
                PrefsAction::Zoom(_) => "zoom",
                PrefsAction::Accent(_) => "accent",
                PrefsAction::AdaptColors(_) => "adapt_colors",
                PrefsAction::Backdrop(_) => "backdrop",
                PrefsAction::Waveform(_) => "waveform",
                PrefsAction::AlphaRail(_) => "alpha_rail",
                PrefsAction::ArtistPhotos(_) => "artist_photos",
                PrefsAction::CombineCopies(_) => "combine_copies",
                PrefsAction::PreferCopy(_) => "prefer_copy",
                PrefsAction::Scrobble(_) => "scrobble",
                PrefsAction::Diagnostics(_) => "diagnostics_bar",
                // A managed server is the Nix config's, name and all.
                PrefsAction::SourceName(..) => return self.prefs.managed("server") || self.prefs.managed("sources"),
                PrefsAction::SourceColor(..) | PrefsAction::CollapseSidebar(_) => return false,
                // Partly managed groups: the managed parts are put back.
                PrefsAction::WaveformBars(_)
                | PrefsAction::Experimental(_)
                | PrefsAction::Queue(_)
                | PrefsAction::AlbumView(_)
                | PrefsAction::ArtistView(_) => return false,
            },
            Action::Window(WindowAction::SetSystemTitleBar(_)) => "window.system_title_bar",
            Action::Analysis(AnalysisAction::AnalyzePlaying(_)) => "analyze_playing",
            Action::Offline(OfflineAction::SetLimit(_)) => "offline_limit_gb",
            Action::Offline(OfflineAction::Move) => "offline_dir",
            Action::Offline(OfflineAction::WorkOffline(_)) => "work_offline",
            Action::Offline(OfflineAction::Unplayable(_)) => "offline_unplayable",
            Action::Update(super::UpdateAction::Check(_)) => "updates",
            Action::Update(super::UpdateAction::Channel(_)) => "update_channel",
            Action::Sources(
                super::SourceAction::AskRemove(_)
                | super::SourceAction::Remove(_)
                | super::SourceAction::RemoveFolder(..)
                | super::SourceAction::Choose(super::FolderTarget::Source(_))
                | super::SourceAction::AddFolders,
            ) => "sources",
            _ => return false,
        };
        self.prefs.managed(path)
    }

    pub(super) fn apply_prefs(&mut self, action: PrefsAction) {
        match action {
            PrefsAction::Updates(check) => self.set_update_check(check),
            PrefsAction::UpdateChannel(channel) => self.set_update_channel(channel),
            PrefsAction::Scope(a) => self.apply_scope(a),
            PrefsAction::Theme(pref) => {
                crate::theme::set_pref(&self.ctx, pref);
                self.prefs.edit(|s| s.theme = pref);
            }
            PrefsAction::Zoom(percent) => {
                let percent = shell::zoom::nearest(f64::from(percent));
                if self.prefs.get(|s| s.zoom) == percent {
                    return;
                }
                self.prefs.edit(|s| s.zoom = percent);
                shell::zoom::set(&self.ctx, percent);
                // The window's minimum is the content's, so it follows.
                self.prefs.get(|s| s.window.plan()).refit(&self.ctx, self.ui.window.seen);
                shell::zoom::announce(&mut self.ui.toasts, percent);
            }
            PrefsAction::Accent(accent) => self.prefs.edit(|s| s.accent = accent),
            PrefsAction::AdaptColors(on) => self.prefs.edit(|s| s.adapt_colors = on),
            PrefsAction::Backdrop(on) => self.prefs.edit(|s| s.backdrop = on),
            PrefsAction::Waveform(on) => self.prefs.edit(|s| s.waveform = on),
            PrefsAction::WaveformBars(bars) => self.prefs.edit(|s| s.waveform_bars = bars),
            PrefsAction::AlphaRail(on) => self.prefs.edit(|s| s.alpha_rail = on),
            PrefsAction::ArtistPhotos(on) => self.prefs.edit(|s| s.artist_photos = on),
            PrefsAction::CombineCopies(on) => {
                self.prefs.edit(|s| s.combine_copies = on);
                self.project_sources();
            }
            PrefsAction::PreferCopy(prefer) => {
                self.prefs.edit(|s| s.prefer_copy = prefer);
                self.favorites.combine(&self.data, prefer);
            }
            PrefsAction::AlbumView(v) => self.prefs.edit(|s| s.album_view = v),
            PrefsAction::ArtistView(v) => self.prefs.edit(|s| s.artist_view = v),
            PrefsAction::Scrobble(on) => {
                self.now_playing.set_scrobbling(on);
                self.prefs.edit(|s| s.scrobble = on);
            }
            PrefsAction::Diagnostics(on) => self.prefs.edit(|s| s.diagnostics_bar = on),
            PrefsAction::SourceName(id, name) => {
                let edit = |s: &mut crate::settings::Settings| {
                    let name = name.trim();
                    let default = s.source(id).map(super::sidebar::default_name).unwrap_or_default();
                    s.set_source_name(id, (!name.is_empty() && name != default).then(|| name.to_owned()));
                };
                self.prefs.edit(edit);
                // The session's copy is what the switcher and Settings draw.
                if let Some(s) = self.session.settings.as_mut() {
                    edit(s);
                }
                for state in self.session.accounts.values_mut() {
                    if let Some(s) = state.settings.as_mut() {
                        edit(s);
                    }
                }
            }
            PrefsAction::SourceColor(id, color) => {
                self.prefs.edit(|s| s.set_source_color(id, color));
                if let Some(s) = self.session.settings.as_mut() {
                    s.set_source_color(id, color);
                }
                for state in self.session.accounts.values_mut() {
                    if let Some(s) = state.settings.as_mut() {
                        s.set_source_color(id, color);
                    }
                }
            }
            PrefsAction::Experimental(x) => self.prefs.edit(|s| s.experimental = x),
            PrefsAction::CollapseSidebar(on) => self.prefs.edit(|s| s.sidebar_collapsed = on),
            PrefsAction::Queue(q) => {
                self.prefs.edit(|s| s.queue = q);
                // As saved: managed parts may have been put back.
                self.player.queue.prefs = self.prefs.get(|s| s.queue);
            }
        }
    }

    /// The preferences as they are now (not as this frame started).
    pub(super) fn prefs_now(&self) -> PrefsView {
        PrefsView::read(&self.prefs)
    }

    /// Takes this frame's copy of the preferences, and of what streams are
    /// converted to.
    pub(super) fn read_prefs(&mut self) {
        self.ui.prefs = self.prefs_now();
        self.ui.transcode = self.output.transcode();
    }
}
