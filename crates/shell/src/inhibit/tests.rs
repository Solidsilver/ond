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
