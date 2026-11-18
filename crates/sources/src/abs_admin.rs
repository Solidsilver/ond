//! Audiobookshelf's Overview mapping. The HTTP rights check is independent
//! of a live connection; a 403 stays typed so the app can recheck Source::admin.

use crate::{Error, LibraryId, Position, Result, Stamp, admin::*};
use async_trait::async_trait;
use std::sync::Mutex;

pub(crate) struct AbsAdmin {
    client: abs::Client,
    commands: Mutex<Option<abs::realtime::Commands>>,
}

impl AbsAdmin {
    pub(crate) fn new(client: abs::Client) -> Self {
        Self { client, commands: Mutex::new(None) }
    }
}

#[async_trait]
impl Admin for AbsAdmin {
    fn can(&self) -> AdminCaps {
        AdminCaps { overview: true, tasks: true, listeners: true, libraries: true, scan: true, cancel_scan: true, live: true }
    }

    async fn overview(&self) -> Result<Overview> {
        let auth = self.client.authorize().await?;
        if !self.client.role().is_some_and(|r| r.can_admin()) {
            return Err(Error::Server { status: 403, message: Some("This account can no longer manage the server".into()) });
        }
        let stats = self.client.server_stats().await?;
        let settings = auth.server_settings.unwrap_or_default();
        let address = self.client.server_address();
        Ok(Overview {
            server: ServerInfo { name: address.clone(), address, version: settings.version },
            books: stats.books.map(counts),
            podcasts: stats.podcasts.map(counts),
            total: stats.total.map(counts),
            watcher_enabled: settings.scanner_disable_watcher.map(|disabled| !disabled),
            automatic_backups: settings.backup_schedule.map(|s| !s.is_empty() && s != "false"),
        })
    }

    async fn tasks(&self) -> Result<Vec<Task>> {
        Ok(self.client.tasks().await?.into_iter().map(task).collect())
    }

    async fn listeners(&self) -> Result<Listeners> {
        let listening = self.client.open_sessions().await?.into_iter().map(listener).collect();
        let online = self.client.online_users().await?.into_iter().map(online_user).collect();
        Ok(Listeners { listening, online })
    }

    async fn libraries_summary(&self) -> Result<Vec<LibrarySummary>> {
        let mut libraries = Vec::new();
        for summary in self.client.admin_libraries().await? {
            let issues = self.client.library_issue_count(&summary.library.id).await?;
            let Some(library) = crate::abs_source::library(summary.library) else { continue };
            let stats = summary.stats.unwrap_or_default();
            libraries.push(LibrarySummary {
                library,
                items: stats.total_items,
                issues,
                bytes: stats.total_size,
                duration: stats.total_duration.map(Position::from_secs),
            });
        }
        Ok(libraries)
    }

    async fn scan(&self, library: &LibraryId, full: bool) -> Result<()> {
        Ok(self.client.scan_library(library, full).await?)
    }

    async fn cancel_scan(&self, library: &LibraryId) -> Result<()> {
        self.commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .ok_or_else(|| Error::Network("The live connection is down".into()))?
            .send(abs::realtime::Command::CancelScan(library.clone()))
            .map_err(realtime_error)
    }

    async fn events(&self) -> Result<EventStream> {
        let connection = self.client.realtime();
        *self.commands.lock().unwrap_or_else(|e| e.into_inner()) = Some(connection.commands());
        Ok(Box::new(AbsEvents { connection, pending: None }))
    }
}

struct AbsEvents {
    connection: abs::realtime::Connection,
    pending: Option<Event>,
}

#[async_trait]
impl Events for AbsEvents {
    async fn next(&mut self) -> Option<Result<Event>> {
        if let Some(event) = self.pending.take() {
            return Some(Ok(event));
        }
        loop {
            let event = match self.connection.next().await? {
                Ok(e) => e,
                Err(e) => return Some(Err(realtime_error(e))),
            };
            use abs::realtime::Event as Wire;
            return Some(Ok(match event {
                Wire::Connected(users) => {
                    self.pending = Some(Event::Online(users.into_iter().map(online_user).collect()));
                    Event::Live(true)
                }
                Wire::Disconnected => Event::Live(false),
                Wire::TaskStarted(t) => Event::TaskStarted(task(t)),
                Wire::TaskFinished(t) => Event::TaskFinished(task(t)),
                Wire::TaskProgress(p) => {
                    Event::TaskProgress { item: p.library_item_id, fraction: p.progress.filter(|n| n.is_finite()).map(|n| (n / 100.0).clamp(0.0, 1.0)) }
                }
                Wire::UserOnline(u) => Event::UserOnline(online_user(u)),
                Wire::UserOffline(u) => Event::UserOffline(online_user(u)),
                Wire::UserStreamUpdate(u) => Event::UserStreamUpdate(online_user(u)),
                Wire::LibraryAdded(_) | Wire::LibraryUpdated(_) | Wire::LibraryRemoved(_) => Event::LibrariesChanged,
                Wire::BackupApplied => Event::BackupApplied,
                Wire::Log(_) => continue,
            }));
        }
    }
}

fn realtime_error(error: abs::realtime::Error) -> Error {
    match error {
        abs::realtime::Error::Auth(abs::AuthError::RateLimited { retry_after }) => Error::Busy { retry_after },
        abs::realtime::Error::Auth(_) => Error::SignedOut,
        abs::realtime::Error::Protocol => Error::Decode("The server sent an invalid live handshake".into()),
        _ => Error::Network(error.to_string()),
    }
}

fn counts(c: abs::admin::SizeStats) -> Counts {
    Counts { items: c.num_items, bytes: c.total_size, audio_files: c.num_audio_files }
}

fn task(t: abs::admin::Task) -> Task {
    let data = t.data.unwrap_or_default();
    Task {
        id: t.id,
        kind: match t.action.as_deref() {
            Some("library-scan") => TaskKind::LibraryScan,
            Some("encode-m4b") => TaskKind::Encode,
            Some("embed-metadata") => TaskKind::EmbedMetadata,
            other => TaskKind::Other(other.unwrap_or_default().into()),
        },
        library: data.library_id,
        library_name: data.library_name,
        item: data.library_item_id,
        title: t.title,
        description: t.description,
        started: t.started_at.map(Stamp::from_millis),
        finished: t.finished_at.map(Stamp::from_millis),
        is_finished: t.is_finished.unwrap_or(false),
        failed: t.is_failed.unwrap_or(false),
        error: t.error,
        progress: None,
    }
}

fn listener(s: abs::admin::OpenSession) -> Listener {
    let device = s.device_info.unwrap_or_default();
    Listener {
        id: s.id,
        user_id: s.user_id.or_else(|| s.user.as_ref().map(|u| u.id.clone())),
        username: s.user.and_then(|u| u.username),
        library: s.library_id,
        cover: s.cover_path.and(s.library_item_id.clone()),
        item: s.library_item_id,
        title: s.display_title,
        author: s.display_author,
        device: device.device_description.or(device.device_name).or(device.model),
        client: device.client_name,
        position: s.current_time.map(Position::from_secs),
        duration: s.duration.map(Position::from_secs),
        started: s.started_at.map(Stamp::from_millis),
        updated: s.updated_at.map(Stamp::from_millis),
    }
}

fn online_user(u: abs::admin::OnlineUser) -> OnlineUser {
    let name = u.username;
    let id = u.id;
    let listener = u.session.map(|s| {
        let mut s = listener(s);
        s.user_id = Some(id.clone());
        s.username = name.clone();
        s
    });
    OnlineUser { id, name, last_seen: u.last_seen.map(Stamp::from_millis), connections: u.connections, listener }
}

#[cfg(test)]
mod tests;
