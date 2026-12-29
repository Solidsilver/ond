//! What the window shows between messages: where the trail is, the one line at
//! the top that says what failed, the toasts over the foot, and how far the
//! sync is.
//!
//! Everything here changes only when a message or an action says so, so an idle
//! window draws nothing and asks for nothing.

use super::Nav;
use std::time::{Duration, Instant};

/// How often the library is listed while the app is in use: on start and when
/// the window comes to the front, at most this often.
pub const SYNC_EVERY: Duration = Duration::from_secs(5 * 60);

/// How long to wait after each failed try in a row to reach the server; the
/// last goes on. The first ones are short because a phone that has just woken
/// has no network for some seconds.
const RECONNECT: [Duration; 4] = [Duration::from_secs(5), Duration::from_secs(10), Duration::from_secs(30), Duration::from_secs(60)];

/// How many tries in a row fail before the user hears of it unasked.
const TRIES_BEFORE_SAYING: usize = 3;

/// One thing worth reading at the top of the page: what failed, or something
/// the user should know. Plain, one line, dismissible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    /// Said in the error color, and louder than a note.
    pub error: bool,
    /// It says the server can't be reached, so it goes when one answers.
    pub connection: bool,
}

impl Notice {
    pub fn error(text: impl Into<String>) -> Self {
        Self { text: text.into(), error: true, connection: false }
    }

    pub fn note(text: impl Into<String>) -> Self {
        Self { text: text.into(), error: false, connection: false }
    }

    pub fn unreachable() -> Self {
        Self { text: crate::failure::UNREACHABLE.into(), error: true, connection: true }
    }
}

#[derive(Debug, Default)]
pub struct SyncState {
    /// A sync is running (until its outcome arrives, whatever it is).
    pub running: bool,
    /// Server changes observed during a sync need one more pass after it.
    pub pending: bool,
    /// Books the running sync has written.
    pub applied: usize,
    /// When a sync last started: the clock the [`SYNC_EVERY`] wait runs on.
    pub last: Option<Instant>,
    /// A sync the server asked us to hold off on, or one to retry after the
    /// network failed.
    pub retry_at: Option<Instant>,
    /// When a sync last finished and wrote what changed: the wall clock, so
    /// Settings can say how long ago.
    pub synced: Option<std::time::SystemTime>,
    /// The last sync couldn't reach the server. Cleared when one gets
    /// through.
    pub offline: bool,
    /// The user asked for the running sync, so how it ends is said.
    pub asked: bool,
    /// Syncs in a row that couldn't reach the server.
    pub failed: usize,
    /// The user has been told of this outage: once is enough.
    pub told: bool,
}

impl SyncState {
    /// Whether a sync is due by the clock alone: one hasn't run, or the last
    /// one is old enough.
    pub fn due(&self) -> bool {
        self.last.is_none_or(|at| at.elapsed() >= SYNC_EVERY)
    }

    /// How long to wait before trying the server again.
    pub fn reconnect_wait(&self) -> Duration {
        RECONNECT[self.failed.saturating_sub(1).min(RECONNECT.len() - 1)]
    }

    /// Whether an outage has gone on long enough to mention.
    pub fn worth_saying(&self) -> bool {
        self.failed >= TRIES_BEFORE_SAYING
    }
}

#[derive(Default)]
pub struct UiState {
    pub nav: Nav,
    /// The line above the page, until it's dismissed or replaced.
    pub notice: Option<Notice>,
    /// The chapters column's tab, and whether it's a sheet.
    pub panel: super::panel::PanelState,
    /// Settings' tab, kept while the page is away.
    pub settings: super::settings_page::Tab,
    /// In the compact layout, Settings shows its list of tabs rather than
    /// the one in `settings`.
    pub settings_menu: bool,
    /// Confirmations and offers over the foot of the window: a bookmark
    /// made or deleted, a position picked up from another device.
    pub toasts: shell::kit::Toasts<super::Action>,
    /// The other-device notice the toasts are showing, so a new pick-up
    /// replaces it and an undone one takes it away.
    pub reconcile_toast: Option<String>,
    /// Whether the window may still open on Home: armed at a start or a
    /// sign-in, until the first positions say whether anything is in
    /// progress or the user goes somewhere first.
    pub landing: bool,
    /// The search palette, while it's open.
    pub palette: Option<super::palette::Palette>,
}

impl UiState {
    pub fn new() -> Self {
        Self { landing: true, ..Self::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sync_is_due_on_the_first_listing_and_then_once_every_five_minutes() {
        let mut sync = SyncState::default();
        assert!(sync.due(), "nothing has been listed yet");
        sync.last = Some(Instant::now());
        assert!(!sync.due(), "just listed");
        sync.last = Some(Instant::now() - SYNC_EVERY - Duration::from_secs(1));
        assert!(sync.due());
    }
}
