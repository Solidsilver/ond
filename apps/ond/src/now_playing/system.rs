//! Ond's music policy over the shared playback integration: MediaPlayer on
//! macOS, MPRIS on Linux and the BSDs.

use super::{Info, Remote, State};
use shell::now_playing as shared;
use std::sync::Arc;

const APP: shared::App =
    shared::App { name: "ond", identity: "Ond", desktop_entry: "dev.solidsilver.ond", can_raise: true, rates: (1.0, 1.0), controls_when_stopped: true };

pub fn install(handler: Arc<dyn Fn(Remote) + Send + Sync>) {
    shared::install(
        APP,
        Arc::new(move |command| {
            handler(match command {
                shared::Remote::Play => Remote::Play,
                // Stopping keeps the queue and the place, as Windows' Stop does.
                shared::Remote::Pause | shared::Remote::Stop => Remote::Pause,
                shared::Remote::Toggle => Remote::Toggle,
                shared::Remote::Next => Remote::Next,
                shared::Remote::Previous => Remote::Previous,
                shared::Remote::Seek(at) => Remote::Seek(at),
                shared::Remote::SkipBy(by) => Remote::SkipBy(by),
                shared::Remote::Raise => Remote::Raise,
                // Ond plays at one rate, so the shared layer never sends this.
                shared::Remote::SetRate(_) => return,
            })
        }),
        false,
    );
    shared::intervals(15.0, 15.0);
}

pub fn publish(info: Option<Info>, state: State, elapsed: f64) {
    let info = info.map(|info| shared::Info {
        track_id: info.key.item,
        title: info.title,
        artist: info.artist,
        album: info.album,
        duration_secs: info.duration_secs,
        rate: 1.0,
        chapter: None,
    });
    let state = match state {
        State::Playing => shared::State::Playing,
        State::Buffering => shared::State::Buffering,
        State::Paused => shared::State::Paused,
        State::Stopped => shared::State::Stopped,
    };
    shared::publish(info, state, elapsed);
}

pub use shared::set_artwork;
