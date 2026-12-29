//! Headless frames of the real views: catches layout panics, and checks the
//! views wire up to the actions and the messages the app handles. No server,
//! no keychain: the fixture writes the shelf the app reads.

use super::fixture::*;
use super::*;
use crate::settings::LibrarySort;

#[test]
fn every_view_draws() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    frame(&ctx, &mut app);
    // The library in each order, then a book's page, then one the shelf no
    // longer has (a stale link, or a listing that dropped it).
    for sort in LibrarySort::ALL {
        app.apply_prefs(PrefsAction::Sort(sort));
        frame(&ctx, &mut app);
    }
    for filter in crate::settings::LibraryFilter::ALL {
        app.apply_prefs(PrefsAction::Filter(filter));
        frame(&ctx, &mut app);
    }
    app.apply_prefs(PrefsAction::Filter(crate::settings::LibraryFilter::All));
    let mut routes = vec![
        Route::Home,
        Route::Library,
        Route::Downloads,
        Route::Stats,
        Route::AllSeries,
        Route::Series("Hainish".into()),
        Route::Series("A series gone".into()),
        book_route(0),
        book_route(5),
        Route::Book("book-gone".into()),
    ];
    for route in routes.drain(..) {
        app.go(route);
        for _ in 0..2 {
            frame(&ctx, &mut app);
        }
    }
    let trail = std::mem::take(&mut app.ui.nav);
    // Narrowed to a library, then to one with no books, and back to all.
    libraries(&mut app, true);
    for library in [Some(KIDS), Some("lib-pictures"), None] {
        show_library(&mut app, library);
        for route in [Route::Home, Route::Library, Route::AllSeries, Route::Series("Hainish".into())] {
            app.go(route);
            frame(&ctx, &mut app);
        }
    }
    app.ui.nav = trail;
    // Stats with a year of listening, then with this computer's alone.
    listening_history(&mut app);
    app.go(Route::Stats);
    frame(&ctx, &mut app);
    app.stats.history = None;
    app.stats.arrived(Vec::new(), Some(Err(crate::failure::Failure::Server("The server answered with an error (500).".into()))));
    frame(&ctx, &mut app);
    app.back();
    // Settings on each tab.
    for tab in super::settings_page::Tab::ALL {
        app.apply(Action::OpenSettings(tab));
        frame(&ctx, &mut app);
    }
    // The question before signing out, asked from Settings.
    app.apply(Action::AskSignOut);
    frame(&ctx, &mut app);
    app.apply(Action::CloseSheet);
    assert_eq!(app.sheet, Some(super::sheets::Sheet::Settings));
    app.apply(Action::CloseSheet);
    playing(&mut app, false);
    frame(&ctx, &mut app);
    app.player.paused = true;
    frame(&ctx, &mut app);
    // The chapters column on each tab, the bookmarks empty and then not.
    app.apply_panel(super::panel::PanelAction::Show(super::panel::Tab::Chapters));
    for tab in [super::panel::Tab::Chapters, super::panel::Tab::Bookmarks, super::panel::Tab::Info] {
        app.apply_panel(super::panel::PanelAction::Tab(tab));
        frame(&ctx, &mut app);
    }
    bookmarks(&mut app);
    app.apply_panel(super::panel::PanelAction::Tab(super::panel::Tab::Bookmarks));
    frame(&ctx, &mut app);
    // The toasts: a bookmark made, and a position from another device.
    app.bookmarked("Chapter 5", 14_200.0);
    reconciled(&mut app);
    frame(&ctx, &mut app);
    for mode in [crate::window::Mode::Player, crate::window::Mode::Mini] {
        app.mode = mode;
        frame(&ctx, &mut app);
    }
    app.reconciliation = None;
    app.mode = crate::window::Mode::Full;
    // The sidebar as its rail, and the account syncing, connecting and
    // offline.
    app.apply_prefs(PrefsAction::CollapseSidebar(true));
    frame(&ctx, &mut app);
    app.apply_prefs(PrefsAction::CollapseSidebar(false));
    for state in 0..3 {
        (app.sync.running, app.session.connecting, app.sync.offline) = (state == 0, state == 1, state == 2);
        frame(&ctx, &mut app);
    }
    (app.sync.running, app.session.connecting, app.sync.offline) = (false, false, false);
    // The palette: empty, a query, a name chosen, and nothing found.
    app.apply(Action::OpenPalette);
    frame(&ctx, &mut app);
    for query in ["le guin", "zzqx"] {
        if let Some(p) = app.ui.palette.as_mut() {
            p.typed(query);
        }
        frame(&ctx, &mut app);
    }
    app.apply(Action::PaletteName("Ursula K. Le Guin".into()));
    frame(&ctx, &mut app);
    app.apply(Action::ClosePalette);
    // The trail went Library → book → book → gone; back walks it.
    assert!(app.ui.nav.can_back());
    app.back();
    frame(&ctx, &mut app);
    assert_eq!(app.ui.nav.current(), &book_route(5));
    // Home and the library again, with books partway and one finished.
    listened(&mut app);
    for route in [Route::Home, Route::Library] {
        app.go(route);
        for _ in 0..2 {
            frame(&ctx, &mut app);
        }
    }
    // Downloads in every state: the place, each book's page, the library
    // narrowed to what's here, and all of it offline.
    downloaded(&mut app);
    for offline in [false, true] {
        app.sync.offline = offline;
        for route in [Route::Downloads, book_route(0), book_route(2), book_route(7), book_route(8), book_route(9), book_route(1), Route::Home, Route::Library] {
            app.go(route);
            frame(&ctx, &mut app);
        }
    }
    app.sync.offline = false;
    app.apply_prefs(PrefsAction::Filter(crate::settings::LibraryFilter::Downloaded));
    frame(&ctx, &mut app);
    app.apply_prefs(PrefsAction::Filter(crate::settings::LibraryFilter::All));
    // The Server place: for an account that can't manage its server (a
    // stale link), then an admin's, waiting, quiet, busy and offline.
    let server = Route::Server(super::server::Section::Overview);
    app.go(server.clone());
    frame(&ctx, &mut app);
    app.go(Route::Library);
    admin(&mut app, EVERY_CAP);
    app.go(server.clone());
    frame(&ctx, &mut app);
    for fill in [quiet_server, busy_server] {
        fill(&mut app);
        frame(&ctx, &mut app);
    }
    app.sync.offline = true;
    frame(&ctx, &mut app);
    app.sync.offline = false;
    app.go(Route::Library);
    // And the sign-in screen, with and without an error.
    let mut login = signed_out(&ctx, dir.path());
    frame(&ctx, &mut login);
    login.login.as_mut().unwrap().error = Some("Wrong username or password.".into());
    frame(&ctx, &mut login);
    drop(login);
    for (both, waiting) in [(false, false), (true, false), (false, true)] {
        let mut login = signin(&ctx, dir.path(), both, waiting);
        frame(&ctx, &mut login);
    }
    // Passwords only, a password on its way, and a browser sign-in through
    // Audiobookshelf's link.
    let mut login = signin_with(&ctx, dir.path(), &["local"], None);
    frame(&ctx, &mut login);
    login.login.as_mut().unwrap().busy = true;
    login.session.connecting = true;
    frame(&ctx, &mut login);
    drop(login);
    let mut login = signin_with(&ctx, dir.path(), &["openid"], Some(pending_openid_fallback()));
    frame(&ctx, &mut login);
}

#[test]
fn a_book_page_asks_for_its_details_once_and_keeps_them() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    app.books.details.clear();
    app.go(book_route(0));
    // The page asks the shelf (and the source) and says it's waiting.
    assert!(matches!(app.books.details.get("book-0"), Some(Details::Loading)));
    // What comes back is kept, and opening the page again doesn't ask anew.
    let item = super::fixture::details(0);
    app.handle(crate::bridge::Msg::Library {
        session: app.bridge.session(),
        event: crate::bridge::LibraryMsg::Book { key: accounts::ItemKey::new(super::fixture::account().id, "book-0"), item: Box::new(item) },
    });
    assert!(matches!(app.books.details.get("book-0"), Some(Details::Loaded(_))));
    app.go(Route::Library);
    app.go(book_route(0));
    assert!(matches!(app.books.details.get("book-0"), Some(Details::Loaded(_))));
}

#[test]
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn unsupported_browser_sign_in_leaves_the_password_form_available() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = signed_out(&ctx, dir.path());
    let mut status = abs::ServerStatus { auth_methods: vec!["openid".into(), "local".into()], ..Default::default() };
    status.auth_form_data.auth_open_id_auto_launch = true;
    app.handle(crate::bridge::AccountMsg::Status { session: app.bridge.session(), status, warning: None, server: "https://books.example.com".into() });
    assert!(!app.login.as_ref().unwrap().busy, "the password form remains available");
    assert!(app.openid.pending.is_none());
    app.apply(Action::OpenId);
    assert!(app.login.as_ref().unwrap().error.as_deref().unwrap().contains("isn't available on Windows"));
    assert!(!app.login.as_ref().unwrap().busy);
}

#[test]
fn a_bare_address_becomes_the_full_one_the_server_answered_at() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = signed_out(&ctx, dir.path());
    app.login.as_mut().unwrap().server = "nas.local:13378".into();
    app.handle(crate::bridge::AccountMsg::Status {
        session: app.bridge.session(),
        status: abs::ServerStatus { auth_methods: vec!["local".into()], ..Default::default() },
        warning: None,
        server: "http://nas.local:13378".into(),
    });
    let form = app.login.as_ref().unwrap();
    assert_eq!(form.server, "http://nas.local:13378", "the field shows the address that worked");
    assert_eq!(form.checked_server, form.server, "and signing in uses it as it stands");
    assert!(form.status.is_some());
}

#[test]
fn signing_in_with_an_empty_form_says_what_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = signed_out(&ctx, dir.path());
    // No server, no username, no password: the first empty field is named, and
    // nothing is sent.
    app.sign_in();
    assert_eq!(app.login.as_ref().unwrap().error.as_deref(), Some("Enter the server's address, for example books.example.com."));
    let form = app.login.as_mut().unwrap();
    form.server = "https://books.example.com".into();
    form.checked_server = form.server.clone();
    form.status = Some(abs::ServerStatus { auth_methods: vec!["local".into()], ..Default::default() });
    app.sign_in();
    assert_eq!(app.login.as_ref().unwrap().error.as_deref(), Some("Enter your username."));
    app.login.as_mut().unwrap().username = "sam".into();
    app.sign_in();
    assert_eq!(app.login.as_ref().unwrap().error.as_deref(), Some("Enter your password."));
}

#[test]
fn signing_out_forgets_the_tokens_and_keeps_the_books() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let session = app.bridge.session();
    let shelf = app.session.shelf.clone();
    app.sign_out();
    assert!(app.login.is_some(), "the sign-in screen comes back");
    assert_eq!(app.login.as_ref().unwrap().username, "sam", "filled in with who was signed in");
    assert!(!app.session.signed_in());
    assert_eq!(app.books.len(), 0, "the shelf's books are no longer shown");
    assert!(app.bridge.session() > session, "work for the old session is dropped");
    assert!(shelf.is_some(), "the shelf itself was kept");
    frame(&ctx, &mut app);
}

#[test]
fn a_rate_limited_server_is_waited_out_without_a_word() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let before = app.books.len();
    app.sync.running = true;
    app.sync_done(crate::sync::Outcome::Busy { retry_after: Some(std::time::Duration::from_secs(30)) });
    assert!(app.ui.notice.is_none(), "a rate limit is not an error to show");
    assert!(app.sync.retry_at.is_some(), "and it's tried again later");
    assert_eq!(app.books.len(), before, "the books already there stay");
}

#[test]
fn a_signed_out_server_returns_to_the_sign_in_screen_saying_so() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    app.sync.running = true;
    app.sync_done(crate::sync::Outcome::SignedOut);
    let form = app.login.as_ref().expect("the sign-in screen");
    assert_eq!(form.error.as_deref(), Some(crate::failure::SIGNED_OUT));
    assert!(!app.session.signed_in());
}

fn unanswered() -> crate::sync::Outcome {
    crate::sync::Outcome::Failed(crate::failure::Failure::Network("error sending request".into()))
}

#[test]
fn a_server_out_of_reach_is_mentioned_after_a_few_tries_and_until_one_gets_through() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let mut waits = Vec::new();
    for _ in 0..2 {
        app.sync_done(unanswered());
        assert!(app.sync.offline && app.ui.notice.is_none(), "a phone's network may still be waking up");
        waits.push(app.sync.retry_at.unwrap());
    }
    assert!(waits[0] <= std::time::Instant::now() + std::time::Duration::from_secs(5), "the first tries come soon");
    app.sync_done(unanswered());
    assert_eq!(app.ui.notice.as_ref().map(|n| n.text.as_str()), Some(crate::failure::UNREACHABLE), "in plain words");
    // Dismissed, it stays away for the rest of the outage.
    app.ui.notice = None;
    app.sync_done(unanswered());
    assert!(app.ui.notice.is_none());
    app.say_unreachable();
    app.sync_done(crate::sync::Outcome::Done(crate::sync::Report::default()));
    assert!(!app.sync.offline && app.ui.notice.is_none(), "and goes once the server answers");
    // Another message isn't the connection's to take away.
    app.show_error("Couldn't save the book.");
    app.sync_done(crate::sync::Outcome::Done(crate::sync::Report::default()));
    assert!(app.ui.notice.is_some());
}

#[test]
fn a_sync_the_user_asked_for_says_at_once_that_it_failed() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    app.sync.running = true;
    app.apply(Action::SyncNow);
    app.sync_done(unanswered());
    assert_eq!(app.ui.notice.as_ref().map(|n| n.text.as_str()), Some(crate::failure::UNREACHABLE));
    assert!(!app.sync.asked, "the retries are Rede's own");

    // One that couldn't start leaves nothing behind for the next.
    app.sync = Default::default();
    app.session.source = None;
    app.apply(Action::SyncNow);
    assert!(!app.sync.running && !app.sync.asked);
}

#[test]
fn a_failed_sync_on_this_computer_is_not_retried() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    app.sync_done(crate::sync::Outcome::Failed(crate::failure::Failure::Local("Couldn't read the shelf: no room".into())));
    assert!(app.ui.notice.is_some() && app.sync.retry_at.is_none());
}

#[test]
fn a_listing_remembers_the_libraries_for_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), 0);
    let report = crate::sync::Report { libraries: vec![crate::settings::KnownLibrary { id: LIBRARY.into(), name: "Books".into() }], items: 12, removed: 0 };
    app.sync.running = true;
    app.sync_done(crate::sync::Outcome::Done(report));
    assert_eq!(app.session.account.as_ref().unwrap().libraries.len(), 1);
    assert_eq!(app.prefs.get(|s| s.account().map(|a| a.libraries.len())), Some(1), "saved with the account");
}

/// A frame with nothing moving asks for no further frame: the window draws when
/// the system or the user gives it a reason, and not otherwise. (A spinner
/// that's spinning, a cover on its way or a loading page is a reason; this
/// fixture has none.)
#[test]
fn an_idle_window_asks_for_no_frames() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(FULL[0], FULL[1])).with_pixels_per_point(2.0).build_ui_state(
        |ui, app: &mut Option<RedeApp>| {
            if let Some(app) = app {
                app.main_ui(ui);
            }
        },
        None,
    );
    let ctx = h.ctx.clone();
    *h.state_mut() = Some(app(&ctx, dir.path(), BOOKS.len()));
    idle(&mut h, "an idle library");
    app_mut(&mut h).apply(Action::Source(super::manage::SourceAction::ShownLibrary(account().id, Some(LIBRARY.into()))));
    idle(&mut h, "a narrowed library");
    app_mut(&mut h).apply(Action::Source(super::manage::SourceAction::ShownLibrary(account().id, None)));
    idle(&mut h, "All libraries after switching back");
    // A book page too, once its details are there.
    app_mut(&mut h).go(book_route(0));
    idle(&mut h, "an idle book page");
    playing(app_mut(&mut h), true);
    idle(&mut h, "a paused player");
    app_mut(&mut h).apply_panel(super::panel::PanelAction::Show(super::panel::Tab::Chapters));
    idle(&mut h, "the chapters column, paused");
    app_mut(&mut h).apply_prefs(PrefsAction::CollapseSidebar(true));
    idle(&mut h, "the sidebar's rail");
    app_mut(&mut h).sync.offline = true;
    idle(&mut h, "an account offline");
    // Downloads on their way move only when the store says so.
    downloaded(app_mut(&mut h));
    app_mut(&mut h).go(Route::Downloads);
    idle(&mut h, "the Downloads place with a book on its way");
    app_mut(&mut h).go(book_route(2));
    idle(&mut h, "a book page downloading");
    // The Server page: still with nothing running; with a scan running,
    // still once it's out of sight or out of reach, and moving otherwise.
    app_mut(&mut h).sync.offline = false;
    admin(app_mut(&mut h), EVERY_CAP);
    quiet_server(app_mut(&mut h));
    app_mut(&mut h).go(Route::Server(super::server::Section::Overview));
    idle(&mut h, "a quiet Server page");
    busy_server(app_mut(&mut h));
    app_mut(&mut h).go(Route::Library);
    idle(&mut h, "a running scan with its page closed");
    app_mut(&mut h).go(Route::Server(super::server::Section::Overview));
    app_mut(&mut h).sync.offline = true;
    idle(&mut h, "a running scan offline");
    app_mut(&mut h).sync.offline = false;
    h.step();
    assert!(h.ctx.has_requested_repaint(), "a running scan's spinner and clock move");
    app_mut(&mut h).go(Route::Library);
    // A running sync is something moving: its spinner turns (for at most
    // half a minute, which is more frames than this test steps).
    app_mut(&mut h).sync.running = true;
    h.step();
    assert!(h.ctx.has_requested_repaint(), "the spinner turns at first");
}

#[test]
fn the_column_toggle_is_remembered_and_opening_it_finds_the_chapter_playing() {
    use super::panel::{PanelAction, Tab};
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    frame(&ctx, &mut app);
    assert!(!app.prefs.get(|s| s.show_panel), "hidden until it's asked for");
    app.apply_panel(PanelAction::Toggle);
    assert!(app.prefs.get(|s| s.show_panel), "saved with the preferences");
    assert!(app.ui.panel.reveal, "the chapter playing is brought into view");
    frame(&ctx, &mut app);
    assert!(!app.ui.panel.reveal, "once");
    app.apply_panel(PanelAction::Tab(Tab::Info));
    assert!(!app.ui.panel.reveal, "another tab is just another tab");
    app.apply_panel(PanelAction::Toggle);
    assert!(!app.prefs.get(|s| s.show_panel));
    // A narrow window opens the sheet instead, and leaves the preference be.
    app.ui.panel.narrow = true;
    app.apply_panel(PanelAction::Show(Tab::Chapters));
    assert!(app.ui.panel.sheet && !app.prefs.get(|s| s.show_panel));
    assert_eq!(app.ui.panel.tab, Tab::Chapters);
}

/// The sign-in screen is still too (once nothing's being typed), and so is one waiting on the browser once
/// its spinner has had its few seconds: the browser may take minutes.
#[test]
fn a_sign_in_screen_asks_for_no_frames_even_while_the_browser_takes_its_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(FULL[0], FULL[1])).with_pixels_per_point(2.0).build_ui_state(
        |ui, app: &mut Option<RedeApp>| {
            if let Some(app) = app {
                app.login_ui(ui);
            }
        },
        None,
    );
    let ctx = h.ctx.clone();
    *h.state_mut() = Some(signin(&ctx, dir.path(), true, false));
    // A caret blinking in the server's field is a reason to draw; with
    // nothing focused, there's none.
    h.step();
    h.ctx.memory_mut(|m| m.stop_text_input());
    idle(&mut h, "the sign-in form");
    *h.state_mut() = Some(signin(&ctx, dir.path(), false, true));
    h.step();
    assert!(h.ctx.has_requested_repaint(), "the spinner turns at first");
    idle(&mut h, "a sign-in waiting on the browser");
    assert!(app_mut(&mut h).openid.pending.is_some(), "still waiting, only still");
}

/// Runs frames until nothing asks for another, then a few more, and says the
/// frames stayed quiet. Settling first is fair: a cover is looked for on disk
/// once, and the frame that miss lands on is a frame with something to do.
fn idle(h: &mut egui_kittest::Harness<'static, Option<RedeApp>>, what: &str) {
    let mut quiet = 0;
    for _ in 0..600 {
        h.step();
        quiet = if h.ctx.has_requested_repaint() { 0 } else { quiet + 1 };
        if quiet >= 3 {
            break;
        }
    }
    assert_eq!(quiet, 3, "{what} never settled");
    for _ in 0..20 {
        h.step();
        assert!(!h.ctx.has_requested_repaint(), "{what} keeps asking for repaints");
    }
}

fn app_mut<'a>(h: &'a mut egui_kittest::Harness<'static, Option<RedeApp>>) -> &'a mut RedeApp {
    h.state_mut().as_mut().expect("the fixture app")
}

#[test]
fn queued_playback_results_from_a_signed_out_account_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let session = app.bridge.session();
    app.sign_out();
    app.handle(Msg::Playback {
        session,
        event: crate::listening::Event::Positions(vec![sources::Progress {
            item: accounts::ItemKey::new(account().id, "book-0"),
            position: sources::Position::from_secs(500.0),
            finished: false,
            at: None,
        }]),
    });
    assert!(app.positions.is_empty());
    app.handle(Msg::Engine { session, event: audio::Event::Error { kind: audio::ErrorKind::Other, track_id: None, message: "old device".into() } });
    assert!(app.ui.notice.is_none());
}

/// The app signed in to a server that knows no progress and takes every write,
/// so a test can follow a progress intent all the way out. What arrived is in
/// the returned fake.
fn listening_server(app: &mut RedeApp) -> testkit::JsonFake {
    let server = testkit::JsonFake::start(|seen| match seen.path() {
        "/api/me" => testkit::Answer::ok(r#"{"id":"user","mediaProgress":[]}"#),
        "/api/me/bookmarks" => testkit::Answer::ok(r#"{"bookmarks":[]}"#),
        _ => testkit::Answer::ok(""),
    });
    let client =
        abs::Client::new(server.base(), abs::DeviceInfo::new("fixture", "1")).expect("the fake's address").with_tokens(abs::Tokens::new("access", "refresh"));
    app.session.source = Some(std::sync::Arc::new(sources::AbsSource::new(account().id, client, Vec::new())));
    server
}

/// What the progress endpoints were sent, in order.
fn progress_bodies(server: &testkit::JsonFake) -> Vec<serde_json::Value> {
    server.seen().into_iter().filter(|seen| seen.method == "PATCH" && seen.path().starts_with("/api/me/progress")).map(|seen| seen.json()).collect()
}

/// A place a pull found, for the tests that start from one.
fn saved(app: &mut RedeApp, id: &str, secs: f64, finished: bool) {
    let progress = sources::Progress {
        item: accounts::ItemKey::new(account().id, id),
        position: sources::Position::from_secs(secs),
        finished,
        at: Some(std::time::SystemTime::now() - Duration::from_secs(60)),
    };
    app.positions.insert(id.to_owned(), progress);
}

#[test]
fn a_book_marked_finished_shows_finished_at_once_and_keeps_the_stamp_it_was_written_with() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let server = listening_server(&mut app);
    let key = accounts::ItemKey::new(account().id, "book-0");
    saved(&mut app, "book-0", 1_200.0, false);
    let version = app.positions.version();
    app.apply(Action::MarkFinished("book-0".into()));
    let shown = app.positions.get("book-0").expect("the book is still shown");
    assert!(shown.finished, "the finish shows at once");
    assert_eq!(shown.position.secs(), 1_200.0, "a finished book stays where it got to");
    let stamp = sources::Stamp::from(shown.at.unwrap()).millis();
    assert!(app.positions.version() > version, "what's derived from the positions refreshes");
    testkit::wait_until("the finish to reach the server", || progress_bodies(&server).len() == 1);
    let bodies = progress_bodies(&server);
    let body = &bodies[0][0];
    assert_eq!(body["libraryItemId"], "book-0");
    assert_eq!(body["currentTime"], 1_200.0);
    assert_eq!(body["isFinished"], true);
    assert_eq!(body["lastUpdate"], stamp, "the server keeps the log's stamp, not its own clock");
    testkit::wait_until("the shelf to keep the finish", || app.session.shelf.as_ref().unwrap().position(&key).unwrap().is_some_and(|p| p.finished));
}

#[test]
fn a_book_marked_unfinished_goes_back_to_the_place_it_was_left_at() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let server = listening_server(&mut app);
    // A phone finished the book a third of the way in.
    saved(&mut app, "book-0", 1_234.5, true);
    app.apply(Action::MarkUnfinished("book-0".into()));
    let shown = app.positions.get("book-0").expect("the book is still shown");
    assert!(!shown.finished);
    assert_eq!(shown.position.secs(), 1_234.5, "the known place is kept, not the start");
    testkit::wait_until("the un-finish to reach the server", || progress_bodies(&server).len() == 1);
    let bodies = progress_bodies(&server);
    assert_eq!(bodies[0][0]["currentTime"], 1_234.5);
    assert!(bodies[0][0].get("isFinished").is_none(), "the reset clears the finish; this writes the place");
}

#[test]
fn starting_a_book_over_moves_the_loaded_player_to_the_start_and_keeps_it_paused() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let server = listening_server(&mut app);
    playing(&mut app, true);
    app.apply(Action::StartOver("book-0".into()));
    assert_eq!(app.player.position, 0.0, "the loaded book moves to the start");
    assert!(app.player.paused, "and stays as it was");
    let shown = app.positions.get("book-0").expect("the book is still shown");
    assert_eq!(shown.position.secs(), 0.0);
    assert!(!shown.finished);
    testkit::wait_until("the start to reach the server", || progress_bodies(&server).len() == 1);
    assert_eq!(progress_bodies(&server)[0][0]["currentTime"], 0.0);
}

#[test]
fn a_progress_intent_from_a_signed_out_account_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let _server = listening_server(&mut app);
    let session = app.bridge.session();
    app.apply(Action::MarkFinished("book-0".into()));
    assert!(app.positions.get("book-0").is_some_and(|p| p.finished));
    app.apply(Action::SignOut);
    let late = sources::Progress {
        item: accounts::ItemKey::new(account().id, "book-0"),
        position: sources::Position::from_secs(1_200.0),
        finished: true,
        at: Some(std::time::SystemTime::now()),
    };
    app.handle(Msg::Playback { session, event: crate::listening::Event::Positions(vec![late]) });
    assert!(app.positions.is_empty(), "the signed-out account's positions stay gone");
    assert!(app.ui.notice.is_none());
}

#[test]
fn needing_credentials_returns_a_small_window_to_full_size() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    app.set_mode(crate::window::Mode::Mini);
    app.needs_sign_in(None);
    assert_eq!(app.mode, crate::window::Mode::Full);
    assert_eq!(app.prefs.get(|s| s.window.mode), crate::window::Mode::Full);
    assert!(app.login.is_some());
    frame(&ctx, &mut app);
}

#[test]
fn a_mismatched_browser_redirect_cannot_finish_or_cancel_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = signin(&ctx, dir.path(), false, true);
    let session = app.bridge.session();
    app.handle(AccountMsg::Redirect("rede://oauth?state=wrong&code=untrusted".into()));
    app.handle(AccountMsg::Redirect("rede://oauth?state=wrong&error=access_denied".into()));
    app.handle(AccountMsg::Redirect("audiobookshelf://oauth?state=fixture-state&code=untrusted".into()));
    assert!(app.openid.pending.is_some());
    assert!(!app.openid.exchanging);
    assert_eq!(app.bridge.session(), session);
    assert!(app.login.as_ref().unwrap().error.is_none());
}

#[test]
fn cancel_and_timeout_drop_the_attempt_and_ignore_late_redirects() {
    for timeout in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut app = signin(&ctx, dir.path(), false, true);
        let session = app.bridge.session();
        if timeout {
            let deadline = app.openid.pending.as_ref().unwrap().started + crate::openid::TIMEOUT;
            app.expire_openid(deadline - Duration::from_secs(1));
            assert!(app.openid.pending.is_some());
            app.expire_openid(deadline);
        } else {
            app.apply(Action::CancelSignIn);
        }
        assert!(app.openid.pending.is_none());
        assert!(!app.login.as_ref().unwrap().busy);
        assert!(app.login.as_ref().unwrap().error.as_ref().unwrap().contains(if timeout { "timed out" } else { "cancelled" }));
        assert!(app.bridge.session() > session);
        app.handle(AccountMsg::Redirect("rede://oauth?state=fixture-state&code=late".into()));
        assert!(!app.openid.exchanging);
        assert!(app.openid.pending.is_none());
    }
}

#[test]
fn a_launch_redirect_waits_for_keyring_recovery_and_is_then_validated() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = signed_out(&ctx, dir.path());
    app.handle(AccountMsg::Redirect("rede://oauth?state=wrong&code=launch".into()));
    assert!(app.openid.early_redirect.is_some());
    app.handle(AccountMsg::OpenIdRestored { session: 0, pending: Some(Box::new(pending_openid())) });
    assert!(app.openid.restored);
    assert!(app.openid.early_redirect.is_none());
    assert!(app.openid.pending.is_some());
    assert!(!app.openid.exchanging, "an unmatched launch URL leaves the real attempt available");
}

#[test]
fn a_cancelled_discovery_cannot_reopen_the_browser_or_restore_a_login() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = signed_out(&ctx, dir.path());
    let session = app.bridge.session();
    app.apply(Action::CancelSignIn);
    app.handle(AccountMsg::OpenIdReady { session, pending: Box::new(pending_openid()) });
    app.handle(AccountMsg::OpenIdRestored { session, pending: Some(Box::new(pending_openid())) });
    app.handle(AccountMsg::NoTokens { session });
    assert!(app.openid.pending.is_none());
    assert!(!app.login.as_ref().unwrap().busy);
    assert!(app.login.as_ref().unwrap().error.as_ref().unwrap().contains("cancelled"));
}

/// ⌘B in the window's keys, as a frame reads them.
fn command_b(ctx: &egui::Context, app: &mut RedeApp) {
    let modifiers = egui::Modifiers::COMMAND;
    let key = egui::Event::Key { key: egui::Key::B, physical_key: None, pressed: true, repeat: false, modifiers };
    let input = egui::RawInput { events: vec![key], ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| app.window_keys(ui.ctx()));
    out.textures_delta.clear();
}

#[test]
fn command_b_asks_for_a_bookmark_where_the_book_is_named_for_its_chapter() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    command_b(&ctx, &mut app);
    assert!(app.actions.is_empty(), "with nothing loaded there's nowhere to mark");
    playing(&mut app, true);
    for mode in [crate::window::Mode::Full, crate::window::Mode::Player, crate::window::Mode::Mini] {
        app.mode = mode;
        command_b(&ctx, &mut app);
        let Some(Action::AddBookmark { item, time, title }) = app.actions.pop() else { panic!("⌘B asks for a bookmark in {mode:?}") };
        assert_eq!(item, accounts::ItemKey::new(account().id, "book-0"));
        assert_eq!(time, 14_200.0);
        assert_eq!(title, "Chapter 5");
    }
}

/// A confirmation fades on its own, and once it's gone the window is still
/// again; the other-device notice waits for an answer without drawing.
#[test]
fn toasts_stop_asking_for_frames() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(FULL[0], FULL[1])).with_pixels_per_point(2.0).build_ui_state(
        |ui, app: &mut Option<RedeApp>| {
            if let Some(app) = app {
                app.main_ui(ui);
            }
        },
        None,
    );
    let ctx = h.ctx.clone();
    *h.state_mut() = Some(app(&ctx, dir.path(), BOOKS.len()));
    playing(app_mut(&mut h), true);
    app_mut(&mut h).bookmarked("Chapter 5", 14_200.0);
    h.step();
    assert!(h.ctx.has_requested_repaint(), "a confirmation fades");
    idle(&mut h, "a faded confirmation");
    assert!(app_mut(&mut h).ui.toasts.texts().is_empty());
    reconciled(app_mut(&mut h));
    idle(&mut h, "the other-device notice");
    assert_eq!(app_mut(&mut h).ui.toasts.texts().len(), 1, "still offering Undo");
}

#[test]
fn the_window_opens_on_home_only_when_a_book_is_in_progress() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    // Nothing begun: the library, as before, and a later pull doesn't move it.
    let mut app = super::fixture::app(&ctx, dir.path(), BOOKS.len());
    app.playback_event(crate::listening::Event::Positions(vec![sources::Progress {
        item: accounts::ItemKey::new(account().id, "book-3"),
        position: sources::Position::from_secs(0.0),
        finished: false,
        at: None,
    }]));
    assert_eq!(app.ui.nav.current(), &Route::Library);
    listened(&mut app);
    assert_eq!(app.ui.nav.current(), &Route::Library, "the first answer decided; a later one never moves the window");
    drop(app);
    // A book partway: Home, with no step back to the library.
    let mut app = super::fixture::app(&ctx, dir.path(), BOOKS.len());
    listened(&mut app);
    assert_eq!(app.ui.nav.current(), &Route::Home);
    assert!(!app.ui.nav.can_back());
    drop(app);
    // An empty first answer (a fresh shelf) waits for the server's, but not
    // past the user going somewhere.
    let mut app = super::fixture::app(&ctx, dir.path(), BOOKS.len());
    app.playback_event(crate::listening::Event::Positions(Vec::new()));
    app.go(book_route(3));
    listened(&mut app);
    assert_eq!(app.ui.nav.current(), &book_route(3));
}

#[test]
fn home_lists_the_books_in_progress_last_heard_first_and_the_newest() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    listened(&mut app);
    let titles = |ids: &[usize], app: &RedeApp| ids.iter().map(|&i| app.books.all()[i].title.clone()).collect::<Vec<_>>();
    let ids = app.books.in_progress(&app.positions);
    assert_eq!(titles(&ids, &app), ["Piranesi", "Dune", "Kindred", "Wolf Hall"]);
    assert!(std::sync::Arc::ptr_eq(&ids, &app.books.in_progress(&app.positions)), "worked out once, not every frame");
    let recent = app.books.recent(None);
    assert_eq!(titles(&recent[..2], &app), ["The Left Hand of Darkness", "Dune"]);
}

#[derive(Default)]
struct MemoryTokens(std::sync::Mutex<std::collections::HashMap<accounts::AccountId, abs::Tokens>>);

impl crate::tokens::TokenLoad for std::sync::Arc<MemoryTokens> {
    fn load(&self, account: &crate::settings::Account) -> Option<abs::Tokens> {
        self.0.lock().unwrap().get(&account.id).cloned()
    }
}

impl crate::tokens::TokenStore for std::sync::Arc<MemoryTokens> {
    fn store(&self, account: &crate::settings::Account, tokens: &abs::Tokens) {
        self.0.lock().unwrap().insert(account.id, tokens.clone());
    }

    fn forget(&self, account: &crate::settings::Account) {
        self.0.lock().unwrap().remove(&account.id);
    }
}

fn abs_fake(
    username: &'static str,
    book_id: &'static str,
    book_title: &'static str,
    reject_progress: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> testkit::JsonFake {
    let item_json = serde_json::json!({
        "id": book_id,
        "addedAt": 1_765_000_000_000_i64,
        "updatedAt": 1_766_000_000_000_i64,
        "mediaType": "book",
        "media": {
            "duration": 3600.0,
            "metadata": {
                "title": book_title,
                "authorName": "Test Author",
            }
        }
    });
    let items_body = serde_json::json!({
        "results": [item_json],
        "total": 1,
        "limit": 0,
        "page": 0,
    })
    .to_string();
    let login_body = serde_json::json!({
        "user": {
            "id": format!("user-{username}"),
            "username": username,
            "accessToken": format!("access-{username}"),
            "refreshToken": format!("refresh-{username}"),
        },
        "serverSettings": { "version": "2.36.0" }
    })
    .to_string();
    testkit::JsonFake::start(move |seen| match seen.path() {
        "/status" => testkit::Answer::ok(r#"{"app":"audiobookshelf","serverVersion":"2.36.0","authMethods":["local"]}"#),
        "/login" => testkit::Answer::ok(login_body.clone()),
        "/api/libraries" => testkit::Answer::ok(r#"{"libraries":[{"id":"lib-1","name":"Books","mediaType":"book"}]}"#),
        "/api/libraries/lib-1/items" => testkit::Answer::ok(items_body.clone()),
        "/api/me" => testkit::Answer::ok(r#"{"id":"u1","mediaProgress":[]}"#),
        "/api/me/bookmarks" => testkit::Answer::ok(r#"{"bookmarks":[]}"#),
        p if p.starts_with("/api/me/progress") && reject_progress.load(std::sync::atomic::Ordering::Acquire) => {
            testkit::Answer::new("500 Internal Server Error", "offline")
        }
        _ => testkit::Answer::ok(""),
    })
}

fn pump(app: &mut RedeApp, mut done: impl FnMut(&RedeApp) -> bool) {
    let deadline = testkit::Deadline::new();
    while !done(app) {
        while let Ok(msg) = app.inbox.try_recv() {
            app.handle(msg);
        }
        if done(app) {
            return;
        }
        assert!(
            !deadline.passed(),
            "timed out waiting for app state (signed_in={}, synced={:?}, login_err={:?}, notice={:?})",
            app.session.signed_in(),
            app.sync.synced.is_some(),
            app.login.as_ref().and_then(|f| f.error.as_deref()),
            app.ui.notice.as_ref().map(|n| n.text.as_str()),
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn sign_in_via_form(app: &mut RedeApp, server: &str, username: &str) {
    let server = server.trim_end_matches('/').to_owned();
    app.login = Some(LoginForm { server: server.clone(), ..Default::default() });
    app.apply(Action::CheckServer);
    pump(app, |app| app.login.as_ref().is_some_and(|f| f.status.is_some()));
    let form = app.login.as_mut().unwrap();
    form.username = username.into();
    form.password = "pw".into();
    app.apply(Action::SignIn);
    pump(app, |app| {
        app.session.signed_in()
            && app.session.account.as_ref().is_some_and(|a| a.username == username && a.server.trim_end_matches('/').eq_ignore_ascii_case(&server))
            && app.sync.synced.is_some()
    });
}

#[test]
fn signing_in_twice_to_different_servers_keeps_both_accounts() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let server_a = abs_fake("sam", "book-a", "First Server Book", Default::default());
    let server_b = abs_fake("alex", "book-b", "Second Server Book", Default::default());

    let mut app = RedeApp::build_with_store(&ctx, paths(dir.path()), tokens).unwrap();
    sign_in_via_form(&mut app, server_a.base(), "sam");
    let first_id = app.session.account.as_ref().unwrap().id;
    assert_eq!(app.books.all().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["First Server Book"]);

    sign_in_via_form(&mut app, server_b.base(), "alex");
    let second_id = app.session.account.as_ref().unwrap().id;
    assert_ne!(first_id, second_id);
    assert_eq!(app.books.all().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Second Server Book"]);

    let (accounts, scope) = app.prefs.get(|s| (s.accounts.clone(), s.scope.clone()));
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[0].id, first_id);
    assert_eq!(accounts[1].id, second_id);
    assert_eq!(accounts[0].color, accounts::SourceColor::new(0));
    assert_eq!(accounts[1].color, accounts::SourceColor::new(1));
    assert_eq!(scope, accounts::Scope::only(second_id));
}

#[test]
fn signing_in_again_to_the_same_server_and_user_reuses_the_account_and_shelf() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let server_a = abs_fake("sam", "book-a", "Kept Book", Default::default());

    let mut app = RedeApp::build_with_store(&ctx, paths(dir.path()), tokens).unwrap();
    sign_in_via_form(&mut app, server_a.base(), "sam");
    let first = app.session.account.clone().unwrap();
    let book_key = accounts::ItemKey::new(first.id, "book-a");
    assert!(app.session.shelf.as_ref().unwrap().item(&book_key).unwrap().is_none());
    let detail = details(0);
    app.session.shelf.as_ref().unwrap().set_details(&book_key, &detail).unwrap();

    app.apply(Action::SignOut);
    assert!(app.prefs.get(|s| s.accounts.len() == 1 && s.accounts[0].signed_out));

    // Signing back in with a trailing slash and uppercase host still matches the same account.
    let again = format!("{}/", server_a.base().to_ascii_uppercase());
    sign_in_via_form(&mut app, &again, "sam");
    let returned = app.session.account.clone().unwrap();
    assert_eq!(returned.id, first.id);
    assert_eq!(returned.device_id, first.device_id);
    assert_eq!(returned.color, first.color);
    assert!(!returned.signed_out);
    assert_eq!(app.prefs.get(|s| s.accounts.len()), 1);
    assert!(app.session.shelf.as_ref().unwrap().item(&book_key).unwrap().is_some(), "the old shelf data stays intact");
}

#[test]
fn switching_accounts_drops_late_results_from_the_previous_account() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let server_a = abs_fake("sam", "book-a", "Book From A", Default::default());
    let server_b = abs_fake("alex", "book-b", "Book From B", Default::default());

    let mut app = RedeApp::build_with_store(&ctx, paths(dir.path()), tokens).unwrap();
    sign_in_via_form(&mut app, server_a.base(), "sam");
    let id_a = app.session.account.as_ref().unwrap().id;
    sign_in_via_form(&mut app, server_b.base(), "alex");
    let id_b = app.session.account.as_ref().unwrap().id;

    let session_b = app.bridge.session();
    app.apply(Action::SwitchAccount(id_a));
    assert_ne!(app.bridge.session(), session_b);

    // Late messages tagged with B's ended session arrive after the switch.
    app.handle(Msg::Library { session: session_b, event: crate::bridge::LibraryMsg::Books(vec![summaries()[1].clone()]) });
    app.handle(Msg::Playback {
        session: session_b,
        event: crate::listening::Event::Positions(vec![sources::Progress {
            item: accounts::ItemKey::new(id_b, "book-b"),
            position: sources::Position::from_secs(777.0),
            finished: false,
            at: None,
        }]),
    });
    app.handle(Msg::Stats { session: session_b, log: Vec::new(), history: Some(Ok(Vec::new())) });
    app.handle(Msg::Error { session: session_b, error: crate::failure::Failure::Network("late error from B".into()) });
    assert_eq!(app.books.len(), 0);
    assert!(app.positions.is_empty());
    assert!(!app.sync.offline);
    assert!(app.ui.notice.is_none());

    pump(&mut app, |app| app.session.signed_in() && app.sync.synced.is_some());
    assert_eq!(app.session.account.as_ref().unwrap().id, id_a);
    assert_eq!(app.books.all().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Book From A"]);
}

#[test]
fn progress_pending_at_switch_time_is_flushed_to_the_right_account() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let reject_a = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let server_a = abs_fake("sam", "book-a", "Book From A", reject_a.clone());
    let server_b = abs_fake("alex", "book-b", "Book From B", Default::default());

    let mut app = RedeApp::build_with_store(&ctx, paths(dir.path()), tokens).unwrap();
    sign_in_via_form(&mut app, server_a.base(), "sam");
    let id_a = app.session.account.as_ref().unwrap().id;
    sign_in_via_form(&mut app, server_b.base(), "alex");
    let id_b = app.session.account.as_ref().unwrap().id;

    // Switch to A and pump until A's library is synced.
    app.apply(Action::SwitchAccount(id_a));
    pump(&mut app, |app| app.session.signed_in() && app.sync.synced.is_some());

    // Fail the first progress write so an unsynced progress entry stays queued on A's shelf.
    reject_a.store(true, std::sync::atomic::Ordering::Release);
    app.apply(Action::MarkFinished("book-a".into()));
    testkit::wait_until("failed progress attempt to reach A", || !progress_bodies(&server_a).is_empty());
    let shelf_a = app.session.shelf.clone().unwrap();
    assert!(!shelf_a.pending_progress().unwrap().is_empty(), "entry stays pending until acknowledged");

    // Re-allow writes on A, then switch to B: the queued entry flushes to A, never B.
    reject_a.store(false, std::sync::atomic::Ordering::Release);
    let before_a = progress_bodies(&server_a).len();
    app.apply(Action::SwitchAccount(id_b));
    pump(&mut app, |app| app.session.signed_in() && app.sync.synced.is_some());

    testkit::wait_until("pending progress flushed to A on switch", || {
        progress_bodies(&server_a).len() > before_a && shelf_a.pending_progress().unwrap().is_empty()
    });
    assert!(progress_bodies(&server_b).is_empty(), "account B must never receive account A's pending progress");
}

#[test]
fn the_active_account_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let server_a = abs_fake("sam", "book-a", "Book From A", Default::default());
    let server_b = abs_fake("alex", "book-b", "Book From B", Default::default());

    let mut app = RedeApp::build_with_store(&ctx, paths(dir.path()), tokens.clone()).unwrap();
    sign_in_via_form(&mut app, server_a.base(), "sam");
    let id_a = app.session.account.as_ref().unwrap().id;
    sign_in_via_form(&mut app, server_b.base(), "alex");
    let id_b = app.session.account.as_ref().unwrap().id;
    app.apply(Action::SwitchAccount(id_a));
    pump(&mut app, |app| app.session.signed_in() && app.sync.synced.is_some());
    drop(app);

    let mut reopened = RedeApp::build_with_store(&ctx, paths(dir.path()), tokens.clone()).unwrap();
    assert!(reopened.login.is_none());
    pump(&mut reopened, |app| app.session.signed_in() && app.sync.synced.is_some());
    assert_eq!(reopened.session.account.as_ref().unwrap().id, id_a);
    assert_eq!(reopened.books.all().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Book From A"]);

    reopened.apply(Action::SwitchAccount(id_b));
    pump(&mut reopened, |app| app.session.signed_in() && app.sync.synced.is_some());
    drop(reopened);

    let mut reopened_b = RedeApp::build_with_store(&ctx, paths(dir.path()), tokens).unwrap();
    pump(&mut reopened_b, |app| app.session.signed_in() && app.sync.synced.is_some());
    assert_eq!(reopened_b.session.account.as_ref().unwrap().id, id_b);
    assert_eq!(reopened_b.books.all().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Book From B"]);
}

#[test]
fn an_old_settings_file_with_one_account_opens_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let server = abs_fake("sam", "book-old", "Legacy Account Book", Default::default());
    let legacy_id = accounts::AccountId::new();
    let legacy_json = serde_json::json!({
        "accounts": [{
            "id": legacy_id,
            "server": server.base().trim_end_matches('/'),
            "username": "sam",
            "device_id": "legacy-device",
        }]
    });
    let app_paths = paths(dir.path());
    std::fs::write(&app_paths.config_file, serde_json::to_vec(&legacy_json).unwrap()).unwrap();

    let tokens = std::sync::Arc::new(MemoryTokens::default());
    tokens.0.lock().unwrap().insert(legacy_id, abs::Tokens::new("access-sam", "refresh-sam"));

    let mut app = RedeApp::build_with_store(&ctx, app_paths, tokens).unwrap();
    assert!(app.login.is_none());
    pump(&mut app, |app| app.session.signed_in() && app.sync.synced.is_some());
    let active = app.session.account.as_ref().unwrap();
    assert_eq!(active.id, legacy_id);
    assert_eq!(active.color, accounts::SourceColor::default());
    assert_eq!(app.books.all().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Legacy Account Book"]);
}

/// Two accounts signed in through fakes, the second in view.
fn two_accounts(dir: &std::path::Path, tokens: std::sync::Arc<MemoryTokens>) -> (RedeApp, [testkit::JsonFake; 2], [accounts::AccountId; 2]) {
    let ctx = egui::Context::default();
    let server_a = abs_fake("sam", "book-a", "Book From A", Default::default());
    let server_b = abs_fake("alex", "book-b", "Book From B", Default::default());
    let mut app = RedeApp::build_with_store(&ctx, paths(dir), tokens).unwrap();
    sign_in_via_form(&mut app, server_a.base(), "sam");
    let id_a = app.session.account.as_ref().unwrap().id;
    sign_in_via_form(&mut app, server_b.base(), "alex");
    let id_b = app.session.account.as_ref().unwrap().id;
    (app, [server_a, server_b], [id_a, id_b])
}

/// Where `id`'s shelf lives on disk.
fn shelf_of(dir: &std::path::Path, id: accounts::AccountId) -> std::path::PathBuf {
    paths(dir).shelves.join(format!("{id}.redb"))
}

#[test]
fn removing_an_account_not_in_view_deletes_its_shelf_and_sign_in_and_leaves_the_one_in_view() {
    let dir = tempfile::tempdir().unwrap();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let (mut app, _servers, [id_a, id_b]) = two_accounts(dir.path(), tokens.clone());
    let shelf_a = shelf_of(dir.path(), id_a);
    assert!(shelf_a.is_file() && tokens.0.lock().unwrap().contains_key(&id_a));
    let session = app.bridge.session();

    app.apply(Action::Source(manage::SourceAction::AskRemove(id_a)));
    assert_eq!(app.sheet, Some(sheets::Sheet::RemoveSource(id_a)), "it asks first");
    app.apply(Action::Source(manage::SourceAction::Remove(id_a)));
    assert_eq!(app.sheet, Some(sheets::Sheet::Settings), "and goes back to Settings");

    assert_eq!(app.prefs.get(|s| s.accounts.iter().map(|a| a.id).collect::<Vec<_>>()), [id_b]);
    assert_eq!(app.bridge.session(), session, "the account in view carries on");
    assert!(app.session.signed_in() && app.session.account.as_ref().unwrap().id == id_b);
    testkit::wait_until("A's shelf and sign-in to go", || !shelf_a.exists() && !tokens.0.lock().unwrap().contains_key(&id_a));
    assert!(shelf_of(dir.path(), id_b).is_file(), "B's shelf stays");
}

#[test]
fn removing_the_account_in_view_opens_the_next_and_drops_what_the_old_one_had_in_flight() {
    let dir = tempfile::tempdir().unwrap();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let (mut app, _servers, [id_a, id_b]) = two_accounts(dir.path(), tokens.clone());
    let shelf_b = shelf_of(dir.path(), id_b);
    let session_b = app.bridge.session();

    app.apply(Action::Source(manage::SourceAction::Remove(id_b)));
    assert_ne!(app.bridge.session(), session_b, "B's session ended");
    app.handle(Msg::Library { session: session_b, event: crate::bridge::LibraryMsg::Books(vec![summaries()[1].clone()]) });
    app.handle(Msg::Error { session: session_b, error: crate::failure::Failure::Server("late error from B".into()) });
    assert_eq!(app.books.len(), 0);
    assert!(app.ui.notice.is_none());

    pump(&mut app, |app| app.session.signed_in() && app.sync.synced.is_some());
    assert_eq!(app.session.account.as_ref().unwrap().id, id_a);
    assert_eq!(app.books.all().iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Book From A"]);
    assert_eq!(app.prefs.get(|s| (s.accounts.len(), s.scope.clone())), (1, accounts::Scope::only(id_a)));
    testkit::wait_until("B's shelf and sign-in to go", || !shelf_b.exists() && !tokens.0.lock().unwrap().contains_key(&id_b));
}

#[test]
fn removing_the_last_account_opens_the_first_run_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let server = abs_fake("sam", "book-a", "Book From A", Default::default());
    let mut app = RedeApp::build_with_store(&ctx, paths(dir.path()), tokens.clone()).unwrap();
    sign_in_via_form(&mut app, server.base(), "sam");
    let id = app.session.account.as_ref().unwrap().id;
    let shelf = shelf_of(dir.path(), id);
    app.sheet = Some(sheets::Sheet::Settings);

    app.apply(Action::Source(manage::SourceAction::Remove(id)));
    assert!(app.prefs.get(|s| s.accounts.is_empty()));
    assert!(app.signing_in() && app.onboarding.is_some(), "the first-run sheet");
    assert!(app.login.as_ref().is_some_and(|f| f.server.is_empty() && f.account.is_none()), "on a blank form");
    assert_eq!(app.sheet, None);
    assert!(!app.session.signed_in());
    testkit::wait_until("the shelf and sign-in to go", || !shelf.exists() && tokens.0.lock().unwrap().is_empty());
    frame(&ctx, &mut app);
}

#[test]
fn signing_out_of_an_account_not_in_view_forgets_only_its_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let (mut app, _servers, [id_a, id_b]) = two_accounts(dir.path(), tokens.clone());
    let session = app.bridge.session();
    app.apply(Action::Source(manage::SourceAction::AskSignOut(id_a)));
    assert_eq!(app.sheet, Some(sheets::Sheet::SignOutOf(id_a)));
    app.apply(Action::Source(manage::SourceAction::SignOut(id_a)));
    assert_eq!(app.sheet, Some(sheets::Sheet::Settings));
    testkit::wait_until("A's sign-in to go", || !tokens.0.lock().unwrap().contains_key(&id_a));
    assert!(tokens.0.lock().unwrap().contains_key(&id_b), "B's stays");
    assert_eq!(app.prefs.get(|s| s.accounts.iter().map(|a| (a.id, a.signed_out)).collect::<Vec<_>>()), [(id_a, true), (id_b, false)]);
    assert_eq!(app.bridge.session(), session);
    assert!(app.session.signed_in());
    assert!(shelf_of(dir.path(), id_a).is_file(), "its books stay on this computer");
}

#[test]
fn renaming_and_recolouring_an_account_saves_it_and_shows_it_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let tokens = std::sync::Arc::new(MemoryTokens::default());
    let (mut app, _servers, [id_a, id_b]) = two_accounts(dir.path(), tokens);
    app.apply(Action::Source(manage::SourceAction::Rename(id_b, "Office".into())));
    app.apply(Action::Source(manage::SourceAction::Color(id_b, accounts::SourceColor::new(6))));
    app.apply(Action::Source(manage::SourceAction::Rename(id_a, "Home".into())));
    let live = app.session.account.as_ref().unwrap();
    assert_eq!((live.display_name(), live.color), ("Office", accounts::SourceColor::new(6)), "the account in view, at once");
    let saved = app.prefs.get(|s| s.accounts.iter().map(|a| (a.display_name().to_owned(), a.color)).collect::<Vec<_>>());
    assert_eq!(saved, [("Home".to_owned(), accounts::SourceColor::new(0)), ("Office".to_owned(), accounts::SourceColor::new(6))]);
    let shown: Vec<String> = app.view().source_entries().into_iter().map(|e| e.name).collect();
    assert_eq!(shown, ["Home", "Office"]);
}

#[test]
fn choosing_a_library_narrows_the_memoised_views_without_reading_the_shelf() {
    use crate::settings::{KnownLibrary, LibraryFilter};
    use std::sync::Arc;

    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    assert!(!app.view().has_library_picker(), "one book library needs no picker");
    listened(&mut app);
    downloaded(&mut app);
    let kids = "kids".to_owned();
    let empty = "empty".to_owned();
    app.prefs.edit(|s| {
        s.accounts[0].libraries.extend([KnownLibrary { id: kids.clone(), name: "Kids".into() }, KnownLibrary { id: empty.clone(), name: "Empty".into() }])
    });
    let mut list = app.books.all().as_ref().clone();
    for (i, book) in list.iter_mut().enumerate() {
        if i % 2 == 0 {
            book.library = kids.clone();
        }
    }
    app.books.set(list);
    // Switching has no shelf or source to ask, and preserves the listing.
    app.sync.offline = true;
    app.session.shelf = None;
    app.session.source = None;
    let all = Arc::clone(app.books.all());
    let version = app.books.version();
    let progress = app.books.in_progress(&app.positions);
    let downloads = app.books.download_rows(&app.downloads);
    let counts = app.books.library_counts();
    assert_eq!(counts.get(&kids), Some(&6));
    assert_eq!(counts.get(LIBRARY), Some(&6));
    assert_eq!(counts.get(&empty).copied().unwrap_or(0), 0);
    let shown = |app: &mut RedeApp, filter| {
        let view = app.view();
        view.books.shown(view.sort, filter, view.positions, None, view.downloads, view.effective_library)
    };
    let everything = shown(&mut app, LibraryFilter::All);
    let recent = app.books.recent(None);
    let series = app.books.series("Hainish", None);
    let all_series = app.books.all_series(None);
    let index = app.books.index(None);
    let not_started = shown(&mut app, LibraryFilter::NotStarted);
    app.apply(Action::Source(super::manage::SourceAction::ShownLibrary(account().id, Some(kids.clone()))));
    assert_eq!(app.prefs.get(|s| s.accounts[0].shown_library.clone()), Some(kids.clone()));
    assert_eq!(app.session.account.as_ref().unwrap().shown_library, Some(kids.clone()));
    {
        let mut view = app.view();
        assert_eq!(view.shown_library, Some(&kids));
        assert_eq!(view.effective_library, Some(&kids));
        assert!(view.has_library_picker());
        assert_eq!(view.book_libraries().len(), 3);
        assert!(!view.narrowed_library_is_empty());
    }
    let narrowed = shown(&mut app, LibraryFilter::All);
    assert_eq!(narrowed.len(), 6);
    assert!(narrowed.iter().all(|&i| all[i].library == kids));
    assert!(!Arc::ptr_eq(&everything, &narrowed));
    assert!(Arc::ptr_eq(&narrowed, &shown(&mut app, LibraryFilter::All)), "redrawing reuses the choice's memo");
    let filtered = shown(&mut app, LibraryFilter::NotStarted);
    assert!(!Arc::ptr_eq(&not_started, &filtered));
    assert!(filtered.iter().all(|&i| all[i].library == kids));
    assert!(Arc::ptr_eq(&filtered, &shown(&mut app, LibraryFilter::NotStarted)));
    let kids_recent = app.books.recent(Some(&kids));
    assert!(!Arc::ptr_eq(&recent, &kids_recent));
    assert!(kids_recent.iter().all(|&i| all[i].library == kids));
    assert_eq!(kids_recent[0], 0);
    let kids_series = app.books.series("Hainish", Some(&kids));
    assert!(!Arc::ptr_eq(&series, &kids_series));
    assert_eq!(*kids_series, [0]);
    let kids_all_series = app.books.all_series(Some(&kids));
    assert!(!Arc::ptr_eq(&all_series, &kids_all_series));
    assert!(kids_all_series.iter().flat_map(|s| &s.books).all(|&i| all[i].library == kids));
    let kids_index = app.books.index(Some(&kids));
    assert!(!Arc::ptr_eq(&index, &kids_index));
    assert!(Arc::ptr_eq(&kids_index, &app.books.index(Some(&kids))));
    assert!(Arc::ptr_eq(&counts, &app.books.library_counts()));
    assert!(Arc::ptr_eq(&progress, &app.books.in_progress(&app.positions)), "Continue listening stays account-wide");
    assert!(progress.iter().any(|&i| all[i].library != kids));
    assert!(Arc::ptr_eq(&downloads, &app.books.download_rows(&app.downloads)), "Downloads stays account-wide");
    assert!(Arc::ptr_eq(&all, app.books.all()));
    assert_eq!(app.books.version(), version);
    assert!(!app.sync.running);

    app.apply(Action::Source(super::manage::SourceAction::ShownLibrary(account().id, Some(empty))));
    assert!(app.view().narrowed_library_is_empty());
    assert!(shown(&mut app, LibraryFilter::All).is_empty());
    app.apply(Action::Source(super::manage::SourceAction::ShownLibrary(account().id, None)));
    assert!(!app.view().narrowed_library_is_empty());
    assert_eq!(shown(&mut app, LibraryFilter::All).len(), all.len());

    app.books.set(vec![all[0].clone()]);
    assert_eq!(app.books.library_counts().get(&kids), Some(&1), "counts follow a new books version");
    app.books.clear();
    assert!(app.books.library_counts().is_empty());
}

#[test]
fn a_missing_or_non_book_library_reads_as_all_without_forgetting_the_choice() {
    use sources::{Library, LibraryKind};

    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app(&ctx, dir.path(), BOOKS.len());
    let remembered = LIBRARY.to_owned();
    app.apply(Action::Source(super::manage::SourceAction::ShownLibrary(account().id, Some(remembered.clone()))));
    let report = |libraries| crate::sync::Outcome::Done(crate::sync::Report { libraries, items: 0, removed: 0 });
    for kind in [None, Some(LibraryKind::Podcasts)] {
        let libraries: Vec<Library> = kind.into_iter().map(|kind| Library { id: remembered.clone(), name: "Books".into(), kind }).collect();
        app.sync_done(report(crate::sync::book_libraries(&libraries)));
        let view = app.view();
        assert_eq!(view.shown_library, Some(&remembered));
        assert_eq!(view.effective_library, None);
        assert!(view.book_libraries().is_empty());
        assert!(!view.has_library_picker());
        let shown = view.books.order(view.sort, view.positions, view.effective_library);
        assert_eq!(shown.len(), BOOKS.len());
        assert_eq!(app.prefs.get(|s| s.accounts[0].shown_library.clone()), Some(remembered.clone()));
    }
    app.sync_done(report(vec![crate::settings::KnownLibrary { id: remembered.clone(), name: "Books".into() }]));
    assert_eq!(app.view().effective_library, Some(&remembered), "a transient empty listing never erases the saved choice");
    assert!(!app.view().has_library_picker());
}
