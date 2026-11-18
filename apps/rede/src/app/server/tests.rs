use super::*;
use crate::app::fixture;

fn scan(id: &str) -> Task {
    Task {
        id: id.into(),
        kind: TaskKind::LibraryScan,
        library: Some("l".into()),
        library_name: Some("Books".into()),
        item: None,
        title: None,
        description: None,
        started: Some(sources::Stamp::EPOCH),
        finished: None,
        is_finished: false,
        failed: false,
        error: None,
        progress: None,
    }
}

fn snapshot(tasks: Vec<Task>) -> Snapshot {
    Snapshot { overview: Overview::default(), tasks, listeners: sources::admin::Listeners { listening: vec![], online: vec![] }, libraries: vec![] }
}

#[test]
fn finished_tasks_survive_refresh_and_a_duplicate_finish_does_not_sync_twice() {
    let mut data = Data::default();
    assert!(!data.refresh(snapshot(vec![scan("t")])));
    let mut finished = scan("t");
    finished.is_finished = true;
    finished.failed = true;
    finished.error = Some("Permission denied".into());
    assert!(data.event(Event::TaskFinished(finished.clone())));
    assert!(!data.event(Event::TaskFinished(finished)));
    assert!(!data.refresh(snapshot(vec![])));
    assert_eq!(data.tasks.len(), 1);
    assert!(data.tasks[0].failed);
    assert_eq!(data.tasks[0].error.as_deref(), Some("Permission denied"));
}

#[test]
fn a_scan_that_disappears_while_disconnected_syncs_without_inventing_an_outcome() {
    let mut data = Data::default();
    data.refresh(snapshot(vec![scan("t")]));
    assert!(data.refresh(snapshot(vec![])));
    assert!(data.tasks[0].is_finished);
    assert_eq!(data.tasks[0].finished, None);
    assert!(!data.refresh(snapshot(vec![])));
}

#[test]
fn an_unchanged_http_refresh_does_not_need_an_idle_frame() {
    let mut data = Data::default();
    data.refresh(snapshot(vec![]));
    let old = data.clone();
    data.refresh(snapshot(vec![]));
    assert!(data.visible_eq(&old));
    assert!(data.last_refresh >= old.last_refresh);
    data.event(Event::Live(true));
    assert!(!data.visible_eq(&old));
}

#[test]
fn closed_pages_and_prior_sessions_reject_already_queued_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = fixture::app(&egui::Context::default(), dir.path(), 1);
    app.server.open = true;
    app.server.page = 7;
    let mut data = Data { live: true, ..Default::default() };
    data.tasks.push(scan("stale"));
    let session = app.bridge.session();
    app.handle(crate::bridge::Msg::Server {
        session: session.wrapping_add(1),
        page: Some(7),
        event: ServerMsg::Data { data: Box::new(data.clone()), sync: false },
    });
    assert!(app.server.data.tasks.is_empty());
    app.server_action(ServerAction::Close);
    app.handle(crate::bridge::Msg::Server { session, page: Some(7), event: ServerMsg::Data { data: Box::new(data), sync: false } });
    assert!(app.server.data.tasks.is_empty());
    assert!(!app.server.data.live);
}

#[test]
fn offline_and_teardown_stop_live_work_and_retain_only_the_right_accounts_data() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = fixture::app(&egui::Context::default(), dir.path(), 1);
    app.server.open = true;
    app.server.data.live = true;
    app.server.data.tasks.push(scan("t"));
    app.show_failure(crate::failure::Failure::Network("down".into()));
    assert!(!app.server.data.live);
    assert!(app.server.open && app.sync.offline);
    assert_eq!(app.server.data.tasks.len(), 1);
    app.teardown_session();
    assert!(!app.server.open);
    assert!(app.server.admin.is_none());
    assert!(app.server.data.tasks.is_empty());
}

#[test]
fn scan_finishes_during_a_sync_coalesce_into_one_catch_up_pass() {
    use std::sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    };
    use testkit::{Answer, Deadline, JsonFake, wait_until};
    let (release, released) = std::sync::mpsc::channel();
    let released = Mutex::new(released);
    let calls = AtomicUsize::new(0);
    let fake = JsonFake::start(move |request| {
        assert_eq!(request.path(), "/api/libraries");
        if calls.fetch_add(1, Ordering::AcqRel) == 0 {
            released.lock().unwrap().recv_timeout(Deadline::new().left()).unwrap();
        }
        Answer::ok(r#"{"libraries":[]}"#)
    });
    let dir = tempfile::tempdir().unwrap();
    let mut app = fixture::app(&egui::Context::default(), dir.path(), 1);
    let account = app.session.account.as_ref().unwrap().id;
    let client = abs::Client::new(fake.base(), abs::DeviceInfo::new("test", "0")).unwrap().with_tokens(abs::Tokens::new("a", "r"));
    app.session.source = Some(Arc::new(sources::AbsSource::new(account, client, vec![])));
    app.server.open = true;
    app.sync_now();
    wait_until("the first sync to list libraries", || fake.count("/api/libraries") == 1);
    for _ in 0..2 {
        app.server_message(Some(app.server.page), ServerMsg::Data { data: Box::new(Data::default()), sync: true });
    }
    release.send(()).unwrap();
    wait_until("both sync passes to finish", || {
        while let Ok(message) = app.inbox.try_recv() {
            app.handle(message);
        }
        !app.sync.running
    });
    assert_eq!(fake.count("/api/libraries"), 2);
    assert!(!app.sync.pending);
}

#[test]
fn a_pending_catch_up_sync_respects_the_servers_retry_delay() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = fixture::app(&egui::Context::default(), dir.path(), 1);
    app.sync.running = true;
    app.server.open = true;
    app.server_message(Some(app.server.page), ServerMsg::Data { data: Box::new(Data::default()), sync: true });
    app.sync_done(crate::sync::Outcome::Busy { retry_after: None });
    assert!(!app.sync.running);
    assert!(app.sync.pending);
    assert!(app.sync.retry_at.is_some());
}

#[test]
fn server_network_failures_use_connectivity_retries_and_stay_quiet_offline() {
    use crate::failure::Failure;
    let dir = tempfile::tempdir().unwrap();
    let mut app = fixture::app(&egui::Context::default(), dir.path(), 1);
    app.server.open = true;
    let data = Data { live: true, last_error: Some(sources::Error::Network("down".into()).into()), ..Default::default() };
    app.server_message(Some(app.server.page), ServerMsg::Data { data: Box::new(data.clone()), sync: false });
    assert!(app.sync.offline);
    assert!(app.sync.retry_at.is_some());
    assert!(!app.server.data.live);
    assert!(app.server.data.last_error.is_none());
    assert!(app.server.open);
    let retry = app.sync.retry_at;
    app.ui.notice = None;
    app.server_message(Some(app.server.page), ServerMsg::Data { data: Box::new(data), sync: false });
    assert_eq!(app.sync.retry_at, retry);
    assert!(app.ui.notice.is_none());
    assert!(app.server.data.last_error.is_none());
    for failure in [Failure::Server("refused".into()), Failure::Local("not connected".into())] {
        let data = Data { last_error: Some(ServerFailure { failure: failure.clone(), forbidden: false, signed_out: false }), ..Default::default() };
        app.server_message(Some(app.server.page), ServerMsg::Data { data: Box::new(data), sync: false });
        assert_eq!(app.server.data.last_error.as_ref().unwrap().failure, failure);
    }
}

#[test]
fn a_cold_offline_account_gets_its_admin_handle_only_after_reconnecting() {
    use testkit::{Answer, JsonFake, wait_until};
    let fake = JsonFake::start(|request| {
        assert_eq!(request.path(), "/api/authorize");
        Answer::ok(r#"{"user":{"id":"u","type":"admin"}}"#)
    });
    let dir = tempfile::tempdir().unwrap();
    let mut app = fixture::app(&egui::Context::default(), dir.path(), 1);
    let client = abs::Client::new(fake.base(), abs::DeviceInfo::new("test", "0")).unwrap().with_tokens(abs::Tokens::new("a", "r"));
    app.session.source = Some(Arc::new(sources::AbsSource::new(app.session.account.as_ref().unwrap().id, client, vec![])));
    app.sync.offline = true;
    assert!(app.server.admin.is_none());
    app.sync_done(crate::sync::Outcome::Done(Default::default()));
    wait_until("the recovered account's role", || {
        while let Ok(message) = app.inbox.try_recv() {
            app.handle(message);
        }
        app.server.admin.is_some()
    });
    assert!(!app.server.open);
    assert_eq!(fake.count("/api/authorize"), 1);
}
