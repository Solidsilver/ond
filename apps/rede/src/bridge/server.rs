//! One abortable worker owns a Server page's reads, writes and live stream.
//!
//! `server_access` rechecks account rights without opening a socket.
//! `open_server(admin, data)` returns a page generation; `close_server`
//! invalidates it and aborts the worker. `refresh_server`, `scan_server` and
//! `cancel_server_scan` submit commands only to a running worker and report
//! whether they were accepted. Views use Actions instead of these methods.
//!
//! Messages have both the sign-in scope and page generation, so closing a
//! page cancels its requests without ending the account's listening session.
//! The stream and HTTP jobs run concurrently; a revision prevents a stale
//! HTTP snapshot from overwriting a newer event. Writes never wait for a
//! future connection. Without live events, reads fall back to a 30-second
//! poll, capped at eight failed reads. A quiet live page does not poll.
//!
//! Network failures end page work and reach the app's existing connectivity
//! path through `ServerFailure`; sync's probe and retry restore the worker.
//! `forbidden` preserves HTTP 403 for a rights recheck, and `signed_out`
//! preserves refused credentials. Only changes to visible data or a requested
//! book sync notify the UI; timestamp-only updates are queued without a frame.

use super::*;
use crate::app::server::{Data, Snapshot};
use sources::admin::{Admin, Event, EventStream};
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFailure {
    pub failure: Failure,
    pub forbidden: bool,
    pub signed_out: bool,
}

impl ServerFailure {
    fn stops_worker(&self) -> bool {
        self.failure.is_network() || self.forbidden || self.signed_out
    }

    pub fn local(message: &str) -> Self {
        Self { failure: Failure::Local(message.into()), forbidden: false, signed_out: false }
    }
}

impl From<sources::Error> for ServerFailure {
    fn from(error: sources::Error) -> Self {
        Self { forbidden: error.status() == Some(403), signed_out: error.is_signed_out(), failure: error.into() }
    }
}

pub enum ServerMsg {
    Access { admin: Option<Arc<dyn Admin>>, error: Option<ServerFailure> },
    Data { data: Box<Data>, sync: bool },
}

#[derive(Default)]
pub(super) struct ServerWork {
    page: u64,
    task: Option<tokio::task::JoinHandle<()>>,
    commands: Option<mpsc::Sender<Command>>,
}

enum Command {
    Refresh,
    Scan(String, bool),
    Cancel(String),
}

impl Bridge {
    pub fn server_page(&self) -> u64 {
        self.server_work.lock().unwrap_or_else(|e| e.into_inner()).page
    }

    pub fn close_server(&self) {
        let mut work = self.server_work.lock().unwrap_or_else(|e| e.into_inner());
        work.page = work.page.wrapping_add(1);
        work.commands = None;
        if let Some(task) = work.task.take() {
            task.abort();
        }
    }

    /// Rechecks rights on resume and after a 403. The source decides whether
    /// the Server entry still exists; the app never infers that from a role.
    pub fn server_access(&self, source: Arc<dyn Source>) {
        let this = self.scoped();
        self.rt.spawn(async move {
            let result = source.refresh_admin().await;
            let admin = source.admin();
            this.send(Msg::Server { session: this.scope.unwrap(), page: None, event: ServerMsg::Access { admin, error: result.err().map(Into::into) } });
        });
    }

    pub fn open_server(&self, admin: Arc<dyn Admin>, data: Data) -> u64 {
        self.close_server();
        let this = self.scoped();
        let mut work = self.server_work.lock().unwrap_or_else(|e| e.into_inner());
        let page = work.page;
        let (tx, rx) = mpsc::channel(16);
        work.commands = Some(tx);
        work.task = Some(self.rt.spawn(async move { worker(this, page, admin, data, rx).await }));
        page
    }

    pub fn refresh_server(&self) -> bool {
        self.server_command(Command::Refresh)
    }
    pub fn scan_server(&self, library: String, full: bool) -> bool {
        self.server_command(Command::Scan(library, full))
    }
    pub fn cancel_server_scan(&self, library: String) -> bool {
        self.server_command(Command::Cancel(library))
    }

    fn server_command(&self, command: Command) -> bool {
        self.server_work.lock().unwrap_or_else(|e| e.into_inner()).commands.as_ref().is_some_and(|tx| tx.try_send(command).is_ok())
    }

    fn server_data(&self, page: u64, data: &Data, sync: bool, repaint: bool) {
        // Sharing the lock with close prevents a worker notifying a page
        // after close has returned. Already-queued data is generation-checked.
        let work = self.server_work.lock().unwrap_or_else(|e| e.into_inner());
        if work.page != page || !self.current() {
            return;
        }
        let _ = self.tx.send(Msg::Server { session: self.scope.unwrap(), page: Some(page), event: ServerMsg::Data { data: Box::new(data.clone()), sync } });
        if repaint || sync {
            (self.notify)();
        }
    }
}

async fn snapshot(admin: &dyn Admin) -> sources::Result<Snapshot> {
    let (overview, tasks, listeners, libraries) = tokio::try_join!(admin.overview(), admin.tasks(), admin.listeners(), admin.libraries_summary())?;
    Ok(Snapshot { overview, tasks, listeners, libraries })
}

async fn receive(events: &mut Option<EventStream>) -> Option<sources::Result<Event>> {
    match events {
        Some(events) => events.next().await,
        None => std::future::pending().await,
    }
}

enum Job {
    Snapshot(u64, sources::Result<Box<Snapshot>>),
    Listeners(sources::Result<sources::admin::Listeners>),
    Write(sources::Result<()>),
}

async fn worker(this: Bridge, page: u64, admin: Arc<dyn Admin>, mut data: Data, mut commands: mpsc::Receiver<Command>) {
    data.last_error = None;
    let mut events = match admin.events().await {
        Ok(events) => Some(events),
        Err(error) => {
            data.last_error = Some(error.into());
            None
        }
    };
    if data.last_error.as_ref().is_some_and(ServerFailure::stops_worker) {
        this.server_data(page, &data, false, true);
        return;
    }
    let mut jobs = tokio::task::JoinSet::new();
    let mut refresh = true;
    let mut refreshing = false;
    let mut revision = 0_u64;
    let mut failures = 0_u32;
    let mut poll = tokio::time::interval(Duration::from_secs(30));
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    poll.tick().await;
    loop {
        if !this.current() {
            return;
        }
        if refresh && !refreshing {
            let admin = admin.clone();
            jobs.spawn(async move { Job::Snapshot(revision, snapshot(&*admin).await.map(Box::new)) });
            refreshing = true;
            refresh = false;
        }
        let previous = data.clone();
        let mut sync = false;
        tokio::select! {
            event = receive(&mut events) => match event {
                Some(Ok(event)) => {
                    refresh |= matches!(&event, Event::LibrariesChanged | Event::BackupApplied | Event::Live(true) | Event::TaskFinished(_));
                    if matches!(&event, Event::UserOffline(_)) {
                        let admin = admin.clone();
                        jobs.spawn(async move { Job::Listeners(admin.listeners().await) });
                    }
                    sync = data.event(event);
                    if !data.visible_eq(&previous) { revision = revision.wrapping_add(1); }
                }
                Some(Err(error)) => { data.live = false; data.last_error = Some(error.into()); }
                None => { data.live = false; events = None; }
            },
            command = commands.recv() => match command {
                Some(Command::Refresh) => { failures = 0; refresh = true; }
                Some(command) => {
                    let admin = admin.clone();
                    jobs.spawn(async move {
                        Job::Write(match command {
                            Command::Scan(library, full) => admin.scan(&library, full).await,
                            Command::Cancel(library) => admin.cancel_scan(&library).await,
                            Command::Refresh => unreachable!(),
                        })
                    });
                }
                None => return,
            },
            result = jobs.join_next(), if !jobs.is_empty() => {
                match result {
                    Some(Ok(Job::Snapshot(at, result))) => {
                        refreshing = false;
                        match result {
                            Ok(snapshot) if at == revision => { failures = 0; sync = data.refresh(*snapshot); }
                            Ok(_) => refresh = true,
                            Err(error) => { failures += 1; data.last_error = Some(error.into()); }
                        }
                    }
                    Some(Ok(Job::Listeners(Ok(listeners)))) => { data.listeners = listeners.listening; data.online_users = listeners.online; }
                    Some(Ok(Job::Write(Ok(())))) => { data.last_error = None; refresh = true; }
                    Some(Ok(Job::Write(Err(error)) | Job::Listeners(Err(error)))) => data.last_error = Some(error.into()),
                    Some(Err(_)) => { refreshing = false; data.last_error = Some(ServerFailure::local("The server request stopped")); }
                    None => {}
                }
            },
            _ = poll.tick() => {
                // At most eight failed fallback polls. Reopening or Refresh
                // starts a new budget; a quiet live page never polls.
                refresh |= !data.live && failures < 8;
            }
        }
        if data != previous || sync {
            this.server_data(page, &data, sync, !data.visible_eq(&previous));
        }
        if data.last_error.as_ref().is_some_and(ServerFailure::stops_worker) {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
