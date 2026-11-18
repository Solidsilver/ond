//! What a view gets to work with: the books, the session and the sync to read,
//! the artwork cache to draw from, and a list of [`Action`]s to ask for
//! everything else. A view that takes a `ViewCtx` never changes state behind the
//! app's back; the app applies the actions after the frame.
//!
//! Library pickers read `shown_library` (saved) and `effective_library`
//! (missing book libraries read as All), `book_libraries()` and the memoised
//! `Books::library_counts()`. `has_library_picker()` hides a one-library
//! account's picker; `narrowed_library_is_empty()` ignores the progress filter.
//! Push `Action::Source(manage::SourceAction::ShownLibrary(account, choice))`
//! to change it. Search exposes its other-library book count on `search::Results`.

use super::session::Session;
use super::{Action, Books, Nav, RedeApp, SyncState};
use crate::art::Art;
use crate::settings::{Account, LibraryFilter, LibrarySort};

pub struct ViewCtx<'a> {
    pub accounts: &'a [Account],
    pub scope: &'a accounts::Scope,
    #[cfg_attr(not(test), expect(dead_code, reason = "The library picker UI will consume this data API."))]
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
    /// The zoom, in percent.
    pub zoom: u16,
    pub opening: bool,
    pub mode: crate::window::Mode,
    pub player: &'a crate::player::Player,
    /// The chapters column's tab, and whether to bring the chapter playing
    /// into view.
    pub panel: super::panel::PanelState,
    /// Settings' tab.
    pub settings: super::settings_page::Tab,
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
        ViewCtx {
            accounts: &self.shown.accounts,
            scope: &self.shown.scope,
            shown_library: self.shown.shown_library.as_ref(),
            effective_library: self.shown.effective_library.as_ref(),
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
            zoom: self.shown.zoom,
            opening: self.opening,
            mode: self.mode,
            player: &self.player,
            panel: self.ui.panel,
            settings: self.ui.settings,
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
    /// The active account's book libraries, including ones with no books.
    #[cfg_attr(not(test), expect(dead_code, reason = "The library picker UI will consume this data API."))]
    pub fn book_libraries(&self) -> &[crate::settings::KnownLibrary] {
        self.scope.single().and_then(|id| self.accounts.iter().find(|a| a.id == id)).or_else(|| self.accounts.first()).map_or(&[], |a| &a.libraries)
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "The library picker UI will consume this data API."))]
    pub fn has_library_picker(&self) -> bool {
        self.book_libraries().len() > 1
    }

    /// Whether the selected library has no books, before any progress filter.
    #[cfg_attr(not(test), expect(dead_code, reason = "The library picker UI will consume this data API."))]
    pub fn narrowed_library_is_empty(&mut self) -> bool {
        self.effective_library.is_some_and(|id| self.books.library_counts().get(id).copied().unwrap_or(0) == 0)
    }
}
