//! Server administration in the app's units, independent of a server API.
//!
//! Only Overview is supported here. `Admin` offers overview, tasks, listeners,
//! library summaries, scan, cancel and events, each with a NotSupported
//! default. Capabilities describe actions the source actually implements;
//! no ABS type or account role belongs in the trait's surface. Timestamps are
//! `Stamp`, positions and durations are `Position`, and ids are source-local.
//!
//! `Source::admin` defaults to None and gates the place itself;
//! `Source::refresh_admin` rechecks rights after resume or refusal. ABS grants
//! a handle only to root/admin. Its cached role lives in memory: a cold start
//! offline has no handle until authorization succeeds after reconnecting.
//! `Capabilities::live_updates` stays false: book changes use normal sync.
//!
//! An event stream owns the live connection: drop it when the Server page
//! closes. Writes are online-only and never replayed. Task progress is a 0–1
//! fraction, absent for library scans. Log controls and events remain in the
//! ABS transport for the later Logs stage. Overview exposes watcher and
//! automatic-backup enablement; backup age needs the later backup-list route.

use crate::{Library, LibraryId, Position, Result, Stamp};
use async_trait::async_trait;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AdminCaps {
    pub overview: bool,
    pub tasks: bool,
    pub listeners: bool,
    pub libraries: bool,
    pub scan: bool,
    pub cancel_scan: bool,
    pub live: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Overview {
    pub server: ServerInfo,
    pub books: Option<Counts>,
    pub podcasts: Option<Counts>,
    pub total: Option<Counts>,
    pub watcher_enabled: Option<bool>,
    pub automatic_backups: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerInfo {
    pub name: String,
    pub address: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    pub items: Option<u64>,
    pub bytes: Option<u64>,
    pub audio_files: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskKind {
    LibraryScan,
    Encode,
    EmbedMetadata,
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: String,
    pub kind: TaskKind,
    pub library: Option<LibraryId>,
    pub library_name: Option<String>,
    pub item: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub started: Option<Stamp>,
    pub finished: Option<Stamp>,
    pub is_finished: bool,
    pub failed: bool,
    pub error: Option<String>,
    /// Fraction from 0 to 1; absent for a library scan.
    pub progress: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Listener {
    pub id: String,
    pub user_id: Option<String>,
    pub username: Option<String>,
    pub library: Option<LibraryId>,
    pub item: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    /// Item id to pass to Source::cover, rather than a server file path.
    pub cover: Option<String>,
    pub device: Option<String>,
    pub client: Option<String>,
    pub position: Option<Position>,
    pub duration: Option<Position>,
    pub started: Option<Stamp>,
    pub updated: Option<Stamp>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OnlineUser {
    pub id: String,
    pub name: Option<String>,
    pub last_seen: Option<Stamp>,
    /// One user can have several connections. An offline event for one
    /// connection must be reconciled against an authoritative online list.
    pub connections: Option<u32>,
    pub listener: Option<Listener>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Listeners {
    pub listening: Vec<Listener>,
    pub online: Vec<OnlineUser>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibrarySummary {
    pub library: Library,
    pub items: Option<u64>,
    pub issues: Option<u64>,
    pub bytes: Option<u64>,
    pub duration: Option<Position>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Live(bool),
    Online(Vec<OnlineUser>),
    TaskStarted(Task),
    TaskFinished(Task),
    TaskProgress { item: String, fraction: Option<f64> },
    UserOnline(OnlineUser),
    UserOffline(OnlineUser),
    UserStreamUpdate(OnlineUser),
    LibrariesChanged,
    BackupApplied,
}

/// Kept abstract so implementations can own their transport and cancellation.
#[async_trait]
pub trait Events: Send {
    async fn next(&mut self) -> Option<Result<Event>>;
}

pub type EventStream = Box<dyn Events>;

#[async_trait]
pub trait Admin: Send + Sync {
    fn can(&self) -> AdminCaps {
        AdminCaps::default()
    }
    async fn overview(&self) -> Result<Overview> {
        unsupported()
    }
    async fn tasks(&self) -> Result<Vec<Task>> {
        unsupported()
    }
    async fn listeners(&self) -> Result<Listeners> {
        unsupported()
    }
    async fn libraries_summary(&self) -> Result<Vec<LibrarySummary>> {
        unsupported()
    }
    async fn scan(&self, _library: &LibraryId, _full: bool) -> Result<()> {
        unsupported()
    }
    async fn cancel_scan(&self, _library: &LibraryId) -> Result<()> {
        unsupported()
    }
    async fn events(&self) -> Result<EventStream> {
        unsupported()
    }
}

fn unsupported<T>() -> Result<T> {
    Err(crate::Error::NotSupported("This source cannot manage the server".into()))
}
