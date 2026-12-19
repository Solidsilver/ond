//! Whether a cpal stream is alive, and what its errors say.
//!
//! cpal's ALSA worker reports an error and goes straight round its loop
//! again. While the error stands it does that as fast as the CPU allows,
//! with nothing to wait on, and two things make one stand when Ond plays
//! through ALSA's PulseAudio plugin:
//!
//! - **A new stream's first moment.** Up to alsa-plugins 1.2.12 the plugin's
//!   `pulse_delay` means to wait for the server's first timing report, but
//!   tests libpulse's "no data yet" with the wrong sign and answers `EIO`.
//!   Until the report arrives (a round trip to the server), every
//!   `snd_pcm_avail_delay` fails: hundreds in a few milliseconds, then none.
//!   It happens after each open, and after an underrun, which makes cpal
//!   prepare the stream anew. No audio is lost to it: there's none in the
//!   stream yet. (Fixed upstream in September 2026, after 1.2.12.)
//! - **The server going away.** Every call fails from then on, and the plugin
//!   never reconnects: the stream is dead and the worker a busy loop.
//!
//! [`Health::failed`] runs on the worker, in its error callback, so it can
//! slow the loop down: errors with no audio asked for in between are paced,
//! further apart the longer they last. If they last [`DEAD_AFTER`] (or cpal
//! says the stream is finished) the stream is [`dead`](Health::dead), and the
//! engine starts another. The log gets each error once, and how many more
//! there were once they've stopped.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Errors this long, without the stream asking for audio once, mean it's dead.
const DEAD_AFTER: Duration = Duration::from_secs(1);
/// ... if there were at least this many: two, far apart, are just two errors.
const DEAD_ERRORS: u32 = 20;
/// How long an error stays away before its repeats are summed up.
const QUIET: Duration = Duration::from_secs(2);
/// An error that never stays away is summed up this often.
const SUM_EVERY: Duration = Duration::from_secs(60);
/// Different errors counted at once.
const RUNS: usize = 8;

/// One stream's health: told by its callbacks, read by the engine's thread.
#[derive(Debug, Default)]
pub(crate) struct Health {
    /// Times the stream asked for audio. Realtime callback.
    fed: AtomicU64,
    dead: AtomicBool,
    errors: Mutex<Errors>,
}

#[derive(Debug, Default)]
struct Errors {
    log: Log,
    /// The errors since the stream last asked for audio: how many, since
    /// when, and what `fed` was.
    unfed: Option<(u32, Instant, u64)>,
}

impl Health {
    /// The stream asked for audio. Realtime-safe.
    pub(crate) fn fed(&self) {
        self.fed.fetch_add(1, Ordering::Relaxed);
    }

    /// The stream won't play again.
    pub(crate) fn dead(&self) -> bool {
        self.dead.load(Ordering::Acquire)
    }

    /// Takes an error from the stream. Returns how long the thread it came
    /// on should rest before it goes on.
    pub(crate) fn failed(&self, e: &cpal::Error, now: Instant) -> Duration {
        use cpal::ErrorKind as K;
        let text = e.to_string();
        let mut errors = self.errors();
        // It plays on: not a failure.
        if matches!(e.kind(), K::DeviceChanged | K::RealtimeDenied) {
            tracing::info!("output stream: {text}");
            return Duration::ZERO;
        }
        let expected = timing_pending(e.kind(), &text);
        for line in errors.log.note(&text, expected, now) {
            line.write();
        }
        let fed = self.fed.load(Ordering::Relaxed);
        let (count, since) = match errors.unfed {
            Some((n, since, at)) if at == fed => (n + 1, since),
            _ => (1, now),
        };
        errors.unfed = Some((count, since, fed));
        let finished = matches!(e.kind(), K::DeviceNotAvailable | K::StreamInvalidated);
        let stuck = count >= DEAD_ERRORS && now.duration_since(since) >= DEAD_AFTER;
        if (finished || stuck) && !self.dead.swap(true, Ordering::AcqRel) {
            tracing::warn!("output stream: it has stopped for good ({text})");
        }
        pause(count)
    }

    /// Logs the count of errors that have stopped coming; with `all`, of every
    /// one (the stream is closed).
    pub(crate) fn sum_up(&self, all: bool) {
        for line in self.errors().log.sum_up(Instant::now(), all) {
            line.write();
        }
    }

    fn errors(&self) -> MutexGuard<'_, Errors> {
        self.errors.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The plugin's `EIO` for "the server hasn't reported the timing yet" (see
/// the module header). If it isn't that, it lasts, and the stream is found
/// dead with the error in the log.
fn timing_pending(kind: cpal::ErrorKind, text: &str) -> bool {
    cfg!(target_os = "linux") && kind == cpal::ErrorKind::BackendError && text.contains("'snd_pcm_avail_delay'") && text.contains("(5)")
}

/// How long to rest after the `n`th error in a row. Not after the first: an
/// underrun is mended by going on at once.
fn pause(n: u32) -> Duration {
    Duration::from_millis(match n {
        0 | 1 => 0,
        2..=10 => 1,
        11..=30 => 5,
        _ => 20,
    })
}

/// A line for the log, at debug if it's an error we know to be harmless.
#[derive(Debug, PartialEq)]
struct Line {
    text: String,
    expected: bool,
}

impl Line {
    fn write(&self) {
        if self.expected {
            tracing::debug!("output stream, waiting for the sound server: {}", self.text);
        } else {
            tracing::warn!("output stream: {}", self.text);
        }
    }
}

/// The same error coming again and again.
#[derive(Debug)]
struct Run {
    text: String,
    expected: bool,
    /// Since the last line about it.
    repeats: u64,
    since: Instant,
    last: Instant,
}

impl Run {
    fn sum(&self) -> Option<Line> {
        (self.repeats > 0).then(|| {
            let over = self.last.duration_since(self.since).as_millis().max(1);
            let times = if self.repeats == 1 { "time" } else { "times" };
            Line { text: format!("{} ({} more {times} in {over} ms)", self.text, self.repeats), expected: self.expected }
        })
    }
}

/// Says each error once, then how often it came again.
#[derive(Debug, Default)]
struct Log(Vec<Run>);

impl Log {
    /// The lines to write for an error that has just come.
    fn note(&mut self, text: &str, expected: bool, now: Instant) -> Vec<Line> {
        if let Some(run) = self.0.iter_mut().find(|r| r.text == text) {
            run.repeats += 1;
            run.last = now;
            return Vec::new();
        }
        let mut lines = Vec::new();
        if self.0.len() >= RUNS {
            lines.extend(self.0.remove(0).sum());
        }
        self.0.push(Run { text: text.to_owned(), expected, repeats: 0, since: now, last: now });
        lines.push(Line { text: text.to_owned(), expected });
        lines
    }

    /// The lines for errors that have stopped, or go on and on.
    fn sum_up(&mut self, now: Instant, all: bool) -> Vec<Line> {
        let mut lines = Vec::new();
        self.0.retain_mut(|run| {
            let over = all || now.duration_since(run.last) >= QUIET;
            if over || now.duration_since(run.since) >= SUM_EVERY {
                lines.extend(run.sum());
                (run.repeats, run.since) = (0, now);
            }
            !over
        });
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::{Error, ErrorKind};

    const MS: Duration = Duration::from_millis(1);

    fn lost() -> Error {
        Error::with_message(ErrorKind::BackendError, "ALSA function 'snd_pcm_poll_descriptors_revents' failed with error 'Unknown errno (-5)'")
    }

    /// Reports `e` for `time`, resting as it's told to. Returns how many fitted in.
    fn fail_for(h: &Health, e: &Error, start: Instant, time: Duration) -> u32 {
        let (mut now, mut n) = (start, 0);
        while now < start + time && !h.dead() {
            // A worker's turn round its loop takes a few microseconds.
            now += h.failed(e, now) + Duration::from_micros(5);
            n += 1;
        }
        n
    }

    #[test]
    fn a_burst_that_ends_leaves_the_stream_alive_and_doesnt_spin() {
        let h = Health::default();
        let n = fail_for(&h, &lost(), Instant::now(), 40 * MS);
        assert!(n < 25, "{n} turns in 40 ms");
        assert!(!h.dead());
        h.fed();
        // Another, later: counted from its own start.
        fail_for(&h, &lost(), Instant::now() + 5000 * MS, 900 * MS);
        assert!(!h.dead());
    }

    #[test]
    fn errors_that_never_end_mean_the_stream_is_dead() {
        let h = Health::default();
        let n = fail_for(&h, &lost(), Instant::now(), 10 * DEAD_AFTER);
        assert!(h.dead());
        assert!(n < 120, "{n} turns before it was given up");
    }

    #[test]
    fn errors_between_audio_are_only_errors() {
        let h = Health::default();
        let start = Instant::now();
        for i in 0..500 {
            h.failed(&ErrorKind::Xrun.into(), start + i * 20 * MS);
            h.fed();
        }
        assert!(!h.dead(), "ten seconds of underruns, and it still plays");
    }

    #[test]
    fn a_stream_cpal_gave_up_on_is_dead_at_once_and_one_it_moved_is_not() {
        let h = Health::default();
        h.failed(&ErrorKind::DeviceChanged.into(), Instant::now());
        assert!(!h.dead());
        h.failed(&ErrorKind::DeviceNotAvailable.into(), Instant::now());
        assert!(h.dead());
    }

    #[test]
    fn a_repeated_error_is_logged_once_with_a_count() {
        let (mut log, start) = (Log::default(), Instant::now());
        let texts = |lines: Vec<Line>| lines.into_iter().map(|l| l.text).collect::<Vec<_>>();
        assert_eq!(texts(log.note("xrun", false, start)), ["xrun"]);
        for i in 0..689 {
            let first = log.note("eio", false, start + i * MS / 100);
            assert_eq!(first.len(), usize::from(i == 0));
        }
        assert!(log.sum_up(start + 500 * MS, false).is_empty(), "it may not be over");
        assert_eq!(texts(log.sum_up(start + 3000 * MS, false)), ["eio (688 more times in 6 ms)"], "and nothing more about the one that came once");
        assert_eq!(texts(log.note("eio", false, start + 9000 * MS)), ["eio"], "the next burst is news");
        log.note("eio", false, start + 9001 * MS);
        assert_eq!(texts(log.sum_up(start + 9001 * MS, true)), ["eio (1 more time in 1 ms)"], "closing says what's left");
    }

    #[test]
    fn an_error_that_goes_on_is_summed_up_now_and_then() {
        let (mut log, start) = (Log::default(), Instant::now());
        let mut lines = 0;
        for s in 0..180 {
            let now = start + Duration::from_secs(s);
            lines += log.note("eio", false, now).len() + log.sum_up(now, false).len();
        }
        assert!((3..=4).contains(&lines), "{lines} lines in three minutes");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_plugins_missing_timing_is_called_expected() {
        assert!(timing_pending(ErrorKind::BackendError, "ALSA function 'snd_pcm_avail_delay' failed with error 'I/O error (5)'"));
        assert!(!timing_pending(ErrorKind::BackendError, "ALSA function 'snd_pcm_avail_delay' failed with error 'No such device (19)'"));
        assert!(!timing_pending(ErrorKind::BackendError, &lost().to_string()));
    }
}
