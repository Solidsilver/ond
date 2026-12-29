//! Output backends. The engine hands each one a [`RingInput`]; the backend's
//! realtime callback drains it through [`RingInput::fill`].
//!
//! [`CpalBackend`] works everywhere (shared mode). On macOS the native
//! CoreAudio backend (`coreaudio`) adds device choice, rate switching, hog
//! mode and integer formats. On Linux the ALSA backend (`alsa`) adds device
//! choice and exclusive hardware access in bit-perfect mode, and plays
//! through the sound server with cpal otherwise. See [`crate::default_backend`].

use crate::device::{DeviceEvent, DeviceInfo, PlayingOn};
use crate::dither::{Tpdf, Treatment, needs_dither};
use crate::health::Health;
use crate::signal::{DeviceCaps, RateRange};
use crate::{PlaybackMode, Status};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use crossbeam_channel::{Sender, bounded};
use rtrb::Consumer;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Software volume changes glide over this long instead of jumping (no zipper noise).
const GAIN_RAMP_SECS: f32 = 0.015;
/// Fade applied to the audio cut off by a seek, in Normal mode only.
const SEEK_FADE_SECS: f32 = 0.004;
/// After a seek, a track start or an underrun, output stays silent until this
/// much audio is queued (or the input ends first).
pub(crate) const PREBUFFER_SECS: f32 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    pub sample_rate: u32,
    pub channels: u16,
    /// Source bit depth when the codec reports one (FLAC, ALAC, PCM).
    pub bits_per_sample: Option<u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error("no output device")]
    NoDevice,
    #[error("device does not support {channels}ch @ {rate} Hz")]
    Unsupported { rate: u32, channels: u16 },
    #[error("audio device: {0}")]
    Device(String),
    /// See [`ErrorKind::OutputOutOfReach`](crate::ErrorKind::OutputOutOfReach).
    #[error("the sound server restarted, and can't be reached until the app starts again")]
    OutOfReach,
}

/// Control shared between the decoder, the engine and the realtime callback of
/// one ring. Everything is atomics so the callback never blocks.
///
/// Seeking uses two handshakes:
/// - *hold*: the engine bumps `hold_gen` the moment a seek is requested. While
///   `hold_gen > released_gen` the callback plays silence and discards whatever
///   is queued, so stale audio stops immediately even if the decoder's seek is
///   stuck on the network.
/// - *flush*: once the decoder has repositioned, it asks the callback to drop
///   the ring and reset its position counters, and releases the hold in the same
///   step (`pending_release` becomes `released_gen` when the flush is serviced).
#[derive(Debug, Default)]
pub(crate) struct RingCtl {
    hold_gen: AtomicU64,
    released_gen: AtomicU64,
    pending_release: AtomicU64,
    flush_requested: AtomicU64,
    flush_acked: AtomicU64,
}

impl RingCtl {
    /// Starts holding; returns the generation the decoder must release.
    pub(crate) fn hold(&self) -> u64 {
        self.hold_gen.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(crate) fn holding(&self) -> bool {
        self.hold_gen.load(Ordering::Acquire) > self.released_gen.load(Ordering::Acquire)
    }

    /// Asks the callback to empty the ring; releases holds up to `release`.
    pub(crate) fn request_flush(&self, release: u64) -> u64 {
        self.pending_release.fetch_max(release, Ordering::AcqRel);
        self.flush_requested.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(crate) fn flushed(&self, generation: u64) -> bool {
        self.flush_acked.load(Ordering::Acquire) >= generation
    }

    /// The decoder has asked for a flush the callback hasn't serviced yet.
    #[cfg(test)]
    pub(crate) fn flush_pending(&self) -> bool {
        self.flush_requested.load(Ordering::Acquire) > self.flush_acked.load(Ordering::Acquire)
    }
}

/// Where the next track begins in a ring, and what the callback needs to know
/// about it from its first sample on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Marker {
    /// Sample position (since the ring started or was last flushed).
    pub(crate) at: u64,
    /// The track's bit depth, when it has one: tracks of different depths
    /// share a ring (it only needs the same rate and layout), and whether
    /// one needs dither depends on its own depth.
    pub(crate) source_bits: Option<u32>,
}

/// A linear piece of source time beside the sample ring. Positions are samples
/// in the ring and frames in the file, so channel mapping never changes time.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Segment {
    pub(crate) at: u64,
    pub(crate) source_frame: f64,
    pub(crate) source_rate: u32,
    pub(crate) ratio: f64,
    pub(crate) processed: bool,
    pub(crate) skip_silence: bool,
    pub(crate) silence_saved: f64,
}

/// Track boundaries a ring can hold at once. The decoder waits for room once
/// it is this many tracks ahead of the output. (Must stay below
/// [`crate::replaygain::GAIN_SLOTS`]: the gain table is indexed by track number
/// modulo its size, so the decoder may not get a whole table ahead.)
pub(crate) const MARKER_CAP: usize = 16;

/// What a backend reads from: interleaved f32 samples, track-boundary markers
/// and the state the realtime callback keeps between calls. Opaque outside
/// this crate: a backend elsewhere (a test's) only passes it along.
pub struct RingInput {
    pub(crate) samples: Consumer<f32>,
    /// Where the next tracks begin. Pushed by the decoder when it continues gaplessly.
    pub(crate) markers: Consumer<Marker>,
    segments: Option<Consumer<Segment>>,
    segment: Option<Segment>,
    /// Set by the decoder after its last push; starvation after this is the end, not an underrun.
    pub(crate) input_done: Arc<AtomicBool>,
    pub(crate) ctl: Arc<RingCtl>,
    /// Samples consumed since the ring started or was last flushed.
    pos: u64,
    /// Current volume gain (ramps toward the volume).
    gain: f32,
    /// Current ReplayGain factor: jumps to the next track's value on its first
    /// sample, glides when the setting changes mid-track. Multiplied with `gain`.
    rg: f32,
    /// Silent until enough audio is queued.
    buffering: bool,
    /// Hold generation whose fade-out has been played.
    faded: u64,
    /// Bit depth of the track playing, when it has one (lossy codecs don't).
    /// Set from each track's [`Marker`] as the output crosses into it.
    source_bits: Option<u32>,
    /// The decoder recomputes this ring's samples (resamples or downmixes):
    /// the same for every track in it.
    processed: bool,
}

impl std::fmt::Debug for RingInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingInput").field("queued", &self.samples.slots()).field("pos", &self.pos).finish_non_exhaustive()
    }
}

impl RingInput {
    pub(crate) fn new(samples: Consumer<f32>, markers: Consumer<Marker>, input_done: Arc<AtomicBool>, ctl: Arc<RingCtl>) -> Self {
        Self {
            samples,
            markers,
            segments: None,
            segment: None,
            input_done,
            ctl,
            pos: 0,
            gain: 1.0,
            rg: 1.0,
            buffering: true,
            faded: 0,
            source_bits: None,
            processed: false,
        }
    }

    pub(crate) fn with_timeline(mut self, segments: Consumer<Segment>) -> Self {
        self.segments = Some(segments);
        self
    }

    /// Takes the timeline out, so a test can hold a segment's publication to
    /// `Status` back until it wants it (see the format-change savings test).
    #[cfg(test)]
    pub(crate) fn hold_timeline(&mut self) -> Option<Consumer<Segment>> {
        self.segments.take()
    }

    #[cfg(test)]
    pub(crate) fn resume_timeline(&mut self, segments: Consumer<Segment>) {
        self.segments = Some(segments);
    }

    /// Describes what's in the ring, for the dither decision: the first
    /// track's bit depth (later tracks bring theirs in their [`Marker`]), and
    /// whether the decoder recomputes the samples (resamples or downmixes).
    pub(crate) fn with_source(mut self, first_bits: Option<u32>, processed: bool) -> Self {
        self.source_bits = first_bits;
        self.processed = processed;
        self
    }

    /// Whether what plays now may be off a `device_bits`-bit integer grid and
    /// need requantizing, by the rule in `dither::needs_dither`.
    #[cfg(test)]
    pub(crate) fn needs_dither(&self, device_bits: u32) -> bool {
        needs_dither(Some(device_bits), self.treatment(self.gain * self.rg != 1.0))
    }

    fn treatment(&self, gained: bool) -> Treatment {
        Treatment { processed: self.processed || self.segment.is_some_and(|s| s.processed), gained, source_bits: self.source_bits }
    }

    /// The realtime path for an integer device seen through a float stream:
    /// [`fill`](Self::fill), requantizing with TPDF dither to `device_bits`
    /// each stretch that needs it (a gain ramp, a track of another depth:
    /// one buffer can hold both kinds). With `device_bits` `None` (float
    /// device) samples pass through untouched.
    pub(crate) fn fill_for_device(
        &mut self,
        out: &mut [f32],
        channels: usize,
        rate: u32,
        status: &Status,
        device_bits: Option<u32>,
        dither: &mut Tpdf,
    ) -> bool {
        self.fill_with(out, channels, rate, status, |stretch, treatment| {
            if let Some(bits) = device_bits
                && needs_dither(device_bits, treatment)
            {
                dither.quantize(stretch, bits);
            }
        })
    }

    /// Drops everything queued if a flush was requested. Realtime-safe.
    pub(crate) fn service_flush(&mut self) {
        let requested = self.ctl.flush_requested.load(Ordering::Acquire);
        if requested != self.ctl.flush_acked.load(Ordering::Relaxed) {
            self.discard();
            while self.markers.pop().is_ok() {}
            if let Some(segments) = self.segments.as_mut() {
                while segments.pop().is_ok() {}
            }
            self.segment = None;
            self.pos = 0;
            self.buffering = true;
            self.ctl.released_gen.fetch_max(self.ctl.pending_release.load(Ordering::Acquire), Ordering::AcqRel);
            self.ctl.flush_acked.store(requested, Ordering::Release);
        }
    }

    fn discard(&mut self) -> usize {
        let n = self.samples.slots();
        if let Ok(chunk) = self.samples.read_chunk(n) {
            chunk.commit_all();
        }
        n
    }

    /// The realtime path: copy what's available, split at track boundaries,
    /// apply volume and ReplayGain (Normal mode only), pad with silence, update atomics.
    ///
    /// Returns whether everything has been played out: the input is done and
    /// this call had nothing left to write. (The call that writes the last
    /// samples returns false: the device has yet to play that buffer, and
    /// closing it now would cut them off.)
    pub(crate) fn fill<T>(&mut self, out: &mut [T], channels: usize, rate: u32, status: &Status) -> bool
    where
        T: SizedSample + FromSample<f32>,
    {
        self.fill_with(out, channels, rate, status, |_, _| {})
    }

    /// [`fill`](Self::fill), handing each stretch of audio it writes to
    /// `written_to` with what was done to it (silence is left out).
    fn fill_with<T>(&mut self, out: &mut [T], channels: usize, rate: u32, status: &Status, mut written_to: impl FnMut(&mut [T], Treatment)) -> bool
    where
        T: SizedSample + FromSample<f32>,
    {
        // A device reporting no channels gets mono rather than a division by zero.
        let channels = channels.max(1);
        let silence = T::EQUILIBRIUM;
        let bit_perfect = status.bit_perfect.load(Ordering::Relaxed);
        // Before the pause check, so a seek while paused doesn't wait for resume.
        self.service_flush();

        if self.ctl.holding() {
            let generation = self.ctl.hold_gen.load(Ordering::Acquire);
            let mut start = 0;
            if self.faded < generation {
                self.faded = generation;
                // Normal mode: fade out the first few ms of what was about to play.
                if !bit_perfect && !status.paused.load(Ordering::Relaxed) {
                    let frames = ((SEEK_FADE_SECS * rate as f32) as usize).max(1);
                    start = self.fade_out(out, channels, frames);
                    written_to(&mut out[..start], self.treatment(true));
                }
            }
            self.discard();
            out[start..].fill(silence);
            self.buffering = true;
            status.buffering.store(true, Ordering::Relaxed);
            return false;
        }
        if status.paused.load(Ordering::Relaxed) {
            out.fill(silence);
            return false;
        }

        self.consume_endpoints(status, bit_perfect);
        let done = self.input_done.load(Ordering::Acquire);
        status.buffered_frames.store((self.samples.slots() / channels) as u64, Ordering::Relaxed);
        if self.buffering {
            let target = ((PREBUFFER_SECS * rate as f32) as usize * channels).min(self.samples.buffer().capacity() / 2);
            if self.samples.slots() >= target || done {
                self.buffering = false;
                // Fade in from silence (Normal mode); bit-perfect starts on the exact sample.
                if !bit_perfect {
                    self.gain = 0.0;
                    self.rg = status.gains.get(status.track_seq.load(Ordering::Acquire));
                }
            } else {
                out.fill(silence);
                status.buffering.store(true, Ordering::Relaxed);
                return false;
            }
        }
        status.buffering.store(false, Ordering::Relaxed);

        let target = if bit_perfect { 1.0 } else { status.volume() };
        let step = 1.0 / (GAIN_RAMP_SECS * rate.max(1) as f32);
        let tap = status.tap.active();
        let avail = self.samples.slots().min(out.len());
        let avail = avail - avail % channels;
        let mut written = 0;
        while written < avail {
            let until = match self.markers.peek() {
                Ok(m) if m.at <= self.pos => {
                    // The next track's first sample is about to play.
                    self.source_bits = m.source_bits;
                    let _ = self.markers.pop();
                    status.frames_played.store(0, Ordering::Relaxed);
                    let seq = status.track_seq.fetch_add(1, Ordering::AcqRel) + 1;
                    // Its ReplayGain applies from exactly this sample.
                    if !bit_perfect {
                        self.rg = status.gains.get(seq);
                    }
                    continue;
                }
                Ok(m) => (m.at - self.pos) as usize,
                Err(_) => usize::MAX,
            };
            let source_until = match self.segments.as_mut().and_then(|segments| segments.peek().ok()) {
                Some(segment) if segment.at <= self.pos => {
                    self.segment = self.segments.as_mut().and_then(|segments| segments.pop().ok());
                    if let Some(segment) = self.segment.filter(|segment| segment.skip_silence) {
                        status.silence_saved_bits.store(segment.silence_saved.to_bits(), Ordering::Relaxed);
                    }
                    continue;
                }
                Some(segment) => (segment.at - self.pos) as usize,
                None => usize::MAX,
            };
            let until = until.min(source_until);
            let rg_target = if bit_perfect { 1.0 } else { status.gains.get(status.track_seq.load(Ordering::Acquire)) };
            let n = (avail - written).min(until);
            let Ok(chunk) = self.samples.read_chunk(n) else { break };
            let (a, b) = chunk.as_slices();
            if tap {
                // A read-only copy for visuals; what reaches the device is untouched.
                status.tap.write(a, b, channels, rate);
            }
            let unity_before = self.gain * self.rg == 1.0;
            let gains = Gains { vol: &mut self.gain, vol_target: target, rg: &mut self.rg, rg_target, step };
            apply_gain(&mut out[written..written + n], a, b, channels, gains);
            chunk.commit_all();
            // Gained if any of it was: a ramp may have ended on unity inside it.
            let gained = !unity_before || self.gain * self.rg != 1.0;
            written_to(&mut out[written..written + n], self.treatment(gained));
            written += n;
            self.pos += n as u64;
            status.frames_played.fetch_add((n / channels) as u64, Ordering::Relaxed);
            if let Some(segment) = self.segment {
                let frames = (self.pos - segment.at) / channels as u64;
                let source = (segment.source_frame + frames as f64 * segment.ratio) / segment.source_rate.max(1) as f64;
                status.source_position_bits.store(source.to_bits(), Ordering::Relaxed);
            }
        }
        self.consume_endpoints(status, bit_perfect);
        out[written..].fill(silence);

        if written < out.len() {
            // Loaded again: the decoder may have queued its last samples and
            // finished after `done` was read above. That's the end, not a dropout.
            if done || self.input_done.load(Ordering::Acquire) {
                return written == 0 && self.samples.slots() < channels;
            }
            // Ran dry mid-track: count it once and rebuild the prebuffer before resuming.
            status.underruns.fetch_add(1, Ordering::Relaxed);
            self.buffering = true;
        }
        false
    }

    fn consume_endpoints(&mut self, status: &Status, bit_perfect: bool) {
        let next = self.segments.as_mut().and_then(|segments| segments.peek().ok());
        if !self.segment.is_some_and(|segment| segment.skip_silence) && !next.is_some_and(|segment| segment.skip_silence) {
            return;
        }
        // Cuts can end a file without contributing any samples. Consume their
        // endpoint only after all preceding audio has reached the device.
        if self.samples.slots() == 0 {
            while self.markers.peek().is_ok_and(|marker| marker.at <= self.pos) {
                if let Ok(marker) = self.markers.pop() {
                    self.source_bits = marker.source_bits;
                    status.frames_played.store(0, Ordering::Relaxed);
                    let seq = status.track_seq.fetch_add(1, Ordering::AcqRel) + 1;
                    if !bit_perfect {
                        self.rg = status.gains.get(seq);
                    }
                }
            }
            while self.segments.as_mut().and_then(|segments| segments.peek().ok()).is_some_and(|segment| segment.at <= self.pos) {
                self.segment = self.segments.as_mut().and_then(|segments| segments.pop().ok());
                if let Some(segment) = self.segment {
                    let source = segment.source_frame / segment.source_rate.max(1) as f64;
                    status.source_position_bits.store(source.to_bits(), Ordering::Relaxed);
                    status.silence_saved_bits.store(segment.silence_saved.to_bits(), Ordering::Relaxed);
                }
            }
        }
    }

    /// Plays up to `frames` queued frames with a linear fade to silence. Returns samples written.
    fn fade_out<T>(&mut self, out: &mut [T], channels: usize, frames: usize) -> usize
    where
        T: SizedSample + FromSample<f32>,
    {
        let n = self.samples.slots().min(out.len()).min(frames * channels);
        let n = n - n % channels;
        let total = (n / channels).max(1) as f32;
        if let Ok(chunk) = self.samples.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            let level = self.gain * self.rg;
            for (i, (o, s)) in out.iter_mut().zip(a.iter().chain(b)).enumerate() {
                let g = (level * (1.0 - (i / channels) as f32 / total)).clamp(0.0, 1.0);
                *o = T::from_sample(*s * g);
            }
            chunk.commit_all();
        }
        n
    }
}

/// The two gain factors of the callback and where each is heading.
struct Gains<'a> {
    vol: &'a mut f32,
    vol_target: f32,
    rg: &'a mut f32,
    rg_target: f32,
    /// Largest change per frame for either factor.
    step: f32,
}

fn toward(x: f32, target: f32, step: f32) -> f32 {
    if x < target { (x + step).min(target) } else { (x - step).max(target) }
}

/// Copies `a` then `b` into `dst` under volume × ReplayGain: one multiply per
/// sample. At unity (always the case in bit-perfect mode once any ramp has
/// finished) samples are copied untouched; no multiply happens at all.
fn apply_gain<T>(dst: &mut [T], a: &[f32], b: &[f32], channels: usize, g: Gains<'_>)
where
    T: SizedSample + FromSample<f32>,
{
    let src = a.iter().chain(b);
    if *g.vol == g.vol_target && *g.rg == g.rg_target {
        let f = *g.vol * *g.rg;
        if f == 1.0 {
            for (o, s) in dst.iter_mut().zip(src) {
                *o = T::from_sample(*s);
            }
        } else {
            for (o, s) in dst.iter_mut().zip(src) {
                *o = T::from_sample(*s * f);
            }
        }
    } else {
        let mut f = *g.vol * *g.rg;
        for (i, (o, s)) in dst.iter_mut().zip(src).enumerate() {
            if i % channels == 0 {
                *g.vol = toward(*g.vol, g.vol_target, g.step);
                *g.rg = toward(*g.rg, g.rg_target, g.step);
                f = *g.vol * *g.rg;
            }
            *o = T::from_sample(*s * f);
        }
    }
}

pub trait OutputBackend: Send {
    fn name(&self) -> &str;
    /// Output devices to choose from. Empty when the backend only uses the default.
    fn devices(&mut self) -> Vec<DeviceInfo> {
        Vec::new()
    }
    /// The device playback goes to: the open stream's, else the one a new
    /// `open` would use.
    fn current_device(&mut self) -> Option<DeviceInfo> {
        None
    }
    /// The device a new `open` would use: the selected one if it's plugged in,
    /// else the system default. Differs from [`current_device`](Self::current_device)
    /// when the default has moved while a stream stays on its device.
    fn target_device(&mut self) -> Option<DeviceInfo> {
        self.current_device()
    }
    /// The output the music comes out of, or would, when something other than
    /// the device list knows: a sound server moves streams between its outputs
    /// on its own. `None` when it can't be known. Asked a few times a second.
    fn playing_on(&mut self) -> Option<PlayingOn> {
        None
    }
    /// Picks a device by UID; `None` follows the system default. Takes effect at the next `open`.
    fn select_device(&mut self, uid: Option<&str>) -> Result<(), OutputError> {
        match uid {
            None => Ok(()),
            Some(_) => Err(OutputError::Device("this output can't choose devices".into())),
        }
    }
    /// Device list or default-device changes since the last call.
    fn poll_device_events(&mut self) -> Vec<DeviceEvent> {
        Vec::new()
    }
    /// The playback mode changed. Native backends take or release exclusive access here.
    fn set_mode(&mut self, mode: PlaybackMode) {
        let _ = mode;
    }
    /// Whether Normal mode switches the device to each song's rate (and an
    /// integer format), as bit-perfect does, or leaves it as the system has it.
    fn set_match_rate(&mut self, on: bool) {
        let _ = on;
    }
    /// The open stream no longer fits the mode and the backend can't switch it
    /// in place (ALSA: exclusive hardware vs. the sound server), or switching
    /// it failed (CoreAudio: the unit wouldn't start again): the engine starts
    /// the track over where it is. Asked after each [`set_mode`](Self::set_mode),
    /// and when [`playing_on`](Self::playing_on) changes (a stream moved to
    /// or from Bluetooth, which needs a larger buffer than the rest).
    fn wants_reopen(&mut self) -> bool {
        false
    }
    /// The device's own volume control, while we hold the device in
    /// bit-perfect mode and it has one we may set.
    fn device_volume(&mut self) -> Option<crate::DeviceVolume> {
        None
    }
    /// Sets the device's own volume, in dB (clamped to its range, and to 0 dB).
    fn set_device_volume(&mut self, db: f32) {
        let _ = db;
    }
    fn set_device_mute(&mut self, muted: bool) {
        let _ = muted;
    }
    /// What the current output device can do, if the backend can tell. Used to
    /// judge whether bit-perfect playback is possible for a file.
    fn device_caps(&mut self) -> Option<DeviceCaps>;
    /// Opens the device for `format` and starts draining `input`. Replaces any open stream.
    fn open(&mut self, format: StreamFormat, input: RingInput, status: Arc<Status>) -> Result<(), OutputError>;
    /// The open stream has died and won't play again (the sound server went
    /// away, say): the engine closes it and opens another. Asked on every
    /// turn of the engine while a stream is open.
    fn stream_lost(&mut self) -> bool {
        false
    }
    /// True once the input is done and every sample has been handed to the device.
    fn drained(&self) -> bool;
    /// Stops the device asking for audio while playback is paused, keeping
    /// the stream and everything queued for it. A paused stream that keeps
    /// asking plays silence, which keeps the sound hardware (and on a phone
    /// the sound server and the CPU) awake. True if it stopped; false leaves
    /// it as it was. The engine [wakes](Self::wake) it before anything else.
    fn suspend(&mut self) -> bool {
        false
    }
    /// Starts a [suspended](Self::suspend) stream asking for audio again.
    fn wake(&mut self) {}
    /// Stops the stream. When this returns, the callback will not run again.
    fn close(&mut self);
    /// Stops the stream like [`close`](Self::close) because another `open`
    /// follows at once (the format changed): a backend may keep the device
    /// claimed (exclusive access) across the two.
    fn close_for_reopen(&mut self) {
        self.close();
    }
}

/// cpal on the default output device. On macOS cpal sets the device's nominal
/// rate when the stream opens, so matching rates works, but it shares the
/// device (no hog mode) and always runs the float mixer path, so it can never
/// verify bit-perfect output.
pub(crate) struct CpalBackend {
    name: String,
    /// Tells the stream's thread what to do; the flag is set before it's
    /// told to close, so the stream ending under us isn't reported as an
    /// error.
    ctl: Option<(Sender<StreamCtl>, JoinHandle<()>, Arc<AtomicBool>)>,
    drained: Arc<AtomicBool>,
    /// The open stream's.
    health: Arc<Health>,
    /// An ALSA card to play through instead of the default output: the
    /// output the sound server (PipeWire) has for it, when there is one.
    card: Option<u32>,
    /// The sound server is bringing the card's output back (we just handed
    /// it the card): wait for it until then rather than play elsewhere.
    card_returning: Option<Instant>,
    /// See [`set_roomy`](Self::set_roomy).
    roomy: bool,
}

impl Default for CpalBackend {
    fn default() -> Self {
        Self {
            name: "cpal".into(),
            ctl: None,
            drained: Arc::new(AtomicBool::new(false)),
            health: Arc::default(),
            card: None,
            card_returning: None,
            roomy: false,
        }
    }
}

/// What the engine asks of a cpal stream, on the thread it lives on.
enum StreamCtl {
    /// Stop asking for audio, saying whether it did.
    Pause(Sender<bool>),
    Play,
    Close,
}

/// Half the buffer of a [roomy](CpalBackend::set_roomy) stream: the callback
/// fills this much at a time, with as much again still to play. Both halves
/// fit in the [`PREBUFFER_SECS`] a ring starts with.
const ROOMY_PERIOD: Duration = Duration::from_millis(150);

impl CpalBackend {
    /// Opens streams with a larger buffer from now on. Bluetooth takes its
    /// audio in bursts, after the radio or the phone's CPU was late, and runs
    /// through the default buffer (some 60 ms ahead of the callback on a
    /// phone). The price is that a pause or a seek is heard later, so it's
    /// only for where it's needed.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn set_roomy(&mut self, roomy: bool) {
        self.roomy = roomy;
    }

    /// Whether [`set_roomy`](Self::set_roomy) does anything: PipeWire picks
    /// its own buffers.
    pub(crate) fn can_be_roomy() -> bool {
        #[cfg(target_os = "linux")]
        return cpal::default_host().id() == cpal::HostId::Alsa;
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// Plays through ALSA card `card` (by index) from the next `open`, or the
    /// default output with `None`. A card the sound server doesn't offer falls
    /// back to the default.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn route_to_card(&mut self, card: Option<u32>) {
        self.card = card;
    }

    /// The card was just given back to the sound server: the next stream
    /// waits (up to `wait`) for its output to appear.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) fn card_returning(&mut self, wait: Duration) {
        self.card_returning = Some(Instant::now() + wait);
    }
}

/// The output device for `card` (see [`CpalBackend::route_to_card`]), else
/// the default. Until `returning`, a card's missing output is waited for.
fn output_device(card: Option<u32>, returning: Option<Instant>) -> Option<cpal::Device> {
    // A new host each time: one lists the devices there were when it was made.
    let find = |card: u32| {
        cpal::default_host().output_devices().ok()?.find(|d| d.description().ok().and_then(|desc| desc.address().and_then(alsa_card_of)) == Some(card))
    };
    let mut routed = card.and_then(find);
    while let Some(card) = card.filter(|_| routed.is_none() && returning.is_some_and(|t| Instant::now() < t)) {
        thread::sleep(Duration::from_millis(100));
        routed = find(card);
    }
    routed.or_else(|| cpal::default_host().default_output_device())
}

/// The ALSA card index in a device path like PipeWire's `api.alsa.path`:
/// `front:1`, `hw:1,0`, `hdmi:1,2`, `surround51:CARD=1`.
pub(crate) fn alsa_card_of(path: &str) -> Option<u32> {
    let args = path.split_once(':')?.1;
    let first = args.split(',').next()?;
    first.strip_prefix("CARD=").unwrap_or(first).parse().ok()
}

impl OutputBackend for CpalBackend {
    fn name(&self) -> &str {
        &self.name
    }

    fn device_caps(&mut self) -> Option<DeviceCaps> {
        let device = output_device(self.card, self.card_returning)?;
        let name = device.description().map(|d| d.name().to_owned()).unwrap_or_else(|_| "default".into());
        let mut configs = Vec::new();
        let mut any_float = false;
        let mut max_int_bits = None;
        for c in device.supported_output_configs().ok()? {
            configs.push(RateRange { channels: c.channels(), min: c.min_sample_rate(), max: c.max_sample_rate() });
            let bits = match c.sample_format() {
                SampleFormat::F32 | SampleFormat::F64 => {
                    any_float = true;
                    None
                }
                SampleFormat::I32 | SampleFormat::U32 => Some(32),
                SampleFormat::I24 => Some(24),
                SampleFormat::I16 | SampleFormat::U16 => Some(16),
                _ => None,
            };
            max_int_bits = max_int_bits.max(bits);
        }
        Some(DeviceCaps {
            name,
            configs,
            // A float stream hides the device's real word length (CoreAudio's
            // virtual format is always f32), so only integer-only devices tell us.
            max_bits: if any_float { None } else { max_int_bits },
            exclusive: false,
            shared_reason: Some("shared mode (cpal)".into()),
            ..Default::default()
        })
    }

    fn open(&mut self, format: StreamFormat, input: RingInput, status: Arc<Status>) -> Result<(), OutputError> {
        self.close();
        self.drained = Arc::new(AtomicBool::new(false));
        let drained = self.drained.clone();
        self.health = Arc::default();
        let health = self.health.clone();
        let (ctl_tx, ctl_rx) = bounded::<StreamCtl>(4);
        let (ready_tx, ready_rx) = bounded(1);
        let closing = Arc::new(AtomicBool::new(false));
        let closing_in = closing.clone();
        // cpal streams are !Send on some platforms, so each lives on its own thread
        // until told to close.
        // The wait for a returning card holds until a stream opens, so a retry
        // after a failed open waits for the card too instead of playing elsewhere.
        let place = Place { card: self.card, returning: self.card_returning, roomy: self.roomy && Self::can_be_roomy() };
        let handle = thread::Builder::new()
            .name("audio-output".into())
            .spawn(move || match start_stream(format, input, status, drained, place, Watch { closing: closing_in, health }) {
                Ok((stream, device)) => {
                    let _ = ready_tx.send(Ok(device));
                    // Until told to close, or the backend is gone.
                    while let Ok(ctl) = ctl_rx.recv() {
                        match ctl {
                            StreamCtl::Pause(done) => {
                                let paused = stream.pause();
                                if let Err(e) = &paused {
                                    tracing::debug!("the output can't pause, so it plays silence: {e}");
                                }
                                let _ = done.send(paused.is_ok());
                            }
                            StreamCtl::Play => {
                                if let Err(e) = stream.play() {
                                    tracing::warn!("the output wouldn't play again: {e}");
                                }
                            }
                            StreamCtl::Close => break,
                        }
                    }
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| OutputError::Device(e.to_string()))?;
        let device = match ready_rx.recv() {
            Ok(r) => r,
            Err(_) => Err(OutputError::Device("output thread died".into())),
        };
        let device = match device {
            Ok(d) => d,
            Err(e) => {
                let _ = handle.join();
                return Err(e);
            }
        };
        self.name = format!("cpal · {device}");
        self.ctl = Some((ctl_tx, handle, closing));
        self.card_returning = None;
        Ok(())
    }

    fn stream_lost(&mut self) -> bool {
        self.health.sum_up(false);
        self.ctl.is_some() && self.health.dead()
    }

    fn drained(&self) -> bool {
        self.drained.load(Ordering::Acquire)
    }

    fn suspend(&mut self) -> bool {
        let Some((ctl, ..)) = &self.ctl else { return false };
        let (done_tx, done_rx) = bounded(1);
        ctl.send(StreamCtl::Pause(done_tx)).is_ok() && done_rx.recv().unwrap_or(false)
    }

    fn wake(&mut self) {
        if let Some((ctl, ..)) = &self.ctl {
            let _ = ctl.send(StreamCtl::Play);
        }
    }

    fn close(&mut self) {
        if let Some((ctl, handle, closing)) = self.ctl.take() {
            closing.store(true, Ordering::Release);
            let _ = ctl.send(StreamCtl::Close);
            // Dropping the stream stops the device callback; joining makes that a
            // guarantee for the caller (no stale callback after close returns).
            let _ = handle.join();
            self.health.sum_up(true);
        }
    }
}

/// Where a stream opens (see [`output_device`]), and with which buffer.
struct Place {
    card: Option<u32>,
    returning: Option<Instant>,
    roomy: bool,
}

/// What a stream's callbacks share with the backend besides the audio.
struct Watch {
    /// We're closing it: its errors from here on are no news.
    closing: Arc<AtomicBool>,
    health: Arc<Health>,
}

fn start_stream(
    format: StreamFormat,
    input: RingInput,
    status: Arc<Status>,
    drained: Arc<AtomicBool>,
    place: Place,
    watch: Watch,
) -> Result<(cpal::Stream, String), OutputError> {
    let dev_err = |e: cpal::Error| OutputError::Device(e.to_string());
    let device = output_device(place.card, place.returning).ok_or(OutputError::NoDevice)?;
    let device_name = device.description().map(|d| d.name().to_owned()).unwrap_or_else(|_| "default".into());

    let range = device
        .supported_output_configs()
        .map_err(dev_err)?
        .filter(|c| c.channels() == format.channels && c.min_sample_rate() <= format.sample_rate && c.max_sample_rate() >= format.sample_rate)
        // Prefer float, then the widest integer format.
        .max_by_key(|c| match c.sample_format() {
            SampleFormat::F32 => 4,
            SampleFormat::I32 => 3,
            SampleFormat::I24 => 2,
            SampleFormat::I16 => 1,
            _ => 0,
        })
        .ok_or(OutputError::Unsupported { rate: format.sample_rate, channels: format.channels })?;
    let sample_format = range.sample_format();
    let period = place.roomy.then(|| period_for(range.buffer_size(), format.sample_rate)).flatten();
    let mut config: StreamConfig = range.with_sample_rate(format.sample_rate).into();
    if let Some(frames) = period {
        config.buffer_size = cpal::BufferSize::Fixed(frames);
    }

    // 16- and 24-bit integer formats get TPDF dither when samples are off their
    // grid; 32-bit integers are finer than the f32 samples themselves.
    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(&device, config, input, status, drained, None, watch),
        SampleFormat::I32 => build::<i32>(&device, config, input, status, drained, None, watch),
        SampleFormat::I24 => build::<cpal::I24>(&device, config, input, status, drained, Some(24), watch),
        SampleFormat::I16 => build::<i16>(&device, config, input, status, drained, Some(16), watch),
        other => return Err(OutputError::Device(format!("unsupported sample format {other}"))),
    }
    .map_err(dev_err)?;
    stream.play().map_err(dev_err)?;
    Ok((stream, format!("{device_name} · {sample_format}")))
}

/// [`ROOMY_PERIOD`] in frames, if the device takes one that long.
fn period_for(offers: &cpal::SupportedBufferSize, rate: u32) -> Option<u32> {
    let frames = (ROOMY_PERIOD.as_secs_f64() * rate as f64) as u32;
    match offers {
        cpal::SupportedBufferSize::Range { min, max } => (*min..=*max).contains(&frames).then_some(frames),
        cpal::SupportedBufferSize::Unknown => None,
    }
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut input: RingInput,
    status: Arc<Status>,
    drained: Arc<AtomicBool>,
    device_bits: Option<u32>,
    watch: Watch,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels as usize;
    let rate = config.sample_rate;
    // Allocated here, never in the callback.
    let mut scratch = vec![0.0f32; SCRATCH_FRAMES * channels];
    let mut dither = Tpdf::default();
    let Watch { closing, health } = watch;
    let fed = health.clone();
    // The first silent buffer is asked for with the last of the audio still to
    // play. By the second it has played, which matters when that's 150 ms.
    let ends_after = if matches!(config.buffer_size, cpal::BufferSize::Fixed(_)) { 2 } else { 1 };
    let mut silent = 0u32;
    let callback = move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
        fed.fed();
        let ended = fill_converted(&mut input, out, &mut scratch, channels, rate, &status, device_bits, &mut dither);
        silent = if ended { silent.saturating_add(1) } else { 0 };
        if silent >= ends_after {
            drained.store(true, Ordering::Release);
        }
    };
    // PipeWire reports a stream we're tearing down as disconnected: not news.
    let on_error = move |e: cpal::Error| {
        if closing.load(Ordering::Acquire) {
            tracing::debug!("output stream, closing: {e}");
        } else {
            // This is the thread that runs the stream, and it would go round
            // again at once (see `health`). It has no audio to give now.
            let rest = health.failed(&e, Instant::now());
            if !rest.is_zero() {
                thread::sleep(rest);
            }
        }
    };
    device.build_output_stream(config, callback, on_error, None)
}

/// Frames the cpal callback converts at a time. A device may ask for more in
/// one buffer: [`fill_converted`] then fills it in chunks of this size.
const SCRATCH_FRAMES: usize = 16_384;

/// Fills `out` from the ring. For an integer device (`device_bits`) the samples
/// go through `scratch` first so they're dithered to its grid where needed,
/// rather than truncated by the conversion.
#[allow(clippy::too_many_arguments)]
fn fill_converted<T>(
    input: &mut RingInput,
    out: &mut [T],
    scratch: &mut [f32],
    channels: usize,
    rate: u32,
    status: &Status,
    device_bits: Option<u32>,
    dither: &mut Tpdf,
) -> bool
where
    T: SizedSample + FromSample<f32>,
{
    if device_bits.is_none() || scratch.is_empty() {
        return input.fill(out, channels, rate, status);
    }
    // Played out only if no part of this buffer had audio left to play.
    let mut drained = true;
    for chunk in out.chunks_mut(scratch.len()) {
        let buf = &mut scratch[..chunk.len()];
        drained &= input.fill_for_device(buf, channels, rate, status, device_bits, dither);
        for (o, s) in chunk.iter_mut().zip(buf.iter()) {
            *o = T::from_sample(*s);
        }
    }
    drained
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const RATE: u32 = 1000;

    /// A ring with `samples` queued (and room for 64 at least), for any test
    /// that drives a callback. Prebuffering is skipped, unless the test turns
    /// it back on.
    pub(crate) fn ring(samples: &[f32], done: bool) -> (rtrb::Producer<f32>, rtrb::Producer<Marker>, RingInput) {
        let (mut p, c) = rtrb::RingBuffer::new(samples.len().max(64));
        p.push_entire_slice(samples).unwrap();
        let (m, mc) = rtrb::RingBuffer::new(4);
        let mut input = RingInput::new(c, mc, Arc::new(AtomicBool::new(done)), Arc::default());
        input.buffering = false;
        (p, m, input)
    }

    /// A boundary at sample `n`, to a 16-bit track.
    fn at(n: u64) -> Marker {
        Marker { at: n, source_bits: Some(16) }
    }

    fn bit_perfect_status() -> Status {
        let s = Status::default();
        s.bit_perfect.store(true, Ordering::Relaxed);
        s
    }

    #[test]
    fn fill_copies_whole_frames_and_pads() {
        let status = bit_perfect_status();
        let (_p, _m, mut input) = ring(&[0.1, 0.2, 0.3, 0.4, 0.5], false);
        let mut out = [9.0f32; 8];
        assert!(!input.fill(&mut out, 2, RATE, &status));
        // 5 samples available but only 2 whole stereo frames are taken.
        assert_eq!(out, [0.1, 0.2, 0.3, 0.4, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(status.frames_played.load(Ordering::Relaxed), 2);
        assert_eq!(status.underruns.load(Ordering::Relaxed), 1);
        // An underrun drops back into buffering.
        assert!(input.buffering);
    }

    #[test]
    fn the_tap_copies_what_plays_without_changing_it() {
        let samples: Vec<f32> = (0..32).map(|i| (i as f32 * 0.37).sin() * 0.8).collect();
        for bit_perfect in [true, false] {
            let play = |tap: bool| {
                let status = Status::default();
                status.bit_perfect.store(bit_perfect, Ordering::Relaxed);
                status.set_volume(0.5);
                status.tap.set_active(tap);
                let (_p, _m, mut input) = ring(&samples, false);
                let mut out = [0.0f32; 32];
                input.fill(&mut out, 2, RATE, &status);
                let mut copy = [0.0f32; 16];
                let (written, _) = status.tap.read(&mut copy);
                (out, written, copy)
            };
            let (plain, none, _) = play(false);
            let (tapped, written, copy) = play(true);
            assert_eq!(plain.map(f32::to_bits), tapped.map(f32::to_bits), "the device gets the same samples, bit for bit");
            assert_eq!((none, written), (0, 16), "off, the tap is skipped; on, it sees every frame");
            // Mono, before the volume.
            for (i, c) in copy.iter().enumerate() {
                assert!((c - (samples[2 * i] + samples[2 * i + 1]) / 2.0).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn starvation_after_input_done_is_drain_not_underrun() {
        let status = bit_perfect_status();
        let (_p, _m, mut input) = ring(&[0.5, 0.5], true);
        let mut out = [0.0f32; 4];
        assert!(!input.fill(&mut out, 2, RATE, &status), "this buffer carries the last frame: not played yet");
        assert_eq!(out, [0.5, 0.5, 0.0, 0.0]);
        assert!(input.fill(&mut out, 2, RATE, &status), "a whole callback with nothing left: played out");
        assert_eq!(status.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_device_without_channels_gets_silence_not_a_panic() {
        let status = Status::default();
        status.set_volume(0.5);
        let (_p, mut m, mut input) = ring(&[0.5; 8], true);
        m.push(at(3)).unwrap();
        let mut out = [9.0f32; 6];
        input.fill(&mut out, 0, RATE, &status);
        input.ctl.hold();
        input.fill(&mut out, 0, RATE, &status);
        assert!(out.iter().all(|s| s.abs() <= 0.5));
    }

    #[test]
    fn flush_drops_queued_audio_once() {
        let status = bit_perfect_status();
        let (_p, _m, mut input) = ring(&[0.1, 0.2, 0.3, 0.4], false);
        let generation = input.ctl.request_flush(0);
        let mut out = [9.0f32; 4];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out, [0.0; 4]);
        assert!(input.ctl.flushed(generation));
        assert!(input.samples.is_empty());
    }

    #[test]
    fn paused_outputs_silence_without_consuming() {
        let status = bit_perfect_status();
        status.paused.store(true, Ordering::Relaxed);
        let (_p, _m, mut input) = ring(&[0.5, 0.5], false);
        let mut out = [1i16; 2];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out, [0, 0]);
        assert_eq!(input.samples.slots(), 2);
    }

    #[test]
    fn marker_splits_tracks_at_the_exact_sample() {
        let status = bit_perfect_status();
        // Track A is 3 stereo frames, B starts at sample 6.
        let (_p, mut m, mut input) = ring(&[1., 1., 2., 2., 3., 3., 4., 4., 5., 5.], false);
        m.push(at(6)).unwrap();
        let mut out = [0.0f32; 4];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!((status.track_seq.load(Ordering::Relaxed), status.frames_played.load(Ordering::Relaxed)), (0, 2));
        // This callback plays A's last frame and B's first: the boundary is mid-buffer.
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out, [3., 3., 4., 4.]);
        assert_eq!(status.track_seq.load(Ordering::Relaxed), 1);
        assert_eq!(status.frames_played.load(Ordering::Relaxed), 1, "position is relative to B");
    }

    #[test]
    fn bit_perfect_never_touches_samples() {
        let status = bit_perfect_status();
        status.set_volume(0.3);
        let src: Vec<f32> = (0..32).map(|i| (i as f32 * 0.123_456_7).sin()).collect();
        let (_p, _m, mut input) = ring(&src, false);
        let mut out = [0.0f32; 32];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out.map(f32::to_bits).to_vec(), src.iter().map(|s| s.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn gain_ramps_smoothly_then_holds() {
        let status = Status::default();
        status.set_volume(0.5);
        // 1 kHz "device": the 15 ms ramp is 15 frames.
        let (_p, _m, mut input) = ring(&[1.0; 64], false);
        let mut out = [0.0f32; 40];
        input.fill(&mut out, 1, RATE, &status);
        let steps: Vec<f32> = out.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        assert!(steps.iter().all(|s| *s <= 1.0 / 15.0 + 1e-6), "no jumps: {out:?}");
        assert!((out[0] - (1.0 - 1.0 / 15.0)).abs() < 1e-6);
        assert!(out[20..].iter().all(|s| *s == 0.5), "settles on the target: {out:?}");
    }

    #[test]
    fn switching_to_bit_perfect_ramps_to_unity_then_bypasses() {
        let status = Status::default();
        status.set_volume(0.5);
        let src: Vec<f32> = (0..64).map(|i| i as f32 / 64.0).collect();
        let (_p, _m, mut input) = ring(&src, false);
        let mut out = [0.0f32; 24];
        input.fill(&mut out, 1, RATE, &status);
        assert_eq!(input.gain, 0.5);

        status.bit_perfect.store(true, Ordering::Relaxed);
        let mut out = [0.0f32; 40];
        input.fill(&mut out, 1, RATE, &status);
        // ~7.5 frames of ramp (0.5 → 1.0), then exact copies.
        assert_eq!(input.gain, 1.0);
        assert_eq!(out[20..].iter().map(|s| s.to_bits()).collect::<Vec<_>>(), src[44..64].iter().map(|s| s.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn replay_gain_switches_on_the_first_sample_of_the_next_track() {
        let status = Status::default();
        status.set_volume(1.0);
        status.gains.set(0, 0.5);
        status.gains.set(1, 0.25);
        // Track A: 3 stereo frames, B starts at sample 6. All samples 0.8.
        let (_p, mut m, mut input) = ring(&[0.8; 12], false);
        input.rg = 0.5; // as set when A's prebuffer finished
        m.push(at(6)).unwrap();
        let mut out = [0.0f32; 12];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(&out[..6], &[0.4; 6], "A at its gain");
        assert_eq!(&out[6..], &[0.2; 6], "B at its gain from its first sample, no glide across the boundary");
        assert_eq!(status.track_seq.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn replay_gain_and_volume_multiply_once() {
        let status = Status::default();
        status.set_volume(0.5);
        status.gains.set(0, 0.5);
        let (_p, _m, mut input) = ring(&[1.0; 8], false);
        (input.gain, input.rg) = (0.5, 0.5);
        let mut out = [0.0f32; 8];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out, [0.25; 8]);
        assert!(input.needs_dither(24), "a gained signal is off the integer grid");
    }

    #[test]
    fn changing_replay_gain_mid_track_glides() {
        let status = Status::default();
        status.set_volume(1.0);
        let (_p, _m, mut input) = ring(&[1.0; 64], false);
        status.gains.set(0, 0.5);
        let mut out = [0.0f32; 40];
        input.fill(&mut out, 1, RATE, &status);
        let steps: Vec<f32> = out.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        assert!(steps.iter().all(|s| *s <= 1.0 / 15.0 + 1e-6), "no jumps: {out:?}");
        assert!(out[20..].iter().all(|s| *s == 0.5), "settles on the new gain: {out:?}");
    }

    #[test]
    fn bit_perfect_ignores_replay_gain() {
        let status = bit_perfect_status();
        status.set_volume(0.3);
        status.gains.set(0, 0.4);
        status.gains.set(1, 0.2);
        let src: Vec<f32> = (0..32).map(|i| (i as f32 * 0.123_456_7).sin()).collect();
        let (_p, mut m, mut input) = ring(&src, false);
        m.push(at(16)).unwrap();
        let mut out = [0.0f32; 32];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out.map(f32::to_bits).to_vec(), src.iter().map(|s| s.to_bits()).collect::<Vec<_>>());
        assert_eq!(status.track_seq.load(Ordering::Relaxed), 1);
        assert_eq!(input.gain * input.rg, 1.0, "nothing to dither away");
    }

    #[test]
    fn prebuffer_end_picks_up_the_current_tracks_gain() {
        let status = Status::default();
        status.set_volume(1.0);
        status.gains.set(0, 0.5);
        let (_p, _m, mut input) = ring(&[1.0; 64], false);
        input.buffering = true;
        let mut out = [0.0f32; 40];
        input.fill(&mut out, 1, RATE, &status);
        // Fades in from silence to the track's gain; never overshoots it.
        assert!(out.iter().all(|s| *s <= 0.5 + 1e-6), "{out:?}");
        assert_eq!(out[39], 0.5);
    }

    #[test]
    fn hold_silences_and_discards_until_the_decoder_releases_it() {
        let status = Status::default();
        let (mut p, _m, mut input) = ring(&[0.5; 32], false);
        let generation = input.ctl.hold();
        let mut out = [0.0f32; 16];
        input.fill(&mut out, 2, RATE, &status);
        // Normal mode: a short fade (4 frames at 1 kHz) then silence.
        assert!(out[..8].iter().all(|s| *s <= 0.5) && out[0] > 0.0, "fade: {out:?}");
        assert!(out[8..].iter().all(|s| *s == 0.0));
        assert!(input.samples.is_empty(), "stale audio is dropped");

        // Stale audio the decoder pushes before it notices the seek is dropped too.
        p.push_entire_slice(&[0.7; 8]).unwrap();
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out, [0.0; 16]);
        assert!(input.samples.is_empty());

        // The decoder repositions and releases the hold through a flush.
        input.ctl.request_flush(generation);
        p.push_entire_slice(&[0.25; 16]).unwrap();
        input.fill(&mut out, 2, RATE, &status);
        assert!(!input.ctl.holding());
        assert!(status.buffering.load(Ordering::Relaxed), "back to prebuffering after the flush");
    }

    #[test]
    fn buffering_waits_for_the_prebuffer_target() {
        let status = bit_perfect_status();
        let (mut p, _m, mut input) = ring(&[], false);
        input.buffering = true;
        // Ring capacity 64 caps the target at 32 samples.
        p.push_entire_slice(&[0.5; 20]).unwrap();
        let mut out = [9.0f32; 8];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out, [0.0; 8]);
        assert!(status.buffering.load(Ordering::Relaxed));
        assert_eq!(input.samples.slots(), 20, "nothing consumed while buffering");
        p.push_entire_slice(&[0.5; 12]).unwrap();
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out, [0.5; 8]);
        assert!(!status.buffering.load(Ordering::Relaxed));
    }

    #[test]
    fn integer_device_path_dithers_only_off_grid_audio() {
        let status = bit_perfect_status();
        let mut dither = Tpdf::default();
        // 16-bit source on a 16-bit device: on the grid already, passed through exactly.
        let src: Vec<f32> = (0..32).map(|i| (i as f32 * 977.0 - 15_000.0) / 32_768.0).collect();
        let (_p, _m, input) = ring(&src, false);
        let mut input = input.with_source(Some(16), false);
        let mut out = [0.0f32; 32];
        input.fill_for_device(&mut out, 2, RATE, &status, Some(16), &mut dither);
        assert_eq!(out.map(f32::to_bits).to_vec(), src.iter().map(|s| s.to_bits()).collect::<Vec<_>>());

        // Resampled audio is requantized onto the 16-bit grid.
        let off: Vec<f32> = (0..32).map(|i| (i as f32 * 0.031_7).sin() * 0.5).collect();
        let (_p, _m, input) = ring(&off, false);
        let mut input = input.with_source(Some(16), true);
        input.fill_for_device(&mut out, 2, RATE, &status, Some(16), &mut dither);
        assert!(out.iter().all(|s| (*s * 32_768.0).fract() == 0.0));
        assert!(out.iter().zip(&off).all(|(a, b)| (a - b).abs() <= 1.5 / 32_768.0));

        // 24-bit source on a 16-bit device needs it too; a float device never does.
        let (_p, _m, input) = ring(&off, false);
        let mut input = input.with_source(Some(24), false);
        assert!(input.needs_dither(16) && !input.needs_dither(24));
        input.fill_for_device(&mut out, 2, RATE, &status, None, &mut dither);
        assert_eq!(out.map(f32::to_bits).to_vec(), off.iter().map(|s| s.to_bits()).collect::<Vec<_>>());
    }

    fn on_grid(s: &[f32], bits: u32) -> bool {
        s.iter().all(|v| (*v * (1u32 << (bits - 1)) as f32).fract() == 0.0)
    }

    #[test]
    fn a_volume_ramp_that_reaches_unity_mid_buffer_is_dithered_all_the_way() {
        let status = Status::default();
        status.set_volume(1.0);
        // A 16-bit source on a 16-bit device, still gliding up from half volume.
        let src: Vec<f32> = (0..64).map(|i| (i as f32 * 977.0 - 30_000.0) / 32_768.0).collect();
        let (_p, _m, input) = ring(&src, false);
        let mut input = input.with_source(Some(16), false);
        input.gain = 0.5;
        let mut out = [0.0f32; 40];
        input.fill_for_device(&mut out, 1, RATE, &status, Some(16), &mut Tpdf::default());
        assert_eq!(input.gain, 1.0, "the ramp ended inside this buffer");
        assert!(on_grid(&out, 16), "the ramped part is requantized too: {out:?}");
        // From here on the signal is untouched.
        let mut out = [0.0f32; 24];
        input.fill_for_device(&mut out, 1, RATE, &status, Some(16), &mut Tpdf::default());
        assert_eq!(out.map(f32::to_bits).to_vec(), src[40..].iter().map(|s| s.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn each_track_in_a_ring_is_dithered_by_its_own_depth() {
        let status = bit_perfect_status();
        // 16-bit audio (on the grid), then from sample 16 a 24-bit track (off it).
        let a: Vec<f32> = (0..16).map(|i| (i as f32 * 977.0 - 7_000.0) / 32_768.0).collect();
        let b: Vec<f32> = (0..16).map(|i| (i as f32 * 0.031_7).sin() * 0.5 + 0.1 / 32_768.0).collect();
        let joined: Vec<f32> = a.iter().chain(&b).copied().collect();
        for (first, then) in [(Some(16), Some(24)), (Some(24), Some(16)), (None, Some(16))] {
            let (_p, mut m, input) = ring(&joined, false);
            let mut input = input.with_source(first, false);
            m.push(Marker { at: 16, source_bits: then }).unwrap();
            // One device buffer holds the end of one and the start of the other.
            let mut out = [0.0f32; 32];
            input.fill_for_device(&mut out, 2, RATE, &status, Some(16), &mut Tpdf::default());
            let (out_a, out_b) = out.split_at(16);
            for (part, src, bits) in [(out_a, &a, first), (out_b, &b, then)] {
                let exact = part.iter().zip(src).all(|(o, s)| o.to_bits() == s.to_bits());
                if bits == Some(16) {
                    assert!(exact, "{first:?} → {then:?}: the 16-bit track reaches the device untouched");
                } else {
                    assert!(!exact && on_grid(part, 16), "{first:?} → {then:?}: the {bits:?}-bit track is dithered");
                }
            }
        }
    }

    #[test]
    fn a_device_buffer_larger_than_the_scratch_is_filled_in_chunks() {
        // 10 stereo frames through a 3-frame scratch (3 + 3 + 3 + 1), with a
        // track boundary inside the second chunk.
        let src: Vec<f32> = (1..=20).map(|i| i as f32 / 32_768.0).collect();
        let (_p, mut m, input) = ring(&src, true);
        let mut input = input.with_source(Some(16), false);
        m.push(at(8)).unwrap();
        let status = bit_perfect_status();
        let (mut out, mut scratch) = ([0i16; 20], [0.0f32; 6]);
        let drained = fill_converted(&mut input, &mut out, &mut scratch, 2, RATE, &status, Some(16), &mut Tpdf::default());
        assert_eq!(out.to_vec(), (1..=20).collect::<Vec<i16>>(), "every chunk in order, nothing repeated or lost");
        assert_eq!(status.track_seq.load(Ordering::Relaxed), 1);
        assert_eq!(status.frames_played.load(Ordering::Relaxed), 6, "frames since the boundary");
        assert_eq!(status.underruns.load(Ordering::Relaxed), 0);
        assert!(!drained, "the chunks after the end don't hide that this buffer has the last samples");
        let drained = fill_converted(&mut input, &mut out, &mut scratch, 2, RATE, &status, Some(16), &mut Tpdf::default());
        assert!(drained && out == [0; 20]);
    }

    #[test]
    fn the_alsa_card_is_read_from_each_form_of_device_path() {
        let paths = [("front:1", Some(1)), ("hw:2,0", Some(2)), ("hdmi:3,2", Some(3)), ("surround51:CARD=4", Some(4)), ("hw:12,3", Some(12))];
        for (path, card) in paths {
            assert_eq!(alsa_card_of(path), card, "{path}");
        }
        // A card by name, or no card at all, isn't an index.
        for path in ["hw:CARD=Intel,0", "default", "pipewire:", ""] {
            assert_eq!(alsa_card_of(path), None, "{path}");
        }
    }

    #[test]
    fn a_seek_fade_with_less_queued_than_its_length_fades_what_there_is() {
        let status = Status::default();
        // The fade is 4 frames at 1 kHz; only 2 are queued.
        let (_p, _m, mut input) = ring(&[0.8; 4], false);
        input.ctl.hold();
        let mut out = [9.0f32; 16];
        input.fill(&mut out, 2, RATE, &status);
        assert_eq!(out[..4], [0.8, 0.8, 0.4, 0.4], "faded over the two frames there are");
        assert!(out[4..].iter().all(|s| *s == 0.0));
        assert!(input.samples.is_empty());
    }

    #[test]
    fn a_16_bit_cpal_device_gets_dither_not_truncation() {
        // A quarter of a 16-bit step, from a 24-bit source: truncation would
        // turn all of it into silence; dither keeps it, on average.
        let quarter = 0.25 / 32_768.0;
        let samples = vec![quarter as f32; 64];
        let (_p, _m, input) = ring(&samples, true);
        let mut input = input.with_source(Some(24), false);
        let status = Status::default();
        status.set_volume(1.0);
        let mut out = [0i16; 64];
        let mut scratch = vec![0.0f32; 128];
        fill_converted(&mut input, &mut out, &mut scratch, 2, RATE, &status, Some(16), &mut Tpdf::default());
        assert!(out.iter().any(|&s| s != 0), "dither keeps sub-step detail");
        assert!(out.iter().all(|&s| (-2..=2).contains(&s)), "{out:?}");

        // Bit-perfect content already on the grid passes through exactly.
        let exact: Vec<f32> = (0..64).map(|i| (i as f32 - 32.0) / 32_768.0).collect();
        let (_p, _m, input) = ring(&exact, true);
        let mut input = input.with_source(Some(16), false);
        let status = bit_perfect_status();
        let mut out = [0i16; 64];
        fill_converted(&mut input, &mut out, &mut scratch, 2, RATE, &status, Some(16), &mut Tpdf::default());
        assert_eq!(out.to_vec(), (0..64).map(|i| i as i16 - 32).collect::<Vec<_>>());
    }
}
