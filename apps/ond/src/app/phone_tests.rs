//! The compact layout (see `phone`), driven as a thumb would: every page at a
//! phone's size, the tabs, the strip and the Player, and the window modes
//! that must not strand a phone.

use super::fixture::*;
use super::phone::{BAR_H, PhoneAction, PlayerTab};
use super::*;
use egui::accesskit::Role;
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use shell::phone::{PULL_CLOSE, TOUCH};
use std::path::Path;

type App = Harness<'static, Option<OndApp>>;

const PHONE: Vec2 = vec2(360.0, 720.0);
/// On its side, and the smallest of them.
const SIDEWAYS: Vec2 = vec2(720.0, 360.0);
const FRAME: f32 = 1.0 / 60.0;

/// The fixture app in a window `size` big, its frames `step` seconds apart.
fn window(dir: &Path, size: Vec2, step: f32, setup: impl FnOnce(&mut OndApp)) -> App {
    let mut h = Harness::builder().with_size(size).with_os(egui::os::OperatingSystem::Mac).with_step_dt(step).allow_missing_glyphs().build_ui_state(
        |ui, app: &mut Option<OndApp>| {
            if let Some(app) = app {
                whole_window(ui, |ui| {
                    if app.signing_in() {
                        app.phone_frame(ui.ctx());
                        app.login_ui(ui)
                    } else {
                        app.main_ui(ui)
                    }
                });
            }
        },
        None,
    );
    // A folder of its own: a window before it in the same test may still be
    // letting go of its library's file.
    let mut app = populated(&h.ctx.clone(), &tempfile::tempdir_in(dir).unwrap().keep());
    setup(&mut app);
    *h.state_mut() = Some(app);
    h.run_steps(3);
    h
}

fn phone(dir: &Path, setup: impl FnOnce(&mut OndApp)) -> App {
    window(dir, PHONE, 0.25, setup)
}

fn state(h: &App) -> &OndApp {
    h.state().as_ref().expect("the fixture app")
}

fn paused(app: &mut OndApp) {
    app.engine.status.preview(PlayState::Paused, 141.0, 383.0, 0.72);
}

/// The pages a phone can get to, every kind of them.
fn pages() -> Vec<Route> {
    vec![
        Route::Recent,
        Route::Library,
        Route::Albums,
        Route::Artists,
        Route::Songs,
        Route::Playlists,
        Route::Favorites,
        Route::Offline,
        Route::Album(album_id(0)),
        Route::Album(album_id(1)),
        Route::Playlist { id: "pl-0".into(), name: "Late night, low volume".into() },
        Route::Artist { name: "Bill Evans".into(), id: Some("ar-be".into()) },
        Route::Filter { kind: crate::nav::FilterKind::Genre, value: "Jazz".into() },
    ]
}

/// Everything drawn keeps inside the window's width, and every control says
/// what it is.
fn fits(h: &App, what: &str) {
    let width = h.ctx.content_rect().width();
    for node in h.query_all(egui_kittest::kittest::by()) {
        // Containers have no place of their own.
        let Some(at) = node.accesskit_node().bounding_box() else { continue };
        let rect = Rect::from_min_max(pos2(at.x0 as f32, at.y0 as f32), pos2(at.x1 as f32, at.y1 as f32));
        let role = node.accesskit_node().role();
        if rect.width() <= 0.0 || matches!(role, Role::Window | Role::GenericContainer | Role::Unknown) {
            continue;
        }
        let node = node.accesskit_node();
        let label = node.label().or(node.value()).unwrap_or_default();
        assert!(rect.left() >= -0.5 && rect.right() <= width + 0.5, "{what}: {role:?} “{label}” at {rect:?} in a window {width} wide");
    }
    h.check_accessibility();
}

/// Steps until nothing moves, and says so: no frame is asked for.
fn settle(h: &mut App) {
    h.run_steps(40);
    assert!(!h.ctx.has_requested_repaint(), "still asking for frames once settled");
}

/// What a finger at `at` sends: the touch, and the pointer it moves.
fn touch(h: &mut App, at: Pos2, phase: egui::TouchPhase) {
    h.event(egui::Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase, pos: at, force: None });
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    match phase {
        egui::TouchPhase::Start => {
            h.event(egui::Event::PointerMoved(at));
            h.event(button(true));
        }
        egui::TouchPhase::Move => h.event(egui::Event::PointerMoved(at)),
        egui::TouchPhase::End | egui::TouchPhase::Cancel => {
            h.event(button(false));
            h.event(egui::Event::PointerGone);
        }
    }
}

/// A finger pressed at `from` and dragged to `to`, still down.
fn press_and_drag(h: &mut App, from: Pos2, to: Pos2) {
    touch(h, from, egui::TouchPhase::Start);
    h.run_steps(1);
    for k in 1..=4 {
        touch(h, from + (to - from) * k as f32 / 4.0, egui::TouchPhase::Move);
        h.run_steps(1);
    }
}

fn lift(h: &mut App, at: Pos2) {
    touch(h, at, egui::TouchPhase::End);
    h.run_steps(2);
}

fn tap(h: &mut App, at: Pos2) {
    touch(h, at, egui::TouchPhase::Start);
    h.run_steps(1);
    lift(h, at);
}

#[test]
fn every_page_fits_a_phone_upright_and_on_its_side() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    for size in [PHONE, SIDEWAYS] {
        for route in pages() {
            reset(&mut h, size, route.clone());
            assert!(state(&h).ui.phone.frame.compact);
            fits(&h, &format!("{route:?} at {size}"));
        }
        for tab in [favorites_page::FavTab::Albums, favorites_page::FavTab::Artists] {
            reset(&mut h, size, Route::Favorites);
            app_mut(&mut h).ui.fav_tab = tab;
            h.run_steps(3);
            fits(&h, "Favorites");
        }
        for route in [Route::Albums, Route::Artists] {
            reset(&mut h, size, route);
            app_mut(&mut h).prefs.edit(|s| (s.album_view, s.artist_view) = (crate::settings::ViewMode::List, crate::settings::ViewMode::List));
            h.run_steps(3);
            fits(&h, "a list");
        }
    }
}

#[test]
fn the_player_and_its_views_fit_a_phone_upright_and_on_its_side() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    for size in [PHONE, SIDEWAYS] {
        for tab in [PlayerTab::Playing, PlayerTab::Queue, PlayerTab::Lyrics] {
            for queue_tab in [QueueTab::UpNext, QueueTab::History, QueueTab::Info] {
                reset(&mut h, size, Route::Recent);
                fixture_lyrics(app_mut(&mut h), true);
                app_mut(&mut h).ui.queue_ui.tab = queue_tab;
                app_mut(&mut h).apply(Action::Phone(PhoneAction::Show(tab)));
                h.run_steps(6);
                h.get_by_label("Close the Player");
                fits(&h, &format!("{tab:?}, {queue_tab:?} at {size}"));
                // The transport is reachable without scrolling.
                for name in ["Pause", "Next"] {
                    let rect = h.get_by_role_and_label(Role::Button, name).rect();
                    assert!(rect.top() >= BAR_H && rect.bottom() <= size.y, "{name} at {rect:?} in {size}");
                }
            }
        }
    }
}

fn plays_on(name: &str, kind: audio::DeviceKind) -> audio::Event {
    audio::Event::PlayingOn(Some(audio::PlayingOn { name: name.into(), kind }))
}

#[test]
fn the_player_says_where_the_music_comes_out_and_follows_it() {
    use audio::DeviceKind as Kind;
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    let long = "Wohnzimmer Lautsprecher mit einem wirklich sehr langen Namen, zweites Paar";
    // With a strip of the screen taken by a keyboard, too.
    for size in [PHONE, vec2(360.0, 480.0), SIDEWAYS] {
        reset(&mut h, size, Route::Recent);
        app_mut(&mut h).handle_engine(audio::Event::PlayingOn(None));
        app_mut(&mut h).apply(Action::Phone(PhoneAction::Show(PlayerTab::Playing)));
        h.run_steps(6);
        assert!(h.query_by_label_contains("Playing on").is_none(), "not known, not guessed");
        for (name, kind) in [("Speaker", Kind::BuiltInSpeakers), ("Technics EAH-AZ100", Kind::Bluetooth), (long, Kind::Bluetooth)] {
            app_mut(&mut h).handle_engine(plays_on(name, kind));
            h.run_steps(2);
            let line = h.get_by_label(&format!("Playing on {name}")).rect();
            fits(&h, &format!("{name} at {size}"));
            let play = h.get_by_role_and_label(Role::Button, "Pause").rect();
            let tabs = h.get_by_label("Lyrics").rect();
            assert!(line.top() >= play.bottom() && line.bottom() <= tabs.top(), "{name} at {size}: {play:?}, {line:?}, {tabs:?}");
            assert!(tabs.bottom() <= size.y, "{name} at {size}: nothing to scroll to");
        }
        app_mut(&mut h).handle_engine(audio::Event::PlayingOn(None));
    }
}

#[test]
fn settings_search_and_sign_in_fit_a_phone() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    for size in [PHONE, SIDEWAYS] {
        reset(&mut h, size, Route::Recent);
        app_mut(&mut h).apply(Action::Phone(PhoneAction::Settings));
        h.run_steps(3);
        h.get_by_label("Close Settings");
        fits(&h, "Settings");
        for section in state(&h).sections() {
            app_mut(&mut h).apply(Action::OpenSettings(section));
            h.run_steps(3);
            h.get_by_label("Back to Settings");
            fits(&h, section.label());
        }
        reset(&mut h, size, Route::Recent);
        app_mut(&mut h).apply(Action::OpenPalette);
        h.event(egui::Event::Text("blue".into()));
        h.run_steps(6);
        fits(&h, "Search");
        app_mut(&mut h).ui.palette = None;
        app_mut(&mut h).login = Some(session::LoginForm::default());
        for step in [shell::kit::OnboardingStep::Kinds, shell::kit::OnboardingStep::Form(0)] {
            app_mut(&mut h).onboarding = Some(onboarding::Onboard { step, ..Default::default() });
            h.run_steps(3);
            fits(&h, "sign-in");
        }
    }
}

#[test]
fn dialogs_keep_inside_a_phone() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    for overlay in [
        Overlay::new_playlist(Vec::new()),
        Overlay::Delete { id: "pl-0".into(), name: "Late night, low volume".into() },
        Overlay::SignOut { host: "music.example.com".into(), from_settings: false },
    ] {
        app_mut(&mut h).ui.overlay = Some(overlay);
        h.run_steps(4);
        let cancel = h.get_by_role_and_label(Role::Button, "Cancel").rect();
        assert!(cancel.height() >= TOUCH - 0.5, "{cancel:?}");
        fits(&h, "a dialog");
    }
}

#[test]
fn the_tabs_lead_to_their_pages_and_library_stays_lit_below_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    for (tab, route) in [("Favorites", Route::Favorites), ("Playlists", Route::Playlists), ("Library", Route::Library), ("Home", Route::Recent)] {
        h.get_by_role_and_label(Role::Tab, tab).click();
        h.run_steps(3);
        assert_eq!(state(&h).ui.nav.current(), &route);
        assert!(h.query_by_role_and_label(Role::Button, "Back").is_none(), "{tab} is a first page");
    }
    h.get_by_role_and_label(Role::Tab, "Library").click();
    h.run_steps(3);
    h.get_by_label_contains("Albums").click();
    h.run_steps(3);
    assert_eq!(state(&h).ui.nav.current(), &Route::Albums);
    app_mut(&mut h).apply(Action::Go(Route::Album(album_id(0))));
    h.run_steps(3);
    assert_eq!(state(&h).ui.nav.tab(), Route::Library);
    h.get_by_role_and_label(Role::Button, "Back").click();
    h.run_steps(3);
    assert_eq!(state(&h).ui.nav.current(), &Route::Albums);
}

#[test]
fn a_tap_on_a_song_plays_it_and_its_more_button_opens_its_menu() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |app| app.ui.nav.go(Route::Album(album_id(1))));
    wheel(&mut h, pos2(180.0, 400.0), -300.0, 2);
    let more = h.query_all_by_label_contains("More for So What").next().expect("the song's More").rect();
    assert!(more.width() >= TOUCH - 0.5 && more.height() >= TOUCH - 0.5, "{more:?}");
    assert!(more.bottom() < PHONE.y - 120.0, "over the strip: {more:?}");
    tap(&mut h, more.center());
    h.get_by_label("Play next");
    egui::Popup::close_all(&h.ctx);
    h.run_steps(2);
    // With no server behind the fixture a song that starts is skipped at
    // once, so it's looked for among the ones played, too.
    let played = |h: &App| {
        let queue = &state(h).player.queue;
        queue.current.iter().chain(&queue.history).any(|i| i.track.title == "So What")
    };
    assert!(!played(&h));
    let row = pos2(120.0, more.center().y);
    tap(&mut h, row);
    assert!(played(&h));
}

#[test]
fn a_drag_along_a_list_scrolls_it_and_plays_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for (open, label) in [(false, "More for Fingerlings Part 5"), (true, "More for Alice in Wonderland")] {
        let mut h = window(dir.path(), PHONE, FRAME, |app| app.ui.nav.go(Route::Songs));
        if open {
            app_mut(&mut h).apply(Action::Phone(PhoneAction::Show(PlayerTab::Queue)));
        }
        settle_playing(&mut h);
        let top = |h: &App| h.query_all_by_label_contains(label).next().map(|n| n.rect().center());
        let from = pos2(120.0, top(&h).expect("the row").y);
        let before = state(&h).player.queue.current.as_ref().unwrap().track.id.clone();
        let order: Vec<_> = state(&h).player.queue.upcoming.iter().map(|i| i.uid).collect();
        press_and_drag(&mut h, from, from - vec2(0.0, 120.0));
        let after = top(&h).map_or(0.0, |p| p.y);
        assert!(after < from.y - 60.0, "the list followed the finger: {from:?} {after}");
        lift(&mut h, from - vec2(0.0, 120.0));
        assert_eq!(state(&h).player.queue.current.as_ref().unwrap().track.id, before);
        assert!(state(&h).player.queue.upcoming.iter().map(|i| i.uid).eq(order), "nothing was reordered");
        *h.state_mut() = None;
    }
}

/// [`settle`] while a song plays, whose clock keeps asking for frames.
fn settle_playing(h: &mut App) {
    h.run_steps(40);
}

#[test]
fn the_strip_opens_the_player_and_the_chevron_back_and_escape_close_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    let open = |h: &App| state(h).ui.phone.frame.player();
    for how in ["chevron", "back", "escape"] {
        h.get_by_label("Open the Player").click();
        h.run_steps(6);
        assert!(open(&h));
        assert_eq!(state(&h).prefs_now().mode, WindowMode::Full, "the window keeps its mode");
        match how {
            "chevron" => h.get_by_label("Close the Player").click(),
            "back" => app_mut(&mut h).apply(Action::Back),
            _ => h.key_press(egui::Key::Escape),
        }
        h.run_steps(6);
        assert!(!open(&h), "{how}");
        assert_eq!(state(&h).ui.nav.current(), &Route::Recent);
    }
}

#[test]
fn the_strip_goes_away_with_the_song_and_takes_the_player_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    app_mut(&mut h).apply(Action::Phone(PhoneAction::OpenPlayer));
    h.run_steps(6);
    app_mut(&mut h).player.queue = crate::queue::Queue::default();
    h.run_steps(6);
    assert!(!state(&h).ui.phone.frame.player());
    assert!(h.query_by_label("Open the Player").is_none());
    app_mut(&mut h).apply(Action::Phone(PhoneAction::OpenPlayer));
    h.run_steps(3);
    assert!(!state(&h).ui.phone.frame.player(), "nothing to show");
    h.get_by_role_and_label(Role::Tab, "Home");
}

#[test]
fn a_pull_down_on_the_cover_closes_the_player_and_a_short_one_springs_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(dir.path(), PHONE, FRAME, paused);
    app_mut(&mut h).apply(Action::Phone(PhoneAction::OpenPlayer));
    settle(&mut h);
    let from = pos2(180.0, 200.0);
    for (pull, open) in [(PULL_CLOSE - 30.0, true), (PULL_CLOSE + 40.0, false)] {
        press_and_drag(&mut h, from, from + vec2(0.0, pull));
        lift(&mut h, from + vec2(0.0, pull));
        settle(&mut h);
        assert_eq!(state(&h).ui.phone.frame.player(), open, "pulled {pull}");
    }
}

#[test]
fn whatever_would_change_the_window_opens_the_player_inside_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    for (what, action, tab) in [
        ("the Player", Action::Window(WindowAction::SetMode(WindowMode::Player)), None),
        ("Mini", Action::Window(WindowAction::SetMode(WindowMode::Mini)), None),
        ("the Player's shortcut", Action::Window(WindowAction::TogglePlayer), None),
        ("Mini's shortcut", Action::Window(WindowAction::ToggleMini), None),
        ("the lyrics drawer", Action::Window(WindowAction::SetLyricsDrawer(true)), Some(PlayerTab::Lyrics)),
        ("lyrics", Action::Lyrics, Some(PlayerTab::Lyrics)),
        ("the queue column", Action::Window(WindowAction::ToggleQueue), Some(PlayerTab::Queue)),
        ("info", Action::Info, Some(PlayerTab::Queue)),
    ] {
        reset(&mut h, PHONE, Route::Recent);
        app_mut(&mut h).apply(action);
        h.run_steps(4);
        let app = state(&h);
        assert!(app.ui.phone.frame.player(), "{what}");
        assert!(tab.is_none_or(|t| t == app.ui.phone.tab), "{what} shows {:?}", app.ui.phone.tab);
        assert_eq!(app.prefs_now().mode, WindowMode::Full, "{what}");
        let commands = &h.output().viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(!commands.iter().any(|c| matches!(c, egui::ViewportCommand::InnerSize(_))), "{what} resized the window: {commands:?}");
    }
}

#[test]
fn a_saved_player_or_mini_filling_a_phone_opens_the_compact_player() {
    for mode in [WindowMode::Player, WindowMode::Mini] {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone(dir.path(), |app| app.edit_windows(|w| w.mode = mode));
        // Floating on a desktop, it's that mode's own window.
        assert_eq!(state(&h).prefs_now().mode, mode);
        h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(true);
        h.run_steps(3);
        assert_eq!(state(&h).prefs_now().mode, WindowMode::Full, "{mode:?}");
        h.get_by_label("Close the Player").click();
        h.run_steps(6);
        h.get_by_role_and_label(Role::Tab, "Library");
    }
}

#[test]
fn a_swipe_from_the_left_edge_goes_back_but_not_from_a_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |app| {
        app.ui.nav.go(Route::Library);
        app.ui.nav.go(Route::Songs);
    });
    for expected in [Route::Library, Route::Library] {
        press_and_drag(&mut h, pos2(4.0, 300.0), pos2(150.0, 306.0));
        lift(&mut h, pos2(150.0, 306.0));
        assert_eq!(state(&h).ui.nav.current(), &expected);
    }
}

#[test]
fn a_pull_down_from_any_pages_top_looks_for_a_server_thats_away() {
    let dir = tempfile::tempdir().unwrap();
    for route in pages() {
        let mut h = phone(dir.path(), |app| {
            app.session.online = false;
            app.session.unreachable = true;
            app.ui.nav.go(route.clone());
        });
        // Beside the letters down the right, which jump.
        let from = pos2(120.0, 200.0);
        let pull = |h: &mut App, by: f32| {
            press_and_drag(h, from, from + vec2(4.0, by));
            lift(h, from + vec2(4.0, by));
        };
        pull(&mut h, 60.0);
        assert!(state(&h).ui.toasts.texts().is_empty(), "{route:?}: too short");
        settle(&mut h);
        pull(&mut h, 200.0);
        assert_eq!(state(&h).ui.toasts.texts(), ["Reconnecting…"], "{route:?}");
        assert_eq!(state(&h).ui.nav.current(), &route, "the pull opened nothing");
        h.state_mut().take();
    }
}

#[test]
fn a_pull_down_a_scrolled_list_or_working_offline_by_choice_refreshes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |app| {
        app.session.online = false;
        app.session.unreachable = true;
        app.ui.nav.go(Route::Songs);
    });
    let (low, high) = (pos2(120.0, 500.0), pos2(120.0, 200.0));
    press_and_drag(&mut h, low, high);
    lift(&mut h, high);
    settle(&mut h);
    press_and_drag(&mut h, high, high + vec2(0.0, 200.0));
    lift(&mut h, high + vec2(0.0, 200.0));
    assert!(state(&h).ui.toasts.texts().is_empty(), "the list's own drag");
    let app = h.state_mut().as_mut().unwrap();
    assert!(app.can_refresh());
    app.session.work_offline = true;
    assert!(!app.can_refresh());
}

#[test]
fn a_swipe_back_slides_the_page_off_the_one_it_goes_back_to() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |app| {
        app.ui.nav.go(Route::Library);
        app.ui.nav.go(Route::Songs);
    });
    let library = |h: &App| h.query_all_by_label("Artists").count();
    assert_eq!(library(&h), 0, "the Library isn't drawn under a page at rest");
    let songs = h.get_by_label("Shuffle").rect().left();
    press_and_drag(&mut h, pos2(4.0, 300.0), pos2(124.0, 320.0));
    assert!(library(&h) > 0, "the Library shows under the page");
    assert_eq!(h.get_by_label("Shuffle").rect().left(), songs + 120.0, "the page follows the finger");
    // Back at the edge and let go: it slides home, and the Library goes.
    press_and_drag(&mut h, pos2(124.0, 320.0), pos2(10.0, 320.0));
    lift(&mut h, pos2(10.0, 320.0));
    settle(&mut h);
    assert_eq!(state(&h).ui.nav.current(), &Route::Songs);
    assert_eq!(library(&h), 0);
    assert_eq!(h.get_by_label("Shuffle").rect().left(), songs);
}

#[test]
fn a_still_phone_asks_for_no_frames_with_the_player_open_or_closed() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(dir.path(), PHONE, FRAME, paused);
    for size in [PHONE, SIDEWAYS] {
        reset(&mut h, size, Route::Recent);
        paused(app_mut(&mut h));
        settle(&mut h);
        for tab in [PlayerTab::Playing, PlayerTab::Queue, PlayerTab::Lyrics] {
            fixture_lyrics(app_mut(&mut h), true);
            app_mut(&mut h).apply(Action::Phone(PhoneAction::Show(tab)));
            settle(&mut h);
        }
        app_mut(&mut h).apply(Action::Phone(PhoneAction::ClosePlayer));
        settle(&mut h);
        app_mut(&mut h).apply(Action::Phone(PhoneAction::Settings));
        settle(&mut h);
    }
}

#[test]
fn a_window_made_wider_is_the_desktops_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    app_mut(&mut h).apply(Action::Phone(PhoneAction::OpenPlayer));
    h.run_steps(6);
    h.set_size(FULL);
    h.run_steps(4);
    assert!(!state(&h).ui.phone.frame.compact && h.query_by_label("Close the Player").is_none());
    assert!(h.query_by_role_and_label(Role::Tab, "Library").is_none());
    h.get_by_label(&crate::keys::shown("Collapse sidebar (⌥⌘S)"));
}

#[test]
fn a_folder_of_music_has_no_tab_it_cannot_fill_and_settings_reaches_the_sources() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), use_folder);
    let caps = state(&h).session.caps();
    assert_eq!(h.query_by_role_and_label(Role::Tab, "Playlists").is_some(), caps.playlists);
    assert_eq!(h.query_by_role_and_label(Role::Tab, "Favorites").is_some(), super::sidebar::place_shown(&Route::Favorites, caps));
    h.get_by_role_and_label(Role::Button, "Settings").click();
    h.run_steps(3);
    h.get_by_label("Sources").click();
    h.run_steps(3);
    assert_eq!(state(&h).ui.settings_section, settings_page::Section::Sources);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_by_label("Close Settings").click();
    h.run_steps(3);
    let visible = Rect::from_min_size(Pos2::ZERO, PHONE);
    assert!(visible.contains_rect(h.get_by_role_and_label(Role::Tab, "Home").rect()));
}

/// The Player's queue, open at a phone's `size` and settled, paused.
fn queue_open(dir: &Path, size: Vec2) -> App {
    let mut h = window(dir, size, FRAME, paused);
    app_mut(&mut h).apply(Action::Phone(PhoneAction::Show(PlayerTab::Queue)));
    settle(&mut h);
    h
}

fn titles(h: &App) -> Vec<String> {
    state(h).player.queue.upcoming.iter().map(|i| i.track.title.clone()).collect()
}

fn uids(h: &App) -> Vec<u64> {
    state(h).player.queue.upcoming.iter().map(|i| i.uid).collect()
}

fn grip(h: &App, title: &str) -> Rect {
    h.get_by_role_and_label(Role::Button, &format!("Drag to move {title}")).rect()
}

/// How far the queue's list is scrolled, by where a heading of it is.
fn heading_y(h: &App) -> Option<f32> {
    h.query_by_label_contains("You added, ").map(|n| n.rect().top())
}

#[test]
fn a_handle_carries_its_row_and_letting_go_moves_it() {
    let dir = tempfile::tempdir().unwrap();
    for size in [PHONE, SIDEWAYS] {
        let mut h = queue_open(dir.path(), size);
        let before = titles(&h);
        let (from, step) = (grip(&h, &before[0]), shell::kit::TOUCH_ROW_H);
        assert!(from.width() >= TOUCH && from.height() >= TOUCH, "{from:?}");
        let playing = state(&h).player.queue.current.as_ref().unwrap().uid;
        // Picked up by the press, before it goes anywhere.
        touch(&mut h, from.center(), egui::TouchPhase::Start);
        h.run_steps(1);
        assert!(state(&h).ui.queue_ui.lift.is_some());
        let to = from.center() + vec2(-60.0, step);
        touch(&mut h, to, egui::TouchPhase::Move);
        h.run_steps(2);
        // It's under the finger, the next has closed up over it, and the
        // queue itself waits.
        assert!((grip(&h, &before[0]).center().y - to.y).abs() < 1.0);
        assert!((grip(&h, &before[1]).center().y - from.center().y).abs() < 1.0);
        assert_eq!(titles(&h), before);
        lift(&mut h, to);
        assert_eq!(titles(&h)[..2], [before[1].clone(), before[0].clone()], "{size}");
        assert_eq!(titles(&h)[2..], before[2..]);
        assert_eq!(state(&h).player.queue.current.as_ref().unwrap().uid, playing, "nothing played");
        settle(&mut h);
        *h.state_mut() = None;
    }
}

#[test]
fn a_row_carried_into_another_group_splits_it_as_the_desktops_drag_does() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = queue_open(dir.path(), PHONE);
    let before = uids(&h);
    let name = titles(&h);
    let (from, to) = (grip(&h, &name[0]).center(), grip(&h, &name[3]).center());
    press_and_drag(&mut h, from, to);
    lift(&mut h, to);
    assert_eq!(uids(&h)[..4], [before[1], before[2], before[3], before[0]]);
    // It's still what the user added, in a group of its own.
    let queue = &state(&h).player.queue;
    assert_eq!(queue.upcoming[3].source, crate::queue::Source::Added);
    assert!(queue.added_is_split());
}

#[test]
fn a_tap_on_a_handle_moves_and_plays_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = queue_open(dir.path(), PHONE);
    let (before, name) = (uids(&h), titles(&h));
    let at = grip(&h, &name[1]).center();
    tap(&mut h, at);
    settle(&mut h);
    assert_eq!(uids(&h), before);
    assert!(state(&h).ui.queue_ui.lift.is_none());
    // Held long enough for a long press, too.
    touch(&mut h, at, egui::TouchPhase::Start);
    h.run_steps(90);
    assert!(h.query_by_label("Move to top").is_none());
    lift(&mut h, at);
    assert_eq!(uids(&h), before);
}

#[test]
fn a_cancelled_or_lost_touch_puts_the_row_back_and_lets_go() {
    let dir = tempfile::tempdir().unwrap();
    for how in ["cancelled", "pointer gone", "focus lost", "Player closed"] {
        let mut h = queue_open(dir.path(), PHONE);
        let (before, name) = (uids(&h), titles(&h));
        let (from, to) = (grip(&h, &name[0]).center(), grip(&h, &name[3]).center());
        press_and_drag(&mut h, from, to);
        assert!(state(&h).ui.queue_ui.lift.is_some());
        match how {
            // As egui-winit passes on a touch the compositor takes over: no release.
            "cancelled" => {
                let touch =
                    egui::Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase: egui::TouchPhase::Cancel, pos: to, force: None };
                h.event(touch);
                h.event(egui::Event::PointerGone);
            }
            "pointer gone" => h.event(egui::Event::PointerGone),
            "focus lost" => h.event(egui::Event::WindowFocused(false)),
            _ => app_mut(&mut h).apply(Action::Phone(PhoneAction::ClosePlayer)),
        }
        h.run_steps(1);
        if how != "Player closed" {
            assert!(state(&h).ui.queue_ui.lift.is_none(), "{how}");
        }
        settle(&mut h);
        app_mut(&mut h).apply(Action::Phone(PhoneAction::Show(PlayerTab::Queue)));
        settle(&mut h);
        // A late release does nothing, and the next carry works.
        lift(&mut h, to);
        assert_eq!(uids(&h), before, "{how}");
        assert!(state(&h).ui.queue_ui.lift.is_none(), "{how}");
        press_and_drag(&mut h, from, from + vec2(0.0, shell::kit::TOUCH_ROW_H));
        lift(&mut h, from + vec2(0.0, shell::kit::TOUCH_ROW_H));
        assert_eq!(uids(&h)[..2], [before[1], before[0]], "{how}");
        *h.state_mut() = None;
    }
}

#[test]
fn the_queue_moving_on_under_a_carried_row_moves_the_right_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = queue_open(dir.path(), PHONE);
    let (before, name) = (uids(&h), titles(&h));
    // The one over it starts playing while it's held still over its own place.
    let from = grip(&h, &name[1]).center();
    press_and_drag(&mut h, from, from + vec2(0.0, 6.0));
    app_mut(&mut h).player.queue.advance();
    h.run_steps(2);
    let (a, b) = (grip(&h, &name[2]).center(), grip(&h, &name[3]).center());
    touch(&mut h, (a + b.to_vec2()) / 2.0 + vec2(0.0, 10.0), egui::TouchPhase::Move);
    h.run_steps(2);
    lift(&mut h, (a + b.to_vec2()) / 2.0 + vec2(0.0, 10.0));
    let after = uids(&h);
    assert_eq!(after.len(), before.len() - 1);
    assert_eq!(after.iter().position(|u| *u == before[1]), Some(1), "{after:?} {before:?}");

    // The carried one itself starts playing: there's nothing left to move.
    let (before, name) = (uids(&h), titles(&h));
    let from = grip(&h, &name[0]).center();
    press_and_drag(&mut h, from, from + vec2(0.0, 100.0));
    app_mut(&mut h).player.queue.advance();
    h.run_steps(1);
    assert!(state(&h).ui.queue_ui.lift.is_none());
    touch(&mut h, from + vec2(0.0, 200.0), egui::TouchPhase::Move);
    h.run_steps(1);
    lift(&mut h, from + vec2(0.0, 200.0));
    assert_eq!(uids(&h), before[1..]);

    // Nor when the queue empties under it.
    let name = titles(&h);
    let from = grip(&h, &name[0]).center();
    press_and_drag(&mut h, from, from + vec2(0.0, 60.0));
    app_mut(&mut h).player.queue.upcoming.clear();
    h.run_steps(2);
    lift(&mut h, from);
    settle(&mut h);
    assert!(uids(&h).is_empty() && state(&h).ui.queue_ui.lift.is_none());
}

#[test]
fn a_row_held_at_the_lists_edge_scrolls_it_until_the_end_and_then_rests() {
    let dir = tempfile::tempdir().unwrap();
    for size in [PHONE, SIDEWAYS] {
        let mut h = queue_open(dir.path(), size);
        // The last group unfolds, so there's a list to go through.
        app_mut(&mut h).ui.queue_ui.open.insert("playlist:pl-0".into(), true);
        for group in state(&h).player.queue.groups().map(|g| g.source.key()).collect::<Vec<_>>() {
            app_mut(&mut h).ui.queue_ui.open.insert(group, true);
        }
        settle(&mut h);
        let (before, name) = (uids(&h), titles(&h));
        let from = grip(&h, &name[0]).center();
        let foot = h.get_by_label_contains("Then: ").rect().top() - 20.0;
        let start = heading_y(&h).unwrap();
        press_and_drag(&mut h, from, pos2(from.x, foot));
        // With the finger still, the list keeps coming.
        h.run_steps(6);
        assert!(h.ctx.has_requested_repaint());
        assert!(heading_y(&h).is_none_or(|y| y < start - 10.0));
        h.run_steps(400);
        // At the end of the list: nothing more to ask for.
        assert!(!h.ctx.has_requested_repaint(), "{size}");
        // Back over the middle, it rests too, wherever it is.
        let middle = (from.y + foot) / 2.0;
        touch(&mut h, pos2(from.x, foot), egui::TouchPhase::Move);
        h.run_steps(2);
        lift(&mut h, pos2(from.x, foot));
        settle(&mut h);
        assert_eq!(uids(&h).last(), Some(&before[0]), "{size}: carried past everything");
        // And back up: released half way, it stops at once.
        let last = titles(&h).last().unwrap().clone();
        let from = grip(&h, &last).center();
        touch(&mut h, from, egui::TouchPhase::Start);
        h.run_steps(2);
        touch(&mut h, pos2(from.x, middle), egui::TouchPhase::Move);
        h.run_steps(3);
        assert!(!h.ctx.has_requested_repaint(), "clear of the edges");
        lift(&mut h, pos2(from.x, middle));
        settle(&mut h);
        *h.state_mut() = None;
    }
}

#[test]
fn picking_up_the_last_row_in_view_does_not_scroll() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = queue_open(dir.path(), PHONE);
    let name = titles(&h);
    let foot = h.get_by_label_contains("Then: ").rect().top();
    let grips = name.iter().filter_map(|n| h.query_by_label(&format!("Drag to move {n}")).map(|g| g.rect()));
    let low = grips.filter(|r| r.center().y < foot - 24.0).last().unwrap();
    let start = heading_y(&h);
    touch(&mut h, low.center(), egui::TouchPhase::Start);
    h.run_steps(60);
    assert_eq!(heading_y(&h), start);
    assert!(!h.ctx.has_requested_repaint());
    lift(&mut h, low.center());
    assert_eq!(titles(&h), name);
}

#[test]
fn a_handles_drag_is_neither_the_back_swipe_nor_the_pull_down() {
    let dir = tempfile::tempdir().unwrap();
    for size in [PHONE, SIDEWAYS] {
        let mut h = queue_open(dir.path(), size);
        h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().maximized = Some(true);
        h.run_steps(3);
        let name = titles(&h);
        let route = state(&h).ui.nav.current().clone();
        for by in [vec2(0.0, PULL_CLOSE + 80.0), vec2(-200.0, 4.0), vec2(0.0, -300.0)] {
            let from = grip(&h, &name[0]).center();
            press_and_drag(&mut h, from, from + by);
            lift(&mut h, from + by);
            settle(&mut h);
            assert!(state(&h).ui.phone.frame.player(), "{by} at {size}");
            assert_eq!(state(&h).ui.nav.current(), &route);
            fill_queue(app_mut(&mut h));
            paused(app_mut(&mut h));
            h.ctx.data_mut(|d| d.remove_by_type::<egui::scroll_area::State>());
            settle(&mut h);
        }
        *h.state_mut() = None;
    }
}

#[test]
fn a_rows_menu_moves_it_a_step_for_whoever_cannot_drag() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = queue_open(dir.path(), PHONE);
    let (before, name) = (uids(&h), titles(&h));
    let open = |h: &mut App, title: &str| {
        h.get_by_label(&format!("More for {title}")).click();
        h.run_steps(4);
    };
    open(&mut h, &name[0]);
    assert!(h.query_by_label("Move up").is_none(), "the first has nowhere up to go");
    h.get_by_label("Move down").click();
    h.run_steps(4);
    assert_eq!(uids(&h)[..2], [before[1], before[0]]);
    open(&mut h, &name[0]);
    h.get_by_label("Move up").click();
    h.run_steps(4);
    assert_eq!(uids(&h), before);
}

/// Every control drawn is a thumb's target: 44 points either way, but for
/// the width of one among several sharing a row (a segment, a short word).
fn thumb_sized(h: &App, what: &str) {
    const CONTROLS: [Role; 11] = [
        Role::Button,
        Role::Switch,
        Role::CheckBox,
        Role::RadioButton,
        Role::Slider,
        Role::SpinButton,
        Role::TextInput,
        Role::PasswordInput,
        Role::Link,
        Role::MenuItem,
        Role::ListBoxOption,
    ];
    let mut seen = 0;
    for node in h.query_all(egui_kittest::kittest::by()) {
        let role = node.accesskit_node().role();
        if !CONTROLS.contains(&role) {
            continue;
        }
        let Some(at) = node.accesskit_node().bounding_box() else { continue };
        let (w, tall) = ((at.x1 - at.x0) as f32, (at.y1 - at.y0) as f32);
        let label = node.accesskit_node().label().unwrap_or_default();
        seen += 1;
        assert!(tall >= TOUCH - 0.01 && w >= TOUCH - 0.01, "{what}: {role:?} “{label}” is {w} by {tall}");
    }
    assert!(seen > 0, "{what}: nothing to press");
}

/// As [`thumb_sized`], and nothing runs off the side or says "computer".
fn made_for_a_phone(h: &App, what: &str) {
    thumb_sized(h, what);
    fits(h, what);
    assert!(h.query_by_label_contains("this computer").is_none(), "{what}: a phone is a device");
}

#[test]
fn every_setting_is_a_thumbs_target() {
    for size in [PHONE, SIDEWAYS] {
        for source in ["a server", "a folder", "two sources"] {
            let dir = tempfile::tempdir().unwrap();
            let mut h = window(dir.path(), size, 0.25, |app| match source {
                "a folder" => use_folder(app),
                "two sources" => two_sources(app),
                _ => {}
            });
            every_setting_on(app_mut(&mut h));
            app_mut(&mut h).apply(Action::Phone(PhoneAction::Settings));
            h.run_steps(3);
            made_for_a_phone(&h, &format!("Settings for {source} at {size}"));
            for section in state(&h).sections() {
                app_mut(&mut h).apply(Action::OpenSettings(section));
                h.run_steps(3);
                made_for_a_phone(&h, &format!("{} for {source} at {size}", section.label()));
            }
            *h.state_mut() = None;
        }
    }
}

#[test]
fn the_menus_settings_open_are_thumb_sized_and_stay_in_the_window() {
    let dir = tempfile::tempdir().unwrap();
    for size in [PHONE, SIDEWAYS] {
        let mut h = window(dir.path(), size, 0.25, two_sources);
        every_setting_on(app_mut(&mut h));
        let inside = |h: &App, label: &str| {
            let at = h.get_by_label(label).rect();
            assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(at), "{label} at {at:?} in {size}");
        };
        app_mut(&mut h).apply(Action::OpenSettings(settings_page::Section::Offline));
        h.run_steps(3);
        h.get_by_role_and_label(Role::Button, "No limit").scroll_to_me();
        h.run_steps(4);
        h.get_by_role_and_label(Role::Button, "No limit").click();
        h.run_steps(4);
        made_for_a_phone(&h, &format!("the storage limit's menu at {size}"));
        inside(&h, "10 GB");
        egui::Popup::close_all(&h.ctx);

        app_mut(&mut h).apply(Action::Phone(PhoneAction::Settings));
        h.run_steps(3);
        h.get_by_label_contains("All sources").click();
        h.run_steps(4);
        made_for_a_phone(&h, &format!("the sources' menu at {size}"));
        inside(&h, "Include Music folder");
        // Its box takes it out without picking it alone.
        h.get_by_label("Include Music folder").click();
        h.run_steps(4);
        assert!(state(&h).session.scope.chip_selected(local_account()));
        *h.state_mut() = None;
    }
}

#[test]
fn the_source_chips_are_thumb_sized() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), two_sources);
    for route in [Route::Albums, Route::Songs, Route::Playlists] {
        reset(&mut h, PHONE, route);
        let mut seen = 0;
        for name in ["All sources", "Home server", "Music folder"] {
            let rect = h.get_by_role_and_label(Role::Button, name).rect();
            assert!(rect.height() >= TOUCH && rect.width() >= TOUCH, "{name} {rect:?}");
            seen += 1;
        }
        assert_eq!(seen, 3);
    }
}

#[test]
fn signing_in_and_adding_a_folder_are_thumb_sized() {
    use shell::kit::OnboardingStep;
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    for size in [PHONE, SIDEWAYS] {
        for busy in [false, true] {
            for (step, adding) in [
                (OnboardingStep::Kinds, false),
                (OnboardingStep::Kinds, true),
                (OnboardingStep::Form(0), true),
                (OnboardingStep::Form(onboarding::FOLDER), true),
            ] {
                reset(&mut h, size, Route::Recent);
                let app = app_mut(&mut h);
                app.login = Some(session::LoginForm { busy, closable: true, ..Default::default() });
                let folders = sources::FolderForm { folders: vec!["/home/demo/Music".into()], busy, ..Default::default() };
                app.onboarding = Some(onboarding::Onboard { step, adding, folders, ..Default::default() });
                h.run_steps(3);
                // Phones aren't computers here either.
                made_for_a_phone(&h, &format!("{step:?}, adding {adding}, busy {busy}, at {size}"));
            }
        }
    }
}

#[test]
fn a_tap_anywhere_on_a_settings_row_flips_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    app_mut(&mut h).apply(Action::OpenSettings(settings_page::Section::Playback));
    h.run_steps(3);
    let on = state(&h).prefs.get(|s| s.scrobble);
    let row = h.get_by_role_and_label(Role::Switch, "Scrobble plays").rect();
    assert!(row.width() > 300.0, "{row:?}");
    tap(&mut h, row.left_center() + vec2(12.0, 0.0));
    h.run_steps(2);
    assert_eq!(state(&h).prefs.get(|s| s.scrobble), !on);
}

#[test]
fn scrolling_a_settings_page_over_a_slider_leaves_its_value_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = phone(dir.path(), |_| {});
    every_setting_on(app_mut(&mut h));
    app_mut(&mut h).apply(Action::OpenSettings(settings_page::Section::Appearance));
    h.run_steps(3);
    let slider = |h: &App| h.get_by_role_and_label(Role::Slider, "Thickness").rect();
    h.get_by_role_and_label(Role::Slider, "Thickness").scroll_to_me();
    h.run_steps(20);
    let width = |h: &App| state(h).prefs.get(|s| s.waveform_bars.width);
    let before = width(&h);

    // A finger going down from near its far end, a little crooked, moves the page.
    let from = slider(&h).right_center() - vec2(12.0, 0.0);
    press_and_drag(&mut h, from, from + vec2(-8.0, 90.0));
    let moved = slider(&h).center().y - from.y;
    lift(&mut h, from + vec2(-8.0, 90.0));
    assert_eq!(width(&h), before);
    assert!(moved > 60.0, "the page followed the finger by {moved}");

    // So does the wheel.
    h.run_steps(20);
    let at = slider(&h);
    wheel(&mut h, at.center(), -60.0, 4);
    assert_eq!(width(&h), before);
    assert!(slider(&h).top() < at.top() - 20.0, "the wheel scrolls the page");

    // Sideways is the slider's, and so is a tap.
    h.run_steps(20);
    let at = slider(&h);
    press_and_drag(&mut h, at.center(), at.right_center() + vec2(-2.0, 10.0));
    lift(&mut h, at.right_center() + vec2(-2.0, 10.0));
    assert_eq!(width(&h), *crate::visuals::waveform::Bars::WIDTHS.end());
    let start = slider(&h).left_center() + vec2(2.0, 0.0);
    tap(&mut h, start);
    assert_eq!(width(&h), *crate::visuals::waveform::Bars::WIDTHS.start());
}
