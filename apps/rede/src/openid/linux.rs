//! The desktop entry runs `rede %u` for a `rede://` link, which on Linux
//! starts a second process. That process hands the link to the Rede already
//! running and exits before it opens a window, the keyring or a database. With
//! no Rede running it carries on as the cold start, and the link waits in the
//! inbox until the app attaches (and, past that, until keyring recovery).
//!
//! Instances meet in one folder: `$XDG_RUNTIME_DIR/app/$FLATPAK_ID` inside a
//! Flatpak, which every instance of the app shares (the sandbox's own runtime
//! folder is private to each instance), and a folder of Rede's own under
//! `$XDG_RUNTIME_DIR` otherwise. Whoever holds `instance.lock` there is the
//! primary and owns `openid.sock`; the lock dies with its process, so a
//! socket left by a crash is replaced rather than trusted. The folder must
//! be the user's own and closed to others, since what arrives on the socket
//! is treated as a sign-in redirect (it's still checked against the pending
//! attempt's state before anything is done with it).
//!
//! The launch's activation token goes ahead of the link on a connection of its
//! own (see `shell::launch`), so the desktop's launch feedback ends and the
//! running Rede comes forward. A Rede too old to know tokens refuses that one
//! and still takes the link.
//!
//! Links are secrets: neither side logs one.

// Built on macOS too for its tests, where only the tests use it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::fs::{DirBuilder, File};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

type Receive = Arc<dyn Fn(String) + Send + Sync>;

/// Rede's only registered scheme on Linux. `audiobookshelf://` belongs to
/// other apps there, so a link in it is never ours to take.
const SCHEME: &str = "rede:";
/// Longer than any real callback (a provider's code and Rede's state); a
/// longer line is dropped unread.
const MAX: usize = 16 * 1024;
/// How long a launch waits on a primary that holds the lock but hasn't
/// bound its socket yet, or is slow to answer.
const PATIENCE: Duration = Duration::from_secs(3);
/// How long the primary waits on one connection, so a client that connects
/// and says nothing can't hold the rest up.
const READ: Duration = Duration::from_secs(2);
const ACK: &[u8] = b"1";
/// What marks a message as a token rather than a link.
const TOKEN: &str = "activate:";

/// What `main` does next.
pub enum Start {
    /// The running Rede has the link: exit without opening anything.
    Forwarded,
    /// A link for a running Rede that couldn't be handed over: exit, since a
    /// second copy would fight the first over its databases.
    Lost,
    /// Carry on starting up.
    Run,
}

/// Called from `main` before the window and the app: claims the instance
/// folder or hands this launch's link, and its activation `token`, to the
/// Rede that holds it.
pub fn start(token: Option<&str>) -> Start {
    let link = link(std::env::args_os().skip(1));
    let Some(dir) = folder() else {
        tracing::warn!("no private runtime folder; browser sign-in links can't reach a running Rede");
        return inbox_only(link);
    };
    match claim(&dir, inbox().clone()) {
        Ok(Claim::Primary(primary)) => {
            if let Some(link) = link {
                inbox().deliver(link);
            }
            // The primary lives as long as the process; its thread with it.
            static HELD: OnceLock<Primary> = OnceLock::new();
            let _ = HELD.set(primary);
            Start::Run
        }
        Ok(Claim::Secondary) => match link {
            Some(link) => match forward_launch(&dir, token, &link) {
                Ok(()) => Start::Forwarded,
                Err(e) => {
                    tracing::warn!("couldn't hand a sign-in link to the running Rede: {}", e.kind());
                    Start::Lost
                }
            },
            None => Start::Run,
        },
        Err(e) => {
            tracing::warn!("couldn't set up sign-in link delivery: {}", e.kind());
            inbox_only(link)
        }
    }
}

/// Without a folder to meet in, a launch can still take its own link.
fn inbox_only(link: Option<String>) -> Start {
    if let Some(link) = link {
        inbox().deliver(link);
    }
    Start::Run
}

/// Connects the inbox to the app, including a link that launched us.
pub fn attach(receive: Receive) {
    inbox().attach(receive);
}

fn inbox() -> &'static Arc<Inbox> {
    static INBOX: OnceLock<Arc<Inbox>> = OnceLock::new();
    INBOX.get_or_init(Default::default)
}

/// The link among the launch arguments, if one is Rede's. The desktop entry
/// passes it alone; anything else is ignored.
fn link(args: impl Iterator<Item = std::ffi::OsString>) -> Option<String> {
    args.filter_map(|a| a.into_string().ok()).find(|a| ours(a))
}

fn ours(link: &str) -> bool {
    link.len() <= MAX && link.get(..SCHEME.len()).is_some_and(|s| s.eq_ignore_ascii_case(SCHEME)) && !link.contains(['\n', '\r', '\0'])
}

/// Buffers a link until the app attaches. Only one sign-in is ever pending,
/// so only the latest early link is kept.
#[derive(Default)]
struct Inbox(Mutex<(Option<Receive>, Option<String>)>);

impl Inbox {
    fn deliver(&self, link: String) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match slot.0.clone() {
            Some(receive) => {
                drop(slot);
                receive(link);
            }
            None => slot.1 = Some(link),
        }
    }

    fn attach(&self, receive: Receive) {
        let early = {
            let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
            slot.0 = Some(receive.clone());
            slot.1.take()
        };
        if let Some(link) = early {
            receive(link);
        }
    }
}

/// Where instances meet; created closed to everyone else if it's missing.
fn folder() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
    let flatpak = std::env::var("FLATPAK_ID").ok().filter(|id| !id.is_empty() && !id.contains('/'));
    let dir = match (runtime, flatpak) {
        (Some(runtime), Some(id)) => runtime.join("app").join(id),
        (Some(runtime), None) => runtime.join("dev.solidsilver.rede"),
        // No runtime folder (a bare session): the app's data folder, which a
        // Flatpak also shares between its instances.
        (None, _) => directories::ProjectDirs::from("dev", "solidsilver", "rede")?.data_local_dir().to_owned(),
    };
    private(&dir).ok().map(|()| dir)
}

/// Makes `dir` if needed and checks that it's ours and that no one else can
/// write in it (or, for one we make, so much as look).
fn private(dir: &Path) -> std::io::Result<()> {
    match DirBuilder::new().recursive(false).mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) if e.kind() == ErrorKind::NotFound => DirBuilder::new().recursive(true).mode(0o700).create(dir)?,
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(dir)?;
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o022 != 0 {
        return Err(std::io::Error::new(ErrorKind::PermissionDenied, "the instance folder isn't private"));
    }
    Ok(())
}

enum Claim {
    /// This process holds the lock and listens; the guard keeps both.
    Primary(Primary),
    /// Another process holds the lock.
    Secondary,
}

/// The lock and the socket, held for the life of the process.
struct Primary {
    _lock: File,
    path: PathBuf,
}

impl Drop for Primary {
    fn drop(&mut self) {
        // Only reached in tests: a running app forgets its primary.
        let _ = std::fs::remove_file(&self.path);
    }
}

fn claim(dir: &Path, inbox: Arc<Inbox>) -> std::io::Result<Claim> {
    let lock = File::options().create(true).truncate(false).write(true).open(dir.join("instance.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(Claim::Secondary),
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
    }
    // With the lock held, any socket here is a dead primary's.
    let path = dir.join("openid.sock");
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    std::thread::Builder::new().name("openid-links".into()).spawn(move || listen(listener, &inbox))?;
    Ok(Claim::Primary(Primary { _lock: lock, path }))
}

fn listen(listener: UnixListener, inbox: &Inbox) {
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        match receive(&mut stream) {
            Some(Arrived::Link(link)) => {
                let _ = stream.write_all(ACK);
                inbox.deliver(link);
            }
            // The link behind it wakes the window, which then gives it back.
            Some(Arrived::Token(token)) => {
                shell::launch::note(token);
                let _ = stream.write_all(ACK);
            }
            None => {}
        }
    }
}

#[derive(Debug, PartialEq)]
enum Arrived {
    Link(String),
    Token(String),
}

/// One message per connection, ended by the client shutting its side.
fn receive(stream: &mut UnixStream) -> Option<Arrived> {
    stream.set_read_timeout(Some(READ)).ok()?;
    stream.set_write_timeout(Some(READ)).ok()?;
    let mut bytes = Vec::new();
    stream.take(MAX as u64 + 1).read_to_end(&mut bytes).ok()?;
    read(String::from_utf8(bytes).ok()?)
}

fn read(message: String) -> Option<Arrived> {
    if let Some(token) = message.strip_prefix(TOKEN) {
        return shell::launch::valid(token).then(|| Arrived::Token(token.to_owned()));
    }
    ours(&message).then_some(Arrived::Link(message))
}

/// The token is a courtesy: whatever becomes of it, the link still goes.
fn forward_launch(dir: &Path, token: Option<&str>, link: &str) -> std::io::Result<()> {
    if let Some(token) = token {
        let _ = forward(dir, &format!("{TOKEN}{token}"));
    }
    forward(dir, link)
}

/// Hands `link` to the primary and waits for it to say it has it. A primary
/// that has just taken the lock may not be listening yet, so connecting is
/// retried for a moment; once connected, the link is sent once, so it can't
/// arrive twice.
fn forward(dir: &Path, link: &str) -> std::io::Result<()> {
    let path = dir.join("openid.sock");
    let deadline = Instant::now() + PATIENCE;
    let stream = loop {
        match UnixStream::connect(&path) {
            Ok(stream) => break stream,
            Err(e) if Instant::now() >= deadline || !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    send(stream, link)
}

/// The primary takes connections one at a time, each for at most `READ`, so
/// the wait for its answer is longer than that.
fn send(mut stream: UnixStream, link: &str) -> std::io::Result<()> {
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.write_all(link.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut ack = [0u8; 1];
    stream.read_exact(&mut ack)?;
    if ack != ACK {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn collector() -> (Arc<Inbox>, mpsc::Receiver<String>) {
        let inbox = Arc::new(Inbox::default());
        let (tx, rx) = mpsc::channel();
        inbox.attach(Arc::new(move |link| {
            let _ = tx.send(link);
        }));
        (inbox, rx)
    }

    fn folder_in(dir: &tempfile::TempDir) -> PathBuf {
        let path = dir.path().join("instance");
        private(&path).unwrap();
        path
    }

    #[test]
    fn a_second_launch_hands_its_link_to_the_running_rede() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = folder_in(&tmp);
        let (inbox, rx) = collector();
        let Claim::Primary(_primary) = claim(&dir, inbox).unwrap() else { panic!("the first launch is the primary") };
        assert!(matches!(claim(&dir, Arc::default()).unwrap(), Claim::Secondary));
        forward(&dir, "rede://oauth?state=s&code=one").unwrap();
        forward(&dir, "rede://oauth?state=s&code=two").unwrap();
        assert_eq!(rx.recv_timeout(testkit::WAIT).unwrap(), "rede://oauth?state=s&code=one");
        assert_eq!(rx.recv_timeout(testkit::WAIT).unwrap(), "rede://oauth?state=s&code=two");
    }

    #[test]
    fn a_link_that_arrives_before_the_app_attaches_waits_for_it() {
        let inbox = Inbox::default();
        inbox.deliver("rede://oauth?code=old".into());
        inbox.deliver("rede://oauth?code=cold".into());
        let (tx, rx) = mpsc::channel();
        inbox.attach(Arc::new(move |link| {
            let _ = tx.send(link);
        }));
        inbox.deliver("rede://oauth?code=running".into());
        assert_eq!(rx.try_recv().unwrap(), "rede://oauth?code=cold");
        assert_eq!(rx.try_recv().unwrap(), "rede://oauth?code=running");
        assert!(rx.try_recv().is_err(), "only the latest early link is kept");
    }

    #[test]
    fn a_crashed_primarys_socket_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = folder_in(&tmp);
        // A socket file with nothing behind it, and no one holding the lock.
        drop(UnixListener::bind(dir.join("openid.sock")).unwrap());
        assert!(UnixStream::connect(dir.join("openid.sock")).is_err());
        let (inbox, rx) = collector();
        let Claim::Primary(_primary) = claim(&dir, inbox).unwrap() else { panic!("the stale socket's lock is free") };
        forward(&dir, "rede://oauth?code=fresh").unwrap();
        assert_eq!(rx.recv_timeout(testkit::WAIT).unwrap(), "rede://oauth?code=fresh");
        let mode = std::fs::metadata(dir.join("openid.sock")).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn the_lock_passes_on_when_the_primary_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = folder_in(&tmp);
        let Claim::Primary(first) = claim(&dir, Arc::default()).unwrap() else { panic!() };
        drop(first);
        assert!(matches!(claim(&dir, Arc::default()).unwrap(), Claim::Primary(_)));
    }

    #[test]
    fn what_isnt_a_rede_link_is_dropped_and_the_next_still_arrives() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = folder_in(&tmp);
        let (inbox, rx) = collector();
        let Claim::Primary(_primary) = claim(&dir, inbox).unwrap() else { panic!() };
        let path = dir.join("openid.sock");
        let send = |link: &str| send(UnixStream::connect(&path).unwrap(), link);
        assert!(send("audiobookshelf://oauth?state=s&code=c").is_err(), "no answer for another app's scheme");
        assert!(send("https://example.org/").is_err());
        assert!(send(&format!("rede://oauth?code={}", "x".repeat(MAX))).is_err(), "an oversized link is refused");
        // A client that connects and says nothing only holds the line briefly.
        let idle = UnixStream::connect(&path).unwrap();
        forward(&dir, "rede://oauth?code=real").unwrap();
        drop(idle);
        assert_eq!(rx.recv_timeout(testkit::WAIT).unwrap(), "rede://oauth?code=real");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_launchs_token_is_told_apart_from_its_link() {
        assert_eq!(read("activate:abc-1_TIME2".into()), Some(Arrived::Token("abc-1_TIME2".into())));
        assert_eq!(read("rede://oauth?code=c".into()), Some(Arrived::Link("rede://oauth?code=c".into())));
        assert_eq!(read("activate:".into()), None);
        assert_eq!(read("activate:a\nb".into()), None);
    }

    #[test]
    fn a_link_arrives_whether_or_not_its_token_is_taken() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = folder_in(&tmp);
        let (inbox, rx) = collector();
        let Claim::Primary(_primary) = claim(&dir, inbox).unwrap() else { panic!() };
        forward_launch(&dir, Some("abc-1_TIME2"), "rede://oauth?code=one").unwrap();
        forward_launch(&dir, Some("refused\n"), "rede://oauth?code=two").unwrap();
        assert_eq!(rx.recv_timeout(testkit::WAIT).unwrap(), "rede://oauth?code=one");
        assert_eq!(rx.recv_timeout(testkit::WAIT).unwrap(), "rede://oauth?code=two");
        assert!(rx.try_recv().is_err(), "a token isn't a link");
    }

    #[test]
    fn a_launch_without_a_primary_listening_gives_up_in_time() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = folder_in(&tmp);
        let started = Instant::now();
        assert!(forward(&dir, "rede://oauth?code=x").is_err());
        assert!(started.elapsed() >= PATIENCE);
    }

    #[test]
    fn only_rede_links_are_taken_from_the_launch_arguments() {
        let args = |a: &[&str]| link(a.iter().map(std::ffi::OsString::from));
        assert_eq!(args(&["rede://oauth?state=s&code=c"]).as_deref(), Some("rede://oauth?state=s&code=c"));
        assert_eq!(args(&["--verbose", "REDE://oauth?code=c"]).as_deref(), Some("REDE://oauth?code=c"));
        assert_eq!(args(&["audiobookshelf://oauth?code=c"]), None);
        assert_eq!(args(&["/home/me/book.m4b"]), None);
        assert_eq!(args(&["rede://oauth?code=c\nrede://other"]), None);
        assert_eq!(args(&[]), None);
    }

    #[test]
    fn the_instance_folder_is_made_private_and_an_open_one_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("deep/instance");
        private(&dir).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(private(&dir).is_err());
    }
}
