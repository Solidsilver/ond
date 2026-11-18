//! User preferences held in memory as the one source of truth, saved to the
//! settings file in the background. A change is visible at once; the file is
//! written shortly after the last change in a burst (a dragged slider is one
//! write, not one per frame), and on the way out.

use crate::managed::Managed;
use crate::settings::Settings;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// How long the file waits after a change for more changes to arrive.
const DEBOUNCE: Duration = Duration::from_millis(400);

/// What reading the settings file found at start-up.
#[derive(Debug, Clone, PartialEq)]
pub enum Loaded {
    /// No file yet (first launch).
    Missing,
    Read,
    /// The file couldn't be parsed; it was moved to `aside` and defaults used.
    Unreadable {
        aside: PathBuf,
    },
}

/// A cheap handle; clones share the same preferences.
#[derive(Clone)]
pub struct Prefs {
    handle: Arc<Handle>,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    path: PathBuf,
    overlay: Overlay,
    /// Why the last write failed, until the app has said so (once a run).
    write_error: Mutex<Option<String>>,
    /// A failure has been handed to the app; later ones are only logged.
    write_error_told: AtomicBool,
    /// How long the writer waits for a burst of changes to end.
    debounce: Duration,
}

/// The managed settings (see [`crate::managed`]) and what they lie over.
struct Overlay {
    managed: Managed,
    /// The user's own settings as read, for the values saved under managed ones.
    users: serde_json::Value,
    /// The user's own downloads folder (`None`: the default) when a managed
    /// one replaced it at start-up.
    offline_was: Option<Option<PathBuf>>,
}

struct State {
    settings: Settings,
    /// Bumped by every change.
    revision: u64,
    /// The revision last written to the file.
    written: u64,
    /// The last handle went away: write what's left and stop.
    closing: bool,
}

/// Owns the writer thread; dropping the last [`Prefs`] flushes and joins it.
struct Handle {
    shared: Arc<Shared>,
    writer: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Prefs {
    /// Reads the settings file at `path`, with the managed settings beside it
    /// (see [`crate::managed`]) over it. A value this build doesn't know costs
    /// only that setting (see [`Settings::from_json`]). A file that isn't JSON
    /// at all is moved aside, never silently overwritten, and the defaults
    /// used instead.
    pub fn open(path: impl Into<PathBuf>) -> (Self, Loaded) {
        Self::open_debounced(path, DEBOUNCE)
    }

    /// [`open`](Self::open) with the wait for a burst of changes to end set by
    /// the caller, so a test needn't race the real one against the clock.
    fn open_debounced(path: impl Into<PathBuf>, debounce: Duration) -> (Self, Loaded) {
        let path = path.into();
        let (settings, loaded, migrated_legacy) = match std::fs::read(&path) {
            Err(_) => (Settings::default(), Loaded::Missing, false),
            Ok(bytes) => match Settings::from_json(&bytes) {
                Ok(mut s) => {
                    s.migrate();
                    let legacy = serde_json::from_slice::<serde_json::Value>(&bytes).ok().and_then(|v| v.as_object().cloned()).is_some_and(|map| {
                        (!map.contains_key("sources") && ["server", "username", "account", "source_name", "source_color"].iter().any(|k| map.contains_key(*k)))
                            || has_unkeyed_folders(&map)
                    });
                    (s, Loaded::Read, legacy)
                }
                Err(e) => {
                    let aside = set_aside(&path);
                    tracing::warn!("settings file unreadable ({e}); moved to {} and starting from defaults", aside.display());
                    (Settings::default(), Loaded::Unreadable { aside }, false)
                }
            },
        };
        let previous_account = settings.account_id();
        let mut managed = Managed::read(&path);
        let mut users = serde_json::to_value(&settings).unwrap_or_default();
        managed.check(&users);
        let adopted = managed.adopt(&mut users);
        let mut settings: Settings = serde_json::from_value(users.clone()).unwrap_or(settings);
        // Another server or user: sign in to it, with the form filled in.
        if adopted.iter().any(|(key, _)| key == "server" || key == "username") {
            settings.signed_out = true;
        }
        managed.apply(&mut settings);
        if settings.account_id() != previous_account
            && let Some(entry) = settings.subsonic_mut()
        {
            entry.id = accounts::AccountId::new();
            entry.server_identity = None;
        }
        // Managed lists replace configuration wholesale; their learned metadata
        // lives beside the user's own list so taking the overlay away restores it.
        // Match the login rather than its id, which startup may have just minted.
        if managed.has("sources") {
            let saved = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
            if let Some(entries) = saved.as_ref().and_then(|v| v.get("managed_sources")).and_then(serde_json::Value::as_array) {
                for entry in &mut settings.sources {
                    entry.server_identity = entries
                        .iter()
                        .filter_map(|v| serde_json::from_value::<crate::settings::SourceEntry>(v.clone()).ok())
                        .find(|old| old.kind == entry.kind && old.server == entry.server && old.username == entry.username)
                        .and_then(|old| old.server_identity);
                }
            }
        }
        let offline_was = adopted.iter().find(|(key, _)| key == "offline_dir").map(|(_, old)| serde_json::from_value(old.clone()).ok().flatten());
        let prefs = Self::with(settings, path, Overlay { managed, users, offline_was }, debounce);
        if !adopted.is_empty() || migrated_legacy {
            // Saved with what was adopted or migrated from the legacy shape.
            prefs.lock().revision += 1;
            prefs.handle.shared.wake.notify_all();
        }
        (prefs, loaded)
    }

    fn with(settings: Settings, path: PathBuf, overlay: Overlay, debounce: Duration) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State { settings, revision: 0, written: 0, closing: false }),
            wake: Condvar::new(),
            path,
            overlay,
            write_error: Mutex::new(None),
            write_error_told: AtomicBool::new(false),
            debounce,
        });
        let writer_shared = shared.clone();
        let writer = std::thread::Builder::new().name("settings-writer".into()).spawn(move || writer_loop(&writer_shared)).ok();
        Self { handle: Arc::new(Handle { shared, writer: Mutex::new(writer) }) }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.handle.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reads one or more preferences.
    pub fn get<R>(&self, read: impl FnOnce(&Settings) -> R) -> R {
        read(&self.lock().settings)
    }

    /// A copy of everything.
    pub fn snapshot(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// Changes preferences now and saves them shortly. Changes from any thread
    /// apply one at a time, so none is lost. An edit that changes nothing
    /// (asked for every frame, say) doesn't cause a save.
    pub fn edit(&self, change: impl FnOnce(&mut Settings)) {
        let mut state = self.lock();
        let before = state.settings.clone();
        change(&mut state.settings);
        // Whatever asked, managed settings stay as they're set.
        self.handle.shared.overlay.managed.apply(&mut state.settings);
        if state.settings == before {
            return;
        }
        state.revision += 1;
        drop(state);
        self.handle.shared.wake.notify_all();
    }

    /// Records a successful login, keeping every other preference as it is.
    pub fn set_login(&self, server: &str, username: &str, account: accounts::AccountId) {
        self.edit(|s| {
            let entry = crate::settings::SourceEntry::subsonic(account, server, username);
            match s.sources.iter_mut().find(|e| e.id == account) {
                Some(slot) => {
                    slot.id = account;
                    slot.server = entry.server;
                    slot.username = entry.username;
                    slot.signed_out = false;
                }
                None => s.sources.insert(0, entry),
            }
            s.make_primary(account);
            s.signed_out = false;
        });
    }

    /// Whether an account was ever saved (else the login form starts empty).
    pub fn has_login(&self) -> bool {
        self.get(|s| !s.sources.is_empty())
    }

    /// Whether a setting (dotted, like `playback.kbps`) is managed, so its
    /// control is locked.
    pub fn managed(&self, path: &str) -> bool {
        self.handle.shared.overlay.managed.has(path)
    }

    /// The user's own downloads folder (`None`: the default) when a managed
    /// one replaced it at start-up, so the downloads move there.
    pub fn offline_dir_was(&self) -> Option<Option<PathBuf>> {
        self.handle.shared.overlay.offline_was.clone()
    }

    /// Why saving the settings failed, the first time it does in a run (the
    /// app polls this each frame and says so once; later failures are only
    /// logged). An uncontended lock per frame until then; a flag after.
    pub fn take_write_error(&self) -> Option<String> {
        let shared = &self.handle.shared;
        if shared.write_error_told.load(Ordering::Acquire) {
            return None;
        }
        let e = shared.write_error.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        shared.write_error_told.store(true, Ordering::Release);
        Some(e)
    }

    /// Flushes settings before a migration can move files under their identity.
    pub fn flush_checked(&self) -> anyhow::Result<()> {
        flush(&self.handle.shared)
    }

    /// Writes now if anything changed (quitting, tests).
    pub fn flush(&self) {
        let _ = flush(&self.handle.shared);
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        {
            let mut state = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            state.closing = true;
        }
        self.shared.wake.notify_all();
        if let Some(writer) = self.writer.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = writer.join();
        }
        // Whatever the writer hadn't got to yet (or if it never started).
        let _ = flush(&self.shared);
    }
}

/// Waits for a change, then for the burst to end, then writes the latest.
fn writer_loop(shared: &Shared) {
    let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
    while !state.closing {
        if state.revision == state.written {
            state = shared.wake.wait(state).unwrap_or_else(|e| e.into_inner());
            continue;
        }
        // Let a burst of changes settle: each new change restarts the wait.
        let seen = state.revision;
        let (next, timeout) = shared.wake.wait_timeout(state, shared.debounce).unwrap_or_else(|e| e.into_inner());
        state = next;
        if state.closing || !timeout.timed_out() || state.revision != seen {
            continue;
        }
        drop(state);
        let _ = flush(shared);
        state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
    }
}

/// Writes the latest preferences if anything changed since the last write.
/// The snapshot is taken while holding the writer lock, so a later write never
/// carries older preferences than an earlier one.
fn flush(shared: &Shared) -> anyhow::Result<()> {
    static WRITER: Mutex<()> = Mutex::new(());
    let _one = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let (snapshot, revision) = {
        let state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.revision == state.written {
            return Ok(());
        }
        (state.settings.clone(), state.revision)
    };
    if let Err(e) = write(&shared.path, &snapshot, &shared.overlay) {
        tracing::warn!("saving settings: {e}");
        if !shared.write_error_told.load(Ordering::Acquire) {
            *shared.write_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
        }
        return Err(e);
    }
    shared.state.lock().unwrap_or_else(|e| e.into_inner()).written = revision;
    Ok(())
}

/// Writes `settings`, with the user's own values where managed ones lie over them.
fn has_unkeyed_folders(map: &serde_json::Map<String, serde_json::Value>) -> bool {
    let Some(sources) = map.get("sources").and_then(serde_json::Value::as_array) else { return false };
    sources.iter().any(|entry| {
        entry.get("folders").and_then(serde_json::Value::as_array).is_some_and(|folders| {
            folders.iter().any(|item| match item {
                serde_json::Value::Object(o) => o.get("key").and_then(serde_json::Value::as_str).is_none_or(str::is_empty),
                _ => true,
            })
        })
    })
}

fn write(path: &Path, settings: &Settings, overlay: &Overlay) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut v = serde_json::to_value(settings)?;
    overlay.managed.restore(&mut v, &overlay.users);
    if overlay.managed.has("sources") {
        let learned: Vec<_> = settings.sources.iter().filter(|e| e.server_identity.is_some()).map(serde_json::to_value).collect::<Result<Vec<_>, _>>()?;
        if !learned.is_empty() {
            v["managed_sources"] = serde_json::Value::Array(learned);
        }
    }
    replace_file(path, &path.with_extension("json.tmp"), &serde_json::to_vec_pretty(&v)?)?;
    Ok(())
}

/// Replaces `path` with `bytes` through `tmp`, renamed over it, so a reader
/// never sees half a file. The bytes reach the disk before the rename: without
/// that a power cut can leave an empty file behind the new name (and empty
/// settings would sign the user out). It waits for the disk, so call it off the
/// UI thread.
pub fn replace_file(path: &Path, tmp: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(tmp, path)?;
    // The rename itself lasts once the directory is on disk too. Best effort:
    // the file is whole either way.
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
        let _ = std::fs::File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}

/// `settings.json` → `settings.json.bad-<unix seconds>`.
fn set_aside(path: &Path) -> PathBuf {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".bad-{secs}"));
    let aside = path.with_file_name(name);
    if let Err(e) = std::fs::rename(path, &aside) {
        tracing::warn!("setting aside {}: {e}", path.display());
    }
    aside
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::DeviceMode;
    use crate::theme::ThemePref;

    fn read(path: &Path) -> Settings {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn a_changed_managed_server_or_user_gets_a_new_account_and_no_old_branding() {
        for (server, username) in [("https://other.example.com", "me"), ("https://music.example.com", "someone-else")] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("settings.json");
            let mut old = crate::settings::SourceEntry::subsonic(accounts::AccountId::new(), "https://music.example.com", "me");
            old.server_identity = Some(crate::settings::ServerIdentity { server_type: Some("gonic".into()), open_subsonic: true });
            let users = serde_json::json!({ "sources": [old.clone()], "managed_sources": [old.clone()] });
            std::fs::write(&path, serde_json::to_vec(&users).unwrap()).unwrap();
            let managed = serde_json::json!({ "sources": [{ "id": old.id, "server": server, "username": username }] });
            std::fs::write(dir.path().join("managed.json"), serde_json::to_vec(&managed).unwrap()).unwrap();
            let (prefs, _) = Prefs::open(&path);
            let settings = prefs.snapshot();
            let source = settings.primary().unwrap();
            assert_ne!(source.id, old.id, "a changed login must not reuse the old account's files");
            assert_eq!((source.server.as_str(), source.username.as_str()), (server, username));
            assert_eq!(source.server_identity, None, "branding must not follow an id reused by managed config");
        }
    }

    #[test]
    fn a_managed_source_keeps_its_learned_identity_without_managing_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let managed = dir.path().join("managed.json");
        std::fs::write(&managed, r#"{"sources":[{"server":"https://music.example.com","username":"me"}]}"#).unwrap();
        let identity = crate::settings::ServerIdentity { server_type: Some("gonic".into()), open_subsonic: true };
        let account = {
            let (prefs, _) = Prefs::open(&path);
            assert_eq!(prefs.snapshot().primary().unwrap().server_identity, None);
            prefs.edit(|s| s.primary_mut().unwrap().server_identity = Some(identity.clone()));
            prefs.edit(|s| s.volume = 0.5);
            assert_eq!(prefs.snapshot().primary().unwrap().server_identity.as_ref(), Some(&identity));
            prefs.flush();
            let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!(raw.get("sources").is_none(), "the user's own sources are preserved");
            assert_eq!(raw["managed_sources"][0]["server_identity"]["server_type"], "gonic");
            prefs.snapshot().account().unwrap()
        };
        let saved = std::fs::read(&path).unwrap();
        {
            let (prefs, _) = Prefs::open(&path);
            let settings = prefs.snapshot();
            assert_ne!(settings.account(), Some(account), "startup still mints an account for a different managed login");
            assert_eq!(settings.primary().unwrap().server_identity.as_ref(), Some(&identity));
            assert_eq!(crate::source::Appearance::of(settings.primary().unwrap()).name, "gonic");
            prefs.edit(|s| s.volume = 0.6);
            assert_eq!(prefs.snapshot().primary().unwrap().server_identity.as_ref(), Some(&identity));
            prefs.flush();
            std::fs::remove_file(&path).unwrap();
            prefs.edit(|s| s.primary_mut().unwrap().server_identity = Some(identity.clone()));
            prefs.flush();
            assert!(!path.exists(), "the same identity isn't another settings write");
        }
        std::fs::write(&path, saved).unwrap();
        std::fs::remove_file(&managed).unwrap();
        let (prefs, _) = Prefs::open(&path);
        assert!(prefs.snapshot().sources.is_empty(), "removing managed config restores the user's sources");
    }

    #[test]
    fn a_configured_offline_account_is_minted_and_saved_before_connecting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, br#"{"server":"https://music.example.com","username":"me","work_offline":true}"#).unwrap();
        let (prefs, _) = Prefs::open(&path);
        let account = prefs.snapshot().account().unwrap();
        prefs.flush();
        assert_eq!(read(&path).account(), Some(account));
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains(r#""sources""#), "{raw}");
        assert!(!raw.contains(r#""account""#), "{raw}");
        drop(prefs);
        let (again, _) = Prefs::open(&path);
        assert_eq!(again.snapshot().account(), Some(account));
    }

    #[test]
    fn an_existing_settings_file_reads_every_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        // Every field the app has ever written, as an older build wrote them.
        std::fs::write(
            &path,
            r#"{
  "server": "https://music.example.com",
  "username": "me",
  "stream_cache_mb": 4096,
  "output_device": "uid-umc22",
  "device_modes": { "uid-umc22": "bit-perfect", "uid-speakers": "normal" },
  "theme": "dark",
  "show_queue": false,
  "window": { "mode": "mini" },
  "scrobble": false,
  "signed_out": true,
  "playback": { "replay_gain": "album", "preamp_db": 2.0, "untagged_db": -6.0, "quality": "auto", "format": "mp3", "kbps": 192 },
  "offline_dir": "/Volumes/Music/Ond Offline",
  "offline_limit_gb": 50,
  "offline_move_from": "/old/place",
  "analyze_playing": true,
  "analysis_resume": true,
  "diagnostics_bar": true,
  "sidebar_width": 240.0,
  "queue_width": 360.0
}"#,
        )
        .unwrap();
        let (prefs, loaded) = Prefs::open(&path);
        assert_eq!(loaded, Loaded::Read);
        let s = prefs.snapshot();
        assert_eq!(s.server(), "https://music.example.com");
        assert_eq!(s.stream_cache_mb, Some(4096));
        assert_eq!(s.output_device.as_deref(), Some("uid-umc22"));
        assert_eq!(s.device_modes.get("uid-umc22"), Some(&DeviceMode::BitPerfect));
        assert_eq!(s.device_modes.get("uid-speakers"), Some(&DeviceMode::Normal));
        assert_eq!(s.theme, ThemePref::Dark);
        assert!(!s.show_queue && !s.scrobble && s.signed_out);
        assert_eq!(s.window.mode, crate::window::WindowMode::Mini);
        assert_eq!(s.playback.replay_gain, crate::playback::RgMode::Album);
        assert_eq!(s.playback.kbps, 192);
        assert_eq!(s.offline_limit_gb, Some(50));
        assert!(s.analyze_playing && s.analysis_resume && s.diagnostics_bar);
        assert_eq!((s.sidebar_width, s.queue_width), (Some(240.0), Some(360.0)));
        assert_eq!(s.volume, 1.0, "older files have no volume: full");
        // Written back, the modes keep their old spelling.
        prefs.edit(|_| {});
        prefs.flush();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""uid-umc22": "bit-perfect""#), "{text}");
    }

    #[test]
    fn a_value_this_build_does_not_know_costs_only_that_setting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        // A format and a theme from a newer build (as Opus was to 0.4.2).
        std::fs::write(
            &path,
            r#"{
  "server": "https://music.example.com",
  "username": "me",
  "theme": "sepia",
  "show_queue": false,
  "volume": 0.3,
  "device_modes": { "uid-umc22": "bit-perfect" },
  "playback": { "replay_gain": "album", "format": "flac-hd", "kbps": 192 }
}"#,
        )
        .unwrap();
        let (prefs, loaded) = Prefs::open(&path);
        assert_eq!(loaded, Loaded::Read, "read, not set aside");
        let s = prefs.snapshot();
        assert_eq!((s.server(), s.username()), ("https://music.example.com", "me"), "still signed in");
        assert_eq!(s.theme, ThemePref::default());
        assert_eq!(s.playback.format, crate::playback::TranscodeFormat::default());
        assert_eq!(s.playback.replay_gain, crate::playback::RgMode::Album);
        assert_eq!(s.playback.kbps, 192);
        assert!(!s.show_queue);
        assert_eq!(s.volume, 0.3);
        assert_eq!(s.device_modes.get("uid-umc22"), Some(&DeviceMode::BitPerfect));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing set aside");
    }

    #[test]
    fn a_failed_save_is_told_once() {
        let dir = tempfile::tempdir().unwrap();
        // The settings folder can't be made: a file is in the way.
        std::fs::write(dir.path().join("Ond"), b"").unwrap();
        let (prefs, _) = Prefs::open(dir.path().join("Ond").join("settings.json"));
        assert_eq!(prefs.take_write_error(), None);
        prefs.edit(|s| s.volume = 0.5);
        prefs.flush();
        assert!(prefs.take_write_error().is_some());
        assert_eq!(prefs.take_write_error(), None, "told already");
        prefs.edit(|s| s.volume = 0.6);
        prefs.flush();
        assert_eq!(prefs.take_write_error(), None, "later failures are only logged");
    }

    #[test]
    fn a_file_without_a_login_reads_as_signed_out() {
        let s = Settings::from_json(br#"{ "theme": "dark" }"#).unwrap();
        assert_eq!((s.server(), s.theme), ("", ThemePref::Dark));
    }

    #[test]
    fn replacing_a_file_leaves_the_new_contents_and_no_temporary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let tmp = dir.path().join("settings.json.tmp");
        replace_file(&path, &tmp, b"first").unwrap();
        replace_file(&path, &tmp, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert!(!tmp.exists());
        // A directory that isn't there is an error, not a panic.
        let gone = dir.path().join("missing").join("settings.json");
        assert!(replace_file(&gone, &gone.with_extension("json.tmp"), b"x").is_err());
    }

    #[test]
    fn an_unreadable_file_is_set_aside_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, b"{ not json").unwrap();
        let (prefs, loaded) = Prefs::open(&path);
        let Loaded::Unreadable { aside } = loaded else { panic!("expected unreadable, got {loaded:?}") };
        assert_eq!(std::fs::read(&aside).unwrap(), b"{ not json", "the old file is kept as it was");
        assert!(!prefs.has_login());
        prefs.edit(|s| s.theme = ThemePref::Light);
        prefs.flush();
        assert_eq!(read(&path).theme, ThemePref::Light, "a fresh file replaces it");
    }

    #[test]
    fn a_burst_of_changes_is_one_write() {
        // An hour's wait can't end mid-burst however the scheduler stalls; the
        // last value reaches the file only when the handle goes away.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (prefs, _) = Prefs::open_debounced(&path, Duration::from_secs(3600));
        for i in 0..50 {
            prefs.edit(|s| s.volume = i as f32 / 50.0);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!path.exists(), "nothing written while changes keep coming");
        drop(prefs);
        assert_eq!(read(&path).volume, 49.0 / 50.0, "the last value, once the burst is over");
    }

    #[test]
    fn a_change_is_written_once_the_wait_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (prefs, _) = Prefs::open_debounced(&path, Duration::from_millis(10));
        prefs.edit(|s| s.volume = 0.25);
        testkit::wait_until("the writer to save", || path.exists());
        assert_eq!(read(&path).volume, 0.25, "the writer thread saved it without a flush");
    }

    #[test]
    fn an_edit_that_changes_nothing_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (prefs, _) = Prefs::open(&path);
        let volume = prefs.get(|s| s.volume);
        prefs.edit(|s| s.volume = volume);
        // Dropping flushes: if the no-op edit had marked the file dirty, it
        // would be written here.
        drop(prefs);
        assert!(!path.exists(), "no change, no write");
    }

    #[test]
    fn volume_and_preferences_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        {
            let (prefs, _) = Prefs::open(&path);
            prefs.edit(|s| {
                s.volume = 0.42;
                s.device_modes.insert("uid".into(), DeviceMode::BitPerfect);
            });
            // Dropped right away: the change is still written.
        }
        let (prefs, loaded) = Prefs::open(&path);
        assert_eq!(loaded, Loaded::Read);
        assert_eq!(prefs.get(|s| s.volume), 0.42);
        assert_eq!(prefs.get(|s| s.device_modes.get("uid").copied()), Some(DeviceMode::BitPerfect));
    }

    #[test]
    fn a_login_keeps_preferences_changed_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (prefs, _) = Prefs::open(&path);
        prefs.edit(|s| s.theme = ThemePref::Dark);
        prefs.set_login("https://new", "me", accounts::AccountId::new());
        prefs.flush();
        let now = read(&path);
        assert_eq!(now.server(), "https://new");
        assert_eq!(now.theme, ThemePref::Dark);
        assert!(!now.signed_out);
    }

    #[test]
    fn concurrent_edits_are_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (prefs, _) = Prefs::open(&path);
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let prefs = prefs.clone();
                std::thread::spawn(move || {
                    for k in 0..10 {
                        prefs.edit(|s| {
                            s.device_modes.insert(format!("dev-{i}-{k}"), DeviceMode::Normal);
                        });
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        prefs.flush();
        assert_eq!(read(&path).device_modes.len(), 80);
    }

    #[test]
    fn a_managed_setting_comes_and_goes_without_losing_the_users_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let managed = dir.path().join("managed.json");
        std::fs::write(&path, r#"{ "server": "", "username": "", "theme": "light" }"#).unwrap();
        std::fs::write(&managed, r#"{ "theme": "dark", "volume": 0.1 }"#).unwrap();
        {
            let (prefs, _) = Prefs::open(&path);
            assert_eq!(prefs.get(|s| s.theme), ThemePref::Dark);
            assert!(prefs.managed("theme") && !prefs.managed("volume"));
            prefs.edit(|s| s.theme = ThemePref::System);
            assert_eq!(prefs.get(|s| s.theme), ThemePref::Dark, "edits can't change it");
            assert_eq!(prefs.get(|s| s.volume), 1.0, "the volume isn't taken from managed.json");
            prefs.edit(|s| s.volume = 0.5);
            prefs.flush();
        }
        assert_eq!(read(&path).theme, ThemePref::Light, "the file keeps the user's own");
        std::fs::remove_file(&managed).unwrap();
        let (prefs, _) = Prefs::open(&path);
        assert_eq!(prefs.get(|s| (s.theme, s.volume)), (ThemePref::Light, 0.5));
        assert!(!prefs.managed("theme"));
    }

    #[test]
    fn a_managed_server_asks_to_sign_in_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{ "server": "https://old.example.com", "username": "me" }"#).unwrap();
        std::fs::write(dir.path().join("managed.json"), r#"{ "server": "https://music.example.com", "offline_dir": "/data/music" }"#).unwrap();
        let (prefs, _) = Prefs::open(&path);
        let s = prefs.snapshot();
        assert_eq!((s.server(), s.username(), s.signed_out), ("https://music.example.com", "me", true));
        assert_eq!(s.offline_dir.as_deref(), Some(Path::new("/data/music/Ond Offline")));
        assert_eq!(prefs.offline_dir_was(), Some(None), "it was the default folder");
        drop(prefs);
        let saved = read(&path);
        assert_eq!((saved.server(), saved.signed_out), ("https://music.example.com", true), "adopted, so saved");
        // Signed in, the next start is as usual.
        let (prefs, _) = Prefs::open(&path);
        prefs.set_login("https://music.example.com", "me", accounts::AccountId::new());
        drop(prefs);
        let (prefs, _) = Prefs::open(&path);
        assert!(!prefs.get(|s| s.signed_out));
        assert_eq!(prefs.offline_dir_was(), None, "already moved");
    }
}
