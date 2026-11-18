use super::*;
use async_trait::async_trait;
use sources::admin::{LibrarySummary, Listeners, Overview, Task};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use testkit::{Deadline, wait_until};

struct FakeAdmin {
    reads: AtomicUsize,
    fail: Option<&'static str>,
    events: Mutex<Option<mpsc::Receiver<sources::Result<Event>>>>,
    dropped: Arc<AtomicBool>,
}

use std::sync::Mutex;
struct FakeEvents {
    rx: mpsc::Receiver<sources::Result<Event>>,
    dropped: Arc<AtomicBool>,
}
impl Drop for FakeEvents {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Release);
    }
}
#[async_trait]
impl sources::admin::Events for FakeEvents {
    async fn next(&mut self) -> Option<sources::Result<Event>> {
        self.rx.recv().await
    }
}
#[async_trait]
impl Admin for FakeAdmin {
    async fn overview(&self) -> sources::Result<Overview> {
        self.reads.fetch_add(1, Ordering::AcqRel);
        if self.fail == Some("snapshot") {
            return Err(sources::Error::Network("down".into()));
        }
        Ok(Overview::default())
    }
    async fn tasks(&self) -> sources::Result<Vec<Task>> {
        Ok(vec![])
    }
    async fn listeners(&self) -> sources::Result<Listeners> {
        Ok(Listeners { listening: vec![], online: vec![] })
    }
    async fn libraries_summary(&self) -> sources::Result<Vec<LibrarySummary>> {
        Ok(vec![])
    }
    async fn scan(&self, _: &String, _: bool) -> sources::Result<()> {
        Err(sources::Error::Network("down".into()))
    }
    async fn events(&self) -> sources::Result<EventStream> {
        if self.fail == Some("connect") {
            return Err(sources::Error::Network("down".into()));
        }
        Ok(Box::new(FakeEvents { rx: self.events.lock().unwrap().take().unwrap(), dropped: self.dropped.clone() }))
    }
}

#[test]
fn closing_or_ending_a_session_drops_the_stream_and_closed_pages_never_notify() {
    for end_session in [false, true] {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        let bridge = Bridge::new(
            rt.handle().clone(),
            tx,
            Arc::new(move || {
                count.fetch_add(1, Ordering::AcqRel);
            }),
            Keeper::start(),
            Arc::new(Paths { config_file: dir.path().join("settings.json"), shelves: dir.path().join("shelves"), art_cache: dir.path().join("art") }),
        );
        let (events, incoming) = mpsc::channel(8);
        let dropped = Arc::new(AtomicBool::new(false));
        let admin = Arc::new(FakeAdmin { reads: AtomicUsize::new(0), fail: None, events: Mutex::new(Some(incoming)), dropped: dropped.clone() });
        bridge.open_server(admin, Data::default());
        let deadline = Deadline::new();
        loop {
            let message = rx.recv_timeout(deadline.left()).unwrap();
            if matches!(message, Msg::Server { event:ServerMsg::Data { data, .. }, .. } if data.last_refresh.is_some()) {
                break;
            }
        }
        if end_session {
            bridge.end_session();
        } else {
            bridge.close_server();
        }
        wait_until("the server stream to drop", || dropped.load(Ordering::Acquire));
        let before = wakes.load(Ordering::Acquire);
        assert!(events.blocking_send(Ok(Event::Live(true))).is_err());
        assert_eq!(wakes.load(Ordering::Acquire), before);
    }
}

#[test]
fn forbidden_is_distinct_from_a_network_or_other_server_failure() {
    let forbidden = ServerFailure::from(sources::Error::Server { status: 403, message: None });
    assert!(forbidden.forbidden);
    assert!(!forbidden.failure.is_network());
    assert!(!ServerFailure::from(sources::Error::Network("down".into())).forbidden);
    assert!(!ServerFailure::from(sources::Error::Server { status: 500, message: None }).forbidden);
}

#[test]
fn network_failures_from_reads_writes_and_sockets_end_page_work() {
    for stage in ["snapshot", "write", "socket", "connect"] {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let bridge = Bridge::new(
            rt.handle().clone(),
            tx,
            Arc::new(|| {}),
            Keeper::start(),
            Arc::new(Paths { config_file: dir.path().join("settings.json"), shelves: dir.path().join("shelves"), art_cache: dir.path().join("art") }),
        );
        let (events, incoming) = mpsc::channel(8);
        let dropped = Arc::new(AtomicBool::new(false));
        let admin = Arc::new(FakeAdmin { reads: AtomicUsize::new(0), fail: Some(stage), events: Mutex::new(Some(incoming)), dropped: dropped.clone() });
        bridge.open_server(admin, Data::default());
        let deadline = Deadline::new();
        if matches!(stage, "write" | "socket") {
            loop {
                if matches!(rx.recv_timeout(deadline.left()).unwrap(), Msg::Server { event: ServerMsg::Data { data, .. }, .. } if data.last_refresh.is_some()) {
                    break;
                }
            }
            if stage == "write" {
                assert!(bridge.scan_server("l".into(), false));
            } else {
                events.blocking_send(Err(sources::Error::Network("down".into()))).unwrap();
            }
        }
        loop {
            if matches!(rx.recv_timeout(deadline.left()).unwrap(), Msg::Server { event: ServerMsg::Data { data, .. }, .. } if data.last_error.as_ref().is_some_and(|e| e.failure.is_network()))
            {
                break;
            }
        }
        wait_until("page work to stop after the network failure", || !bridge.refresh_server());
        if stage != "connect" {
            assert!(dropped.load(Ordering::Acquire));
        }
    }
}

#[test]
fn library_changes_request_an_account_sync_and_refresh_the_summaries() {
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let bridge = Bridge::new(
        rt.handle().clone(),
        tx,
        Arc::new(|| {}),
        Keeper::start(),
        Arc::new(Paths { config_file: dir.path().join("settings.json"), shelves: dir.path().join("shelves"), art_cache: dir.path().join("art") }),
    );
    let (events, incoming) = mpsc::channel(8);
    let admin = Arc::new(FakeAdmin { reads: AtomicUsize::new(0), fail: None, events: Mutex::new(Some(incoming)), dropped: Arc::new(AtomicBool::new(false)) });
    bridge.open_server(admin.clone(), Data::default());
    let deadline = Deadline::new();
    loop {
        if matches!(rx.recv_timeout(deadline.left()).unwrap(), Msg::Server { event: ServerMsg::Data { data, .. }, .. } if data.last_refresh.is_some()) {
            break;
        }
    }
    events.blocking_send(Ok(Event::LibrariesChanged)).unwrap();
    loop {
        if matches!(rx.recv_timeout(deadline.left()).unwrap(), Msg::Server { event: ServerMsg::Data { sync: true, .. }, .. }) {
            break;
        }
    }
    wait_until("the library summaries to refresh", || admin.reads.load(Ordering::Acquire) >= 2);
    bridge.close_server();
}
