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
    let mut h = Harness::builder().with_size(size).with_os(egui::os::OperatingSystem::Mac).with_step_dt(step).build_ui_state(
        |ui, app: &mut Option<OndApp>| {
            if let Some(app) = app {
                whole_window(ui, |ui| if app.signing_in() { app.login_ui(ui) } else { app.main_ui(ui) });
            }
        },
        None,
    );
    let mut app = populated(&h.ctx.clone(), dir);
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
        let label = node.accesskit_node().label().unwrap_or_default();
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
