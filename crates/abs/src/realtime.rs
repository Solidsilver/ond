//! The Server page's Engine.IO v4 / socket.io default namespace over a
//! direct WebSocket, including any configured reverse-proxy base path.
//! rust_socketio 0.6 requires reqwest 0.12, so this small transport uses
//! tokio-tungstenite on the existing Tokio runtime instead.
//!
//! `Connection` owns a bounded typed event receiver and worker. Its `commands`
//! sender supports CancelScan, SetLogListener and RemoveLogListener without
//! keeping the worker alive. Commands while disconnected fail immediately;
//! they are never queued for a later connection. Unknown events are ignored.
//!
//! Authentication sends an `auth` frame with the access token, then waits for
//! `init` or `auth_failed`. The exact ABS message `Token expired` uses the HTTP
//! client's single-flight refresh and reauthenticates the same socket. Tokens
//! never enter the URL. Reconnect backoff is capped from 250 ms to 30 s.
//!
//! Dropping the connection aborts its worker, including reconnect sleeps and
//! refresh requests. Raw transport logging is disabled on the worker because
//! tungstenite's trace logs include frame payloads and `auth` carries secrets.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::instrument::WithSubscriber;

use crate::{
    AuthError, Client, Library,
    admin::{OnlineUser, Task, TaskProgress},
};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Connected(Vec<OnlineUser>),
    Disconnected,
    TaskStarted(Task),
    TaskFinished(Task),
    TaskProgress(TaskProgress),
    UserOnline(OnlineUser),
    UserOffline(OnlineUser),
    UserStreamUpdate(OnlineUser),
    LibraryAdded(Library),
    LibraryUpdated(Library),
    LibraryRemoved(Library),
    BackupApplied,
    Log(Log),
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Log {
    pub timestamp: Option<String>,
    pub source: Option<String>,
    pub message: Option<String>,
    pub level_name: Option<String>,
    pub level: Option<u8>,
}

/// No raw frames, peer-supplied reasons or transport errors are retained.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("the live connection was interrupted")]
    Transport,
    #[error("the server sent an invalid live handshake")]
    Protocol,
    #[error("the live connection is not authenticated")]
    Unavailable,
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error("couldn't refresh the live connection's credentials")]
    Refresh,
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Command {
    CancelScan(String),
    SetLogListener(u8),
    RemoveLogListener,
}

/// A command sender doesn't keep the connection's worker alive.
#[derive(Clone)]
pub struct Commands {
    tx: mpsc::Sender<Command>,
    live: Arc<AtomicBool>,
}

impl std::fmt::Debug for Commands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Commands").field("live", &self.live.load(Ordering::Acquire)).finish_non_exhaustive()
    }
}

impl Commands {
    pub fn send(&self, command: Command) -> Result<()> {
        if !self.live.load(Ordering::Acquire) {
            return Err(Error::Unavailable);
        }
        self.tx.try_send(command).map_err(|_| Error::Unavailable)
    }
}

pub struct Connection {
    rx: mpsc::Receiver<Result<Event>>,
    commands: Commands,
    worker: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection").field("commands", &self.commands).finish_non_exhaustive()
    }
}

impl Connection {
    pub fn commands(&self) -> Commands {
        self.commands.clone()
    }

    pub async fn next(&mut self) -> Option<Result<Event>> {
        self.rx.recv().await
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.commands.live.store(false, Ordering::Release);
        self.worker.abort();
    }
}

impl Client {
    /// Starts on the caller's Tokio runtime. No token is ever put in the URL.
    pub fn realtime(&self) -> Connection {
        let (tx, rx) = mpsc::channel(128);
        let (commands, incoming) = mpsc::channel(16);
        let live = Arc::new(AtomicBool::new(false));
        let client = self.clone();
        let state = live.clone();
        let worker = tokio::spawn(async move { run(client, tx, incoming, state).await }.with_subscriber(tracing::subscriber::NoSubscriber::default()));
        Connection { rx, commands: Commands { tx: commands, live }, worker }
    }

    fn socket_url(&self) -> url::Url {
        let mut url = self.url("socket.io/", &[]);
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).expect("HTTP and WebSocket URLs are hierarchical");
        url.query_pairs_mut().append_pair("EIO", "4").append_pair("transport", "websocket");
        url
    }
}

async fn run(client: Client, tx: mpsc::Sender<Result<Event>>, mut commands: mpsc::Receiver<Command>, live: Arc<AtomicBool>) {
    let mut backoff = Duration::from_millis(250);
    loop {
        let outcome = session(&client, &tx, &mut commands, &live).await;
        let was_live = live.swap(false, Ordering::AcqRel);
        // Commands belong to the connection on which they were requested.
        while commands.try_recv().is_ok() {}
        if was_live && tx.send(Ok(Event::Disconnected)).await.is_err() {
            return;
        }
        if let Err(error) = outcome {
            let terminal = matches!(error, Error::Auth(AuthError::SignedOut | AuthError::BadCredentials));
            if tx.send(Err(error)).await.is_err() || terminal {
                return;
            }
        }
        if was_live {
            backoff = Duration::from_millis(250);
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(30));
    }
}

async fn session(client: &Client, tx: &mpsc::Sender<Result<Event>>, commands: &mut mpsc::Receiver<Command>, live: &AtomicBool) -> Result<()> {
    let (mut socket, _) = tokio::time::timeout(crate::CONNECT_TIMEOUT, connect_async(client.socket_url().as_str()))
        .await
        .map_err(|_| Error::Transport)?
        .map_err(|_| Error::Transport)?;
    let mut ready = false;
    let mut authenticated = false;
    let mut refreshed = false;
    let mut ticket = client.inner.auth.ticket().map_err(|_| Error::Auth(AuthError::SignedOut))?;
    let mut heartbeat = Duration::from_secs(45);
    let mut expires = tokio::time::Instant::now() + crate::CONNECT_TIMEOUT;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(expires) => return Err(Error::Transport),
            command = commands.recv(), if authenticated => {
                let Some(command) = command else { return Ok(()) };
                let payload = match command {
                    Command::CancelScan(id) => serde_json::json!(["cancel_scan", id]),
                    Command::SetLogListener(level) => serde_json::json!(["set_log_listener", level]),
                    Command::RemoveLogListener => serde_json::json!(["remove_log_listener"]),
                };
                socket.send(Message::Text(format!("42{payload}").into())).await.map_err(|_| Error::Transport)?;
            }
            message = socket.next() => {
                let message = message.ok_or(Error::Transport)?.map_err(|_| Error::Transport)?;
                let Message::Text(text) = message else {
                    if matches!(message, Message::Close(_)) { return Err(Error::Transport) }
                    continue;
                };
                if let Some(open) = text.strip_prefix('0') {
                    #[derive(Deserialize)]
                    #[serde(rename_all="camelCase")]
                    struct Open { ping_interval: u64, ping_timeout: u64 }
                    let open: Open = serde_json::from_str(open).map_err(|_| Error::Protocol)?;
                    heartbeat = Duration::from_millis(open.ping_interval.saturating_add(open.ping_timeout)).clamp(Duration::from_secs(1), Duration::from_secs(120));
                    socket.send(Message::Text("40".into())).await.map_err(|_| Error::Transport)?;
                } else if text.starts_with("40") && !ready {
                    ready = true;
                    socket.send(Message::Text(auth_packet(ticket.tokens.access()).into())).await.map_err(|_| Error::Transport)?;
                } else if let Some(ping) = text.strip_prefix('2') {
                    expires = tokio::time::Instant::now() + heartbeat;
                    socket.send(Message::Text(format!("3{ping}").into())).await.map_err(|_| Error::Transport)?;
                } else if let Some(data) = text.strip_prefix("42") {
                    let Some((name, value)) = packet(data) else { continue };
                    match name.as_str() {
                        "init" if ready => {
                            #[derive(Deserialize)]
                            #[serde(rename_all="camelCase")]
                            struct Init {
                                #[serde(default, deserialize_with="crate::lenient::list")]
                                users_online: Vec<OnlineUser>
                            }
                            let init: Init = serde_json::from_value(value).map_err(|_| Error::Protocol)?;
                            authenticated = true;
                            refreshed = false;
                            live.store(true, Ordering::Release);
                            expires = tokio::time::Instant::now() + heartbeat;
                            tx.send(Ok(Event::Connected(init.users_online))).await.map_err(|_| Error::Unavailable)?;
                        }
                        "auth_failed" => {
                            authenticated = false;
                            live.store(false, Ordering::Release);
                            if value.get("message").and_then(Value::as_str) != Some("Token expired") || refreshed {
                                return Err(Error::Auth(AuthError::SignedOut));
                            }
                            refreshed = true;
                            client.refreshed(ticket.generation).await.map_err(|e| match e { crate::Error::Auth(e) => Error::Auth(e), _ => Error::Refresh })?;
                            ticket = client.inner.auth.ticket().map_err(|_| Error::Auth(AuthError::SignedOut))?;
                            socket.send(Message::Text(auth_packet(ticket.tokens.access()).into())).await.map_err(|_| Error::Transport)?;
                            expires = tokio::time::Instant::now() + crate::CONNECT_TIMEOUT;
                        }
                        _ if authenticated => {
                            if let Some(event) = event(&name, value) {
                                tx.send(Ok(event)).await.map_err(|_| Error::Unavailable)?;
                            }
                        }
                        _ => {}
                    }
                } else if text == "1" || text.starts_with("41") || text.starts_with("44") {
                    return Err(Error::Transport);
                }
            }
        }
    }
}

fn auth_packet(access: &str) -> String {
    format!("42{}", serde_json::json!(["auth", access]))
}

fn packet(data: &str) -> Option<(String, Value)> {
    let mut values = serde_json::from_str::<Vec<Value>>(data).ok()?.into_iter();
    let name = values.next()?.as_str()?.to_owned();
    Some((name, values.next().unwrap_or(Value::Null)))
}

fn event(name: &str, value: Value) -> Option<Event> {
    // Decode failures and unknown events carry no data into logs or errors.
    Some(match name {
        "task_started" => Event::TaskStarted(serde_json::from_value(value).ok()?),
        "task_finished" => Event::TaskFinished(serde_json::from_value(value).ok()?),
        "task_progress" => Event::TaskProgress(serde_json::from_value(value).ok()?),
        "user_online" => Event::UserOnline(serde_json::from_value(value).ok()?),
        "user_offline" => Event::UserOffline(serde_json::from_value(value).ok()?),
        "user_stream_update" => Event::UserStreamUpdate(serde_json::from_value(value).ok()?),
        "library_added" => Event::LibraryAdded(serde_json::from_value(value).ok()?),
        "library_updated" => Event::LibraryUpdated(serde_json::from_value(value).ok()?),
        "library_removed" => Event::LibraryRemoved(serde_json::from_value(value).ok()?),
        "backup_applied" => Event::BackupApplied,
        "log" => Event::Log(serde_json::from_value(value).ok()?),
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
