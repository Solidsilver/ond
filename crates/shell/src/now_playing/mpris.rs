//! MPRIS on Linux and the BSDs: GNOME's and KDE Plasma's media controls, the
//! desktop's media keys, and phones through KDE Connect / GSConnect.
//!
//! The server lives on a thread of its own with a single-threaded runtime, and
//! updates reach it over a channel. It answers from what the app last
//! published, except the position: the app publishes only when something
//! changes or drifts, so the position is kept as a clock and read off it,
//! moving at the published rate while playing and holding still otherwise.
//! `Seeked` goes out only when playback jumps (a seek, a new track, the end
//! of a buffering hold), not on every publish.
//!
//! What the bus offers follows what's published: Next, Previous and seeking
//! go away when nothing is, unless the app says they still work then
//! ([`App::controls_when_stopped`]). Stop reaches the app as [`Remote::Stop`]
//! for it to decide what stopping means.
//!
//! MPRIS has no skip-interval buttons: a client's relative Seek carries its
//! own offset and arrives as [`Remote::SkipBy`], so `skip` and [`intervals`]
//! have nothing to set here.

use super::{App, Info, Remote, State};
use mpris_server::zbus::{self, fdo};
use mpris_server::{
    LocalPlayerInterface, LocalRootInterface, LocalServer, LoopStatus, Metadata, PlaybackRate, PlaybackStatus, Property, Signal, Time, TrackId, Volume,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

enum Msg {
    Publish(Option<Info>, State, f64),
    Artwork(String, Vec<u8>),
}

static TX: OnceLock<UnboundedSender<Msg>> = OnceLock::new();

/// Claims `org.mpris.MediaPlayer2.<name>` on the session bus. `handler` runs
/// on the MPRIS thread.
pub fn install(app: App, handler: Arc<dyn Fn(Remote) + Send + Sync>, _skip: bool) {
    let (tx, rx) = unbounded_channel();
    if TX.set(tx).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new().name("mpris".into()).spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => return tracing::warn!("MPRIS off: no runtime ({e})"),
        };
        tokio::task::LocalSet::new().block_on(&rt, async move {
            if let Err(e) = serve(app, handler, rx).await {
                tracing::warn!("MPRIS off: {e}");
            }
        });
    });
    if let Err(e) = spawned {
        tracing::warn!("MPRIS off: {e}");
    }
}

/// Nothing to set; see the module header.
pub fn intervals(_back: f64, _forward: f64) {}

/// Sets what's playing and where. `None` clears it.
pub fn publish(info: Option<Info>, state: State, elapsed: f64) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Msg::Publish(info, state, elapsed));
    }
}

/// Artwork for `track_id` (encoded image bytes). The worker sends only the
/// cover of the track it last asked about, so a slow fetch never replaces a newer one.
pub fn set_artwork(track_id: String, bytes: Vec<u8>) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Msg::Artwork(track_id, bytes));
    }
}

async fn serve(app: App, handler: Arc<dyn Fn(Remote) + Send + Sync>, mut rx: UnboundedReceiver<Msg>) -> mpris_server::zbus::Result<()> {
    let root = object_root(app.desktop_entry);
    let art_dir = art_dir(app.name, std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from), flatpak_id());
    let server = LocalServer::new(app.name, Imp { handler, shown: RefCell::new(Shown::new(app, root)) }).await?;
    tokio::task::spawn_local(server.run());
    while let Some(msg) = rx.recv().await {
        let now = Instant::now();
        // The borrow ends before the await: the server reads `shown` too.
        let (changed, seeked) = match msg {
            Msg::Publish(info, state, elapsed) => server.imp().shown.borrow_mut().publish(info, state, elapsed, now),
            Msg::Artwork(track_id, bytes) => {
                let mut shown = server.imp().shown.borrow_mut();
                let Some(path) = save_art(&art_dir, &track_id, &bytes, shown.art.take()) else { continue };
                shown.art = Some((track_id, path));
                (shown.metadata().filter(|_| shown.art_is_current()).map(Property::Metadata).into_iter().collect(), None)
            }
        };
        let mut done = Ok(());
        if !changed.is_empty() {
            done = server.properties_changed(changed).await;
        }
        if let Some(position) = seeked {
            done = done.and(server.emit(Signal::Seeked { position }).await);
        }
        if let Err(e) = done {
            tracing::debug!("MPRIS update failed: {e}");
        }
    }
    Ok(())
}

/// Where playback is, as a point it was at and how fast it moves from there,
/// so a read between publishes sees where it is now.
#[derive(Debug, Clone, Copy)]
struct Clock {
    base: f64,
    at: Instant,
    rate: f64,
    running: bool,
}

impl Clock {
    fn stopped(now: Instant) -> Self {
        Self { base: 0.0, at: now, rate: 1.0, running: false }
    }

    fn position(&self, now: Instant) -> f64 {
        let moved = if self.running { now.saturating_duration_since(self.at).as_secs_f64() * self.rate } else { 0.0 };
        (self.base + moved).max(0.0)
    }
}

/// A published position further than this from where the clock says
/// playback should be is a jump that clients hear about through `Seeked`.
const JUMP: f64 = 1.0;

/// What the bus shows, kept apart from it so the rules can be tested. The
/// update loop writes it and the server reads it, both on the MPRIS thread.
struct Shown {
    app: App,
    root: String,
    info: Option<Info>,
    state: State,
    clock: Clock,
    art: Option<(String, PathBuf)>,
}

impl Shown {
    fn new(app: App, root: String) -> Self {
        Self { app, root, info: None, state: State::Stopped, clock: Clock::stopped(Instant::now()), art: None }
    }

    /// Takes a publish from the app. Returns the properties that changed, and
    /// where playback jumped to if clients must re-read the position.
    fn publish(&mut self, info: Option<Info>, state: State, elapsed: f64, now: Instant) -> (Vec<Property>, Option<Time>) {
        let state = if info.is_some() { state } else { State::Stopped };
        let (status, rate, controls, metadata) = (self.status(), self.rate(), self.controls(), self.metadata());
        let expected = self.clock.position(now);
        let new_track = info.as_ref().map(|i| &i.track_id) != self.info.as_ref().map(|i| &i.track_id);
        let was_buffering = self.state == State::Buffering;
        self.info = info;
        self.state = state;
        let position = if state == State::Stopped { 0.0 } else { elapsed.max(0.0) };
        self.clock = Clock { base: position, at: now, rate: self.rate(), running: state == State::Playing };

        let mut changed = Vec::new();
        if self.metadata() != metadata {
            changed.extend(self.metadata().or_else(|| Some(Metadata::new())).map(Property::Metadata));
        }
        if self.status() != status {
            changed.push(Property::PlaybackStatus(self.status()));
        }
        if self.rate() != rate {
            changed.push(Property::Rate(self.rate()));
        }
        if self.controls() != controls {
            let on = self.controls();
            changed.extend([Property::CanGoNext(on), Property::CanGoPrevious(on), Property::CanSeek(on)]);
        }
        // A client shown Playing through a buffering hold has been moving its
        // own clock all along, so leaving one resyncs it as well.
        let jumped = state != State::Stopped && (new_track || was_buffering || (position - expected).abs() > JUMP);
        (changed, jumped.then(|| time(position)))
    }

    /// MPRIS has no "buffering": the play button stays engaged while the
    /// position holds still.
    fn status(&self) -> PlaybackStatus {
        match self.state {
            State::Playing | State::Buffering => PlaybackStatus::Playing,
            State::Paused => PlaybackStatus::Paused,
            State::Stopped => PlaybackStatus::Stopped,
        }
    }

    fn rate(&self) -> f64 {
        self.info.as_ref().map_or(1.0, |i| i.rate)
    }

    /// Whether Next, Previous and seeking are offered.
    fn controls(&self) -> bool {
        self.info.is_some() || self.app.controls_when_stopped
    }

    fn metadata(&self) -> Option<Metadata> {
        self.info.as_ref().map(|info| metadata(&self.root, info, &self.art))
    }

    fn art_is_current(&self) -> bool {
        matches!((&self.info, &self.art), (Some(info), Some((id, _))) if info.track_id == *id)
    }

    fn position(&self, now: Instant) -> Time {
        let at = self.clock.position(now);
        time(self.info.as_ref().and_then(|i| i.duration_secs).map_or(at, |length| at.min(length)))
    }

    /// The spec's SetPosition: ignored unless it names the current track and
    /// a place within it.
    fn set_position(&self, track: &TrackId, at: Time) -> Option<Remote> {
        let info = self.info.as_ref().filter(|_| self.controls())?;
        let at = secs(at);
        let within = at >= 0.0 && info.duration_secs.is_none_or(|length| at <= length);
        (track_id(&self.root, &info.track_id) == *track && within).then_some(Remote::Seek(at))
    }

    /// A rate within the app's range; zero means pause, as the spec asks. An
    /// app with one rate takes none.
    fn set_rate(&self, rate: f64) -> Option<Remote> {
        let (min, max) = self.app.rates;
        if min >= max || !rate.is_finite() || rate < 0.0 {
            None
        } else if rate == 0.0 {
            Some(Remote::Pause)
        } else {
            Some(Remote::SetRate(rate.clamp(min, max)))
        }
    }
}

/// The MPRIS objects: answers from [`Shown`], commands to the app's handler.
struct Imp {
    handler: Arc<dyn Fn(Remote) + Send + Sync>,
    shown: RefCell<Shown>,
}

impl Imp {
    fn send(&self, remote: Option<Remote>) {
        if let Some(remote) = remote {
            (self.handler)(remote);
        }
    }

    fn controlled(&self, remote: Remote) -> Option<Remote> {
        self.shown.borrow().controls().then_some(remote)
    }
}

impl LocalRootInterface for Imp {
    async fn raise(&self) -> fdo::Result<()> {
        let can = self.shown.borrow().app.can_raise;
        self.send(can.then_some(Remote::Raise));
        Ok(())
    }
    async fn quit(&self) -> fdo::Result<()> {
        Ok(())
    }
    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn set_fullscreen(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(self.shown.borrow().app.can_raise)
    }
    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn identity(&self) -> fdo::Result<String> {
        Ok(self.shown.borrow().app.identity.into())
    }
    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok(self.shown.borrow().app.desktop_entry.into())
    }
    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

impl LocalPlayerInterface for Imp {
    async fn next(&self) -> fdo::Result<()> {
        self.send(self.controlled(Remote::Next));
        Ok(())
    }
    async fn previous(&self) -> fdo::Result<()> {
        self.send(self.controlled(Remote::Previous));
        Ok(())
    }
    async fn pause(&self) -> fdo::Result<()> {
        self.send(Some(Remote::Pause));
        Ok(())
    }
    async fn play_pause(&self) -> fdo::Result<()> {
        self.send(Some(Remote::Toggle));
        Ok(())
    }
    async fn stop(&self) -> fdo::Result<()> {
        self.send(Some(Remote::Stop));
        Ok(())
    }
    async fn play(&self) -> fdo::Result<()> {
        self.send(Some(Remote::Play));
        Ok(())
    }
    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        self.send(self.controlled(Remote::SkipBy(secs(offset))));
        Ok(())
    }
    async fn set_position(&self, track_id: TrackId, position: Time) -> fdo::Result<()> {
        let remote = self.shown.borrow().set_position(&track_id, position);
        self.send(remote);
        Ok(())
    }
    async fn open_uri(&self, _: String) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("Opening a URI is not supported".into()))
    }
    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(self.shown.borrow().status())
    }
    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(LoopStatus::None)
    }
    async fn set_loop_status(&self, _: LoopStatus) -> zbus::Result<()> {
        Ok(())
    }
    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(self.shown.borrow().rate())
    }
    async fn set_rate(&self, rate: PlaybackRate) -> zbus::Result<()> {
        let remote = self.shown.borrow().set_rate(rate);
        self.send(remote);
        Ok(())
    }
    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(false)
    }
    async fn set_shuffle(&self, _: bool) -> zbus::Result<()> {
        Ok(())
    }
    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(self.shown.borrow().metadata().unwrap_or_default())
    }
    async fn volume(&self) -> fdo::Result<Volume> {
        Ok(1.0)
    }
    async fn set_volume(&self, _: Volume) -> zbus::Result<()> {
        Ok(())
    }
    async fn position(&self) -> fdo::Result<Time> {
        Ok(self.shown.borrow().position(Instant::now()))
    }
    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(self.shown.borrow().app.rates.0)
    }
    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(self.shown.borrow().app.rates.1)
    }
    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(self.shown.borrow().controls())
    }
    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(self.shown.borrow().controls())
    }
    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(true)
    }
    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(self.shown.borrow().controls())
    }
    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}

fn metadata(root: &str, info: &Info, art: &Option<(String, PathBuf)>) -> Metadata {
    let mut m = Metadata::new();
    m.set_trackid(Some(track_id(root, &info.track_id)));
    m.set_title(Some(info.title.clone()));
    m.set_artist(info.artist.clone().map(|a| [a]));
    m.set_album(info.album.clone());
    m.set_length(info.duration_secs.map(time));
    let art = art.as_ref().filter(|(id, _)| *id == info.track_id);
    m.set_art_url(art.and_then(|(_, path)| url::Url::from_file_path(path).ok()).map(String::from));
    m
}

/// The object path tracks live under: the desktop entry's parts as path
/// elements, so `dev.solidsilver.ond` gives `/dev/solidsilver/ond/track`.
fn object_root(desktop_entry: &str) -> String {
    let mut root = String::new();
    for part in desktop_entry.split('.').filter(|p| !p.is_empty()) {
        root.push('/');
        root.push_str(&clean(part));
    }
    root + "/track"
}

/// A D-Bus object path for the track: `<root>/<id>`, with anything outside
/// `[A-Za-z0-9_]` replaced.
fn track_id(root: &str, id: &str) -> TrackId {
    let id = clean(id);
    if id.is_empty() {
        return TrackId::NO_TRACK;
    }
    TrackId::try_from(format!("{root}/{id}")).unwrap_or(TrackId::NO_TRACK)
}

fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Where covers go for the shell to read: the per-user runtime folder, or in
/// a Flatpak the app's folder under it, the one part of the sandbox's runtime
/// folder the host can see.
fn art_dir(name: &str, runtime: Option<PathBuf>, flatpak: Option<String>) -> PathBuf {
    match (runtime, flatpak) {
        (Some(runtime), Some(id)) => runtime.join("app").join(id),
        (runtime, _) => runtime.unwrap_or_else(std::env::temp_dir).join(name),
    }
}

/// The Flatpak app id when running inside one: `FLATPAK_ID`, or the name in
/// `/.flatpak-info` if the environment lost it.
fn flatpak_id() -> Option<String> {
    let id = std::env::var("FLATPAK_ID").ok().or_else(|| {
        let info = std::fs::read_to_string("/.flatpak-info").ok()?;
        info_name(&info)
    })?;
    (!id.is_empty() && !id.contains('/') && id != "." && id != "..").then_some(id)
}

/// The app id in a `.flatpak-info` file: `name` in its `[Application]` group.
fn info_name(info: &str) -> Option<String> {
    let mut group = "";
    for line in info.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name;
        } else if group == "Application"
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "name"
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

/// Writes the cover where the shell can read it (see [`art_dir`]), replacing
/// the previous one.
fn save_art(dir: &Path, track_id: &str, bytes: &[u8], previous: Option<(String, PathBuf)>) -> Option<PathBuf> {
    if let Some((_, old)) = previous {
        let _ = std::fs::remove_file(old);
    }
    std::fs::create_dir_all(dir).ok()?;
    let name: String = track_id.chars().filter(char::is_ascii_alphanumeric).collect();
    let path = dir.join(format!("cover-{name}"));
    std::fs::write(&path, bytes).ok()?;
    Some(path)
}

fn secs(t: Time) -> f64 {
    t.as_micros() as f64 / 1e6
}

fn time(secs: f64) -> Time {
    Time::from_micros((secs.max(0.0) * 1e6) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const BOOK: App =
        App { name: "test", identity: "Test", desktop_entry: "org.example.test", can_raise: false, rates: (0.5, 3.0), controls_when_stopped: false };
    const MUSIC: App = App { rates: (1.0, 1.0), can_raise: true, controls_when_stopped: true, ..BOOK };

    fn info(id: &str, rate: f64) -> Info {
        Info { track_id: id.into(), title: "Title".into(), artist: None, album: None, duration_secs: Some(1000.0), rate, chapter: None }
    }

    fn shown(app: App) -> Shown {
        Shown::new(app, object_root(app.desktop_entry))
    }

    fn at(shown: &Shown, now: Instant) -> f64 {
        secs(shown.position(now))
    }

    #[test]
    fn the_position_moves_at_the_rate_while_playing_and_holds_otherwise() {
        let t0 = Instant::now();
        let mut s = shown(BOOK);
        s.publish(Some(info("a", 3.0)), State::Playing, 100.0, t0);
        assert_eq!(at(&s, t0 + Duration::from_secs(5)), 115.0, "five seconds at 3x");
        s.publish(Some(info("a", 3.0)), State::Paused, 115.0, t0 + Duration::from_secs(5));
        assert_eq!(at(&s, t0 + Duration::from_secs(60)), 115.0);
        s.publish(Some(info("a", 3.0)), State::Buffering, 115.0, t0 + Duration::from_secs(60));
        assert_eq!(at(&s, t0 + Duration::from_secs(70)), 115.0, "nothing plays while buffering");
        s.publish(Some(info("a", 1.0)), State::Playing, 990.0, t0);
        assert_eq!(at(&s, t0 + Duration::from_secs(60)), 1000.0, "never past the end");
        s.publish(None, State::Stopped, 0.0, t0);
        assert_eq!((at(&s, t0 + Duration::from_secs(5)), s.status()), (0.0, PlaybackStatus::Stopped));
    }

    #[test]
    fn seeked_goes_out_for_jumps_and_new_tracks_not_for_steady_republishes() {
        let t0 = Instant::now();
        let s5 = t0 + Duration::from_secs(5);
        let mut s = shown(BOOK);
        let (_, seeked) = s.publish(Some(info("a", 2.0)), State::Playing, 100.0, t0);
        assert_eq!(seeked, Some(time(100.0)), "a new track starting mid-way");
        let (changed, seeked) = s.publish(Some(info("a", 2.0)), State::Playing, 110.3, s5);
        assert_eq!((changed, seeked), (vec![], None), "a republish where the clock already was");
        let (_, seeked) = s.publish(Some(info("a", 2.0)), State::Playing, 300.0, s5);
        assert_eq!(seeked, Some(time(300.0)), "a seek");
        s.publish(Some(info("a", 2.0)), State::Buffering, 300.0, s5);
        let (_, seeked) = s.publish(Some(info("a", 2.0)), State::Playing, 300.0, s5 + Duration::from_secs(3));
        assert_eq!(seeked, Some(time(300.0)), "clients ran their clocks through the hold");
        let (_, seeked) = s.publish(Some(info("b", 2.0)), State::Playing, 0.0, s5);
        assert_eq!(seeked, Some(time(0.0)));
        assert_eq!(s.publish(None, State::Stopped, 0.0, s5).1, None);
    }

    #[test]
    fn a_book_with_nothing_published_offers_no_skips_and_music_keeps_them() {
        let t0 = Instant::now();
        let mut s = shown(BOOK);
        assert!(!s.controls());
        let (changed, _) = s.publish(Some(info("a", 1.0)), State::Playing, 10.0, t0);
        assert!(s.controls());
        assert!(changed.contains(&Property::CanSeek(true)) && changed.contains(&Property::CanGoPrevious(true)));
        let (changed, _) = s.publish(None, State::Stopped, 0.0, t0);
        assert!(!s.controls());
        for p in [Property::CanSeek(false), Property::CanGoNext(false), Property::CanGoPrevious(false), Property::PlaybackStatus(PlaybackStatus::Stopped)] {
            assert!(changed.contains(&p), "{p:?} in {changed:?}");
        }
        let track = track_id(&s.root, "a");
        assert_eq!(s.set_position(&track, time(5.0)), None, "nothing to seek in");
        let mut music = shown(MUSIC);
        assert!(music.controls());
        music.publish(None, State::Stopped, 0.0, t0);
        assert!(music.controls(), "a stopped queue can still move on");
    }

    #[test]
    fn set_position_takes_only_a_place_in_the_current_track() {
        let mut s = shown(BOOK);
        s.publish(Some(info("a", 1.0)), State::Paused, 10.0, Instant::now());
        let a = track_id(&s.root, "a");
        assert_eq!(s.set_position(&a, time(500.0)), Some(Remote::Seek(500.0)));
        assert_eq!(s.set_position(&a, time(1000.0)), Some(Remote::Seek(1000.0)));
        assert_eq!(s.set_position(&a, time(1000.5)), None, "past the end");
        assert_eq!(s.set_position(&a, Time::from_micros(-1)), None);
        assert_eq!(s.set_position(&track_id(&s.root, "b"), time(5.0)), None, "another track");
    }

    #[test]
    fn set_rate_keeps_to_the_apps_range_and_a_fixed_rate_takes_none() {
        let s = shown(BOOK);
        assert_eq!(s.set_rate(1.5), Some(Remote::SetRate(1.5)));
        assert_eq!(s.set_rate(8.0), Some(Remote::SetRate(3.0)));
        assert_eq!(s.set_rate(0.1), Some(Remote::SetRate(0.5)));
        assert_eq!(s.set_rate(0.0), Some(Remote::Pause), "the spec's zero");
        assert_eq!(s.set_rate(-1.0), None);
        assert_eq!(s.set_rate(f64::NAN), None);
        assert_eq!(shown(MUSIC).set_rate(2.0), None);
    }

    #[test]
    fn track_ids_become_valid_object_paths() {
        let root = object_root("dev.solidsilver.ond");
        assert_eq!(track_id(&root, "a1-b2.c3").to_string(), "/dev/solidsilver/ond/track/a1_b2_c3");
        assert_eq!(track_id(&root, ""), TrackId::NO_TRACK);
        assert_eq!(object_root("org.example.my-app"), "/org/example/my_app/track");
    }

    #[test]
    fn covers_go_where_the_host_can_read_them_in_and_out_of_a_flatpak() {
        let run = Some(PathBuf::from("/run/user/1000"));
        assert_eq!(art_dir("ond", run.clone(), None), PathBuf::from("/run/user/1000/ond"));
        assert_eq!(art_dir("ond", None, None), std::env::temp_dir().join("ond"));
        assert_eq!(art_dir("rede", run, Some("dev.solidsilver.rede".into())), PathBuf::from("/run/user/1000/app/dev.solidsilver.rede"));
        let info = "[Application]\nname = dev.solidsilver.rede\nruntime=runtime/org.gnome.Platform\n\n[Instance]\nname=other\n";
        assert_eq!(info_name(info).as_deref(), Some("dev.solidsilver.rede"));
        assert_eq!(info_name("[Instance]\nname=x\n"), None);
    }
}
