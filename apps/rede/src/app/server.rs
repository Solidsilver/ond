//! State and actions for the Server view; drawing belongs to the view.
//!
//! Views read `ViewCtx::server` and push `Action::Server`: `Open` on entry,
//! `Close` on every exit (including navigation), `Refresh`, `Scan` or
//! `CancelScan`. `Open` is idempotent. `State::admin` gates the Server place;
//! `name` is the account's label, falling back to its address. Views ask the
//! handle's capabilities rather than inspecting roles. Navigation sends
//! `Open` and `Close` (`RedeApp::travel`), so the view never does; the
//! place's parts are `Section`s, drawn by `page` and `overview`.
//!
//! Each opening has a page generation in addition to the sign-in scope, so
//! results queued before closing cannot land on a later opening. Closing,
//! sign-out and account switch abort the page's HTTP jobs and live stream.
//! `sync.offline` suspends the worker; a successful sync resumes an open page.
//! Network failures use the app's connectivity/retry path and are removed
//! from the page's error state while offline. Server and Local failures stay
//! visible. A 403 rechecks rights; refused credentials use normal sign-in.
//!
//! `Data` retains overview, tasks, listeners, online users, library summaries
//! and the last successful refresh time. An unchanged refresh records its
//! time without requesting a frame. Finished tasks stay for the account
//! session, including across page reopenings. A task disappearing during a
//! disconnect has an unknown outcome (`is_finished` with no `finished` stamp).
//! Scan finishes, library changes and backup restores request a catch-up
//! sync; requests during another sync coalesce and respect retry backoff.
//! User-offline events re-read online users because ABS emits them per socket.

use super::RedeApp;
use crate::bridge::{ServerFailure, ServerMsg};
use sources::admin::{Admin, Event, LibrarySummary, Listener, OnlineUser, Overview, Task, TaskKind};
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerAction {
    Open,
    Close,
    Refresh,
    Scan { library: sources::LibraryId, full: bool },
    CancelScan(sources::LibraryId),
}

/// The parts of the Server place, in its picker's order. Libraries, Users,
/// Backups, Logs and Settings join Overview in later stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    Overview,
}

impl Section {
    pub const ALL: [Section; 1] = [Section::Overview];

    pub fn label(self) -> &'static str {
        match self {
            Section::Overview => "Overview",
        }
    }
}

#[derive(Default)]
pub struct State {
    /// Presence gates the sidebar's Server entry; do not inspect account roles.
    pub admin: Option<Arc<dyn Admin>>,
    /// The account's server label (the address when it has no custom name).
    pub name: String,
    pub open: bool,
    pub data: Data,
    pub(super) page: u64,
}

impl State {
    /// What the sidebar and the page call the server: the account's name
    /// for it, or its address without the scheme.
    pub fn label(&self) -> &str {
        match self.name.split_once("://") {
            Some((_, rest)) => rest.trim_end_matches('/'),
            None => &self.name,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Data {
    pub overview: Option<Overview>,
    /// Includes completed tasks seen since signing in, even after reopening.
    pub tasks: Vec<Task>,
    pub listeners: Vec<Listener>,
    pub online_users: Vec<OnlineUser>,
    pub libraries: Vec<LibrarySummary>,
    pub live: bool,
    pub last_error: Option<ServerFailure>,
    /// Wall clock of the last successful HTTP refresh, including unchanged data.
    pub last_refresh: Option<SystemTime>,
}

pub(crate) struct Snapshot {
    pub overview: Overview,
    pub tasks: Vec<Task>,
    pub listeners: sources::admin::Listeners,
    pub libraries: Vec<LibrarySummary>,
}

impl Data {
    /// A scan disappearing during a disconnect also needs a book sync. Its
    /// outcome is unknown: `finished` remains absent until a finish event.
    pub(crate) fn refresh(&mut self, snapshot: Snapshot) -> bool {
        let mut sync = false;
        for previous in &mut self.tasks {
            if !previous.is_finished && !snapshot.tasks.iter().any(|t| t.id == previous.id) {
                previous.is_finished = true;
                sync |= previous.kind == TaskKind::LibraryScan;
            }
        }
        for task in snapshot.tasks {
            self.task(task);
        }
        self.overview = Some(snapshot.overview);
        self.listeners = snapshot.listeners.listening;
        self.online_users = snapshot.listeners.online;
        self.libraries = snapshot.libraries;
        self.last_refresh = Some(SystemTime::now());
        self.last_error = None;
        sync
    }

    fn task(&mut self, mut task: Task) {
        if let Some(previous) = self.tasks.iter_mut().find(|t| t.id == task.id) {
            task.progress = task.progress.or(previous.progress);
            *previous = task;
        } else {
            self.tasks.push(task);
        }
    }

    pub(crate) fn event(&mut self, event: Event) -> bool {
        match event {
            Event::Live(live) => {
                self.live = live;
                if live {
                    self.last_error = None;
                }
            }
            Event::Online(users) => self.online_users = users,
            Event::TaskStarted(task) => self.task(task),
            Event::TaskFinished(mut task) => {
                let sync = task.kind == TaskKind::LibraryScan && self.tasks.iter().all(|old| old.id != task.id || !old.is_finished);
                task.is_finished = true;
                self.task(task);
                return sync;
            }
            Event::TaskProgress { item, fraction } => {
                for task in self.tasks.iter_mut().filter(|t| t.item.as_ref() == Some(&item) && !t.is_finished) {
                    task.progress = fraction;
                }
            }
            Event::UserOnline(user) | Event::UserStreamUpdate(user) => {
                self.listeners.retain(|l| l.user_id.as_deref() != Some(&user.id));
                if let Some(listener) = user.listener.clone() {
                    self.listeners.push(listener);
                }
                if let Some(old) = self.online_users.iter_mut().find(|u| u.id == user.id) {
                    *old = user;
                } else {
                    self.online_users.push(user);
                }
            }
            // Offline is per socket, not per user; the worker re-reads the list.
            Event::UserOffline(_) => {}
            Event::LibrariesChanged | Event::BackupApplied => return true,
        }
        false
    }

    /// Refreshing a timestamp alone doesn't wake an idle view. The message
    /// is still queued, so the next frame reads the most recent last-seen time.
    pub(crate) fn visible_eq(&self, other: &Self) -> bool {
        let mut this = self.clone();
        this.last_refresh = other.last_refresh;
        this == *other
    }
}

impl RedeApp {
    pub(super) fn server_action(&mut self, action: ServerAction) {
        match action {
            ServerAction::Open => {
                if self.server.open || self.server.admin.is_none() {
                    return;
                }
                self.server.open = true;
                self.start_server();
            }
            ServerAction::Close => {
                self.bridge.close_server();
                self.server.open = false;
                self.server.data.live = false;
                self.server.page = self.bridge.server_page();
            }
            ServerAction::Refresh => {
                if !self.bridge.refresh_server() {
                    self.start_server();
                }
            }
            ServerAction::Scan { library, full } => {
                if self.server.open && !self.sync.offline {
                    if !self.bridge.scan_server(library, full) {
                        self.server.data.last_error = Some(ServerFailure::local("The server request could not be started"));
                    }
                } else {
                    self.server.data.last_error = Some(ServerFailure::local("Needs a connection"));
                }
            }
            ServerAction::CancelScan(library) => {
                if self.server.open && self.server.data.live {
                    if !self.bridge.cancel_server_scan(library) {
                        self.server.data.last_error = Some(ServerFailure::local("The server request could not be started"));
                    }
                } else {
                    self.server.data.last_error = Some(ServerFailure::local("Needs a live connection"));
                }
            }
        }
    }

    pub(super) fn start_server(&mut self) {
        if !self.server.open || self.sync.offline {
            return;
        }
        if let Some(admin) = self.server.admin.clone() {
            self.server.page = self.bridge.open_server(admin, self.server.data.clone());
        }
    }

    /// Stops the worker while retaining the open page and last-seen data.
    pub(super) fn stop_server(&mut self) {
        self.bridge.close_server();
        self.server.page = self.bridge.server_page();
        self.server.data.live = false;
    }

    pub(super) fn server_message(&mut self, page: Option<u64>, message: ServerMsg) {
        if let ServerMsg::Access { admin, error } = message {
            let checked = error.is_none();
            self.server.admin = admin;
            if let Some(error) = error {
                if error.failure.is_network() {
                    self.server.data.last_error = None;
                    self.background_failure(error.failure);
                } else {
                    self.server.data.last_error = Some(error);
                }
            }
            if self.server.admin.is_none() {
                self.server_action(ServerAction::Close);
            } else if checked && self.server.open {
                self.start_server();
            } else if matches!(self.ui.nav.current(), super::Route::Server(_)) {
                // The page was shown before the rights were known.
                self.server_action(ServerAction::Open);
            }
            return;
        }
        if !self.server.open || page != Some(self.server.page) {
            return;
        }
        if let ServerMsg::Data { data, sync } = message {
            let signed_out = data.last_error.as_ref().is_some_and(|e| e.signed_out);
            let forbidden = data.last_error.as_ref().is_some_and(|e| e.forbidden);
            self.server.data = *data;
            if signed_out {
                self.signed_out_and_say(crate::failure::SIGNED_OUT);
                return;
            }
            if self.server.data.last_error.as_ref().is_some_and(|e| e.failure.is_network()) {
                let error = self.server.data.last_error.take().expect("the network error was checked");
                self.background_failure(error.failure);
            }
            if sync {
                self.sync_after_changes();
            }
            if forbidden {
                self.stop_server();
                if let Some(source) = self.session.source.clone() {
                    self.bridge.server_access(source);
                }
            }
        }
    }
}

mod overview;
mod page;
#[cfg(test)]
mod tests;
