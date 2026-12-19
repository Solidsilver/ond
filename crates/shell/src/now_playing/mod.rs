//! System playback metadata and commands, independent of either app's player.
//!
//! One backend per system, each with the same `install` / `intervals` /
//! `publish` / `set_artwork`: MediaPlayer on macOS, MPRIS on Linux and the
//! BSDs. The app says who it is with an [`App`]; nothing here knows which app
//! that is.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{install, intervals, publish, set_artwork};
#[cfg(all(unix, not(target_os = "macos")))]
mod mpris;
#[cfg(all(unix, not(target_os = "macos")))]
pub use mpris::{install, intervals, publish, set_artwork};

/// How an app names itself to the system's media controls. macOS takes the
/// name from the bundle and ignores this.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct App {
    /// The last part of the MPRIS bus name, `org.mpris.MediaPlayer2.<name>`;
    /// also names the folder covers are written to for the shell to read
    /// (in a Flatpak, the app id names it instead).
    pub name: &'static str,
    /// The name the desktop shows for the player.
    pub identity: &'static str,
    /// The desktop file's name without `.desktop`, for the app's name and
    /// icon. Its dots, as slashes, also root the tracks' object paths.
    pub desktop_entry: &'static str,
    /// Whether [`Remote::Raise`] does anything.
    pub can_raise: bool,
    /// The slowest and fastest playback rates [`Info::rate`] can take. With
    /// the two apart, a client may ask for one with [`Remote::SetRate`].
    pub rates: (f64, f64),
    /// Whether Next, Previous and seeking still do something while nothing
    /// is published (a music queue can move on from a stop; a finished book
    /// can't). MPRIS stops offering them otherwise; macOS ignores this.
    pub controls_when_stopped: bool,
}

/// A command from Control Center, headphones or media keys.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Remote {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek(f64),
    SkipBy(f64),
    /// MPRIS's Stop; each app decides what stopping means.
    Stop,
    /// A playback rate within [`App::rates`] (MPRIS only).
    SetRate(f64),
    /// Bring the window forward (clicking the player in the desktop's panel).
    Raise,
}

/// The metadata an app publishes, in the same time base as its seek command.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub track_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_secs: Option<f64>,
    pub rate: f64,
    /// One-based chapter number and total count.
    pub chapter: Option<(u64, u64)>,
}

/// Buffering keeps the play button engaged while stopping the system clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Playing,
    Buffering,
    Paused,
    Stopped,
}
