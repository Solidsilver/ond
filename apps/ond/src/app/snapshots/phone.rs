//! The compact layout at a phone's size, upright and on its side, as
//! `phone-<scene>` and `phone-landscape-<scene>`: the tabs and what's under
//! them, the Player and its views, Settings, sign-in and the palette.
//! `OND_PHONE_ONLY=1` renders only these.

use super::*;
use crate::app::onboarding::Onboard;
use crate::app::phone::{PhoneAction, PlayerTab};
use crate::app::session::LoginForm;
use crate::app::settings_page::Section;
use crate::app::sources::FolderForm;
use shell::kit::OnboardingStep;

const PHONE: egui::Vec2 = vec2(360.0, 720.0);
const SIDEWAYS: egui::Vec2 = vec2(720.0, 360.0);

#[test]
#[ignore = "renders PNGs for review; run with --ignored"]
fn phone_snapshots() {
    let out = out_dir();
    for (theme, name) in [(egui::Theme::Light, "light"), (egui::Theme::Dark, "dark")] {
        let dir = tempfile::tempdir().unwrap();
        // As Phosh shows it: full screen, the window buttons ours and hidden.
        let mut h = Harness::builder()
            .with_size(PHONE)
            .with_pixels_per_point(2.0)
            .with_theme(theme)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .with_os(egui::os::OperatingSystem::Nix)
            .build_ui_state(
                |ui, app: &mut Option<OndApp>| {
                    let Some(app) = app else { return };
                    app.downloads.base = PathBuf::from("/home/demo/Music/Ond/Downloads");
                    if app.downloads.snap.free_bytes != Some(180_000_000_000) {
                        std::sync::Arc::make_mut(&mut app.downloads.snap).free_bytes = Some(180_000_000_000);
                    }
                    whole_window(ui, |ui| {
                        if app.signing_in() {
                            app.phone_frame(ui.ctx());
                            app.login_ui(ui)
                        } else {
                            app.main_ui(ui)
                        }
                    });
                    shell::csd::overlay(ui.ctx(), app.bar_h());
                },
                None,
            );
        h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().fullscreen = Some(true);
        let ctx = h.ctx.clone();
        let app = populated(&ctx, dir.path());
        theme::set_pref(&ctx, if theme == egui::Theme::Dark { ThemePref::Dark } else { ThemePref::Light });
        *h.state_mut() = Some(app);
        println!("{name} phone pictures:");
        let s = Shooter { out: out.clone(), theme: name };
        upright(&mut h, &s);
        sideways(&mut h, &s);
        // After the search pages, whose caret blinks by the frames before them.
        outputs(&mut h, &s, PHONE, "phone-player-output", &["bluetooth", "speaker", "headphones", "long"]);
        outputs(&mut h, &s, vec2(360.0, 480.0), "phone-player-short-output", &["bluetooth"]);
        outputs(&mut h, &s, SIDEWAYS, "phone-landscape-player-output", &["bluetooth", "speaker", "long"]);
        // Last: nothing undoes a second source.
        sources(&mut h, &s);
        *h.state_mut() = None;
    }
}

fn nothing_loaded(h: &mut Harness<'_, Option<OndApp>>) {
    app_mut(h).player.queue = crate::queue::Queue::default();
}

fn routes() -> [(&'static str, Route); 11] {
    [
        ("home", Route::Recent),
        ("library", Route::Library),
        ("favorites", Route::Favorites),
        ("playlists", Route::Playlists),
        ("albums", Route::Albums),
        ("artists", Route::Artists),
        ("songs", Route::Songs),
        ("offline", Route::Offline),
        ("album", Route::Album(album_id(0))),
        ("artist", Route::Artist { name: "Bill Evans".into(), id: None }),
        ("playlist", Route::Playlist { id: "pl-0".into(), name: "Late night, low volume".into() }),
    ]
}

/// Opens the Player on `tab` and lets it finish sliding up.
fn open(h: &mut Harness<'_, Option<OndApp>>, tab: PlayerTab) {
    fixture_lyrics(app_mut(h), true);
    app_mut(h).actions.push(Action::Phone(PhoneAction::Show(tab)));
    h.run_steps(30);
}

/// Outputs the sound server may name.
const OUTPUTS: [(&str, &str, audio::DeviceKind); 4] = [
    ("bluetooth", "Technics EAH-AZ100", audio::DeviceKind::Bluetooth),
    ("speaker", "Speaker", audio::DeviceKind::BuiltInSpeakers),
    ("headphones", "Headphones", audio::DeviceKind::BuiltInHeadphones),
    ("long", "Living Room Soundbar and Rear Speakers (second pair, by the window)", audio::DeviceKind::Bluetooth),
];

/// The Player naming each output, then not knowing it again.
fn outputs(h: &mut Harness<'_, Option<OndApp>>, s: &Shooter, size: egui::Vec2, prefix: &str, only: &[&str]) {
    for (scene, name, kind) in OUTPUTS.into_iter().filter(|o| only.contains(&o.0)) {
        reset(h, size, Route::Recent);
        app_mut(h).handle_engine(audio::Event::PlayingOn(Some(audio::PlayingOn { name: name.into(), kind })));
        open(h, PlayerTab::Playing);
        s.shoot(h, &format!("{prefix}-{scene}"));
    }
    app_mut(h).handle_engine(audio::Event::PlayingOn(None));
}

fn upright(h: &mut Harness<'_, Option<OndApp>>, s: &Shooter) {
    for (name, route) in routes() {
        reset(h, PHONE, route);
        s.shoot(h, &format!("phone-{name}"));
    }
    reset(h, PHONE, Route::Library);
    nothing_loaded(h);
    s.shoot(h, "phone-library-idle");
    for (name, tab) in [("albums", favorites_page::FavTab::Albums), ("artists", favorites_page::FavTab::Artists)] {
        reset(h, PHONE, Route::Favorites);
        app_mut(h).ui.fav_tab = tab;
        s.shoot(h, &format!("phone-favorites-{name}"));
    }
    reset(h, PHONE, Route::Albums);
    app_mut(h).prefs.edit(|p| p.album_view = crate::settings::ViewMode::List);
    s.shoot(h, "phone-albums-list");
    reset(h, PHONE, Route::Filter { kind: crate::nav::FilterKind::Genre, value: "Jazz".into() });
    s.shoot(h, "phone-genre");

    reset(h, PHONE, Route::Album(album_id(0)));
    let screen = egui::Rect::from_min_size(Pos2::ZERO, PHONE);
    h.run_steps(2);
    wheel(h, pos2(180.0, 400.0), -260.0, 2);
    s.shoot(h, "phone-album-scrolled");
    let more = h.query_all_by_label_contains("More").map(|n| n.rect()).rfind(|r| screen.contains_rect(*r)).expect("a song's More");
    h.hover_at(more.center());
    h.drag_at(more.center());
    h.run_steps(1);
    h.drop_at(more.center());
    s.shoot(h, "phone-song-menu");

    for (name, tab) in [("player", PlayerTab::Playing), ("player-queue", PlayerTab::Queue), ("player-lyrics", PlayerTab::Lyrics)] {
        reset(h, PHONE, Route::Recent);
        open(h, tab);
        s.shoot(h, &format!("phone-{name}"));
    }
    for (name, tab) in [("history", QueueTab::History), ("info", QueueTab::Info)] {
        reset(h, PHONE, Route::Recent);
        info_fixture(app_mut(h));
        open(h, PlayerTab::Queue);
        app_mut(h).ui.queue_ui.tab = tab;
        s.shoot(h, &format!("phone-player-{name}"));
    }
    reset(h, PHONE, Route::Recent);
    app_mut(h).prefs.edit(|p| p.waveform = true);
    fixture_waveform(app_mut(h));
    open(h, PlayerTab::Playing);
    s.shoot(h, "phone-player-waveform");
    app_mut(h).prefs.edit(|p| p.waveform = false);
    // A compositor's strip of keyboard, or a very small screen.
    reset(h, vec2(360.0, 480.0), Route::Recent);
    open(h, PlayerTab::Playing);
    s.shoot(h, "phone-player-short");

    reset(h, PHONE, Route::Recent);
    app_mut(h).actions.push(Action::Phone(PhoneAction::Settings));
    s.shoot(h, "phone-settings");
    for section in app_mut(h).sections() {
        reset(h, PHONE, Route::Recent);
        app_mut(h).actions.push(Action::OpenSettings(section));
        s.shoot(h, &format!("phone-settings-{}", section.label().to_lowercase()));
    }
    // Each section whole, with every setting that shows others on.
    for section in app_mut(h).sections() {
        settings_on(h, vec2(360.0, 1900.0), section);
        s.shoot(h, &format!("phone-settings-{}-whole", section.label().to_lowercase()));
        app_mut(h).ui.output_open.clear();
    }
    settings_on(h, PHONE, Section::Offline);
    h.get_by_label("No limit").click();
    s.shoot(h, "phone-settings-limit-menu");
    settings_on(h, vec2(360.0, 1000.0), Section::Output);
    app_mut(h).ui.output_open = std::iter::once("umc".to_owned()).collect();
    h.run_steps(2);
    h.get_all_by_label("Devices").last().expect("the device's group").click();
    s.shoot(h, "phone-settings-group-menu");
    settings_off(h);

    reset(h, PHONE, Route::Recent);
    app_mut(h).actions.push(Action::OpenPalette);
    h.run_steps(2);
    s.shoot(h, "phone-search");
    h.event(egui::Event::Text("blue".into()));
    h.run_steps(6);
    s.shoot(h, "phone-search-results");

    reset(h, PHONE, Route::Recent);
    app_mut(h).ui.overlay = Some(Overlay::new_playlist(Vec::new()));
    s.shoot(h, "phone-new-playlist");

    for (name, step) in [("sign-in", OnboardingStep::Kinds), ("sign-in-form", OnboardingStep::Form(0))] {
        reset(h, PHONE, Route::Recent);
        app_mut(h).login = Some(LoginForm { server: "https://music.example.com".into(), username: "demo".into(), ..Default::default() });
        app_mut(h).onboarding = Some(Onboard { step, ..Default::default() });
        s.shoot(h, &format!("phone-{name}"));
    }
    for (name, busy) in [("folder-form", false), ("folder-form-scanning", true)] {
        reset(h, PHONE, Route::Recent);
        let folders = FolderForm { folders: vec!["/home/demo/Music".into(), "/run/media/demo/card/Lossless".into()], busy, ..Default::default() };
        let step = OnboardingStep::Form(crate::app::onboarding::FOLDER);
        app_mut(h).onboarding = Some(Onboard { adding: true, step, folders, ..Default::default() });
        s.shoot(h, &format!("phone-{name}"));
    }

    reset(h, PHONE, Route::Recent);
    carry(h, s, "phone-player-queue-carried", 2.4);
}

/// Settings at `section`, with every setting that shows others on.
fn settings_on(h: &mut Harness<'_, Option<OndApp>>, size: egui::Vec2, section: Section) {
    reset(h, size, Route::Recent);
    every_setting_on(app_mut(h));
    app_mut(h).actions.push(Action::OpenSettings(section));
    h.run_steps(3);
}

/// Back to the fixture's, for the scenes after.
fn settings_off(h: &mut Harness<'_, Option<OndApp>>) {
    let app = app_mut(h);
    app.ui.output_open.clear();
    app.actions.push(Action::Output(OutputAction::Playback(Default::default())));
    app.prefs.edit(|s| {
        s.waveform = false;
        s.device_hidden.clear();
        s.queue = Default::default();
    });
    let snap = offline::Snapshot { set_aside: None, version: app.downloads.snap.version + 1, ..(*app.downloads.snap).clone() };
    app.downloads.snap = std::sync::Arc::new(snap);
    h.run_steps(2);
}

/// The queue with its first track carried `rows` down, the finger still on
/// it; let go off the picture.
fn carry(h: &mut Harness<'_, Option<OndApp>>, s: &Shooter, name: &str, rows: f32) {
    open(h, PlayerTab::Queue);
    let first = app_mut(h).player.queue.upcoming[0].track.title.clone();
    let from = h.get_by_label(&format!("Drag to move {first}")).rect().center();
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    h.event(egui::Event::PointerMoved(from));
    h.event(button(from, true));
    h.run_steps(2);
    let to = from + vec2(0.0, rows * shell::kit::TOUCH_ROW_H);
    h.event(egui::Event::PointerMoved(to));
    h.run_steps(2);
    s.shoot(h, name);
    h.event(button(to, false));
    h.event(egui::Event::PointerGone);
    h.run_steps(2);
}

/// A server and a folder shown together.
fn sources(h: &mut Harness<'_, Option<OndApp>>, s: &Shooter) {
    reset(h, PHONE, Route::Recent);
    two_sources(app_mut(h));
    for (name, route) in
        [("home", Route::Recent), ("library", Route::Library), ("albums", Route::Albums), ("songs", Route::Songs), ("playlists", Route::Playlists)]
    {
        reset(h, PHONE, route);
        s.shoot(h, &format!("phone-sources-{name}"));
    }
    reset(h, PHONE, Route::Recent);
    app_mut(h).actions.push(Action::Phone(PhoneAction::Settings));
    s.shoot(h, "phone-sources-settings");
    h.get_by_label_contains("All sources").click();
    s.shoot(h, "phone-sources-switcher");
    egui::Popup::close_all(&h.ctx);
    reset(h, PHONE, Route::Recent);
    app_mut(h).actions.push(Action::OpenSettings(Section::Sources));
    s.shoot(h, "phone-sources-settings-sources");
    h.get_by_label_contains("Music folder, ").click();
    s.shoot(h, "phone-sources-settings-menu");
    egui::Popup::close_all(&h.ctx);
    let question = Overlay::SignOutSource { account: crate::test_tracks::account() };
    app_mut(h).ui.overlay = Some(question);
    s.shoot(h, "phone-question");
    app_mut(h).ui.overlay = None;
    reset(h, SIDEWAYS, Route::Recent);
    app_mut(h).actions.push(Action::Phone(PhoneAction::Settings));
    h.run_steps(2);
    h.get_by_label_contains("All sources").click();
    s.shoot(h, "phone-landscape-sources-switcher");
    egui::Popup::close_all(&h.ctx);
}

fn sideways(h: &mut Harness<'_, Option<OndApp>>, s: &Shooter) {
    for (name, route) in routes() {
        reset(h, SIDEWAYS, route);
        s.shoot(h, &format!("phone-landscape-{name}"));
    }
    for (name, tab) in [("player", PlayerTab::Playing), ("player-queue", PlayerTab::Queue), ("player-lyrics", PlayerTab::Lyrics)] {
        reset(h, SIDEWAYS, Route::Recent);
        open(h, tab);
        s.shoot(h, &format!("phone-landscape-{name}"));
    }
    reset(h, SIDEWAYS, Route::Recent);
    app_mut(h).actions.push(Action::Phone(PhoneAction::Settings));
    s.shoot(h, "phone-landscape-settings");
    for section in app_mut(h).sections() {
        // As tall as the compact layout gets, to show more of each.
        settings_on(h, vec2(720.0, 419.0), section);
        s.shoot(h, &format!("phone-landscape-settings-{}", section.label().to_lowercase()));
    }
    settings_off(h);
    reset(h, SIDEWAYS, Route::Recent);
    carry(h, s, "phone-landscape-player-queue-carried", 1.4);
    reset(h, SIDEWAYS, Route::Recent);
    app_mut(h).actions.push(Action::OpenPalette);
    s.shoot(h, "phone-landscape-search");
    app_mut(h).ui.palette = None;
    app_mut(h).login = Some(LoginForm::default());
    app_mut(h).onboarding = Some(Onboard { step: OnboardingStep::Form(0), ..Default::default() });
    s.shoot(h, "phone-landscape-sign-in");
}
