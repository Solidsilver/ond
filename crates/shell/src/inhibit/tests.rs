use super::*;
use std::sync::{Arc, Mutex};
use testkit::wait_until;

#[derive(Clone, Default)]
struct Fake {
    calls: Arc<Mutex<Vec<&'static str>>>,
    fail: bool,
}

impl Inhibitor for Fake {
    fn acquire(&mut self) -> Result<(), String> {
        self.calls.lock().unwrap().push("acquire");
        if self.fail { Err("no portal".into()) } else { Ok(()) }
    }
    fn release(&mut self) {
        self.calls.lock().unwrap().push("release");
    }
}

impl Fake {
    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }
}

const QUICK: Duration = Duration::from_millis(20);

#[test]
fn a_wish_passes_on_only_once_it_has_held() {
    let settle = Duration::from_secs(2);
    let t0 = Instant::now();
    let mut wish = Settle::default();
    assert_eq!(wish.due(settle), None, "nothing pending");
    wish.set(true, t0);
    assert_eq!(wish.settled(settle, t0 + Duration::from_secs(1)), None);
    // Pausing and playing again restarts the wait.
    wish.set(false, t0 + Duration::from_secs(1));
    wish.set(true, t0 + Duration::from_millis(1500));
    assert_eq!(wish.due(settle), Some(t0 + Duration::from_millis(3500)));
    assert_eq!(wish.settled(settle, t0 + Duration::from_secs(3)), None);
    assert_eq!(wish.settled(settle, t0 + Duration::from_millis(3500)), Some(true));
    assert_eq!(wish.settled(settle, t0 + Duration::from_secs(9)), None, "handed out once");
    assert_eq!(wish.due(settle), None);
}

#[test]
fn quick_toggles_reach_the_system_as_one_request_and_dropping_lets_go() {
    let fake = Fake::default();
    let (tx, worker) = spawn(fake.clone(), QUICK).unwrap();
    for on in [true, false, true, false, true] {
        tx.send(on).unwrap();
    }
    wait_until("the inhibitor to be taken", || !fake.calls().is_empty());
    tx.send(false).unwrap();
    wait_until("the inhibitor to be let go", || fake.calls().len() == 2);
    tx.send(true).unwrap();
    wait_until("the inhibitor to be taken again", || fake.calls().len() == 3);
    drop(tx);
    worker.join().unwrap();
    assert_eq!(fake.calls(), ["acquire", "release", "acquire", "release"]);
}

#[test]
fn a_refused_request_is_never_released() {
    let fake = Fake { fail: true, ..Fake::default() };
    let (tx, worker) = spawn(fake.clone(), QUICK).unwrap();
    tx.send(true).unwrap();
    wait_until("the request", || !fake.calls().is_empty());
    tx.send(false).unwrap();
    tx.send(true).unwrap();
    wait_until("the retry", || fake.calls().len() == 2);
    drop(tx);
    worker.join().unwrap();
    assert_eq!(fake.calls(), ["acquire", "acquire"]);
}

#[test]
fn suspend_passes_on_only_changes() {
    let mut suspend = Suspend::new("test");
    suspend.hold(false);
    assert!(suspend.tx.is_none(), "nothing to say until it plays");
}

/// How a fake bus answers `Close`.
#[derive(Clone, Copy, PartialEq)]
enum Closing {
    Works,
    Fails,
    /// Doesn't answer; the call gives up at the link's deadline.
    Stalls,
}

/// A portal that, like the real one, ends a connection's inhibitors when the
/// connection goes away, and counts how many are alive.
#[derive(Clone)]
struct Bus {
    state: Arc<Mutex<BusState>>,
}

struct BusState {
    closing: Closing,
    inhibit_fails: bool,
    /// Live inhibitors per connection, by the connection's number.
    held: Vec<usize>,
    timeouts: Vec<Duration>,
}

impl Bus {
    fn new(closing: Closing) -> Self {
        Self { state: Arc::new(Mutex::new(BusState { closing, inhibit_fails: false, held: Vec::new(), timeouts: Vec::new() })) }
    }
    fn live(&self) -> usize {
        self.state.lock().unwrap().held.iter().sum()
    }
    fn connections(&self) -> usize {
        self.state.lock().unwrap().held.len()
    }
}

struct BusLink {
    state: Arc<Mutex<BusState>>,
    n: usize,
    timeout: Duration,
}

impl Connect for Bus {
    type Link = BusLink;
    fn connect(&mut self, timeout: Duration) -> Result<BusLink, String> {
        let mut state = self.state.lock().unwrap();
        state.held.push(0);
        state.timeouts.push(timeout);
        Ok(BusLink { state: self.state.clone(), n: state.held.len() - 1, timeout })
    }
}

impl Link for BusLink {
    type Handle = usize;
    fn inhibit(&self, _reason: &str) -> Result<usize, String> {
        let mut state = self.state.lock().unwrap();
        // A timed-out request the portal went on to grant.
        state.held[self.n] += 1;
        assert!(state.held.iter().sum::<usize>() <= 1, "two inhibitors alive at once");
        if state.inhibit_fails { Err("timed out".into()) } else { Ok(self.n) }
    }
    fn close(&self, handle: usize) -> Result<(), String> {
        let closing = self.state.lock().unwrap().closing;
        if closing == Closing::Stalls {
            std::thread::sleep(self.timeout);
            return Err("timed out".into());
        }
        let mut state = self.state.lock().unwrap();
        match closing {
            Closing::Works => {
                state.held[handle] -= 1;
                Ok(())
            }
            Closing::Fails | Closing::Stalls => Err("org.freedesktop.DBus.Error.Failed".into()),
        }
    }
}

impl Drop for BusLink {
    fn drop(&mut self) {
        self.state.lock().unwrap().held[self.n] = 0;
    }
}

#[test]
fn every_portal_call_has_a_deadline_and_a_working_bus_keeps_its_connection() {
    let bus = Bus::new(Closing::Works);
    let mut portal = Portal::new(bus.clone(), "test", QUICK);
    for _ in 0..3 {
        portal.acquire().unwrap();
        assert_eq!(bus.live(), 1);
        portal.release();
        assert_eq!(bus.live(), 0);
    }
    assert_eq!(bus.connections(), 1, "one connection serves every request");
    assert_eq!(bus.state.lock().unwrap().timeouts, [QUICK]);
}

#[test]
fn a_failed_or_stalled_close_drops_the_connection_and_lets_go() {
    for closing in [Closing::Fails, Closing::Stalls] {
        let bus = Bus::new(closing);
        let mut portal = Portal::new(bus.clone(), "test", QUICK);
        portal.acquire().unwrap();
        portal.release();
        assert_eq!(bus.live(), 0, "the dropped connection takes its inhibitor with it");
        portal.acquire().unwrap();
        assert_eq!(bus.connections(), 2, "the next request opens a fresh connection");
        assert_eq!(bus.live(), 1);
        drop(portal);
        assert_eq!(bus.live(), 0);
    }
}

#[test]
fn an_uncertain_request_drops_the_connection_so_nothing_is_left_held() {
    let bus = Bus::new(Closing::Works);
    bus.state.lock().unwrap().inhibit_fails = true;
    let mut portal = Portal::new(bus.clone(), "test", QUICK);
    assert!(portal.acquire().is_err());
    assert_eq!(bus.live(), 0, "a request granted after its deadline dies with the connection");
    bus.state.lock().unwrap().inhibit_fails = false;
    portal.acquire().unwrap();
    assert_eq!((bus.connections(), bus.live()), (2, 1));
}

#[test]
fn the_worker_never_holds_two_inhibitors_through_a_failing_close() {
    let bus = Bus::new(Closing::Stalls);
    let (tx, worker) = spawn(Portal::new(bus.clone(), "test", QUICK), QUICK).unwrap();
    for on in [true, false, true, false, true] {
        tx.send(on).unwrap();
        // Each wish holds long enough to reach the bus before the next.
        wait_until("the wish to reach the bus", || bus.live() == usize::from(on));
    }
    drop(tx);
    worker.join().unwrap();
    assert_eq!(bus.live(), 0);
    assert_eq!(bus.connections(), 3, "each request after a lost close starts afresh");
}
