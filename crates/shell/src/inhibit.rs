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
//!
//! That last rule is also the way out when the bus misbehaves. `Portal`
//! talks over a connection of its own and gives every call a deadline; when a
//! request's fate is unknown (a call that timed out, a reply it can't read)
//! or a release fails, it drops the connection, which ends whatever it held,
//! and opens a fresh one for the next request. So after a release nothing is
//! held, whatever the bus said, and there is never more than one inhibitor.

// The worker is Linux's alone; elsewhere only the tests drive it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

#[cfg(target_os = "linux")]
mod linux;

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How long a change must hold before it reaches the system.
const SETTLE: Duration = Duration::from_secs(2);

/// How long a call to the portal may take before it counts as lost.
#[cfg(target_os = "linux")]
const CALL_TIMEOUT: Duration = Duration::from_secs(3);

/// What the worker drives: the portal on Linux, a fake in tests.
trait Inhibitor {
    /// Starts holding off suspend. An error is said once by the worker, and
    /// leaves nothing held.
    fn acquire(&mut self) -> Result<(), String>;
    /// Stops holding it off, by whatever it takes: afterwards nothing is
    /// held. Called only after a successful `acquire`.
    fn release(&mut self);
}

/// Opens a connection to the inhibit service, one per [`Link`].
trait Connect {
    type Link: Link;
    /// Every call on the link gives up after `timeout`.
    fn connect(&mut self, timeout: Duration) -> Result<Self::Link, String>;
}

/// One connection to the inhibit service. Dropping it ends every inhibitor
/// taken over it.
trait Link {
    /// What closes an inhibitor again.
    type Handle;
    fn inhibit(&self, reason: &str) -> Result<Self::Handle, String>;
    fn close(&self, handle: Self::Handle) -> Result<(), String>;
}

/// The inhibitor over a [`Connect`]: see the module header for how it
/// recovers from a bus that fails or stalls.
struct Portal<C: Connect> {
    connect: C,
    reason: &'static str,
    timeout: Duration,
    link: Option<C::Link>,
    handle: Option<<C::Link as Link>::Handle>,
}

impl<C: Connect> Portal<C> {
    fn new(connect: C, reason: &'static str, timeout: Duration) -> Self {
        Self { connect, reason, timeout, link: None, handle: None }
    }

    /// Drops the connection, and with it anything taken over it.
    fn disconnect(&mut self) {
        self.handle = None;
        self.link = None;
    }
}

impl<C: Connect> Inhibitor for Portal<C> {
    fn acquire(&mut self) -> Result<(), String> {
        if self.handle.is_some() {
            self.release();
        }
        let link = match &self.link {
            Some(link) => link,
            None => self.link.insert(self.connect.connect(self.timeout)?),
        };
        match link.inhibit(self.reason) {
            Ok(handle) => {
                self.handle = Some(handle);
                Ok(())
            }
            Err(e) => {
                // A refusal holds nothing, but a timeout or an unreadable
                // reply may have left an inhibitor we have no handle for.
                self.disconnect();
                Err(e)
            }
        }
    }

    fn release(&mut self) {
        let (Some(link), Some(handle)) = (&self.link, self.handle.take()) else { return };
        if let Err(e) = link.close(handle) {
            tracing::debug!("inhibit: closing the request: {e}; dropping the connection instead");
            self.disconnect();
        }
    }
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
    spawn(Portal::new(linux::Session, reason, CALL_TIMEOUT), SETTLE).map(|(tx, _)| tx)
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
