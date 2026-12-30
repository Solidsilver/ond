//! Playback engine.
//!
//! ```text
//!  UI ──Command──▶ engine thread ──spawns──▶ decode thread ──rtrb──▶ OutputBackend callback
//!  UI ◀──Event───        │                 fetch → decode → DSP      gain ramp (realtime)
//!  UI ◀───────── Arc<Status> (atomics, read every frame without locking) ◀────────┘
//! ```
//!
//! A *session* decodes the queue back to back into one ring buffer: while the
//! format stays the same the device stream stays open and the next track starts
//! on the sample after the last one (gapless). The engine reports a new track
//! when the output has actually reached it, not when the decoder did.
//!
//! Network sources are read through a [`StreamCache`]: a seekable file that fills
//! while it plays. Once the current track is fully downloaded (or close to its
//! end) the engine prefetches the track set with [`Command::SetNext`].
//!
//! The realtime callback only touches the ring buffer consumer and atomics: no
//! allocation, no locks, no syscalls.
//!
//! The ring runs at the rate the device will play: the file's own rate when the
//! device supports it, else the decoder resamples (see [`choose_rate`]). Which
//! device, and which mode each device gets, is the engine's call too: the UI
//! hands it the remembered per-device modes and is told what happened.
//!
//! # The life of a seek
//!
//! A seek crosses three threads. The engine silences the output at once, the
//! decoder repositions when it can (which may mean waiting on the network),
//! and the callback lets audio through again only after the decoder says so.
//!
//! 1. [`Command::Seek`] reaches [`Engine::seek`]. If the decoder has exited or
//!    is already on a later track than the output, it can't reposition the
//!    output's track, so [`Engine::restart_at`] starts a new session at the
//!    target instead and the steps below don't happen.
//! 2. The engine calls [`RingCtl::hold`] on the open ring, sets
//!    `Status::buffering`, and records the target in
//!    [`held_seek`](Engine::held_seek). From the next callback on,
//!    [`RingInput::fill_with`] fades out the first few milliseconds (Normal
//!    mode only), throws away whatever is queued and plays silence. With no
//!    ring open yet there is nothing to hold, and the decoder applies the
//!    seek before it queues any audio.
//! 3. [`Session::seek`] queues the request and then raises the session's seek
//!    flag. A decoder blocked on a full ring or a slow read gives up on it
//!    when it sees the flag.
//! 4. On the decode thread, [`Ctx::seek`](decode::Ctx::seek) takes the newest
//!    request. One meant for a track the decoder has left becomes a
//!    [`DecoderMsg::SeekMiss`], and the engine restarts at the target.
//!    Otherwise it repositions the reader and resets the codec. Whether or
//!    not that worked, it then calls [`RingCtl::request_flush`] with the
//!    hold's generation, so the output never stays silent.
//! 5. The callback's [`RingInput::service_flush`] empties the ring and its
//!    markers, rewinds its position and ends the hold, all in one step. The
//!    decoder waits for that acknowledgement before it queues anything, so no
//!    new audio is thrown away with the old.
//! 6. The decoder writes the new `Status::frames_played` and sends
//!    [`DecoderMsg::Seeked`]. It drops decoded frames before the target, and
//!    the callback prebuffers [`PREBUFFER_SECS`](output::PREBUFFER_SECS) before it plays (with a
//!    fade-in in Normal mode).
//! 7. [`Engine::poll_session`] clears `held_seek` if the report carries the
//!    hold's generation, and sends [`Event::Seeked`].
//!
//! `held_seek` is cleared in three places in [`Engine::poll_session`], plus
//! whenever the session stops: when the decoder reports the seek it holds for
//! done (step 7; a report for an earlier seek leaves a later one standing);
//! when the output crosses into the next track, because a hold that's
//! still on record then belongs to a track that has ended; and when the
//! decoder exits with a hold still standing, because nothing would ever
//! release it, so the track restarts at the target.
//!
//! # The life of a track boundary
//!
//! The decoder runs ahead of the output by up to the buffer's length. A track
//! boundary happens on the decode thread first and on the device later, and
//! the engine reports it only when the device gets there.
//!
//! 1. [`Command::SetNext`] reaches [`Engine::set_next`], which passes the
//!    track to [`Session::set_next`] while the decoder is still on the
//!    output's track. Meanwhile [`Engine::poll_fetch`] prefetches the next
//!    file into the cache.
//! 2. At the end of a track, [`Ctx::linger`](decode::Ctx::linger) holds the
//!    decoder until the next track is set or the output is nearly through.
//!    [`Ctx::run`](decode::Ctx::run) then takes the next track under the lock
//!    `Session::set_next` checks, so a choice that arrives later is refused
//!    rather than lost.
//! 3. With the next track's first packet decoded,
//!    [`Ctx::start_track`](decode::Ctx::start_track) publishes its ReplayGain
//!    into `Status::gains`, then [`Ctx::attach`](decode::Ctx::attach) places
//!    it. A track with the ring's rate and layout gets a [`Marker`](output::Marker) at the
//!    sample where it begins, and the device stream carries on. Any other
//!    format ends the ring. The decoder marks it done, waits for the callback
//!    to play it out, and sends a new ring ([`DecoderMsg::Ring`]) once that
//!    holds audio. Either way the decoder sends [`DecoderMsg::Track`] before
//!    it queues the track's audio.
//! 4. Gapless: when [`RingInput::fill_with`] reaches the marker it zeroes
//!    `Status::frames_played`, bumps `Status::track_seq` and switches to the
//!    new track's ReplayGain on that exact sample.
//! 5. [`Engine::poll_session`] sees `track_seq` ahead of its own count,
//!    advances to the new track, forgets the old next track (the UI names the
//!    new one when it hears) and sends [`Event::TrackStarted`] with `gapless`
//!    set through [`Engine::announce`].
//! 6. New ring: [`Engine::open_ring`] waits (briefly) for the device to play
//!    the old ring's last buffer, closes with
//!    [`OutputBackend::close_for_reopen`] so an exclusive device stays held,
//!    opens the new format and announces the track as not gapless.
//! 7. With no next track the decoder marks the ring done and exits. Once the
//!    device has drained it, the engine stops and sends [`Event::Ended`].

// This crate's docs are for its contributors (it isn't published) and are
// built with `--document-private-items`: the walkthroughs above link to the
// private steps they describe.
#![allow(rustdoc::private_intra_doc_links)]

#[cfg(target_os = "linux")]
mod alsa;
mod channels;
#[cfg(target_os = "macos")]
mod coreaudio;
mod decode;
mod device;
mod dither;
mod health;
mod output;
pub mod replaygain;
mod resample;
mod signal;
mod speech;
mod stretch;
pub mod tap;

pub use channels::ChannelChange;
pub use crossbeam_channel::Receiver as EventReceiver;
pub use device::{DeviceEvent, DeviceInfo, DeviceKind, DeviceVolume, PlayingOn};
pub(crate) use output::RingCtl;
pub use output::{OutputBackend, OutputError, RingInput, StreamFormat};
pub use replaygain::{GainConfig, GainMode, ReplayGain};
pub use signal::{BitPerfectStatus, DeviceCaps, GainState, RateRange, SignalPath, describe, khz};
pub(crate) use signal::{adjust, assess, choose_rate};
use streamcache::{CacheKey, StreamCache};

use crossbeam_channel::{Receiver, Select, Sender, TryRecvError, unbounded};
use decode::{DecoderMsg, Session};
use replaygain::{TrackGains, applied_gain};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

// The decoder can be at most `MARKER_CAP` tracks ahead of the output, and both
// write and read the gain table by track number modulo `GAIN_SLOTS`: the table
// must be larger, or the decoder could overwrite the gain of a track still playing.
const _: () = assert!(output::MARKER_CAP < replaygain::GAIN_SLOTS);

/// Start fetching the next track this long before the current one ends, even if
/// the current download hasn't finished.
const PREFETCH_LEAD_SECS: f64 = 30.0;

/// How much DSP the signal is allowed to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackMode {
    /// Software volume, ReplayGain and resampling are allowed.
    #[default]
    Normal,
    /// At unity speed samples reach the device untouched; the device follows
    /// the source rate. Stretching is reported as unavailable for bit-perfect.
    BitPerfect,
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub mode: PlaybackMode,
    /// Decoded audio buffered ahead of the output, in seconds.
    pub buffer_secs: f32,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self { mode: PlaybackMode::Normal, buffer_secs: 2.0 }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TrackSource {
    pub id: String,
    pub url: String,
    /// File extension from the server (`flac`, `m4a`, ...) to speed up probing.
    /// For a transcoded stream, the transcode's format.
    pub suffix: Option<String>,
    /// From the server or library; the file's own tags fill any gaps.
    pub replay_gain: ReplayGain,
    /// The track plays as part of its album (album gain under [`GainMode::Auto`]).
    pub album_context: bool,
    /// The server converts the file on the fly; `None` streams the original.
    pub transcode: Option<Transcode>,
    /// Opaque to the engine and echoed in [`Event::TrackStarted`] / [`Event::Ended`]:
    /// tells two plays of the same track apart (e.g. a queue item id). 0: none.
    pub token: u64,
}

/// A server-side conversion, e.g. AAC at 256 kbps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcode {
    pub format: String,
    pub kbps: u32,
}

impl Transcode {
    /// "AAC 256".
    pub fn label(&self) -> String {
        format!("{} {}", self.format.to_ascii_uppercase(), self.kbps)
    }
}

impl TrackSource {
    /// Original and transcoded copies of a track are cached separately.
    fn cache_key(&self) -> CacheKey {
        match &self.transcode {
            None => CacheKey::original(self.id.clone(), self.suffix.clone()),
            Some(t) => CacheKey::transcode(&self.id, &t.format, t.kbps),
        }
    }

    fn is_local(&self) -> bool {
        self.url.starts_with("file://")
    }
}

#[derive(Debug)]
pub enum Command {
    Play(TrackSource),
    /// Start at a source position, before any audio reaches the device.
    PlayFrom(TrackSource, Duration),
    Pause,
    Resume,
    Stop,
    SetVolume(f32),
    /// Speech speed with pitch kept. Finite values are clamped to 0.5–3.0 in
    /// 0.05 steps; non-finite values are ignored. Flushes and refills from the
    /// current source position through the seek handshake, preserving pause.
    /// Persists across tracks, seeks and new plays until changed again.
    SetSpeed(f32),
    /// Gentle speech compressor, presence EQ and limiter. Off by default.
    /// Uses the seek hold/flush and a 5 ms wet ramp, preserving source time.
    SetVoiceBoost(bool),
    /// Shorten quiet runs before stretching. Off by default. Uses the seek
    /// hold/flush so already queued audio cannot use the previous setting.
    SetSkipSilence(bool),
    /// ReplayGain settings. Applies to the current track at once (with a short
    /// glide) and to every track after it.
    SetGain(GainConfig),
    /// Takes effect immediately: the gain stage is bypassed (after a 15 ms glide
    /// to unity) and the signal-path status is re-judged.
    SetMode(PlaybackMode),
    /// Jump within the current track.
    Seek(Duration),
    /// The track that will play after the current one: prefetched, and played
    /// gaplessly when its format matches. Doesn't change what's playing now.
    SetNext(Option<TrackSource>),
    /// Play through this device (by UID), or `None` to follow the system default.
    /// The current track carries on from where it was.
    SelectDevice(Option<String>),
    /// The modes the user picked per device UID. A device not listed plays
    /// Normal when playback moves to it: bit-perfect takes the device away
    /// from every other app, so it's something to choose, never a surprise.
    DeviceModes(HashMap<String, PlaybackMode>),
    /// Sets the device's own volume, in dB (see [`Event::DeviceVolume`]).
    SetDeviceVolume(f32),
    /// Mutes or unmutes the device itself.
    SetDeviceMute(bool),
    /// Normal mode switches the device to each song's rate (true), or leaves
    /// the device at its own rate and resamples to it (false, the default).
    /// The current track carries on from where it was.
    MatchRate(bool),
    /// Ask for an [`Event::Devices`].
    RefreshDevices,
    Shutdown,
    /// Answers with the track the session's decoder is on (`None`: no
    /// session), so a test can wait for it to move on instead of sleeping.
    #[cfg(test)]
    Decoding(Sender<Option<u64>>),
}

/// Whether another copy can repair a playback failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The file is missing, or its stream could not be fetched.
    Unavailable,
    /// Decode, permission and other failures of an available file.
    Other,
    /// The sound output failed or wouldn't open; the track is fine. When it
    /// ends playback, the track waits paused where it was, and a resume (or
    /// another output) carries on from there.
    Output,
    /// The sound server restarted after a sandboxed app (a Flatpak) started,
    /// and the app can't reach the new one until it starts again: no retry
    /// helps, so none is made. The track waits paused, as for `Output`.
    OutputOutOfReach,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// The output reached a track. `gapless` is true when it followed the previous
    /// track on the next sample without reopening the device. `restart` is true
    /// when the engine started the same track over by itself (device switch, a
    /// seek it couldn't serve in place, the queue changing under it): not a new play.
    TrackStarted {
        track_id: String,
        token: u64,
        format: StreamFormat,
        gapless: bool,
        restart: bool,
    },
    /// The device stream changed, or the mode did; describes what reaches the device.
    SignalPath(SignalPath),
    /// The output devices, and which one playback uses.
    Devices {
        devices: Vec<DeviceInfo>,
        current: Option<String>,
    },
    /// The engine changed mode by itself (device switch or fallback). Not sent for `SetMode`.
    ModeChanged {
        mode: PlaybackMode,
        device: Option<String>,
    },
    /// The device in use went away; playback moved to the system default, in
    /// the mode picked for it if there is one, else in Normal mode.
    DeviceLost {
        name: String,
    },
    /// A device that went away is back; the UI may offer to switch to it.
    DeviceReturned {
        uid: String,
        name: String,
    },
    /// The device's own volume, when Ond holds a device that has one (in
    /// bit-perfect mode); `None` when there's none to set. Sent when it
    /// changes, whoever changed it.
    DeviceVolume(Option<DeviceVolume>),
    /// Which output the music comes out of, or with nothing playing would:
    /// the sound server's word for it on Linux, the device in use elsewhere.
    /// `None` when that can't be known. Sent when it changes, also when the
    /// system moved the music by itself.
    PlayingOn(Option<PlayingOn>),
    /// Playback reached the end of the last queued track.
    Ended {
        track_id: String,
        token: u64,
    },
    /// A seek landed; playback continues from `position_secs` once buffered.
    Seeked {
        track_id: String,
        position_secs: f64,
    },
    Error {
        kind: ErrorKind,
        track_id: Option<String>,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PlayState {
    Stopped = 0,
    Loading = 1,
    Playing = 2,
    Paused = 3,
    /// Playing, but silent until enough audio is queued (after a seek, a track
    /// start or an underrun).
    Buffering = 4,
}

/// Lock-free snapshot the UI polls every frame.
///
/// Three threads write to it: the engine, the output callback and the
/// session's decode thread. Each field says which. Two rules keep them apart:
/// - The engine resets the callback's fields only while no callback runs
///   (after [`OutputBackend::close`], which is synchronous).
/// - The decoder writes only through `Ctx::publish` (in `decode.rs`), which
///   does nothing once the session has been cancelled: a replaced decoder
///   can't reach into its successor's state.
#[derive(Debug, Default)]
pub struct Status {
    /// Engine.
    state: AtomicU8,
    /// Frames the device has actually consumed for the current track.
    /// Callback (advances it, zeroes it at a gapless boundary); engine (zeroes
    /// it on stop and when a format change reopens the device); decoder (sets
    /// it where a seek landed: after the callback has flushed the ring and
    /// before any new audio is queued, so the callback isn't counting then).
    pub(crate) frames_played: AtomicU64,
    /// Current source time as f64 seconds, stored in one atomic so rate and
    /// position cannot be read from different tracks. Callback (from timeline
    /// segments); decoder (after an acknowledged seek, before queuing audio);
    /// engine (zeroes it on stop and when reopening for a new track).
    pub(crate) source_position_bits: AtomicU64,
    /// File duration expressed at the output rate before stretching, or 0
    /// when unknown. Engine. Accessors scale this for source or output time.
    pub(crate) total_frames: AtomicU64,
    /// The output rate of the current track. Engine.
    pub(crate) sample_rate: AtomicU32,
    /// Callback.
    pub(crate) underruns: AtomicU64,
    /// Decoded frames queued ahead of the output (the ring's fill), as of the
    /// last callback. Callback.
    pub(crate) buffered_frames: AtomicU64,
    /// Bytes of the current track on disk (0 when local). Engine.
    pub(crate) fetched_bytes: AtomicU64,
    /// The current track's size in bytes (0 when unknown or local). Engine.
    pub(crate) total_bytes: AtomicU64,
    /// Playback is downloading: the current track (whatever its size, known or
    /// not, as with a transcode) or the next one's prefetch isn't complete. Engine.
    pub(crate) downloading: AtomicBool,
    /// Track boundaries the output has crossed in this session. Callback
    /// (bumps it at each boundary); engine (sets it when a ring opens, resets it on stop).
    pub(crate) track_seq: AtomicU64,
    /// Engine.
    volume_bits: AtomicU32,
    /// Requested speed as f32 bits (0 in a default snapshot means unity).
    /// Engine; the decoder captures it with each seek request.
    speed_bits: AtomicU32,
    /// Requested speech processing. Engine; captured with each seek.
    voice_boost: AtomicBool,
    skip_silence: AtomicBool,
    /// Cumulative removed source seconds heard in this play session. Callback
    /// (timeline segments); engine (new Play). Seeks and internal restarts
    /// retain heard savings, discarding savings in flushed lookahead.
    pub(crate) silence_saved_bits: AtomicU64,
    /// Engine.
    pub(crate) paused: AtomicBool,
    /// The callback is holding or prebuffering. Callback; engine (sets it the
    /// moment it asks for a seek hold, clears it on stop).
    pub(crate) buffering: AtomicBool,
    /// The current mode: read by the output callback (gain bypass). Engine.
    pub(crate) bit_perfect: AtomicBool,
    /// ReplayGain per session track, read by the callback at each boundary.
    /// Decoder (each track's, before its first sample is queued); engine (on a
    /// settings change, when the decoder reports the track, and reset on stop).
    pub(crate) gains: TrackGains,
    /// A copy of what plays, for visuals; idle until something reads it.
    /// Callback writes, the UI reads.
    pub tap: tap::Tap,
}

impl Status {
    pub fn state(&self) -> PlayState {
        match self.state.load(Ordering::Relaxed) {
            1 => PlayState::Loading,
            2 if self.buffering.load(Ordering::Relaxed) => PlayState::Buffering,
            2 => PlayState::Playing,
            3 => PlayState::Paused,
            _ => PlayState::Stopped,
        }
    }

    fn set_state(&self, s: PlayState) {
        self.state.store(s as u8, Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    fn set_volume(&self, v: f32) {
        self.volume_bits.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn mode(&self) -> PlaybackMode {
        if self.bit_perfect.load(Ordering::Relaxed) { PlaybackMode::BitPerfect } else { PlaybackMode::Normal }
    }

    /// Output time in the current track. A seek sets the equivalent output
    /// position at the current speed; callbacks then count device frames.
    pub fn position_secs(&self) -> f64 {
        secs(self.frames_played.load(Ordering::Relaxed), self.sample_rate.load(Ordering::Relaxed))
    }

    pub fn speed(&self) -> f32 {
        let bits = self.speed_bits.load(Ordering::Relaxed);
        if bits == 0 { 1.0 } else { f32::from_bits(bits) }
    }

    pub fn voice_boost(&self) -> bool {
        self.voice_boost.load(Ordering::Relaxed)
    }

    pub fn skip_silence(&self) -> bool {
        self.skip_silence.load(Ordering::Relaxed)
    }

    /// Removed source seconds, independent of speed, accumulated over this
    /// play session (including gapless files and repeated listening after seeks).
    /// New Play/PlayFrom resets this counter; Stop retains the last total.
    pub fn silence_saved_secs(&self) -> f64 {
        f64::from_bits(self.silence_saved_bits.load(Ordering::Relaxed))
    }

    /// Position in the current file's source time, independent of processing
    /// speed and the device rate. Like `position_secs`, this is the end of the
    /// last buffer handed to the device, and freezes while paused or buffering.
    /// At non-unity speed this is nominal source time: pitch-synchronous
    /// overlap can align the waveform within a two-pitch-period (31 ms) window.
    pub fn source_position_secs(&self) -> f64 {
        f64::from_bits(self.source_position_bits.load(Ordering::Relaxed))
    }

    /// Playback is using the network: loading, buffering, or still downloading
    /// the current track or the next one's prefetch. Background work that wants
    /// bandwidth should wait.
    pub fn needs_network(&self) -> bool {
        matches!(self.state(), PlayState::Loading | PlayState::Buffering) || self.downloading.load(Ordering::Relaxed)
    }

    /// Share of the current file downloaded, if the size is known.
    pub fn fetched_fraction(&self) -> Option<f32> {
        let total = self.total_bytes.load(Ordering::Relaxed);
        (total > 0).then(|| self.fetched_bytes.load(Ordering::Relaxed) as f32 / total as f32)
    }

    /// Seconds of decoded audio queued ahead of the output.
    pub fn buffered_secs(&self) -> f64 {
        secs(self.buffered_frames.load(Ordering::Relaxed), self.sample_rate.load(Ordering::Relaxed))
    }

    /// The current track or the next one's prefetch is still downloading.
    pub fn downloading(&self) -> bool {
        self.downloading.load(Ordering::Relaxed)
    }

    /// Times the output ran dry since the engine started.
    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    /// Bytes of the current file on disk and its size (0 when unknown or local).
    pub fn fetched_bytes(&self) -> (u64, u64) {
        (self.fetched_bytes.load(Ordering::Relaxed), self.total_bytes.load(Ordering::Relaxed))
    }

    /// Nominal output duration at the requested speed.
    pub fn duration_secs(&self) -> Option<f64> {
        self.source_duration_secs().map(|duration| duration / self.speed() as f64)
    }

    /// Full file duration in source seconds, or `None` when unknown.
    pub fn source_duration_secs(&self) -> Option<f64> {
        let total = self.total_frames.load(Ordering::Relaxed);
        (total > 0).then(|| secs(total, self.sample_rate.load(Ordering::Relaxed)))
    }

    /// Shows a track at `position` of `duration` seconds in `state`, with
    /// `fetched` of the file downloaded, without an engine stream behind it.
    /// For UI previews only; a running engine overwrites it.
    #[cfg(feature = "preview")]
    pub fn preview(&self, state: PlayState, position: f64, duration: f64, fetched: f32) {
        const RATE: u32 = 44_100;
        let buffering = state == PlayState::Buffering;
        self.set_state(if buffering { PlayState::Playing } else { state });
        self.buffering.store(buffering, Ordering::Relaxed);
        self.sample_rate.store(RATE, Ordering::Relaxed);
        self.frames_played.store((position * RATE as f64) as u64, Ordering::Relaxed);
        self.source_position_bits.store(position.to_bits(), Ordering::Relaxed);
        self.total_frames.store((duration * RATE as f64) as u64, Ordering::Relaxed);
        self.total_bytes.store(1_000_000, Ordering::Relaxed);
        self.fetched_bytes.store((fetched.clamp(0.0, 1.0) * 1_000_000.0) as u64, Ordering::Relaxed);
        self.buffered_frames.store((1.6 * RATE as f64) as u64, Ordering::Relaxed);
        self.downloading.store(fetched < 1.0, Ordering::Relaxed);
    }
}

/// How often the engine checks on playback while something is about to happen
/// that only the callback sees: a track boundary, the end, a stall's end.
const TICK: Duration = Duration::from_millis(10);
/// The longest a format change waits for the old stream's last buffer to play
/// (normally one device period; two of 150 ms over Bluetooth on Linux).
const REOPEN_DRAIN_WAIT: Duration = Duration::from_millis(500);
/// How often it checks while a track simply plays. What the decoder has to say
/// wakes it at once, and a phone with its screen off sleeps in between.
const STEADY_TICK: Duration = Duration::from_millis(200);
/// The longest it sleeps while stopped or paused (it still notices devices
/// coming and going). A command always wakes it at once.
const IDLE_TICK: Duration = Duration::from_millis(250);
/// How often the device's own volume is checked for changes made elsewhere.
const DEVICE_VOLUME_EVERY: Duration = Duration::from_millis(500);
/// How often the output in use is looked at (the backend knows it already).
const PLAYING_ON_EVERY: Duration = Duration::from_millis(200);

/// The next wait after a quiet one: `TICK` while loading or when a track is
/// playing towards something (see [`Engine::imminent`]), `STEADY_TICK` while
/// it simply plays, otherwise doubling up to `IDLE_TICK`, so a stopped engine
/// barely wakes.
fn next_wait(wait: Duration, state: PlayState, imminent: bool) -> Duration {
    match state {
        PlayState::Stopped | PlayState::Paused => (wait * 2).min(IDLE_TICK),
        PlayState::Playing if !imminent => STEADY_TICK,
        _ => TICK,
    }
}

fn secs(frames: u64, rate: u32) -> f64 {
    if rate == 0 { 0.0 } else { frames as f64 / rate as f64 }
}

/// The best output for this platform: native CoreAudio on macOS (device choice,
/// rate switching, exclusive mode), ALSA on Linux (device choice, exclusive
/// hardware access in bit-perfect mode, the sound server otherwise), cpal
/// elsewhere or if CoreAudio can't start.
pub fn default_backend() -> Box<dyn OutputBackend> {
    #[cfg(target_os = "macos")]
    match coreaudio::CoreAudioBackend::new() {
        Ok(b) => return Box::new(b),
        Err(e) => tracing::warn!("CoreAudio output unavailable ({e}); using cpal"),
    }
    #[cfg(target_os = "linux")]
    let backend: Box<dyn OutputBackend> = Box::new(self::alsa::AlsaBackend::new());
    #[cfg(not(target_os = "linux"))]
    let backend: Box<dyn OutputBackend> = Box::new(output::CpalBackend::default());
    backend
}

/// Cloneable handle to a running engine.
#[derive(Clone)]
pub struct EngineHandle {
    commands: Sender<Command>,
    pub events: Receiver<Event>,
    pub status: Arc<Status>,
    /// Disconnects once the engine thread has finished, output closed.
    finished: Receiver<()>,
}

impl EngineHandle {
    pub fn send(&self, cmd: Command) {
        // The engine only goes away on Shutdown; a send after that is a no-op.
        let _ = self.commands.send(cmd);
    }

    /// Stops the engine and waits (up to `wait`) for it to let go of the
    /// output: the backend puts the device back the way it found it, which
    /// can't happen once the process has exited. Calling it again returns at once.
    pub fn shutdown(&self, wait: Duration) {
        self.send(Command::Shutdown);
        let _ = self.finished.recv_timeout(wait);
    }
}

/// Starts the engine thread with the given output backend. Without a cache only
/// `file://` sources play.
pub fn spawn(config: EngineConfig, backend: Box<dyn OutputBackend>, cache: Option<StreamCache>) -> EngineHandle {
    let (cmd_tx, cmd_rx) = unbounded();
    let (ev_tx, ev_rx) = unbounded();
    let status = Arc::new(Status::default());
    status.set_volume(1.0);
    status.bit_perfect.store(config.mode == PlaybackMode::BitPerfect, Ordering::Relaxed);
    let st = status.clone();
    let (finished_tx, finished) = crossbeam_channel::bounded::<()>(0);
    thread::Builder::new()
        .name("audio-engine".into())
        .spawn(move || {
            Engine {
                config,
                backend,
                status: st,
                events: ev_tx,
                cache,
                gain: Arc::default(),
                session: None,
                tracks: Vec::new(),
                out_seq: 0,
                ring: None,
                next: None,
                prefetched: None,
                opening: None,
                held_seek: None,
                opening_at: Duration::ZERO,
                device_modes: HashMap::new(),
                current_device: None,
                known: Vec::new(),
                lost: None,
                restarting: false,
                device_volume: (None, Instant::now()),
                playing_on: (None, Instant::now()),
                recovery: None,
                paused_since: None,
                suspended: false,
            }
            .run(cmd_rx);
            // The engine (and its backend) is gone: the device is released.
            drop(finished_tx);
        })
        .expect("spawn audio engine thread");
    EngineHandle { commands: cmd_tx, events: ev_rx, status, finished }
}

/// A track the current session's decoder has started, by session sequence number.
struct SessionTrack {
    src: TrackSource,
    /// The file's format.
    format: StreamFormat,
    /// What the device plays (after channel mapping and resampling).
    output: StreamFormat,
    /// At the output rate.
    total_frames: Option<u64>,
    /// The source's ReplayGain merged with the file's tags.
    replay_gain: ReplayGain,
    channels: ChannelChange,
}

impl SessionTrack {
    fn gain(&self, cfg: &GainConfig) -> Option<replaygain::AppliedGain> {
        applied_gain(cfg, &self.replay_gain, self.src.album_context)
    }
}

/// The ring currently connected to the device.
struct OpenRing {
    format: StreamFormat,
    ctl: Arc<RingCtl>,
}

/// When to try again after the stream died, one wait per try. The first is
/// nearly at once: the server may be back (or only the stream was lost).
/// Together they cover a sound server's restart; then playback pauses with an
/// error rather than go on trying, and tries again when resumed.
#[cfg(not(test))]
const REOPEN_WAITS: [Duration; 8] = [
    Duration::from_millis(100),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(5),
    Duration::from_secs(5),
    Duration::from_secs(5),
];
#[cfg(test)]
const REOPEN_WAITS: [Duration; 8] = [Duration::from_millis(200); 8];
/// A new stream that has lasted this long ends the count of tries.
const REOPEN_HELD: Duration = Duration::from_secs(10);
/// How long a paused track's stream goes on asking for audio (and playing
/// silence) before it's [suspended](OutputBackend::suspend), so the device
/// can sleep. A pause shorter than this resumes without a wake.
#[cfg(not(test))]
const SUSPEND_AFTER: Duration = Duration::from_secs(5);
#[cfg(test)]
const SUSPEND_AFTER: Duration = Duration::from_millis(300);

/// Getting the output back after its stream died.
struct Recovery {
    tries: usize,
    /// When the last new stream opened.
    opened: Instant,
    /// What to start again, and when: on a resume when there's no time (the
    /// tries ran out). `None` while a try is under way or its stream plays.
    waiting: Option<(Resume, Option<Instant>)>,
}

/// Where to start a track over: from [`Engine::take_position`], or a seek
/// target.
#[derive(Clone)]
struct Resume {
    src: TrackSource,
    at: Duration,
    paused: bool,
    /// The UI has heard this track start, so its new start is a restart.
    announced: bool,
}

struct Engine {
    config: EngineConfig,
    backend: Box<dyn OutputBackend>,
    status: Arc<Status>,
    events: Sender<Event>,
    cache: Option<StreamCache>,
    /// Shared with the decode thread, which sets each new track's gain as it starts.
    gain: Arc<Mutex<GainConfig>>,
    session: Option<Session>,
    /// Indexed by session sequence number.
    tracks: Vec<SessionTrack>,
    /// Sequence number of the track the output is playing.
    out_seq: u64,
    ring: Option<OpenRing>,
    /// What the UI wants after the output's current track.
    next: Option<TrackSource>,
    /// Id of the track already handed to the cache's prefetch slot.
    prefetched: Option<String>,
    /// The track the session started with: what ends if it never produces audio.
    opening: Option<TrackSource>,
    /// A seek the output is holding for, until the decoder reports it done:
    /// the hold's generation and the target.
    held_seek: Option<(u64, Duration)>,
    /// Where the session started (or was last sought to) before its first
    /// track reported in: what a restart while it's still loading picks up.
    opening_at: Duration,
    device_modes: HashMap<String, PlaybackMode>,
    /// UID of the device in use, when the backend can tell.
    current_device: Option<String>,
    /// The last device list seen.
    known: Vec<DeviceInfo>,
    /// A device that disappeared while in use: (uid, name).
    lost: Option<(String, String)>,
    /// The session being started picks up a track that was already playing, so
    /// its start is announced as a restart rather than a new play.
    restarting: bool,
    /// The device volume last reported, and when it was last looked at.
    device_volume: (Option<DeviceVolume>, Instant),
    /// The output last reported, and when it was last looked at.
    playing_on: (Option<PlayingOn>, Instant),
    /// The stream died lately.
    recovery: Option<Recovery>,
    /// Since when the track has been paused with a stream open, or `None`
    /// once the stream is suspended (see [`Engine::suspend_while_paused`]).
    paused_since: Option<Instant>,
    /// The stream is suspended.
    suspended: bool,
}

impl Engine {
    fn run(mut self, commands: Receiver<Command>) {
        let mut wait = TICK;
        loop {
            self.sleep(&commands, wait);
            match commands.try_recv() {
                Ok(Command::Shutdown) | Err(TryRecvError::Disconnected) => break,
                Ok(cmd) => {
                    self.handle(cmd);
                    wait = TICK;
                }
                Err(TryRecvError::Empty) => wait = next_wait(wait, self.status.state(), self.imminent()),
            }
            self.suspend_while_paused();
            self.poll_stream();
            self.poll_session();
            self.poll_fetch();
            self.poll_devices();
            self.poll_device_volume(false);
            self.poll_playing_on();
        }
        self.stop();
        if let Some(cache) = &self.cache {
            cache.cancel_all();
        }
    }

    /// Waits for a command or the decoder, `wait` at most.
    fn sleep(&self, commands: &Receiver<Command>, wait: Duration) {
        let mut select = Select::new();
        select.recv(commands);
        // A finished decoder's channel is closed, which reads as ready for good.
        if let Some(session) = self.session.as_ref().filter(|s| !s.finished()) {
            select.recv(session.msgs());
        }
        let _ = select.ready_timeout(wait);
    }

    /// The output is on its way to something only polling shows, because the
    /// callback can't send anything: the next track, whose first samples are
    /// already queued, the end of the last one, or a stream not open yet.
    fn imminent(&self) -> bool {
        self.ring.is_none() || self.tracks.len() as u64 > self.out_seq + 1 || self.session.as_ref().is_none_or(Session::finished)
    }

    fn handle(&mut self, cmd: Command) {
        // Whatever comes may need the callback (a seek's flush, a resume) or
        // close the stream: it asks for audio again first, and is suspended
        // again once it has been still a while.
        if !matches!(cmd, Command::Pause) {
            self.wake();
        }
        match cmd {
            Command::Play(src) => {
                // A new queue: whatever the old one had lined up doesn't follow this track.
                self.forget_next();
                self.start(src, None);
            }
            Command::PlayFrom(src, at) => {
                self.forget_next();
                self.start(src, Some(at));
            }
            Command::Pause => {
                // Loading too: a pause pressed while a slow server answers must
                // hold once the track opens (`open_ring` respects `paused`).
                if matches!(self.status.state(), PlayState::Loading | PlayState::Playing | PlayState::Buffering) {
                    self.status.paused.store(true, Ordering::Relaxed);
                    self.status.set_state(PlayState::Paused);
                }
            }
            Command::Resume => {
                if self.status.state() == PlayState::Paused {
                    self.status.paused.store(false, Ordering::Relaxed);
                    // Paused while loading: still loading. `open_ring` makes it
                    // Playing once there's a stream.
                    let state = if self.ring.is_some() { PlayState::Playing } else { PlayState::Loading };
                    self.status.set_state(state);
                    // Paused after the output's tries ran out: try it again now.
                    if let Some((_, due @ None)) = self.recovery.as_mut().and_then(|r| r.waiting.as_mut()) {
                        *due = Some(Instant::now());
                    }
                }
            }
            Command::Stop => {
                self.forget_next();
                self.stop();
            }
            Command::SetVolume(v) => {
                let was_full = self.status.volume() >= 1.0;
                self.status.set_volume(v);
                // Leaving or reaching full volume changes whether samples are requantized.
                if was_full != (self.status.volume() >= 1.0) {
                    self.report_signal_path();
                }
            }
            Command::SetGain(cfg) => {
                *self.gain.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
                for seq in self.out_seq..self.tracks.len() as u64 {
                    self.store_gain(seq);
                }
                self.report_signal_path();
            }
            Command::SetMode(m) => {
                // Bit-perfect only where it can mean something (see `DeviceInfo::can_bit_perfect`).
                let in_use = self.current_device.as_ref().and_then(|uid| self.known.iter().find(|d| &d.uid == uid));
                let m = if in_use.is_some_and(|d| !d.can_bit_perfect()) { PlaybackMode::Normal } else { m };
                self.apply_mode(m);
            }
            Command::Seek(to) => self.seek(to),
            Command::SetSpeed(speed) => self.set_speed(speed),
            Command::SetVoiceBoost(enabled) => self.set_speech(enabled, false),
            Command::SetSkipSilence(enabled) => self.set_speech(enabled, true),
            Command::SetNext(next) => self.set_next(next),
            Command::SelectDevice(uid) => match self.backend.select_device(uid.as_deref()) {
                Ok(()) => {
                    self.lost = None;
                    self.device_switched(false);
                    // Chosen but not plugged in (e.g. the saved DAC at startup): offer it when it appears.
                    if let Some(uid) = uid.filter(|u| self.current_device.as_ref() != Some(u)) {
                        self.lost = Some((uid.clone(), uid));
                    }
                }
                Err(e) => {
                    let _ = self.events.send(Event::Error { kind: ErrorKind::Output, track_id: None, message: e.to_string() });
                }
            },
            Command::DeviceModes(modes) => self.device_modes = modes,
            Command::SetDeviceVolume(db) => {
                self.backend.set_device_volume(db);
                self.poll_device_volume(true);
            }
            Command::SetDeviceMute(muted) => {
                self.backend.set_device_mute(muted);
                self.poll_device_volume(true);
            }
            Command::MatchRate(on) => {
                self.backend.set_match_rate(on);
                self.follow_rate();
                self.report_signal_path();
            }
            Command::RefreshDevices => {
                self.known = self.backend.devices();
                self.current_device = self.backend.current_device().map(|d| d.uid);
                self.send_devices();
            }
            Command::Shutdown => unreachable!("handled in run"),
            #[cfg(test)]
            Command::Decoding(reply) => {
                let _ = reply.send(self.session.as_ref().map(Session::decoding));
            }
        }
    }

    fn apply_mode(&mut self, m: PlaybackMode) {
        self.config.mode = m;
        self.status.bit_perfect.store(m == PlaybackMode::BitPerfect, Ordering::Relaxed);
        self.backend.set_mode(m);
        self.follow_rate();
        self.report_signal_path();
    }

    /// The rates the device offers can change with the mode (Normal can leave
    /// the device at its own rate): when the current track would now run at a
    /// different rate, start it over from where it is.
    fn follow_rate(&mut self) {
        let Some((file_rate, channels, rate)) =
            self.ring.as_ref().zip(self.current()).map(|(r, t)| (t.format.sample_rate, r.format.channels, r.format.sample_rate))
        else {
            return;
        };
        let caps = self.backend.device_caps();
        if choose_rate(file_rate, channels, caps.as_ref()) == rate && !self.backend.wants_reopen() {
            return;
        }
        if let Some(at) = self.take_position() {
            self.resume(at);
        }
    }

    /// Starts a new session at `src`, optionally from `start_at`.
    fn start(&mut self, src: TrackSource, start_at: Option<Duration>) {
        self.stop();
        self.status.silence_saved_bits.store(0, Ordering::Relaxed);
        self.begin(src, start_at);
    }

    /// Starts a new session once the old one is stopped.
    fn begin(&mut self, src: TrackSource, start_at: Option<Duration>) {
        self.restarting = false;
        self.status.set_state(PlayState::Loading);
        self.status.paused.store(false, Ordering::Relaxed);
        let caps = self.backend.device_caps();
        self.opening = Some(src.clone());
        self.opening_at = start_at.unwrap_or_default();
        let session = Session::start(src, start_at, self.config.clone(), self.status.clone(), self.cache.clone(), caps, self.gain.clone());
        session.set_next(0, self.next.clone());
        self.session = Some(session);
    }

    fn stop(&mut self) {
        self.recovery = None;
        self.halt(false, Duration::ZERO);
    }

    /// Suspends the stream once the track has been paused with it open for
    /// [`SUSPEND_AFTER`]. The session goes on (a download, the next track's
    /// prefetch) and the ring keeps what it has, so a resume carries on at
    /// once, from the same sample.
    fn suspend_while_paused(&mut self) {
        let idle = self.status.state() == PlayState::Paused && self.ring.is_some() && !self.suspended;
        match self.paused_since {
            Some(since) if idle && since.elapsed() >= SUSPEND_AFTER => {
                self.paused_since = None;
                self.suspended = self.backend.suspend();
                if self.suspended {
                    tracing::debug!("paused a while: the output stops asking for audio");
                }
            }
            Some(_) if idle => {}
            _ => self.paused_since = idle.then(Instant::now),
        }
    }

    /// Starts a suspended stream asking for audio again.
    fn wake(&mut self) {
        if std::mem::take(&mut self.suspended) {
            self.backend.wake();
        }
        self.paused_since = None;
    }

    /// Starts the stream again when it has died, and the track with it.
    fn poll_stream(&mut self) {
        if let Some(recovery) = &mut self.recovery {
            if recovery.waiting.as_ref().is_some_and(|(_, due)| due.is_some_and(|due| Instant::now() >= due)) {
                // Paused or not as it is by now.
                let resume = self.take_position();
                if let Some(recovery) = &mut self.recovery {
                    recovery.waiting = None;
                }
                if let Some(resume) = resume {
                    self.resume(resume);
                }
                return;
            }
            if self.ring.is_some() && recovery.opened.elapsed() >= REOPEN_HELD {
                self.recovery = None;
            }
        }
        if self.ring.is_some() && self.backend.stream_lost() {
            tracing::info!("the output's stream died; opening another");
            self.recover(true, "the sound output stopped".into(), false);
        }
    }

    /// Lets go of a stream that died or wouldn't open, to try again in a
    /// moment. Until then the track is loading (or paused) where it was. After
    /// the last try it pauses there, with `why` as the error, and lets go of
    /// the device: the server may be gone for good, or another app took the
    /// hardware. Nothing else is wrong with the track, so it isn't dropped.
    /// An output [out of reach](ErrorKind::OutputOutOfReach) gets no tries.
    fn recover(&mut self, announced: bool, why: String, out_of_reach: bool) {
        let tries = self.recovery.as_ref().map_or(0, |r| r.tries);
        // A seek it was holding for is where playback was going.
        let sought = self.held_seek.map(|(_, to)| to);
        let Some(mut resume) = self.take_position() else { return self.stop() };
        resume.at = sought.unwrap_or(resume.at);
        resume.announced &= announced;
        let wait = if out_of_reach { None } else { REOPEN_WAITS.get(tries) };
        let total = self.status.total_frames.load(Ordering::Relaxed);
        self.halt(wait.is_some(), resume.at);
        self.status.total_frames.store(total, Ordering::Relaxed);
        let opened = Instant::now();
        let Some(wait) = wait else {
            // The status must already say Paused when a listener wakes on the error.
            resume.paused = true;
            self.status.paused.store(true, Ordering::Relaxed);
            self.status.set_state(PlayState::Paused);
            let track_id = resume.src.id.clone();
            self.recovery = Some(Recovery { tries: 0, opened, waiting: Some((resume, None)) });
            let kind = if out_of_reach { ErrorKind::OutputOutOfReach } else { ErrorKind::Output };
            let _ = self.events.send(Event::Error { kind, track_id: Some(track_id), message: why });
            return;
        };
        self.status.set_state(if resume.paused { PlayState::Paused } else { PlayState::Loading });
        self.recovery = Some(Recovery { tries: tries + 1, opened, waiting: Some((resume, Some(opened + *wait))) });
    }

    /// The position shown while there's no stream to play from it.
    fn show_waiting_at(&self, at: Duration) {
        let (at, rate) = (at.as_secs_f64(), self.status.sample_rate.load(Ordering::Relaxed));
        self.status.source_position_bits.store(at.to_bits(), Ordering::Relaxed);
        self.status.frames_played.store((at / self.status.speed() as f64 * rate as f64) as u64, Ordering::Relaxed);
    }

    /// Stops the session and the stream. With `reopen`, a new session for the
    /// same device follows at once, so the backend may keep exclusive access
    /// (see [`OutputBackend::close_for_reopen`]). If that session never opens a
    /// stream, it ends in a plain [`stop`](Self::stop), which lets go.
    /// The position shown is `at` from here until the next stream's: it's
    /// never zero in between, or an app saving it then would lose the place.
    fn halt(&mut self, reopen: bool, at: Duration) {
        self.held_seek = None;
        self.opening = None;
        // From here on the old decode thread leaves `Status` alone (it may
        // still be winding down).
        if let Some(s) = self.session.take() {
            s.cancel();
        }
        // Synchronous: no callback runs after this. With the decoder silenced
        // too, the counters below stay reset.
        self.suspended = false;
        if reopen {
            self.backend.close_for_reopen();
        } else {
            self.backend.close();
        }
        self.ring = None;
        self.tracks.clear();
        self.out_seq = 0;
        self.status.set_state(PlayState::Stopped);
        self.status.track_seq.store(0, Ordering::Relaxed);
        self.show_waiting_at(at);
        self.status.total_frames.store(0, Ordering::Relaxed);
        self.status.fetched_bytes.store(0, Ordering::Relaxed);
        self.status.total_bytes.store(0, Ordering::Relaxed);
        self.status.downloading.store(false, Ordering::Relaxed);
        self.status.buffering.store(false, Ordering::Relaxed);
        self.status.gains.reset();
    }

    /// Publishes track `seq`'s ReplayGain for the callback (1.0 when off).
    fn store_gain(&self, seq: u64) {
        let Some(t) = self.tracks.get(seq as usize) else { return };
        let cfg = *self.gain.lock().unwrap_or_else(|e| e.into_inner());
        self.status.gains.set(seq, t.gain(&cfg).map_or(1.0, |g| g.linear));
    }

    fn current(&self) -> Option<&SessionTrack> {
        self.tracks.get(self.out_seq as usize)
    }

    fn set_speech(&mut self, enabled: bool, silence: bool) {
        self.poll_session();
        let setting = if silence { &self.status.skip_silence } else { &self.status.voice_boost };
        if setting.swap(enabled, Ordering::Relaxed) == enabled {
            return;
        }
        let at = self.held_seek.map(|(_, to)| to).or_else(|| self.take_position().map(|r| r.at));
        if let Some(at) = at {
            self.seek(at);
        }
        self.report_signal_path();
    }

    fn set_speed(&mut self, speed: f32) {
        if !speed.is_finite() {
            return;
        }
        let speed = (speed.clamp(0.5, 3.0) * 20.0).round() / 20.0;
        if speed == self.status.speed() {
            return;
        }
        // Bring the engine's track up to date before choosing the source time.
        self.poll_session();
        let at = self.held_seek.map(|(_, to)| to).or_else(|| self.take_position().map(|r| r.at));
        self.status.speed_bits.store(speed.to_bits(), Ordering::Relaxed);
        if let Some(at) = at {
            self.seek(at);
        }
        self.report_signal_path();
    }

    fn seek(&mut self, to: Duration) {
        if let Some((resume, _)) = self.recovery.as_mut().and_then(|r| r.waiting.as_mut()) {
            // Nothing is open: the next try starts there.
            resume.at = to;
            let track_id = resume.src.id.clone();
            self.show_waiting_at(to);
            let _ = self.events.send(Event::Seeked { track_id, position_secs: to.as_secs_f64() });
            return;
        }
        let Some(session) = &self.session else { return };
        // The decoder can only reposition the track it's on. Once it has exited
        // (the queue's last track is fully decoded, or the next one failed) or
        // moved on to opening the next track, nothing would release a hold:
        // start the output's track over at the target instead.
        if session.finished() || session.decoding() != self.out_seq {
            if let Some(src) = self.current().map(|t| t.src.clone()) {
                self.restart_at(src, to);
            }
            return;
        }
        if self.current().is_none() {
            // Still loading: the decoder applies this before any audio, and a
            // restart before then should start here too.
            self.opening_at = to;
        }
        // Silence the output now; the decoder releases it once it has repositioned.
        let hold = self.ring.as_ref().map_or(0, |r| r.ctl.hold());
        if hold > 0 {
            self.status.buffering.store(true, Ordering::Relaxed);
            self.held_seek = Some((hold, to));
        }
        session.seek(self.out_seq, to, hold);
    }

    /// Records what the UI wants after the output's track and gets it to the
    /// decoder, which may already be past the point where it could change course.
    ///
    /// | Decoder | What it moved on to, against `next` | Outcome |
    /// |---|---|---|
    /// | no session | n/a | kept for the next session's start |
    /// | still on the output's track | n/a | it takes `next` (`None` clears its choice) |
    /// | exited without moving on | n/a | handed over and never read; [`Event::Ended`] follows and the UI starts the next track |
    /// | moved on (a reported track, else the one it was last told) | the same track (id and token) | nothing to do |
    /// | moved on | another track, or `next` is `None` | the output's track restarts where it is (if playing or paused), so the decoder can follow `next` |
    ///
    /// A different track than the one handed to the cache also resets the
    /// prefetch, so [`poll_fetch`](Self::poll_fetch) starts the new one.
    fn set_next(&mut self, next: Option<TrackSource>) {
        if next.as_ref().map(|n| &n.id) != self.prefetched.as_ref() {
            self.prefetched = None;
        }
        let before = std::mem::replace(&mut self.next, next.clone());
        let Some(session) = &self.session else { return };
        let after = self.out_seq;
        let queued = self.tracks.get(after as usize + 1).map(|t| &t.src);
        // The decoder is still on the output's track (decoding it, or waiting at
        // its end): it takes this as what follows. (A decoder that has exited
        // takes nothing; `Ended` follows and the UI starts the next track itself.)
        if queued.is_none() && session.set_next(after, next.clone()) {
            return;
        }
        // It moved on: to the track it has reported, or, until that track's first
        // audio, to the one it was last told about.
        let queued = queued.or(before.as_ref());
        let same = |a: &TrackSource, b: &TrackSource| a.id == b.id && a.token == b.token;
        if queued.zip(next.as_ref()).is_some_and(|(q, n)| same(q, n)) {
            return;
        }
        // It moved on to a track that's no longer next (the queue changed in the
        // last few seconds of the track). Restart the current track where it is.
        if let Some(resume) = self.take_position() {
            self.resume(resume);
        }
    }

    /// The UI's next track no longer applies (a new queue, or stopped).
    fn forget_next(&mut self) {
        self.next = None;
        self.prefetched = None;
    }

    /// The current track and position, if something is playing, paused or
    /// loading. A track still loading has no audio yet: it's the one being
    /// opened, at the position the session was asked to start from.
    fn take_position(&self) -> Option<Resume> {
        let state = self.status.state();
        if let Some((resume, _)) = self.recovery.as_ref().and_then(|r| r.waiting.as_ref()) {
            return Some(Resume { paused: state == PlayState::Paused, ..resume.clone() });
        }
        if self.session.is_none() || state == PlayState::Stopped {
            return None;
        }
        let paused = state == PlayState::Paused;
        if let Some(t) = self.current() {
            let at = Duration::from_secs_f64(self.status.source_position_secs());
            // Decoded but with no stream yet (its first one wouldn't open), the
            // UI hasn't heard of it either.
            let announced = self.ring.is_some() || self.restarting;
            return Some(Resume { src: t.src.clone(), at, paused, announced });
        }
        // The UI hasn't heard this track start, unless this session is itself
        // a restart of one it has.
        let src = self.opening.clone()?;
        Some(Resume { src, at: self.opening_at, paused, announced: self.restarting })
    }

    /// Starts `src` over at `to`, staying paused if playback was paused.
    fn restart_at(&mut self, src: TrackSource, to: Duration) {
        let paused = self.status.state() == PlayState::Paused;
        let track_id = src.id.clone();
        self.resume(Resume { src, at: to, paused, announced: true });
        // The new session's own report would arrive before it knows its track.
        let _ = self.events.send(Event::Seeked { track_id, position_secs: to.as_secs_f64() });
    }

    /// Restarts at a position from [`take_position`](Self::take_position), keeping pause.
    /// The device stays claimed for the reopen.
    fn resume(&mut self, Resume { src, at, paused, announced }: Resume) {
        self.halt(true, at);
        self.begin(src, Some(at));
        self.restarting = announced;
        if paused {
            self.status.paused.store(true, Ordering::Relaxed);
            self.status.set_state(PlayState::Paused);
        }
    }

    /// Playback moved to another device: pick its mode and carry on where we were.
    /// The mode is the one the user picked for that device, else Normal; with
    /// no device at all, Normal for a `fallback` (the device in use went away).
    fn device_switched(&mut self, fallback: bool) {
        let resume = self.take_position();
        self.stop();
        self.known = self.backend.devices();
        let info = self.backend.current_device();
        self.current_device = info.as_ref().map(|d| d.uid.clone());
        let mode = match &info {
            Some(d) if !d.can_bit_perfect() => PlaybackMode::Normal,
            Some(d) => self.device_modes.get(&d.uid).copied().unwrap_or(PlaybackMode::Normal),
            None if fallback => PlaybackMode::Normal,
            None => self.config.mode,
        };
        if mode != self.config.mode {
            self.apply_mode(mode);
            let _ = self.events.send(Event::ModeChanged { mode, device: self.current_device.clone() });
        } else {
            self.backend.set_mode(mode);
        }
        self.send_devices();
        if let Some(r) = resume {
            self.resume(r);
        }
    }

    fn send_devices(&self) {
        let _ = self.events.send(Event::Devices { devices: self.known.clone(), current: self.current_device.clone() });
    }

    /// Reacts to devices coming and going.
    fn poll_devices(&mut self) {
        let events = self.backend.poll_device_events();
        if events.is_empty() {
            return;
        }
        let devices = self.backend.devices();
        let current = self.current_device.clone();
        let gone = current.as_ref().filter(|uid| !devices.iter().any(|d| &d.uid == *uid));
        if let Some(uid) = gone {
            let name = self.known.iter().find(|d| &d.uid == uid).map_or_else(|| uid.clone(), |d| d.name.clone());
            tracing::warn!("output device {name} went away; falling back to the system default");
            self.lost = Some((uid.clone(), name.clone()));
            let _ = self.backend.select_device(None);
            let _ = self.events.send(Event::DeviceLost { name });
            self.device_switched(true);
        } else if events.contains(&DeviceEvent::DefaultChanged)
            // Where a new stream would go, not where the open one is (it stays put).
            && self.backend.target_device().map(|d| d.uid) != current
        {
            // Following the default and it moved (e.g. headphones plugged in).
            self.device_switched(false);
        } else {
            self.known = devices.clone();
            self.send_devices();
        }
        if let Some((uid, _)) = self.lost.clone()
            && let Some(back) = devices.iter().find(|d| d.uid == uid)
        {
            self.lost = None;
            // Nothing to offer when playback is there already: the default followed
            // it back, or it only dropped out for a moment (Bluetooth can, when the
            // mode changes).
            if self.current_device.as_ref() != Some(&uid) {
                let _ = self.events.send(Event::DeviceReturned { uid, name: back.name.clone() });
            }
        }
    }

    /// Describes the path from the current track to the device.
    /// Reports the device's own volume when it changed: at once with `now`
    /// (after a stream or the mode changed, or we set it), else a few times a
    /// second (the system or the device's buttons can change it too).
    fn poll_device_volume(&mut self, now: bool) {
        if !now && self.device_volume.1.elapsed() < DEVICE_VOLUME_EVERY {
            return;
        }
        let volume = self.backend.device_volume();
        self.device_volume.1 = Instant::now();
        if volume != self.device_volume.0 {
            self.device_volume.0 = volume;
            let _ = self.events.send(Event::DeviceVolume(volume));
        }
    }

    /// Reports where the music comes out, when that has changed.
    fn poll_playing_on(&mut self) {
        if self.playing_on.1.elapsed() < PLAYING_ON_EVERY {
            return;
        }
        self.playing_on.1 = Instant::now();
        // On Linux the devices are sound cards, and which of them the server
        // plays on is a guess. Elsewhere the device in use is what's heard.
        let in_use = || {
            let uid = self.current_device.as_ref().filter(|_| !cfg!(target_os = "linux"))?;
            self.known.iter().find(|d| &d.uid == uid).map(|d| PlayingOn { name: d.name.clone(), kind: d.kind })
        };
        let on = self.backend.playing_on().or_else(in_use);
        if on != self.playing_on.0 {
            self.playing_on.0 = on.clone();
            let _ = self.events.send(Event::PlayingOn(on));
            if self.ring.is_some() && self.backend.wants_reopen() {
                // A seek it was holding for is where playback was going.
                let sought = self.held_seek.map(|(_, to)| to);
                if let Some(mut resume) = self.take_position() {
                    resume.at = sought.unwrap_or(resume.at);
                    self.resume(resume);
                }
            }
        }
    }

    fn report_signal_path(&mut self) {
        let (Some(ring), Some(track)) = (self.ring.as_ref(), self.current()) else { return };
        let (source, device_rate) = (track.format, ring.format.sample_rate);
        let channels = track.channels;
        let transcoded = track.src.transcode.as_ref().map(Transcode::label);
        let gain_cfg = *self.gain.lock().unwrap_or_else(|e| e.into_inner());
        let gain = match track.gain(&gain_cfg) {
            None => GainState::Off,
            Some(_) if self.config.mode == PlaybackMode::BitPerfect => GainState::Bypassed,
            Some(g) => GainState::Applied(g),
        };
        let caps = self.backend.device_caps();
        // Judged on what reaches the device channel-wise; the mapping itself is folded in below.
        let sent = StreamFormat { channels: ring.format.channels, ..source };
        let stretched = self.status.speed() != 1.0;
        let speech = self.status.voice_boost() || self.status.skip_silence();
        let bit_perfect = if speech && self.config.mode == PlaybackMode::BitPerfect {
            BitPerfectStatus::Unavailable { reason: "speech processing".into(), device_limit: false }
        } else if stretched && self.config.mode == PlaybackMode::BitPerfect {
            BitPerfectStatus::Unavailable { reason: format!("speed {}×", self.status.speed()), device_limit: false }
        } else {
            adjust(assess(self.config.mode, &sent, device_rate, caps.as_ref()), channels, transcoded.as_deref())
        };
        // The integer format actually in use: what the callback dithers to.
        let device_bits = caps.as_ref().and_then(|c| c.active_bits);
        let resampled = device_rate != source.sample_rate;
        // Software volume changes samples too, outside bit-perfect mode.
        let volume = self.config.mode == PlaybackMode::Normal && self.status.volume() < 1.0;
        // The same rule the callback applies to what it plays.
        let treatment = dither::Treatment {
            processed: speech || stretched || resampled || matches!(channels, ChannelChange::Downmix { .. }),
            gained: matches!(gain, GainState::Applied(g) if g.linear != 1.0) || volume,
            source_bits: source.bits_per_sample,
        };
        let dithered = dither::needs_dither(device_bits, treatment);
        let path = SignalPath {
            output: self.backend.name().to_owned(),
            source,
            device_rate,
            device_bits,
            resampled,
            dithered,
            bit_perfect,
            channels,
            gain,
            transcoded,
        };
        let _ = self.events.send(Event::SignalPath(path));
        // A new stream or mode can bring a device volume, or take it away.
        self.poll_device_volume(true);
    }

    /// Publishes download progress and starts the next track's prefetch when it's time.
    fn poll_fetch(&mut self) {
        let progress = match (&self.cache, self.current().map(|t| &t.src)) {
            (Some(cache), Some(src)) if !src.is_local() => cache.progress(&src.cache_key()),
            _ => None,
        };
        let downloading = self.network_in_use(progress.as_ref());
        self.status.downloading.store(downloading, Ordering::Relaxed);
        let Some(cache) = &self.cache else { return };
        let Some(src) = self.current().map(|t| &t.src) else { return };
        if src.is_local() {
            return;
        }
        if let Some(pr) = progress {
            self.status.fetched_bytes.store(pr.downloaded, Ordering::Relaxed);
            self.status.total_bytes.store(pr.len.unwrap_or(0), Ordering::Relaxed);
        }

        let Some(next) = &self.next else { return };
        if next.is_local() || self.prefetched.as_ref() == Some(&next.id) {
            return;
        }
        let near_end =
            self.status.source_duration_secs().is_some_and(|d| (d - self.status.source_position_secs()) / self.status.speed() as f64 <= PREFETCH_LEAD_SECS);
        if progress.is_some_and(|p| p.complete) || near_end {
            cache.prefetch(&next.cache_key(), &next.url);
            self.prefetched = Some(next.id.clone());
        }
    }

    /// The current track's stream (whose `progress` the caller already has) or
    /// the next one's prefetch is still downloading.
    fn network_in_use(&self, progress: Option<&streamcache::Progress>) -> bool {
        let Some(cache) = &self.cache else { return false };
        let incomplete = |src: &TrackSource| !src.is_local() && cache.progress(&src.cache_key()).is_none_or(|p| !p.complete);
        let current = self.session.is_some() && self.current().is_some_and(|t| !t.src.is_local() && progress.is_none_or(|p| !p.complete));
        let prefetch = self.prefetched.is_some() && self.next.as_ref().is_some_and(incomplete);
        current || prefetch
    }

    fn poll_session(&mut self) {
        // Read before draining messages: anything the thread sent before exiting is then seen below.
        let finished = self.session.as_ref().is_some_and(Session::finished);
        while let Some(msg) = self.session.as_ref().and_then(Session::try_msg) {
            match msg {
                DecoderMsg::Track { seq, src, format, output, total_frames, replay_gain, channels } => {
                    debug_assert_eq!(seq as usize, self.tracks.len());
                    self.tracks.push(SessionTrack { src, format, output, total_frames, replay_gain, channels });
                    // The decoder set it already; this catches a settings change it raced with.
                    self.store_gain(seq);
                }
                DecoderMsg::Ring { format, input, first_seq } => {
                    if !self.open_ring(format, input, first_seq) {
                        return;
                    }
                }
                DecoderMsg::Seeked { seq, position_secs, hold } => {
                    // Only the seek being held for ends the hold. One the decoder
                    // finished before a newer seek came in (a seek past the end,
                    // after which it exits without reading the next) must leave
                    // the newer one on record: the callback is still holding for
                    // it, and the restart below is all that would release it.
                    if self.held_seek.is_some_and(|(held, _)| hold >= held) {
                        self.held_seek = None;
                    }
                    if let Some(t) = self.tracks.get(seq as usize) {
                        let track_id = t.src.id.clone();
                        let _ = self.events.send(Event::Seeked { track_id, position_secs });
                    }
                }
                DecoderMsg::SeekMiss { seq, to } => {
                    if let Some(src) = self.tracks.get(seq as usize).map(|t| t.src.clone()) {
                        self.restart_at(src, to);
                    }
                    return;
                }
                DecoderMsg::Error { seq, track_id, kind, message } => {
                    let _ = self.events.send(Event::Error { kind, track_id: Some(track_id), message });
                    // A later track failing lets the current one play out; anything else stops.
                    if self.ring.is_none() || seq <= self.out_seq {
                        self.stop();
                        return;
                    }
                }
            }
        }

        // The decoder exited just as a seek went in (it had finished the last
        // track), so nothing will release the output: start over at the target.
        if finished && let Some((_, to)) = self.held_seek.take() {
            if let Some(src) = self.current().map(|t| t.src.clone()) {
                self.restart_at(src, to);
            }
            return;
        }

        // Track boundaries the callback has played past. The decoder reports a
        // track before queuing its audio, but the callback can cross into it
        // between the messages being drained above and this load: such a track is
        // announced on the next poll, once its report is in.
        let crossed = self.status.track_seq.load(Ordering::Acquire);
        let mut advanced = false;
        while self.out_seq < crossed && (self.out_seq as usize + 1) < self.tracks.len() {
            self.out_seq += 1;
            advanced = true;
            // The output can't cross while it holds for a seek: one still on
            // record is stale (it ended its track), and must not restart this one.
            self.held_seek = None;
            // The UI names the new next once it hears about this track.
            self.forget_next();
            self.announce(true);
        }
        if advanced {
            // Same device format, but the gain, transcode or channel layout may differ.
            self.report_signal_path();
        }

        if self.session.is_some() && finished && (self.ring.is_none() || self.backend.drained()) {
            // A session that never produced audio (an empty file) ends too, as its first track.
            let ended = self.current().map(|t| &t.src).or(self.opening.as_ref()).map(|s| (s.id.clone(), s.token));
            self.stop();
            if let Some((track_id, token)) = ended {
                let _ = self.events.send(Event::Ended { track_id, token });
            }
        }
    }

    /// Connects a new ring to the device. Returns false if the session was stopped.
    fn open_ring(&mut self, format: StreamFormat, input: RingInput, first_seq: u64) -> bool {
        let ctl = input.ctl.clone();
        let reopened = self.ring.is_some();
        if reopened {
            // The decoder only sends a new ring once the old one is empty, but
            // the device may not have played the callback's last buffer yet:
            // closing now would cut the end of the old track. (Bounded: a pause
            // pressed just now keeps the callback from reporting it.)
            let deadline = Instant::now() + REOPEN_DRAIN_WAIT;
            while !self.backend.drained() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(1));
            }
        }
        // Close first so the old callback can't touch the counters set below.
        // (The device itself may stay claimed: it's reopened right away.)
        self.suspended = false;
        self.backend.close_for_reopen();
        self.out_seq = first_seq;
        self.status.track_seq.store(first_seq, Ordering::Release);
        if reopened {
            // The new ring starts on a new track. (A first ring keeps the
            // position a session started at, set by the decoder's seek.)
            self.status.frames_played.store(0, Ordering::Relaxed);
            self.status.source_position_bits.store(0, Ordering::Relaxed);
            // As at a gapless boundary: the track that was next is playing
            // now, and the UI names the new next once it hears about it.
            self.forget_next();
        }
        self.status.sample_rate.store(format.sample_rate, Ordering::Relaxed);
        if !reopened && !self.status.paused.load(Ordering::Relaxed) {
            self.status.set_state(PlayState::Playing);
        }
        if self.current_device.is_none() {
            self.current_device = self.backend.current_device().map(|d| d.uid);
        }
        match self.backend.open(format, input, self.status.clone()) {
            Ok(()) => {
                self.ring = Some(OpenRing { format, ctl });
                if let Some(recovery) = &mut self.recovery {
                    recovery.opened = Instant::now();
                }
                self.announce(false);
                self.report_signal_path();
                true
            }
            // A format the device can't take won't change by waiting.
            Err(e) if self.recovery.is_some() || !matches!(e, OutputError::Unsupported { .. }) => {
                // The server may not be back yet, or be restarting just as a
                // track starts.
                tracing::info!("opening the output again: {e}");
                self.recover(!reopened, e.to_string(), matches!(e, OutputError::OutOfReach));
                false
            }
            Err(e) => {
                let track_id = self.current().map(|t| t.src.id.clone()).or_else(|| self.opening.as_ref().map(|s| s.id.clone()));
                let _ = self.events.send(Event::Error { kind: ErrorKind::Output, track_id, message: e.to_string() });
                self.stop();
                false
            }
        }
    }

    /// Publishes the output's current track.
    fn announce(&mut self, gapless: bool) {
        let Some(t) = self.current() else { return };
        let (track_id, token, format, total, rate) = (t.src.id.clone(), t.src.token, t.format, t.total_frames, t.output.sample_rate);
        self.status.total_frames.store(total.unwrap_or(0), Ordering::Relaxed);
        self.status.sample_rate.store(rate, Ordering::Relaxed);
        // Only the first announcement of a restarted session is a restart, and only
        // if it's the track that was restarted (not the next one, when that had no audio left).
        let restarted = self.opening.as_ref().is_some_and(|o| o.id == t.src.id && o.token == t.src.token);
        let restart = !gapless && std::mem::take(&mut self.restarting) && restarted;
        let _ = self.events.send(Event::TrackStarted { track_id, token, format, gapless, restart });
    }
}

#[cfg(test)]
mod tests;
