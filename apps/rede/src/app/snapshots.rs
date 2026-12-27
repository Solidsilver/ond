//! Review snapshots: renders the real views, offscreen through wgpu, to
//! `target/snapshots/rede-<scene>-<theme>.png`. Not a regression test (nothing
//! is compared); it's for looking at the UI without running the app:
//!
//! ```sh
//! cargo test -p rede --release snapshots -- --ignored --nocapture
//! ```
//!
//! Set `OND_SNAPSHOT_DIR` to keep independent render runs in separate folders.
//! Set `REDE_PHONE_ONLY=1` to render only the compact layout.
//!
//! The data is the fixture shelf (`app::fixture`): twelve books, generated
//! covers in three shapes, missing art, titles, authors and chapters. No server, no keychain;
//! the settings and caches live in a temp dir.

use super::fixture::*;
use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use std::path::PathBuf;

struct Shooter {
    out: PathBuf,
    theme: &'static str,
}

impl Shooter {
    fn shoot(&self, h: &mut Harness<'_, Option<RedeApp>>, scene: &str) {
        // The app installs the saved preference (the system's) when it starts;
        // the picture is taken in the theme the run asked for.
        let pref = if self.theme == "dark" { shell::theme::ThemePref::Dark } else { shell::theme::ThemePref::Light };
        shell::theme::set_pref(&h.ctx, pref);
        h.run_steps(4);
        let path = self.out.join(format!("rede-{scene}-{}.png", self.theme));
        match h.render() {
            Ok(image) => image.save(&path).unwrap_or_else(|e| panic!("saving {}: {e}", path.display())),
            Err(e) => panic!("rendering {scene}: {e}"),
        }
        println!("  {}", path.display());
    }
}

/// The window as the app draws it, at `FULL`, with stand-in traffic lights on
/// macOS (where the system's own aren't in an offscreen render).
fn window(theme: egui::Theme) -> Harness<'static, Option<RedeApp>> {
    Harness::builder()
        .with_size(egui::vec2(FULL[0], FULL[1]))
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .with_os(egui::os::OperatingSystem::Mac)
        .build_ui_state(
            |ui, app: &mut Option<RedeApp>| {
                let Some(app) = app else { return };
                whole_window(ui, |ui| if app.signing_in() { app.login_ui(ui) } else { app.main_ui(ui) });
                shell::chrome::stand_in_lights(ui.ctx(), (app.mode != crate::window::Mode::Mini).then_some(super::BAR_H));
            },
            None,
        )
}

/// The window as a phone draws it: Linux, so no traffic lights and no gap
/// kept for them, and fullscreen, so `chrome::folded` says no even when the
/// pictures are taken on a Mac. Starts at a phone's size; the scenes resize it.
fn phone_window(theme: egui::Theme) -> Harness<'static, Option<RedeApp>> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(360.0, 720.0))
        .with_pixels_per_point(2.0)
        .with_theme(theme)
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .with_os(egui::os::OperatingSystem::Nix)
        .build_ui_state(
            |ui, app: &mut Option<RedeApp>| {
                let Some(app) = app else { return };
                whole_window(ui, |ui| if app.signing_in() { app.login_ui(ui) } else { app.main_ui(ui) });
                shell::csd::overlay(ui.ctx(), Some(super::BAR_H));
            },
            None,
        );
    h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().fullscreen = Some(true);
    h.run_steps(1);
    h
}

fn scenes(h: &mut Harness<'_, Option<RedeApp>>, s: &Shooter) {
    let ctx = h.ctx.clone();
    /// Draws one scene: a fresh app, cleared scroll offsets, and the picture.
    fn scene(h: &mut Harness<'_, Option<RedeApp>>, s: &Shooter, name: &str, build: impl FnOnce() -> RedeApp) {
        // The last app lets go of its shelf before the next one opens it.
        *h.state_mut() = None;
        // Clear persisted ScrollArea offsets so narrow scenes don't inherit
        // a scroll position from an earlier scene with the same id_salt.
        h.ctx.data_mut(|d| d.remove_by_type::<egui::scroll_area::State>());
        *h.state_mut() = Some(build());
        s.shoot(h, name);
    }
    // The first-run sheet, as a first start shows it, then its form.
    let dir = tempfile::tempdir().unwrap();
    scene(h, s, "signin", || {
        let mut app = signed_out(&ctx, dir.path());
        app.onboarding = Some(shell::kit::OnboardingStep::Kinds);
        app
    });
    scene(h, s, "signin-form", || signed_out(&ctx, dir.path()));
    // Signed in from the sheet: the accounts, Add another and Done. Its own
    // folder, as for the scenes below that save accounts, so the sign-in
    // scenes after it stay a first run.
    let signed = tempfile::tempdir().unwrap();
    scene(h, s, "signin-added", || {
        let mut app = super::fixture::app(&ctx, signed.path(), 0);
        app.onboarding = Some(shell::kit::OnboardingStep::Added);
        app
    });
    // The switcher's Add source…: the form over the account in view, with
    // Cancel back to it.
    scene(h, s, "signin-add-source", || {
        let mut app = super::fixture::app(&ctx, signed.path(), BOOKS.len());
        app.apply(Action::AddSource);
        app
    });
    // Signed out of sam with alex still signed in: both listed over sam's
    // form, and Done back to alex. Its own folder, so alex isn't in the
    // scenes after it.
    let other = tempfile::tempdir().unwrap();
    scene(h, s, "signin-another-signed-in", || {
        let mut app = signed_out(&ctx, other.path());
        let sam = crate::settings::Account { signed_out: true, ..account() };
        let alex = crate::settings::Account { color: accounts::SourceColor::new(1), ..crate::settings::Account::new("https://two.example.com", "alex") };
        app.prefs.edit(|s| s.accounts = vec![sam.clone(), alex]);
        app.login = Some(LoginForm::for_account(Some(&sam)));
        app.onboarding = Some(shell::kit::OnboardingStep::Kinds);
        app
    });
    // A saved login that stopped working: the form alone.
    scene(h, s, "signin-again", || {
        let mut app = signed_out(&ctx, dir.path());
        app.onboarding = None;
        let form = app.login.as_mut().unwrap();
        (form.server, form.username) = ("https://books.example.com".into(), "sam".into());
        form.error = Some("Your session has ended. Sign in again.".into());
        app
    });
    // Once the server has said how it signs people in: passwords, its
    // provider, both, and waiting on the browser (through Rede's own link, and
    // through Audiobookshelf's when the server hasn't allowed Rede's).
    for (name, methods, waiting) in [
        ("signin-password", &["local"][..], None),
        ("signin-openid", &["openid"], None),
        ("signin-both", &["local", "openid"], None),
        ("signin-waiting", &["openid"], Some(pending_openid())),
        ("signin-fallback", &["openid"], Some(pending_openid_fallback())),
    ] {
        scene(h, s, name, || signin_with(&ctx, dir.path(), methods, waiting));
    }
    // Waiting on the server for a password, and the ways it can go wrong: a
    // wrong password with a warning about the server's version, an address
    // that isn't one, and a server too old to use.
    scene(h, s, "signin-busy", || {
        let mut app = signin_with(&ctx, dir.path(), &["local", "openid"], None);
        let form = app.login.as_mut().unwrap();
        (form.username, form.busy) = ("sam".into(), true);
        app.session.connecting = true;
        app
    });
    let wrong_password = |app: &mut RedeApp| {
        let form = app.login.as_mut().unwrap();
        form.username = "sam".into();
        form.error = Some(crate::bridge::sign_in_error(&abs::Error::Auth(abs::AuthError::BadCredentials)));
        form.warning = Some("Audiobookshelf 2.35.1 has a known security issue. Update the server to 2.36 or newer.".into());
    };
    scene(h, s, "signin-error", || {
        let mut app = signin_with(&ctx, dir.path(), &["local"], None);
        wrong_password(&mut app);
        app
    });
    scene(h, s, "signin-bad-address", || {
        let mut app = signed_out(&ctx, dir.path());
        let form = app.login.as_mut().unwrap();
        form.server = "books example".into();
        form.error = Some(crate::bridge::sign_in_error(&abs::Client::new("books example", account().device()).err().unwrap()));
        app
    });
    scene(h, s, "signin-too-old", || {
        let mut app = signed_out(&ctx, dir.path());
        let form = app.login.as_mut().unwrap();
        form.server = "https://books.example.com".into();
        form.error = Some("This server is version 2.19.0. Rede needs Audiobookshelf 2.26 or newer.".into());
        app
    });
    // Both ways in, gone wrong, in the smallest window Rede opens.
    h.set_size(egui::vec2(crate::MIN_SIZE[0], crate::MIN_SIZE[1]));
    scene(h, s, "signin-narrow", || {
        let mut app = signin_with(&ctx, dir.path(), &["local", "openid"], None);
        wrong_password(&mut app);
        app
    });
    scene(h, s, "signin-waiting-narrow", || signin_with(&ctx, dir.path(), &["openid"], Some(pending_openid_fallback())));
    h.set_size(egui::vec2(FULL[0], FULL[1]));
    // A library with nothing in it yet.
    scene(h, s, "library-empty", || app(&ctx, dir.path(), 0));
    // Twelve books, by title and by author.
    for (sort, name) in [(crate::settings::LibrarySort::Title, "title"), (crate::settings::LibrarySort::Author, "author")] {
        scene(h, s, &format!("library-{name}"), || {
            let app = app(&ctx, dir.path(), BOOKS.len());
            app.prefs.edit(|p| p.sort = sort);
            app
        });
    }
    // A book's page, with its description and chapters.
    scene(h, s, "book", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        app.go(book_route(0));
        app
    });
    for (n, name) in [(1, "book-square"), (2, "book-landscape"), (4, "book-portrait"), (3, "book-missing-art")] {
        scene(h, s, name, || {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            app.go(book_route(n));
            app
        });
    }
    // A book partway, opened from Home (the breadcrumb says so), with how
    // far along it is under Resume; and a finished one.
    scene(h, s, "book-started", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        app.go(book_route(2));
        app
    });
    scene(h, s, "book-finished", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        app.go(book_route(4));
        app
    });
    // The Series place, with one series finished and one begun.
    scene(h, s, "all-series", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        app.go(Route::AllSeries);
        app
    });
    // The same with the pointer on a series: its stack spread out.
    let tile = h.get_by_label_contains("Hainish, ").rect().center();
    h.hover_at(tile);
    h.run_steps(30);
    s.shoot(h, "all-series-hover");
    h.event(egui::Event::PointerGone);
    // A series reached from one of its books, the first finished, so the
    // button goes on with the next.
    scene(h, s, "series", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        let item = accounts::ItemKey::new(account().id, "book-0");
        let done = sources::Progress { item, position: sources::Position::from_secs(40_920.0), finished: true, at: Some(std::time::SystemTime::now()) };
        app.positions.insert("book-0".into(), done);
        app.go(book_route(3));
        app.go(Route::Series("Hainish".into()));
        app
    });
    // The … beside Play, on a book partway: finish it, or start it over.
    scene(h, s, "book-more-menu", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        app.go(book_route(2));
        app
    });
    h.get_by_label_contains("More for ").click();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "book-more-menu");
    // Home with books partway (the one heard last first) and one finished,
    // as the window opens with something in progress; Home with nothing
    // begun; and the library with the same mix on its covers.
    scene(h, s, "home", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        app
    });
    scene(h, s, "home-nothing", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        app.go(Route::Home);
        app
    });
    scene(h, s, "library-progress", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        app.go(Route::Library);
        app
    });
    // The library narrowed to each stage, by the books heard last, with the
    // order's menu open, and narrowed to nothing. A folder of their own, so
    // the saved order and filter don't carry into another scene's app.
    use crate::settings::{LibraryFilter, LibrarySort};
    let shelf_dir = tempfile::tempdir().unwrap();
    let library = |filter: LibraryFilter, sort: LibrarySort, begun: bool| {
        let mut app = app(&ctx, shelf_dir.path(), BOOKS.len());
        if begun {
            listened(&mut app);
        }
        app.apply_prefs(PrefsAction::Filter(filter));
        app.apply_prefs(PrefsAction::Sort(sort));
        app.go(Route::Library);
        app
    };
    for (filter, name) in [(LibraryFilter::InProgress, "in-progress"), (LibraryFilter::NotStarted, "not-started"), (LibraryFilter::Finished, "finished")] {
        scene(h, s, &format!("library-{name}"), || library(filter, LibrarySort::Title, true));
    }
    scene(h, s, "library-listened", || library(LibraryFilter::All, LibrarySort::Listened, true));
    scene(h, s, "library-filter-empty", || library(LibraryFilter::InProgress, LibrarySort::Title, false));
    scene(h, s, "library-sort-menu", || library(LibraryFilter::All, LibrarySort::Progress, true));
    h.get_by_label("Sort: Progress").click();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "library-sort-menu");
    // Where the heading has less room: beside the chapters column, and with
    // the sidebar folded to its rail.
    scene(h, s, "library-panel-in-progress", || {
        let app = library(LibraryFilter::InProgress, LibrarySort::Listened, true);
        app.prefs.edit(|p| p.show_panel = true);
        app
    });
    scene(h, s, "library-collapsed-finished", || {
        let app = library(LibraryFilter::Finished, LibrarySort::Title, true);
        app.prefs.edit(|p| p.sidebar_collapsed = true);
        app
    });
    // Stats: a year of listening with books partway and finished (and in
    // a narrow window, further down), this computer's listening alone while offline, and
    // none at all.
    scene(h, s, "stats", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        listening_history(&mut app);
        app.go(Route::Stats);
        app
    });
    scene(h, s, "stats-offline", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listening_history(&mut app);
        app.stats.history = None;
        app.stats.arrived(Vec::new(), None);
        app.sync.offline = true;
        app.go(Route::Stats);
        app
    });
    scene(h, s, "stats-empty", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        app.stats.arrived(Vec::new(), Some(Ok(Vec::new())));
        app.go(Route::Stats);
        app
    });
    // Downloads: the place empty, then with books here, on their way, being
    // prepared and given up on; the library narrowed to what's here; and
    // each with the marks on the covers.
    scene(h, s, "downloads-empty", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        app.go(Route::Downloads);
        app
    });
    scene(h, s, "downloads", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        downloaded(&mut app);
        app.go(Route::Downloads);
        app
    });
    scene(h, s, "downloads-paused", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        downloaded(&mut app);
        let mut snapshot = (*app.downloads.snapshot).clone();
        snapshot.paused = true;
        app.downloads.snapshot = std::sync::Arc::new(snapshot);
        app.go(Route::Downloads);
        app
    });
    scene(h, s, "library-downloaded", || {
        let mut app = library(LibraryFilter::Downloaded, LibrarySort::Title, true);
        downloaded(&mut app);
        app
    });
    scene(h, s, "library-download-marks", || {
        let mut app = library(LibraryFilter::All, LibrarySort::Title, true);
        downloaded(&mut app);
        app
    });
    // A book's page in each download state: not asked for, being prepared,
    // on its way (and its menu), here, given up on, and couldn't be
    // prepared.
    for (n, name) in [
        (1, "book-download"),
        (8, "book-download-preparing"),
        (2, "book-downloading"),
        (0, "book-downloaded"),
        (7, "book-download-failed"),
        (9, "book-download-unprepared"),
    ] {
        scene(h, s, name, || {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            downloaded(&mut app);
            app.go(book_route(n));
            app
        });
    }
    for (label, name) in [("Downloading 41%", "book-downloading-menu"), ("Downloaded", "book-downloaded-menu")] {
        *h.state_mut() = None;
        *h.state_mut() = Some({
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            downloaded(&mut app);
            app.go(book_route(if name.starts_with("book-downloading") { 2 } else { 0 }));
            app
        });
        h.run_steps(2);
        h.get_by_label(label).click();
        h.run_steps(2);
        h.event(egui::Event::PointerGone);
        s.shoot(h, name);
        egui::Popup::close_all(&ctx);
    }
    // Offline: the books not downloaded are faded on the covers and cards,
    // and a page says "Not downloaded" where Play would be; a downloaded
    // book's page looks as it always does.
    let offline = |route: Route, begun: bool| {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        if begun {
            listened(&mut app);
        }
        downloaded(&mut app);
        app.sync.offline = true;
        app.go(route);
        app
    };
    scene(h, s, "library-offline", || offline(Route::Library, true));
    scene(h, s, "home-offline", || offline(Route::Home, true));
    scene(h, s, "downloads-offline", || offline(Route::Downloads, false));
    scene(h, s, "book-not-downloaded-offline", || offline(book_route(1), false));
    scene(h, s, "book-downloaded-offline", || offline(book_route(0), false));
    // A cover's right-click menu, with Download.
    *h.state_mut() = None;
    *h.state_mut() = Some(app(&ctx, dir.path(), BOOKS.len()));
    h.run_steps(2);
    h.get_by_label("Kindred by Octavia E. Butler").click_secondary();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "library-book-menu");
    egui::Popup::close_all(&ctx);
    // Nothing playing: the capsule's quiet line, and the column saying so.
    scene(h, s, "nothing-playing", || {
        let app = app(&ctx, dir.path(), BOOKS.len());
        app.prefs.edit(|p| p.show_panel = true);
        app
    });
    // The library and a book's page while a book plays (the page's button
    // pauses it), and paused.
    for (name, route, paused) in [("library-playing", None, false), ("library-paused", None, true), ("book-playing", Some(0), false)] {
        scene(h, s, name, || {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            playing(&mut app, paused);
            if let Some(n) = route {
                app.go(book_route(n));
            }
            app
        });
    }
    // The chapters column on each tab, beside the library.
    for (tab, name) in
        [(super::panel::Tab::Chapters, "panel-chapters"), (super::panel::Tab::Bookmarks, "panel-bookmarks"), (super::panel::Tab::Info, "panel-info")]
    {
        scene(h, s, name, || {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            playing(&mut app, false);
            app.apply_panel(super::panel::PanelAction::Show(tab));
            app
        });
    }
    // The same book without its cover: the capsule's thumbnail and the info
    // column's are generated.
    scene(h, s, "panel-info-missing-art", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, false);
        without_art(&mut app);
        app.apply_panel(super::panel::PanelAction::Show(super::panel::Tab::Info));
        app
    });
    // The bookmarks tab with rows (the third, just behind where the book
    // is, marked), and one being renamed.
    scene(h, s, "panel-bookmarks-rows", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        bookmarks(&mut app);
        app.apply_panel(super::panel::PanelAction::Show(super::panel::Tab::Bookmarks));
        app
    });
    *h.state_mut() = None;
    *h.state_mut() = Some({
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        bookmarks(&mut app);
        app.apply_panel(super::panel::PanelAction::Show(super::panel::Tab::Bookmarks));
        app
    });
    h.run_steps(2);
    h.get_by_label("More for Genly meets the king").click();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "panel-bookmarks-menu");
    h.get_by_label("Rename").click();
    h.run_steps(3);
    h.get_by_label("Bookmark title").type_text("The king's fire");
    h.event(egui::Event::PointerGone);
    s.shoot(h, "panel-bookmarks-rename");
    egui::Popup::close_all(&ctx);
    // The toasts: a bookmark made with ⌘B, and a position picked up from
    // another device; then both, stacked.
    scene(h, s, "toast-bookmarked", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        app.bookmarked("Chapter 5", 14_200.0);
        app
    });
    scene(h, s, "toast-reconciled", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        reconciled(&mut app);
        app
    });
    scene(h, s, "toast-both", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        reconciled(&mut app);
        app.bookmarked("Chapter 5", 14_200.0);
        app
    });
    // The Playback and Sleep timer popovers, open from the capsule's chips:
    // the timer off, then running; the Playback one with the volume row, its
    // level moved and muted.
    for (label, name, timer) in [
        ("Playback speed, 1.5×", "title-speed-menu", None),
        ("Sleep timer", "title-sleep-menu", None),
        ("Sleep timer, ", "title-sleep-running", Some(Sleep::Running)),
        ("Playback speed, 1.5×", "title-speed-menu-switches", None),
        ("Playback speed, 1.5×", "title-speed-menu-volume", None),
        ("Playback speed, 1.5×", "title-speed-menu-muted", None),
    ] {
        *h.state_mut() = None;
        *h.state_mut() = Some({
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            playing(&mut app, false);
            if let Some(timer) = timer {
                sleep(&mut app, timer);
            }
            // Both switches on, and three minutes cut from the book.
            if name.ends_with("switches") {
                app.prefs.edit(|p| (p.playback.voice_boost, p.playback.skip_silence) = (true, true));
                app.player.silence_saved = 192.0;
            }
            if name.ends_with("volume") {
                app.prefs.edit(|p| p.playback.volume = 0.65);
            }
            if name.ends_with("muted") {
                app.prefs.edit(|p| (p.playback.volume, p.playback.muted) = (0.4, true));
            }
            app
        });
        h.run_steps(2);
        h.get_by_label_contains(label).click();
        h.run_steps(2);
        h.event(egui::Event::PointerGone);
        s.shoot(h, name);
        // The volume scenes move a preference every later picture's app reads
        // from the same settings file; put it back. (The switches are on in
        // every picture that shows them, so they stay.)
        if (name.ends_with("volume") || name.ends_with("muted"))
            && let Some(app) = h.state_mut().as_mut()
        {
            app.prefs.edit(|p| (p.playback.volume, p.playback.muted) = (1.0, false));
        }
        egui::Popup::close_all(&ctx);
    }
    // The sidebar folded to its rail; the account syncing, connecting and
    // out of reach; an account with several libraries on one shelf; and
    // the account's menu open.
    scene(h, s, "sidebar-collapsed", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, false);
        app.prefs.edit(|p| p.sidebar_collapsed = true);
        app
    });
    for (name, state) in [("sidebar-syncing", 0), ("sidebar-connecting", 1), ("sidebar-offline", 2)] {
        scene(h, s, name, || {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            (app.sync.running, app.sync.applied, app.session.connecting, app.sync.offline) = (state == 0, 40, state == 1, state == 2);
            app
        });
    }
    scene(h, s, "sidebar-collapsed-offline", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        app.prefs.edit(|p| p.sidebar_collapsed = true);
        app.sync.offline = true;
        app
    });
    scene(h, s, "sidebar-libraries", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        libraries(&mut app, false);
        app
    });
    *h.state_mut() = None;
    *h.state_mut() = Some(app(&ctx, dir.path(), BOOKS.len()));
    h.run_steps(2);
    h.get_by_label("sam, books.example.com").click();
    h.run_steps(4);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "account-menu");
    egui::Popup::close_all(&ctx);
    // The Server place: an admin's sidebar has it under the other places
    // (and the rail a logo for it); an account that can't manage its
    // server has neither. Its Overview with nothing to report, busy (and
    // on an old version), and offline with what it last saw; and the
    // account's menu with Manage server….
    let server = |busy: bool, offline: bool| {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        admin(&mut app, EVERY_CAP);
        if busy {
            busy_server(&mut app)
        } else {
            quiet_server(&mut app)
        }
        if offline {
            app.sync.offline = true;
            app.server.data.live = false;
            app.server.data.last_refresh = Some(std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 60));
        }
        on_server(&mut app);
        app
    };
    scene(h, s, "server-overview-empty", || server(false, false));
    scene(h, s, "server-overview", || server(true, false));
    scene(h, s, "server-overview-offline", || server(true, true));
    // The busy Overview whole, in a window tall enough for all of it.
    h.set_size(egui::vec2(FULL[0], 1800.0));
    scene(h, s, "server-overview-tall", || server(true, false));
    h.set_size(egui::vec2(FULL[0], FULL[1]));
    scene(h, s, "sidebar-server", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        admin(&mut app, EVERY_CAP);
        app
    });
    scene(h, s, "sidebar-server-collapsed", || {
        let app = server(true, false);
        app.prefs.edit(|p| p.sidebar_collapsed = true);
        app
    });
    scene(h, s, "sidebar-not-admin", || app(&ctx, dir.path(), BOOKS.len()));
    *h.state_mut() = None;
    *h.state_mut() = Some({
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        admin(&mut app, EVERY_CAP);
        app
    });
    h.run_steps(2);
    h.get_by_label("sam, books.example.com").click();
    h.run_steps(4);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "account-menu-admin");
    egui::Popup::close_all(&ctx);
    // The keyboard shortcuts' sheet.
    scene(h, s, "sheet-shortcuts", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, false);
        app.sheet = Some(super::sheets::Sheet::Shortcuts);
        app
    });
    // The palette (⌘K): the books in progress for an empty query, what a
    // query finds (books, then the author as a name of her own), and a query
    // that finds nothing.
    for (name, query) in [("palette-empty", ""), ("palette-query", "le guin"), ("palette-none", "zzqx")] {
        scene(h, s, name, || palette(&ctx, dir.path(), query));
    }
    // The question before signing out.
    scene(h, s, "sheet-sign-out", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, false);
        app.apply(Action::AskSignOut);
        app
    });
    // Settings, Ond's window, on each tab, then in the narrowest window (the
    // sidebar a rail).
    for (size, suffix) in [(FULL, ""), (crate::MIN_SIZE, "-narrow")] {
        h.set_size(egui::vec2(size[0], size[1]));
        for tab in super::settings_page::Tab::ALL {
            scene(h, s, &format!("settings-{}{suffix}", tab.label().to_lowercase()), || {
                let mut app = app(&ctx, dir.path(), BOOKS.len());
                playing(&mut app, false);
                app.sync.synced = Some(std::time::SystemTime::now() - std::time::Duration::from_secs(12 * 60));
                app.apply(Action::OpenSettings(tab));
                app
            });
        }
    }
    // A newer Rede is out: the notice above the foot, the rail's dot, and
    // Settings › About with the release notes, full and narrow (the GitHub
    // copy's rows with REDE_DISTRIBUTION=github).
    let newer = || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, false);
        let v = crate::updates::Version::parse("0.2.0").unwrap();
        app.update = Some(v.clone());
        app.updates.latest = Some(v.clone());
        app.updates.notes = Some((
            v,
            Some(Ok(vec![
                crate::updates::Block::Paragraph("Rede tells you when a new version is out.".into()),
                crate::updates::Block::Heading("Updates".into()),
                crate::updates::Block::Bullet("Settings › About checks for updates, on the channel you pick, and shows what's new.".into()),
                crate::updates::Block::Bullet("A notice above the sidebar's foot says when one is out.".into()),
            ])),
        ));
        app
    };
    for (size, suffix) in [(FULL, ""), (crate::MIN_SIZE, "-narrow")] {
        h.set_size(egui::vec2(size[0], size[1]));
        scene(h, s, &format!("update-available{suffix}"), newer);
        scene(h, s, &format!("settings-about-update{suffix}"), || {
            let mut app = newer();
            app.apply(Action::OpenSettings(super::settings_page::Tab::About));
            app
        });
    }
    // Installing updates: the switch on; 0.2.0 downloading, ready (in About,
    // narrow too, and in the sidebar's notice), failed, and found where Rede
    // can't replace itself; then the last update not having installed.
    let installing = |install: Option<crate::updates::install::State>, about: bool| {
        let mut app = if install.is_some() {
            newer()
        } else {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            playing(&mut app, false);
            app
        };
        app.prefs.edit(|s| s.updates = crate::updates::UpdateCheck::Install);
        app.updates.checked = Some(std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600));
        if let Some(install) = install {
            app.updates.install = install;
        }
        if about {
            app.apply(Action::OpenSettings(super::settings_page::Tab::About));
        }
        app
    };
    {
        use crate::updates::install::{Error, Fallback, State};
        let v = || crate::updates::Version::parse("0.2.0").unwrap();
        h.set_size(egui::vec2(FULL[0], FULL[1]));
        scene(h, s, "settings-about-install-on", || installing(None, true));
        scene(h, s, "settings-about-update-downloading", || {
            installing(Some(State::Downloading { version: v(), received: 31_000_000, total: Some(58_200_000) }), true)
        });
        for (size, suffix) in [(FULL, ""), (crate::MIN_SIZE, "-narrow")] {
            h.set_size(egui::vec2(size[0], size[1]));
            scene(h, s, &format!("update-ready{suffix}"), || installing(Some(State::preview_ready(v())), false));
        }
        h.set_size(egui::vec2(FULL[0], FULL[1]));
        scene(h, s, "settings-about-update-ready", || installing(Some(State::preview_ready(v())), true));
        // The narrowest window has the switches filling the sheet, so it's
        // scrolled down to the update's row and its buttons.
        h.set_size(egui::vec2(crate::MIN_SIZE[0], crate::MIN_SIZE[1]));
        *h.state_mut() = None;
        *h.state_mut() = Some(installing(Some(State::preview_ready(v())), true));
        h.run_steps(2);
        h.hover_at(egui::pos2(crate::MIN_SIZE[0] * 0.6, crate::MIN_SIZE[1] * 0.6));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -200.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(30);
        h.event(egui::Event::PointerGone);
        s.shoot(h, "settings-about-update-ready-narrow");
        h.set_size(egui::vec2(FULL[0], FULL[1]));
        scene(h, s, "settings-about-update-failed", || installing(Some(State::Failed { version: v(), error: Error::Signature }), true));
        scene(h, s, "settings-about-update-notify-only", || installing(Some(State::NotifyOnly { version: v(), reason: Fallback::Translocated }), true));
        scene(h, s, "settings-about-install-error", || {
            let mut app = installing(None, true);
            app.updates.install_error = Some(Error::Worker("couldn't replace /Applications/Rede.app, so the previous copy was put back".into()));
            app
        });
    }
    // Settings › Sources with the account in view syncing; with three
    // accounts, then with one signed out and the one in view offline, its
    // row's menu open; and the question before removing one.
    scene(h, s, "settings-sources-syncing", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, false);
        app.sync.running = true;
        app.sync.applied = 40;
        app.apply(Action::OpenSettings(super::settings_page::Tab::Sources));
        app
    });
    fn sources(ctx: &egui::Context, dir: &std::path::Path, trouble: bool) -> RedeApp {
        let mut app = app(ctx, dir, BOOKS.len());
        playing(&mut app, false);
        app.sync.synced = Some(std::time::SystemTime::now() - std::time::Duration::from_secs(12 * 60));
        app.sync.offline = trouble;
        let office = crate::settings::Account {
            color: accounts::SourceColor::new(3),
            name: Some("Office".into()),
            signed_out: trouble,
            ..crate::settings::Account::new("https://office.example.com", "alex")
        };
        let family = crate::settings::Account { color: accounts::SourceColor::new(5), ..crate::settings::Account::new("https://family.example.org", "kim") };
        app.prefs.edit(move |s| s.accounts.extend([office, family]));
        app.apply(Action::OpenSettings(super::settings_page::Tab::Sources));
        app
    }
    // Each in a folder of its own, so the accounts they save don't reach
    // the scenes after them.
    let three = tempfile::tempdir().unwrap();
    scene(h, s, "settings-sources-three", || sources(&ctx, three.path(), false));
    let trouble = tempfile::tempdir().unwrap();
    scene(h, s, "settings-sources-trouble", || sources(&ctx, trouble.path(), true));
    h.get_by_label("Office, Audiobookshelf, Signed out").click();
    h.run_steps(3);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "settings-sources-menu");
    egui::Popup::close_all(&ctx);
    scene(h, s, "sheet-remove-source", || {
        let mut app = sources(&ctx, three.path(), false);
        let office = app.prefs.get(|p| p.accounts[1].id);
        app.apply(Action::Source(super::manage::SourceAction::AskRemove(office)));
        app
    });
    // Settings › Downloads with the fixture's downloads, and the question
    // before removing them all.
    scene(h, s, "settings-downloads-filled", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        downloaded(&mut app);
        app.prefs.edit(|p| p.downloads.limit = Some(10_000_000_000));
        app.apply(Action::OpenSettings(super::settings_page::Tab::Downloads));
        app
    });
    scene(h, s, "sheet-remove-downloads", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        downloaded(&mut app);
        app.apply(Action::OpenSettings(super::settings_page::Tab::Downloads));
        app.apply(Action::AskRemoveDownloads);
        app
    });
    if let Some(app) = h.state_mut().as_mut() {
        app.prefs.edit(|p| p.downloads.limit = None);
    }
    // The capsule's cover under the pointer: the way to the Player.
    *h.state_mut() = None;
    *h.state_mut() = Some({
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, false);
        app
    });
    h.run_steps(2);
    let cover = h.get_by_label("Open the Player").rect().center();
    h.hover_at(cover);
    s.shoot(h, "capsule-cover-hover");
    h.event(egui::Event::PointerGone);
    // A right-click on the capsule: what its parts do, and Stop playback.
    h.get_by_label_contains("Now playing: ").click_secondary();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "capsule-menu");
    egui::Popup::close_all(&ctx);
    // The capsule at the window's smallest width, then as it grows with the
    // window: Ond's 1440, a 1920 display, a 2560 one full screen.
    for width in [crate::MIN_SIZE[0], 1440.0, 1920.0, 2560.0] {
        h.set_size(egui::vec2(width, 420.0));
        scene(h, s, &format!("bar-{width}"), || {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            playing(&mut app, false);
            app
        });
    }
    h.set_size(egui::vec2(FULL[0], FULL[1]));
    // The playing book's page, scrolled down to the chapter playing.
    *h.state_mut() = None;
    *h.state_mut() = Some({
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, false);
        app.go(book_route(0));
        app
    });
    h.run_steps(2);
    h.hover_at(egui::pos2(FULL[0] / 2.0, FULL[1] / 2.0));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -240.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run_steps(30);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "book-midway");
    // A description that arrived as HTML, scrolled until the prose fills the
    // page: bold and italic runs, decoded entities, a list, a quote and a
    // link.
    *h.state_mut() = None;
    *h.state_mut() = Some({
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        app.go(book_route(1));
        app
    });
    h.run_steps(2);
    h.hover_at(egui::pos2(FULL[0] / 2.0, FULL[1] / 2.0));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -290.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run_steps(30);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "book-html");
    // Stats scrolled past the calendar: the charts by weekday and hour, and
    // the books, authors and narrators listened to most.
    *h.state_mut() = None;
    *h.state_mut() = Some({
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listening_history(&mut app);
        app.go(Route::Stats);
        app
    });
    h.run_steps(2);
    h.hover_at(egui::pos2(FULL[0] / 2.0, FULL[1] / 2.0));
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -575.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run_steps(30);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "stats-charts");
    // Stats in a wide, tall window: the cards stop growing, the facts go two
    // across and the books sit beside the authors and narrators.
    h.set_size(egui::vec2(1700.0, 1400.0));
    scene(h, s, "stats-wide", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listening_history(&mut app);
        app.go(Route::Stats);
        app
    });
    // The same page at the smallest window Rede opens: the cover goes
    // above the text and the columns stack.
    h.set_size(egui::vec2(crate::MIN_SIZE[0], 560.0));
    scene(h, s, "book-narrow", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        app.go(book_route(0));
        app
    });
    scene(h, s, "book-started-narrow", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        app.go(book_route(2));
        app
    });
    scene(h, s, "home-narrow", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        app
    });
    scene(h, s, "palette-narrow", || palette(&ctx, dir.path(), "earthsea"));
    scene(h, s, "stats-narrow", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        listened(&mut app);
        listening_history(&mut app);
        app.go(Route::Stats);
        app
    });
    scene(h, s, "library-playing-narrow", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        app
    });
    scene(h, s, "library-in-progress-narrow", || library(LibraryFilter::InProgress, LibrarySort::Listened, true));
    scene(h, s, "library-filter-empty-narrow", || library(LibraryFilter::Finished, LibrarySort::Title, false));
    scene(h, s, "library-sort-menu-narrow", || library(LibraryFilter::NotStarted, LibrarySort::Added, true));
    h.get_by_label("Sort: Recently added").click();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "library-sort-menu-narrow");
    // There the column is a sheet over the page.
    scene(h, s, "panel-sheet-narrow", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        app.ui.panel.narrow = true;
        app.apply_panel(super::panel::PanelAction::Show(super::panel::Tab::Chapters));
        app
    });
    scene(h, s, "panel-sheet-narrow-bookmarks", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        bookmarks(&mut app);
        app.ui.panel.narrow = true;
        app.apply_panel(super::panel::PanelAction::Show(super::panel::Tab::Bookmarks));
        app
    });
    scene(h, s, "toast-reconciled-narrow", || {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        reconciled(&mut app);
        app
    });
    // The Player and Mini at their usual sizes and their smallest, with no
    // timer, with one running, and in its last minute with the notice up.
    use crate::window::Mode;
    for (mode, size, name) in [
        (Mode::Player, Mode::Player.size(), "mode-player"),
        (Mode::Player, Mode::Player.min_size(), "mode-player-narrow"),
        (Mode::Mini, Mode::Mini.size(), "mode-mini"),
        (Mode::Mini, Mode::Mini.min_size(), "mode-mini-narrow"),
    ] {
        h.set_size(egui::vec2(size[0], size[1]));
        for (timer, suffix) in [(None, ""), (Some(Sleep::Running), "-sleep"), (Some(Sleep::Chapter), "-sleep-chapter"), (Some(Sleep::Ending), "-notice")] {
            // Mini shows no timer but its notice.
            if mode == Mode::Mini && matches!(timer, Some(Sleep::Running | Sleep::Chapter)) {
                continue;
            }
            scene(h, s, &format!("{name}{suffix}"), || {
                let mut app = app(&ctx, dir.path(), BOOKS.len());
                playing(&mut app, true);
                if let Some(timer) = timer {
                    sleep(&mut app, timer);
                }
                app.mode = mode;
                app
            });
        }
    }
    // A book with no cover playing: the Player and Mini draw its generated one.
    for (mode, name) in [(Mode::Player, "mode-player-missing-art"), (Mode::Mini, "mode-mini-missing-art")] {
        let size = mode.size();
        h.set_size(egui::vec2(size[0], size[1]));
        scene(h, s, name, || {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            playing(&mut app, true);
            without_art(&mut app);
            app.mode = mode;
            app
        });
    }
    // The sleep menu, open over the Player with a timer waiting for the
    // chapter's end.
    let size = Mode::Player.size();
    h.set_size(egui::vec2(size[0], size[1]));
    *h.state_mut() = None;
    *h.state_mut() = Some({
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        playing(&mut app, true);
        sleep(&mut app, Sleep::Chapter);
        app.mode = Mode::Player;
        app
    });
    h.run_steps(2);
    h.get_by_label("Sleep timer, End of chapter").click();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "mode-player-sleep-menu");
    egui::Popup::close_all(&ctx);
    // The Playback popover over the Player, and the shortcuts in one column.
    h.get_by_label_contains("Playback speed, ").click();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "mode-player-speed-menu");
    egui::Popup::close_all(&ctx);
    // Its "…": the shortcuts, and Stop playback.
    h.get_by_label("More").click();
    h.run_steps(2);
    h.event(egui::Event::PointerGone);
    s.shoot(h, "mode-player-more-menu");
    egui::Popup::close_all(&ctx);
    // A bookmark made in the Player: the confirmation over its foot.
    if let Some(app) = h.state_mut().as_mut() {
        app.player.sleep = None;
        app.bookmarked("Chapter 5", 14_200.0);
        reconciled(app);
    }
    s.shoot(h, "mode-player-bookmarked");
    if let Some(app) = h.state_mut().as_mut() {
        app.reconciliation = None;
    }
    if let Some(app) = h.state_mut().as_mut() {
        app.sheet = Some(super::sheets::Sheet::Shortcuts);
    }
    s.shoot(h, "mode-player-shortcuts");
    if let Some(app) = h.state_mut().as_mut() {
        app.sheet = None;
    }
    h.set_size(egui::vec2(FULL[0], FULL[1]));
    // The title bar with a timer running (the sleep chip lit), one waiting
    // for the chapter's end, and the notice over the page.
    for (timer, name) in [(Sleep::Running, "playing-sleep"), (Sleep::Chapter, "playing-sleep-chapter"), (Sleep::Ending, "playing-notice")] {
        scene(h, s, name, || {
            let mut app = app(&ctx, dir.path(), BOOKS.len());
            playing(&mut app, false);
            sleep(&mut app, timer);
            app
        });
    }
    // Zoomed to 150%. Sizes are in points: a 1100×720 window is 733×480 of
    // them, and the narrowest library window is its minimum in points at any
    // zoom. The Player's and Mini's usual sizes are under their minimums at
    // 150%, so they open at those. A folder of their own, so the saved zoom
    // doesn't carry into another scene's app.
    let zoomed = tempfile::tempdir().unwrap();
    let at_150 = |mut app: RedeApp| {
        app.apply_prefs(PrefsAction::Zoom(150));
        app.ui.toasts = shell::kit::Toasts::default();
        app
    };
    for (size, mode, name) in [
        ([FULL[0] / 1.5, FULL[1] / 1.5], Mode::Full, "zoom-150-library"),
        (crate::MIN_SIZE, Mode::Full, "zoom-150-library-narrow"),
        (Mode::Player.min_size(), Mode::Player, "zoom-150-player"),
        (Mode::Mini.min_size(), Mode::Mini, "zoom-150-mini"),
    ] {
        h.set_size(egui::vec2(size[0], size[1]));
        scene(h, s, name, || {
            let mut app = at_150(app(&ctx, zoomed.path(), BOOKS.len()));
            playing(&mut app, mode != Mode::Full);
            app.mode = mode;
            app
        });
    }
    h.set_size(egui::vec2(FULL[0] / 1.5, FULL[1] / 1.5));
    scene(h, s, "zoom-150-settings-appearance", || {
        let mut app = at_150(app(&ctx, zoomed.path(), BOOKS.len()));
        app.apply(Action::OpenSettings(super::settings_page::Tab::Appearance));
        app
    });
    h.set_size(egui::vec2(FULL[0], FULL[1]));
    library_scenes(h, s);
    // Dropping the app (and its runtime) before the phone's window and the
    // next theme.
    *h.state_mut() = None;
    phone_scenes(s);
}

/// The compact layout, at a phone's width: the places with the tabs and the
/// now-playing strip, a book's page (finished, and playing, its chapters,
/// and a chapter tap's Undo), the Player in the window (with its
/// last-minute notice and the chapters sheet over it), and the same at the
/// shortest window Rede opens and on a phone turned on its side; then the
/// window buttons on a maximized and a floating window; the sleep timer's
/// menu (idle and running), the speed's and a failed download's, opened
/// with a tap; and last, a swipe back and a pull down on the Player under
/// way. In its own window ([`phone_window`]), drawn
/// as a phone draws it rather than as a Mac does.
fn phone_scenes(s: &Shooter) {
    let mut h = phone_window(if s.theme == "dark" { egui::Theme::Dark } else { egui::Theme::Light });
    let h = &mut h;
    let ctx = h.ctx.clone();
    let dir = tempfile::tempdir().unwrap();
    let scene = |h: &mut Harness<'_, Option<RedeApp>>, name: &str, build: &dyn Fn() -> RedeApp| {
        *h.state_mut() = None;
        h.ctx.data_mut(|d| d.remove_by_type::<egui::scroll_area::State>());
        *h.state_mut() = Some(build());
        s.shoot(h, name);
    };
    let at = |route: Route, loaded: bool| {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        in_progress(&mut app);
        if loaded {
            playing(&mut app, true);
        }
        app.go(route);
        app
    };
    let player = |timer: Option<Sleep>, chapters: bool| {
        let mut app = at(Route::Library, true);
        if let Some(timer) = timer {
            sleep(&mut app, timer);
        }
        app.phone.player_open = true;
        app.ui.panel.sheet = chapters;
        app
    };
    for (size, suffix) in [([360.0, 720.0], ""), (crate::COMPACT_MIN, "-short")] {
        h.set_size(egui::vec2(size[0], size[1]));
        scene(h, &format!("phone-library{suffix}"), &|| at(Route::Library, false));
        scene(h, &format!("phone-library-playing{suffix}"), &|| at(Route::Library, true));
        scene(h, &format!("phone-player{suffix}"), &|| player(None, false));
        scene(h, &format!("phone-player-chapters{suffix}"), &|| player(None, true));
    }
    // On its side: the tabs and the strip on one bar, and the Player with
    // the cover (or the chapters) beside its controls.
    for (size, suffix) in [([720.0, 330.0], ""), ([760.0, 300.0], "-short")] {
        h.set_size(egui::vec2(size[0], size[1]));
        scene(h, &format!("phone-landscape-library-playing{suffix}"), &|| at(Route::Library, true));
        scene(h, &format!("phone-landscape-player{suffix}"), &|| player(None, false));
        scene(h, &format!("phone-landscape-player-chapters{suffix}"), &|| player(None, true));
    }
    h.set_size(egui::vec2(720.0, 330.0));
    scene(h, "phone-landscape-player-notice", &|| player(Some(Sleep::Ending), false));
    // Our own window buttons (Linux): none on a maximized phone window, as
    // Phosh has it, and the desktop's on a narrow floating one.
    h.set_size(egui::vec2(360.0, 720.0));
    shell::csd::preview(&ctx, true);
    shell::csd::set_window(&ctx, true, true);
    shell::chrome::preview_unfolded(&ctx, true);
    for (maximized, name) in [(true, "phone-maximized"), (false, "phone-floating")] {
        let viewport = h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.fullscreen = Some(false);
        viewport.maximized = Some(maximized);
        scene(h, name, &|| at(Route::Library, true));
        scene(h, &format!("{name}-settings"), &|| {
            let mut app = at(Route::Home, true);
            app.apply(Action::Settings(super::settings_page::SettingsAction::Menu));
            app
        });
    }
    shell::csd::preview(&ctx, false);
    shell::csd::set_window(&ctx, false, false);
    shell::chrome::preview_unfolded(&ctx, false);
    let viewport = h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default();
    viewport.fullscreen = Some(true);
    viewport.maximized = None;
    scene(h, "phone-home", &|| at(Route::Home, true));
    scene(h, "phone-home-unreachable", &|| {
        let mut app = at(Route::Home, true);
        app.say_unreachable();
        app
    });
    // A pull down from the top, held where letting go refreshes.
    *h.state_mut() = None;
    *h.state_mut() = Some(at(Route::Home, true));
    let client = abs::Client::new("http://127.0.0.1:9", abs::DeviceInfo::new("test", "0")).unwrap();
    h.state_mut().as_mut().unwrap().session.source = Some(std::sync::Arc::new(sources::AbsSource::new(account().id, client, vec![])));
    h.run_steps(3);
    let from = egui::pos2(180.0, 200.0);
    h.event(egui::Event::PointerMoved(from));
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
    h.run_steps(1);
    h.event(egui::Event::PointerMoved(from + egui::vec2(0.0, 100.0)));
    h.run_steps(2);
    s.shoot(h, "phone-home-pull");
    h.event(egui::Event::PointerGone);
    h.run_steps(30);
    scene(h, "phone-series", &|| at(Route::AllSeries, true));
    scene(h, "phone-series-detail", &|| at(Route::Series("Hainish".into()), false));
    scene(h, "phone-downloads", &|| {
        let mut app = at(Route::Downloads, false);
        downloaded(&mut app);
        app
    });
    scene(h, "phone-stats", &|| {
        let mut app = at(Route::Stats, false);
        listening_history(&mut app);
        app
    });
    scene(h, "phone-book", &|| {
        let mut app = at(Route::Library, true);
        app.go(book_route(1));
        app
    });
    // The book playing: Resume across the column, and its chapters at a
    // thumb's height; then a tap on a later chapter, with Undo.
    scene(h, "phone-book-playing", &|| {
        let mut app = at(Route::Library, true);
        app.go(book_route(0));
        app
    });
    *h.state_mut() = None;
    h.ctx.data_mut(|d| d.remove_by_type::<egui::scroll_area::State>());
    *h.state_mut() = Some(at(book_route(0), true));
    h.run_steps(3);
    h.get_by_label_contains("Chapter 9 · starts").scroll_to_me();
    s.shoot(h, "phone-book-chapters");
    scene(h, "phone-book-jumped", &|| {
        let mut app = at(Route::Library, true);
        app.go(book_route(0));
        app.apply(Action::PlayBookAt { id: "book-0".into(), time: 27_200.0, chapter: "Chapter 9".into() });
        app
    });
    scene(h, "phone-player-sleep", &|| player(Some(Sleep::Running), false));
    scene(h, "phone-player-notice", &|| player(Some(Sleep::Ending), false));
    scene(h, "phone-player-bookmark", &|| {
        let mut app = player(None, false);
        app.bookmarked("Chapter 5", 14_200.0);
        app
    });
    // A tap on a pill or a row's … opens its menu at a thumb's size: the
    // sleep timer's lengths, and a failed download's reason in full.
    let opened = |h: &mut Harness<'_, Option<RedeApp>>, name: &str, build: &dyn Fn() -> RedeApp, tap: &dyn Fn(&Harness<'_, Option<RedeApp>>) -> egui::Pos2| {
        *h.state_mut() = None;
        h.ctx.data_mut(|d| d.remove_by_type::<egui::scroll_area::State>());
        // The last scene's menu stays shut.
        egui::Popup::close_all(&h.ctx);
        *h.state_mut() = Some(build());
        h.run_steps(3);
        let at = tap(h);
        h.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        }
        // A finger lifts away: nothing is left hovered.
        h.event(egui::Event::PointerGone);
        h.run_steps(3);
        s.shoot(h, name);
    };
    opened(h, "phone-player-sleep-menu", &|| player(None, false), &|h| h.get_by_label("Sleep timer").rect().center());
    let failed = || {
        let mut app = at(Route::Downloads, false);
        downloaded(&mut app);
        app
    };
    opened(h, "phone-downloads-failed-menu", &failed, &|h| {
        let row = h.get_by_label_contains("Can't reach the server.").rect();
        h.query_all_by_label_contains("More for ").map(|n| n.rect()).find(|r| row.y_range().contains(r.center().y)).expect("the failed row's …").center()
    });
    scene(h, "phone-settings", &|| {
        let mut app = at(Route::Home, true);
        app.apply(Action::Settings(super::settings_page::SettingsAction::Menu));
        app
    });
    for tab in super::settings_page::Tab::ALL {
        scene(h, &format!("phone-settings-{}", tab.label().to_lowercase()), &|| {
            let mut app = at(Route::Home, true);
            app.apply(Action::OpenSettings(tab));
            app
        });
    }
    scene(h, "phone-question", &|| {
        let mut app = at(Route::Home, true);
        app.apply(Action::OpenSettings(super::settings_page::Tab::Downloads));
        app.sheet = Some(super::sheets::Sheet::RemoveDownloads);
        app
    });
    h.set_size(egui::vec2(crate::COMPACT_MIN[0], crate::COMPACT_MIN[1]));
    scene(h, "phone-settings-short", &|| {
        let mut app = at(Route::Home, true);
        app.apply(Action::Settings(super::settings_page::SettingsAction::Menu));
        app
    });
    scene(h, "phone-settings-appearance-short", &|| {
        let mut app = at(Route::Home, true);
        app.apply(Action::OpenSettings(super::settings_page::Tab::Appearance));
        app
    });
    h.set_size(egui::vec2(360.0, 720.0));
    // Search fills the window, and keeps to the half the on-screen keyboard
    // leaves it.
    scene(h, "phone-palette", &|| palette(&ctx, dir.path(), ""));
    scene(h, "phone-palette-query", &|| palette(&ctx, dir.path(), "le guin"));
    h.set_size(egui::vec2(360.0, 380.0));
    scene(h, "phone-palette-keyboard", &|| palette(&ctx, dir.path(), "le guin"));
    // Last, so the scenes before keep their pictures (a caret blinks on time).
    h.set_size(egui::vec2(360.0, 720.0));
    opened(h, "phone-player-sleep-running-menu", &|| player(Some(Sleep::Running), false), &|h| h.get_by_label_contains("Sleep timer, ").rect().center());
    opened(h, "phone-player-speed-menu", &|| player(None, false), &|h| h.get_by_label_contains("Playback speed, ").rect().center());
    // A swipe back under way: the book's page slid a little way and half
    // way off the Library under it.
    for (name, travel) in [("phone-swipe-back-start", 60.0), ("phone-swipe-back-half", 180.0)] {
        *h.state_mut() = None;
        h.ctx.data_mut(|d| d.remove_by_type::<egui::scroll_area::State>());
        *h.state_mut() = Some({
            let mut app = at(Route::Library, true);
            app.go(book_route(1));
            app
        });
        h.run_steps(3);
        let (from, to) = (egui::pos2(4.0, 400.0), egui::pos2(4.0 + travel, 404.0));
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
        h.run_steps(1);
        h.event(egui::Event::PointerMoved(to));
        s.shoot(h, name);
        // Let go back at the edge, so nothing goes back.
        h.event(egui::Event::PointerMoved(from));
        h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
        h.event(egui::Event::PointerGone);
        h.run_steps(30);
    }
    // The Player pulled half way down from its cover, the page showing
    // above it.
    *h.state_mut() = None;
    h.ctx.data_mut(|d| d.remove_by_type::<egui::scroll_area::State>());
    *h.state_mut() = Some(player(None, false));
    h.run_steps(3);
    let (from, to) = (egui::pos2(180.0, 200.0), egui::pos2(180.0, 420.0));
    h.event(egui::Event::PointerMoved(from));
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
    h.run_steps(1);
    h.event(egui::Event::PointerMoved(to));
    s.shoot(h, "phone-player-pulled");
    h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
    h.event(egui::Event::PointerGone);
    h.run_steps(2);
    *h.state_mut() = None;
}

/// Choosing a library: the heading's menu and the account menu with two
/// libraries, the library narrowed to Kids, one with no books (its pages,
/// and Home without its shelf), a narrowed search with its line about the
/// rest, the palette's library commands, and a remembered library that's
/// gone, which reads as all of them. Last, so the scenes before keep their
/// pictures. A folder of their own: the choice is saved.
fn library_scenes(h: &mut Harness<'_, Option<RedeApp>>, s: &Shooter) {
    let ctx = h.ctx.clone();
    let dir = tempfile::tempdir().unwrap();
    let build = |empty: bool, library: Option<&str>, route: Route| {
        let mut app = app(&ctx, dir.path(), BOOKS.len());
        libraries(&mut app, empty);
        show_library(&mut app, library);
        app.go(route);
        app
    };
    // The last app lets go of its shelf before the next one opens it.
    let shoot = |h: &mut Harness<'_, Option<RedeApp>>, name: &str, app: &dyn Fn() -> RedeApp, open: Option<&str>| {
        *h.state_mut() = None;
        *h.state_mut() = Some(app());
        if let Some(label) = open {
            h.run_steps(2);
            h.get_by_label_contains(label).click();
            h.run_steps(4);
            h.event(egui::Event::PointerGone);
        }
        s.shoot(h, name);
        egui::Popup::close_all(&ctx);
    };
    shoot(h, "libraries-heading-menu", &|| build(false, None, Route::Library), Some("2 libraries"));
    shoot(h, "libraries-account-menu", &|| build(false, Some(KIDS), Route::Library), Some("sam, "));
    shoot(h, "libraries-kids", &|| build(false, Some(KIDS), Route::Library), None);
    shoot(h, "libraries-kids-series", &|| build(false, Some(KIDS), Route::AllSeries), None);
    shoot(h, "libraries-empty", &|| build(true, Some("lib-pictures"), Route::Library), None);
    shoot(h, "libraries-empty-series", &|| build(true, Some("lib-pictures"), Route::AllSeries), None);
    let home = || {
        let mut app = build(true, Some("lib-pictures"), Route::Home);
        in_progress(&mut app);
        app
    };
    shoot(h, "libraries-empty-home", &home, None);
    for (name, query) in [("libraries-search", "le guin"), ("libraries-palette-commands", "show")] {
        let search = || {
            let mut app = build(false, Some(KIDS), Route::Library);
            app.apply(Action::OpenPalette);
            if let Some(p) = app.ui.palette.as_mut() {
                p.typed(query);
            }
            app
        };
        shoot(h, name, &search, None);
    }
    shoot(h, "libraries-gone", &|| build(false, Some("lib-gone"), Route::Library), None);
}

/// The palette open over the library with `query` typed, a book playing
/// and another half listened to.
fn palette(ctx: &egui::Context, dir: &std::path::Path, query: &str) -> RedeApp {
    let mut app = app(ctx, dir, BOOKS.len());
    playing(&mut app, true);
    in_progress(&mut app);
    let item = accounts::ItemKey::new(account().id, "book-0");
    let yesterday = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
    let paused = sources::Progress { item, position: sources::Position::from_secs(14_200.0), finished: false, at: Some(yesterday) };
    app.positions.insert("book-0".into(), paused);
    app.apply(Action::OpenPalette);
    if let Some(p) = app.ui.palette.as_mut() {
        p.typed(query);
    }
    app
}

/// The sleep timers the scenes show.
#[derive(Clone, Copy)]
enum Sleep {
    /// 23:41 to go.
    Running,
    /// Waiting for the chapter to end.
    Chapter,
    /// In its last minute, with the notice up.
    Ending,
}

fn sleep(app: &mut RedeApp, timer: Sleep) {
    use crate::sleep::{Choice, Timer};
    use std::time::{Duration, Instant};
    let now = Instant::now();
    // A timer started earlier, so it has the time left the scene wants.
    let started = |ago: u64| now.checked_sub(Duration::from_secs(ago)).unwrap_or(now);
    let chapter_end = app.player.book.as_ref().map_or(0.0, |b| b.timeline.chapter_range(app.player.position).1);
    app.player.sleep = Some(match timer {
        Sleep::Running => Timer::new(Choice::Minutes(30), chapter_end, started(30 * 60 - (23 * 60 + 41))),
        Sleep::Chapter => Timer::new(Choice::Chapter, chapter_end, now),
        Sleep::Ending => Timer::new(Choice::Minutes(5), chapter_end, started(5 * 60 - 48)),
    });
}

#[test]
#[ignore = "renders PNGs for review; run with --ignored"]
fn snapshots() {
    let out =
        std::env::var_os("OND_SNAPSHOT_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/snapshots"));
    std::fs::create_dir_all(&out).unwrap();
    let out = out.canonicalize().unwrap();
    for (theme, name) in [(egui::Theme::Light, "light"), (egui::Theme::Dark, "dark")] {
        println!("{name} pictures:");
        let shooter = Shooter { out: out.clone(), theme: name };
        if std::env::var_os("REDE_PHONE_ONLY").is_some() {
            phone_scenes(&shooter);
        } else {
            scenes(&mut window(theme), &shooter);
        }
    }
}
