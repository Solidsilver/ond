//! Holding off system suspend while the user listens.
//!
//! A phone with idle suspend turned on sleeps some minutes after its screen
//! locks, and playback dies with it. [`Suspend`] asks the system to stay up
//! while the app says it's playing and lets go when it says it isn't. The
//! asking happens on a worker thread of its own, so a frame never waits on
//! the bus, and a change only goes out once it has held for a moment, so a
//! run of quick play and pause presses costs one call or none. A failure is
//! logged once; the app plays on regardless.
//!
//! On Linux the request goes through the XDG Inhibit portal, which works in
//! and out of a Flatpak. Elsewhere [`Suspend`] does nothing. Letting go when
//! the app exits is a courtesy: the portal drops an inhibitor whose owner
//! leaves the bus anyway.

// The worker is Linux's alone; elsewhere only the tests drive it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

#[cfg(target_os = "linux")]
mod linux;

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How long a change must hold before it reaches the system.
const SETTLE: Duration = Duration::from_secs(2);

/// What the worker drives: the portal on Linux, a fake in tests.
trait Inhibitor {
    /// Starts holding off suspend. An error is said once by the worker.
    fn acquire(&mut self) -> Result<(), String>;
    /// Stops holding it off. Called only after a successful `acquire`.
    fn release(&mut self);
}

/// Keeps the system awake while [`hold`](Self::hold) says so. Dropping it lets go.
pub struct Suspend {
    reason: &'static str,
    held: bool,
    tx: Option<Sender<bool>>,
}

impl Suspend {
    /// `reason` is shown by systems that list what's keeping them awake.
    pub fn new(reason: &'static str) -> Self {
        Self { reason, held: false, tx: None }
    }

    /// Says whether the system should stay awake. Cheap to call every time the
    /// playback state might have changed: only a change is passed on, and the
    /// worker starts at the first one.
    pub fn hold(&mut self, on: bool) {
        if on == self.held {
            return;
        }
        self.held = on;
        if self.tx.is_none() {
            self.tx = start(self.reason);
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(on);
        }
    }
}

#[cfg(target_os = "linux")]
fn start(reason: &'static str) -> Option<Sender<bool>> {
    spawn(linux::Portal::new(reason), SETTLE).map(|(tx, _)| tx)
}

#[cfg(not(target_os = "linux"))]
fn start(_reason: &'static str) -> Option<Sender<bool>> {
    None
}

fn spawn(inhibitor: impl Inhibitor + Send + 'static, settle: Duration) -> Option<(Sender<bool>, std::thread::JoinHandle<()>)> {
    let (tx, rx) = channel();
    match std::thread::Builder::new().name("inhibit".into()).spawn(move || run(inhibitor, rx, settle)) {
        Ok(worker) => Some((tx, worker)),
        Err(e) => {
            tracing::warn!("can't keep the system awake: {e}");
            None
        }
    }
}

fn run(mut inhibitor: impl Inhibitor, rx: Receiver<bool>, settle: Duration) {
    let mut wanted = Settle::default();
    let mut held = false;
    let mut warned = false;
    loop {
        let got = match wanted.due(settle) {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
        };
        match got {
            Ok(on) => wanted.set(on, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if let Some(on) = wanted.settled(settle, Instant::now())
            && on != held
        {
            if on {
                match inhibitor.acquire() {
                    Ok(()) => held = true,
                    Err(e) if !warned => {
                        warned = true;
                        tracing::warn!("can't keep the system awake while playing: {e}");
                    }
                    Err(e) => tracing::debug!("inhibit: {e}"),
                }
            } else {
                inhibitor.release();
                held = false;
            }
        }
    }
    if held {
        inhibitor.release();
    }
}

/// The latest wish and when it was made, for passing on only those that hold.
#[derive(Default)]
struct Settle {
    on: bool,
    since: Option<Instant>,
}

impl Settle {
    fn set(&mut self, on: bool, now: Instant) {
        if on != self.on || self.since.is_none() {
            self.on = on;
            self.since = Some(now);
        }
    }

    /// When the pending wish will have held long enough, if one is pending.
    fn due(&self, settle: Duration) -> Option<Instant> {
        self.since.map(|at| at + settle)
    }

    /// The wish, once it has held for `settle`; it's handed out once.
    fn settled(&mut self, settle: Duration, now: Instant) -> Option<bool> {
        let at = self.since?;
        (now >= at + settle).then(|| {
            self.since = None;
            self.on
        })
    }
}

#[cfg(test)]
mod tests;
