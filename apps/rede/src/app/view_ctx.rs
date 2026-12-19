//! What a view gets to work with: the books, the session and the sync to read,
//! the artwork cache to draw from, and a list of [`Action`]s to ask for
//! everything else. A view that takes a `ViewCtx` never changes state behind the
//! app's back; the app applies the actions after the frame.
//!
//! The library choice belongs to the account the session shows (`shown_account`:
//! the session's, else the one the scope names, else the first), read from its
//! saved copy so a choice or a sync shows at once. Library pickers read
//! `shown_library` (saved) and `effective_library` (missing book libraries read
//! as All), `book_libraries()` and the memoised `Books::library_counts()`.
//! `has_library_picker()` hides a one-library account's picker;
//! `narrowed_library_is_empty()` ignores the progress filter. Push
//! `Action::Source(manage::SourceAction::ShownLibrary(account, choice))` to
//! change it. Search exposes its other-library book count on `search::Results`.

use super::session::Session;
use super::{Action, Books, Nav, RedeApp, SyncState};
use crate::art::Art;
use crate::settings::{Account, LibraryFilter, LibrarySort};

pub struct ViewCtx<'a> {
    pub accounts: &'a [Account],
    pub scope: &'a accounts::Scope,
    /// The account the session shows, as saved: whose libraries the pickers
    /// list and whose choice the pages follow.
    pub shown_account: Option<&'a Account>,
    /// The saved choice. Views follow `effective_library`; tests check that a
    /// missing library is remembered.
    #[cfg_attr(not(test), expect(dead_code, reason = "Views follow the effective choice; tests read the saved one."))]
    pub shown_library: Option<&'a sources::LibraryId>,
    pub effective_library: Option<&'a sources::LibraryId>,
    pub books: &'a mut Books,
    pub server: &'a super::server::State,
    pub session: &'a Session,
    pub sync: &'a SyncState,
    /// Where the window is, and whether it can go back.
    pub nav: &'a Nav,
    /// The library's order, as this frame's copy of the preferences has it.
    pub sort: LibrarySort,
    /// Which books the library shows, as that copy has it.
    pub filter: LibraryFilter,
    pub playback: crate::settings::PlaybackSettings,
    /// The store's snapshot, and the books being prepared or that failed.
    pub downloads: &'a crate::downloads::State,
    pub download_settings: crate::settings::DownloadSettings,
    pub theme: shell::theme::ThemePref,
    pub accent: shell::theme::Accent,
    /// The zoom, in percent.
    pub zoom: u16,
    pub opening: bool,
    pub mode: crate::window::Mode,
    pub player: &'a crate::player::Player,
    /// The chapters column's tab, and whether to bring the chapter playing
    /// into view.
    pub panel: super::panel::PanelState,
    /// The compact layout's state: whether it's drawn and its Player is up.
    pub phone: super::phone::State,
    /// Settings' tab.
    pub settings: super::settings_page::Tab,
    /// The compact layout's tabs, in order, each shown or hidden.
    pub phone_tabs: crate::settings::PhoneTabs,
    pub positions: &'a super::progress::Positions,
    /// The listening the Stats place counts.
    pub stats: &'a mut crate::stats::State,
    /// The loaded book's bookmarks, sorted by time.
    pub bookmarks: std::sync::Arc<Vec<sources::Bookmark>>,
    /// Covers load as they're first drawn.
    pub art: &'a mut Art,
    /// The search palette, while it's open: what's typed is its own.
    pub palette: &'a mut Option<super::palette::Palette>,
    /// What the update checker knows, for About.
    pub updates: &'a crate::updates::Updates,
    /// A newer version worth the sidebar's notice.
    pub update: Option<&'a crate::updates::Version>,
    pub update_check: crate::settings::UpdateCheck,
    /// The channel picked; `None` follows the build.
    pub update_channel: Option<crate::settings::UpdateChannel>,
    pub skipped_update: Option<&'a str>,
    pub actions: &'a mut Vec<Action>,
}

impl RedeApp {
    /// Lends the parts a view works with.
    pub(super) fn view(&mut self) -> ViewCtx<'_> {
        let bookmarks = self.current_bookmarks();
        let id = self.session.account.as_ref().map(|a| a.id).or_else(|| self.shown.scope.single());
        let shown_account =
            id.and_then(|id| self.shown.accounts.iter().find(|a| a.id == id)).or(self.session.account.as_ref()).or_else(|| self.shown.accounts.first());
        ViewCtx {
            accounts: &self.shown.accounts,
            scope: &self.shown.scope,
            shown_account,
            shown_library: shown_account.and_then(|a| a.shown_library.as_ref()),
            effective_library: shown_account.and_then(|a| a.effective_library()),
            bookmarks,
            books: &mut self.books,
            session: &self.session,
            server: &self.server,
            sync: &self.sync,
            nav: &self.ui.nav,
            sort: self.shown.sort,
            filter: self.shown.filter,
            playback: self.shown.playback,
            downloads: &self.downloads,
            download_settings: self.shown.downloads,
            theme: self.shown.theme,
            accent: self.shown.accent,
            zoom: self.shown.zoom,
            opening: self.opening,
            mode: self.mode,
            player: &self.player,
            panel: self.ui.panel,
            phone: self.phone,
            settings: self.ui.settings,
            phone_tabs: self.shown.phone_tabs,
            positions: &self.positions,
            stats: &mut self.stats,
            art: &mut self.art,
            palette: &mut self.ui.palette,
            updates: &self.updates,
            update: self.update.as_ref(),
            update_check: self.shown.updates,
            update_channel: self.shown.update_channel,
            skipped_update: self.shown.skipped_update.as_deref(),
            actions: &mut self.actions,
        }
    }
}

impl ViewCtx<'_> {
    /// The shown account's book libraries, including ones with no books.
    pub fn book_libraries(&self) -> &[crate::settings::KnownLibrary] {
        self.shown_account.map_or(&[], |a| &a.libraries)
    }

    pub fn has_library_picker(&self) -> bool {
        self.book_libraries().len() > 1
    }

    /// Whether the selected library has no books, before any progress filter.
    pub fn narrowed_library_is_empty(&mut self) -> bool {
        self.effective_library.is_some_and(|id| self.books.library_counts().get(id).copied().unwrap_or(0) == 0)
    }
}
