//! The preferences a frame reads: one copy, taken once when the frame starts,
//! so a view never locks [`crate::prefs::Prefs`] while drawing. Changes
//! are asked for as actions and applied after the frame. The library choice
//! is read from the account the session shows, in [`super::view_ctx`].

use crate::prefs::Prefs;
use crate::settings::{Account, LibraryFilter, LibrarySort};
use accounts::Scope;

pub struct PrefsView {
    pub updates: crate::settings::UpdateCheck,
    pub update_channel: Option<crate::settings::UpdateChannel>,
    pub skipped_update: Option<String>,
    pub accounts: Vec<Account>,
    pub scope: Scope,
    pub sort: LibrarySort,
    /// Which books the library shows.
    pub filter: LibraryFilter,
    pub theme: shell::theme::ThemePref,
    pub accent: shell::theme::Accent,
    /// How large the interface is drawn, in percent.
    pub zoom: u16,
    pub playback: crate::settings::PlaybackSettings,
    pub downloads: crate::settings::DownloadSettings,
    /// The chapters column is docked at the right (when the window has room).
    pub show_panel: bool,
    /// The sidebar is folded to its rail.
    pub sidebar_collapsed: bool,
    /// The compact layout's tabs, in order, each shown or hidden.
    pub phone_tabs: crate::settings::PhoneTabs,
}

impl PrefsView {
    pub fn read(prefs: &Prefs) -> Self {
        prefs.get(|s| Self {
            updates: s.updates,
            update_channel: s.update_channel,
            skipped_update: s.skipped_update.clone(),
            accounts: s.accounts.clone(),
            scope: s.scope.clone(),
            sort: s.sort,
            filter: s.filter,
            theme: s.theme,
            accent: s.accent,
            zoom: s.zoom,
            playback: s.playback,
            downloads: s.downloads,
            show_panel: s.show_panel,
            sidebar_collapsed: s.sidebar_collapsed,
            phone_tabs: s.phone_tabs,
        })
    }
}

/// A change to a preference. Each arm is applied by
/// [`RedeApp::apply_prefs`](super::RedeApp).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PrefsAction {
    Updates(crate::settings::UpdateCheck),
    UpdateChannel(Option<crate::settings::UpdateChannel>),
    /// The library's order.
    Sort(LibrarySort),
    /// A book marked finished, or heard to the end, loses its download.
    RemoveDownloadsWhenFinished(bool),
    /// The most the downloads may take, in bytes; `None` for no limit.
    DownloadLimit(Option<u64>),
    /// Which books the library shows.
    Filter(LibraryFilter),
    Theme(shell::theme::ThemePref),
    Accent(shell::theme::Accent),
    /// The interface's size, in percent.
    Zoom(u16),
    Playback(crate::settings::PlaybackSettings),
    /// Voice boost or skip silence on its own, from a switch, so a switch
    /// never writes back the rest of the playback settings as it last saw
    /// them.
    VoiceBoost(bool),
    SkipSilence(bool),
    /// The listening level, 0..=1. Moving it while muted unmutes: the level
    /// is what the listener just asked to hear.
    Volume(f32),
    /// Silent, with the level kept to come back to.
    Muted(bool),
    /// The chapters column shown or hidden.
    ShowPanel(bool),
    /// The sidebar folded to its rail, or opened out again.
    CollapseSidebar(bool),
    /// The compact layout's tab bar reordered, or a tab shown or hidden.
    PhoneTabs(crate::settings::PhoneTabs),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_speech_action_updates_the_saved_and_frame_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = crate::app::fixture::app(&ctx, dir.path(), 0);
        app.apply_prefs(PrefsAction::VoiceBoost(true));
        app.apply_prefs(PrefsAction::SkipSilence(true));
        assert!(app.prefs.get(|s| s.playback.voice_boost && s.playback.skip_silence));
        assert!(app.shown.playback.voice_boost && app.shown.playback.skip_silence);
        app.apply_prefs(PrefsAction::VoiceBoost(false));
        assert!(!app.shown.playback.voice_boost && app.shown.playback.skip_silence);
        app.apply_prefs(PrefsAction::SkipSilence(false));
        assert!(!app.prefs.get(|s| s.playback.voice_boost || s.playback.skip_silence));
    }

    #[test]
    fn the_volume_is_saved_and_a_level_change_unmutes() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = crate::app::fixture::app(&ctx, dir.path(), 0);
        app.apply_prefs(PrefsAction::Volume(0.3));
        assert_eq!(app.prefs.get(|s| (s.playback.volume, s.playback.muted)), (0.3, false));
        app.apply_prefs(PrefsAction::Muted(true));
        assert_eq!(app.shown.playback.level(), 0.0, "muted is silent with the level kept");
        app.apply_prefs(PrefsAction::Muted(false));
        assert_eq!(app.shown.playback.level(), 0.3);
        app.apply_prefs(PrefsAction::Muted(true));
        app.apply_prefs(PrefsAction::Volume(0.4));
        assert_eq!(app.prefs.get(|s| (s.playback.volume, s.playback.muted)), (0.4, false), "moving the level unmutes");
        app.apply_prefs(PrefsAction::Volume(1.7));
        assert_eq!(app.prefs.get(|s| s.playback.volume), 1.0, "the level stops at full");
    }
}
