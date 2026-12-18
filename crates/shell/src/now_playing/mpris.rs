//! MPRIS on Linux and the BSDs: GNOME's and KDE Plasma's media controls, the
//! desktop's media keys, and phones through KDE Connect / GSConnect.
//!
//! mpris-server's player isn't `Send`, so it lives on a thread of its own with
//! a single-threaded runtime, and updates reach it over a channel.
//!
//! MPRIS has no skip-interval buttons: a client's relative Seek carries its
//! own offset and arrives as [`Remote::SkipBy`], so `skip` and [`intervals`]
//! have nothing to set here.

use super::{App, Info, Remote, State};
use mpris_server::{Metadata, PlaybackStatus, Player, Time, TrackId};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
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
    let player = Player::builder(app.name)
        .identity(app.identity)
        .desktop_entry(app.desktop_entry)
        .can_raise(app.can_raise)
        .minimum_rate(app.rates.0)
        .maximum_rate(app.rates.1)
        .can_play(true)
        .can_pause(true)
        .can_go_next(true)
        .can_go_previous(true)
        .can_seek(true)
        .can_control(true)
        .build()
        .await?;
    let on = |r: Remote| {
        let h = handler.clone();
        move |_: &Player| h(r)
    };
    player.connect_play(on(Remote::Play));
    player.connect_pause(on(Remote::Pause));
    player.connect_stop(on(Remote::Pause));
    player.connect_play_pause(on(Remote::Toggle));
    player.connect_next(on(Remote::Next));
    player.connect_previous(on(Remote::Previous));
    player.connect_raise(on(Remote::Raise));
    let h = handler.clone();
    player.connect_seek(move |_, by| h(Remote::SkipBy(secs(by))));
    let h = handler.clone();
    player.connect_set_position(move |p, track, at| {
        // The spec: ignore a position meant for a track that's no longer playing.
        if p.metadata().trackid().as_ref() == Some(track) && !at.is_negative() {
            h(Remote::Seek(secs(at)));
        }
    });
    tokio::task::spawn_local(player.run());

    let root = object_root(app.desktop_entry);
    let art_dir = art_dir(app.name, std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from), flatpak_id());
    let mut art: Option<(String, PathBuf)> = None;
    let mut last: Option<(Option<Info>, State)> = None;
    while let Some(msg) = rx.recv().await {
        let done = match msg {
            Msg::Publish(info, state, elapsed) => {
                // The same track can come again with more known about it (a
                // late album name, a duration), so compare everything.
                let unchanged = last.as_ref().is_some_and(|(i, _)| *i == info);
                let r = update(&player, &root, info.as_ref(), state, elapsed, unchanged, &art).await;
                last = Some((info, state));
                r
            }
            Msg::Artwork(track_id, bytes) => {
                let Some(path) = save_art(&art_dir, &track_id, &bytes, art.take()) else { continue };
                art = Some((track_id, path));
                match &last {
                    Some((Some(info), _)) if Some(&info.track_id) == art.as_ref().map(|(id, _)| id) => player.set_metadata(metadata(&root, info, &art)).await,
                    _ => Ok(()),
                }
            }
        };
        if let Err(e) = done {
            tracing::debug!("MPRIS update failed: {e}");
        }
    }
    Ok(())
}

async fn update(
    player: &Player,
    root: &str,
    info: Option<&Info>,
    state: State,
    elapsed: f64,
    unchanged: bool,
    art: &Option<(String, PathBuf)>,
) -> mpris_server::zbus::Result<()> {
    let Some(info) = info else {
        player.set_metadata(Metadata::new()).await?;
        return player.set_playback_status(PlaybackStatus::Stopped).await;
    };
    if !unchanged {
        player.set_metadata(metadata(root, info, art)).await?;
    }
    player.set_rate(info.rate).await?;
    // MPRIS has no "buffering": clients extrapolate from the rate, and a drift
    // republish corrects them once audio flows.
    player
        .set_playback_status(match state {
            State::Playing | State::Buffering => PlaybackStatus::Playing,
            State::Paused => PlaybackStatus::Paused,
            State::Stopped => PlaybackStatus::Stopped,
        })
        .await?;
    let at = Time::from_micros((elapsed.max(0.0) * 1e6) as i64);
    player.set_position(at);
    // Position changes don't signal by themselves; `Seeked` makes clients re-read it.
    player.seeked(at).await
}

fn metadata(root: &str, info: &Info, art: &Option<(String, PathBuf)>) -> Metadata {
    let mut m = Metadata::new();
    m.set_trackid(Some(track_id(root, &info.track_id)));
    m.set_title(Some(info.title.clone()));
    m.set_artist(info.artist.clone().map(|a| [a]));
    m.set_album(info.album.clone());
    m.set_length(info.duration_secs.map(|d| Time::from_micros((d * 1e6) as i64)));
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

#[cfg(test)]
mod tests {
    use super::*;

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
