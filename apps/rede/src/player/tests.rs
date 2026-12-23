use super::*;
use accounts::AccountId;
use audio::StreamFormat;
use sources::{Chapter, ItemSummary, TrackFile};
use std::cell::{Cell, RefCell};

pub(crate) struct Fake {
    pub(crate) sent: RefCell<Vec<Command>>,
    state: Cell<PlayState>,
    position: Cell<f64>,
    saved: Cell<f64>,
}
impl Default for Fake {
    fn default() -> Self {
        Self { sent: RefCell::default(), state: Cell::new(PlayState::Loading), position: Cell::new(0.0), saved: Cell::new(0.0) }
    }
}
impl Transport for Fake {
    fn send(&self, cmd: Command) {
        self.sent.borrow_mut().push(cmd);
    }
    fn state(&self) -> PlayState {
        self.state.get()
    }
    fn position(&self) -> f64 {
        self.position.get()
    }
    fn silence_saved(&self) -> f64 {
        self.saved.get()
    }
}

pub fn opened(single: bool) -> Opened {
    let key = ItemKey::new(AccountId::new(), "book");
    let ranges = if single { vec![(0.0, 100.0)] } else { vec![(0.0, 60.0), (60.0, 40.0)] };
    let tracks: Vec<_> = ranges
        .iter()
        .enumerate()
        .map(|(i, &(start_offset, duration))| TrackFile {
            index: i as u32 + 1,
            start_offset,
            duration: Some(duration),
            content_id: format!("file-{}", i + 1),
            suffix: Some("m4b".into()),
            ..Default::default()
        })
        .collect();
    let item = Item {
        summary: ItemSummary { id: "book".into(), title: "Book".into(), duration: Some(100.0), ..Default::default() },
        tracks: tracks.clone(),
        chapters: vec![Chapter { start: 0.0, end: 40.0, title: "First".into() }, Chapter { start: 40.0, end: 100.0, title: "Second".into() }],
        ..Default::default()
    };
    let session = PlaySession {
        id: "session".into(),
        item: "book".into(),
        start: Position::from_secs(75.0),
        duration: Some(100.0),
        tracks: tracks
            .iter()
            .map(|t| SessionTrack {
                index: t.index,
                start_offset: t.start_offset,
                duration: t.duration,
                url: format!("https://example.com/{}?token=secret", t.content_id),
                ..Default::default()
            })
            .collect(),
    };
    Opened { key, item, session, position: 75.0 }
}

fn started(player: &Player, file: usize, gapless: bool) -> Event {
    let file = &player.book.as_ref().unwrap().files[file];
    Event::TrackStarted {
        track_id: file.id.clone(),
        token: file.token,
        format: StreamFormat { sample_rate: 48_000, channels: 2, bits_per_sample: Some(16) },
        gapless,
        restart: false,
    }
}

fn landed(player: &Player, at: f64) -> Event {
    let book = player.book.as_ref().unwrap();
    Event::Seeked { track_id: book.files[book.file].id.clone(), position_secs: at }
}

#[test]
fn resuming_plays_the_right_file_at_its_source_offset() {
    for (single, file, offset) in [(true, 0, 75.0), (false, 1, 15.0)] {
        let engine = Fake::default();
        let mut player = Player::default();
        let open = opened(single);
        let account = open.key.account.to_string();
        player.load(open, 1.5, &engine, Instant::now()).unwrap();
        let sent = engine.sent.borrow();
        assert!(matches!(sent[0], Command::SetSpeed(s) if s == 1.5));
        assert!(matches!(&sent[1], Command::PlayFrom(src, at) if src.id == format!("{account}/file-{}", file + 1) && at.as_secs_f64() == offset));
        assert!(matches!(sent[2], Command::SetNext(None)));
    }
}

#[test]
fn the_next_file_is_prefetched_and_advanced_when_the_output_reaches_it() {
    let engine = Fake::default();
    let mut player = Player::default();
    let mut open = opened(false);
    open.position = 20.0;
    player.load(open, 1.0, &engine, Instant::now()).unwrap();
    assert!(matches!(&engine.sent.borrow()[2], Command::SetNext(Some(src)) if src.id.ends_with("/file-2")));
    engine.position.set(3.0);
    let mut notes = Vec::new();
    player.event(&started(&player, 1, true), &engine, Instant::now(), &mut notes);
    assert_eq!(player.position, 63.0);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetNext(None))));
    assert!(notes.is_empty());
}

#[test]
fn seeking_within_a_file_uses_seek_and_crossing_a_file_uses_play_from() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(false), 1.0, &engine, now).unwrap();
    let mut notes = Vec::new();
    player.control(Control::Seek(80.0), 5.0, &engine, now, &mut notes);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::Seek(at)) if at.as_secs_f64() == 20.0));
    player.control(Control::Seek(10.0), 5.0, &engine, now, &mut notes);
    assert!(engine.sent.borrow().iter().any(|c| matches!(c, Command::PlayFrom(src, at) if src.id.ends_with("file-1") && at.as_secs_f64() == 10.0)));
    player.control(Control::Seek(500.0), 5.0, &engine, now, &mut notes);
    assert_eq!(player.position, 100.0);
}

#[test]
fn chapter_controls_and_skips_use_book_time() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(false), 1.0, &engine, now).unwrap();
    let mut notes = Vec::new();
    for (control, expected) in [
        (Control::Skip(-15.0), 60.0),
        (Control::Skip(30.0), 90.0),
        (Control::PreviousChapter, 40.0),
        (Control::PreviousChapter, 0.0),
        (Control::NextChapter, 40.0),
    ] {
        player.control(control, 5.0, &engine, now, &mut notes);
        assert_eq!(player.position, expected);
    }
}

#[test]
fn a_long_pause_rewinds_on_resume_and_short_pauses_do_not() {
    for (pause, rewind, expected) in [(300, 5.0, 75.0), (301, 5.0, 70.0), (600, 0.0, 75.0)] {
        let engine = Fake::default();
        let mut player = Player::default();
        let now = Instant::now();
        player.load(opened(true), 1.0, &engine, now).unwrap();
        let mut notes = Vec::new();
        player.control(Control::Toggle, rewind, &engine, now, &mut notes);
        player.control(Control::Toggle, rewind, &engine, now + Duration::from_secs(pause), &mut notes);
        assert_eq!(player.position, expected);
        assert!(!player.paused);
        assert!(matches!(engine.sent.borrow().last(), Some(Command::Resume)));
    }
}

#[test]
fn a_pause_the_phone_slept_through_still_rewinds() {
    use std::cell::Cell;
    thread_local!(static SLEPT: Cell<u64> = const { Cell::new(0) });
    // A minute awake on either side of the night; earlier sleep isn't this pause's.
    for (slept, expected) in [(8 * 3600, 70.0), (0, 75.0)] {
        let engine = Fake::default();
        SLEPT.set(7_000);
        let mut player = Player { asleep: || Duration::from_secs(SLEPT.get()), ..Player::default() };
        let now = Instant::now();
        player.load(opened(true), 1.0, &engine, now).unwrap();
        let mut notes = Vec::new();
        player.control(Control::Toggle, 5.0, &engine, now, &mut notes);
        SLEPT.set(7_000 + slept);
        player.control(Control::Toggle, 5.0, &engine, now + Duration::from_secs(60), &mut notes);
        assert_eq!(player.position, expected, "slept {slept} s");
    }
}

#[test]
fn a_seek_during_a_long_pause_resumes_at_the_chosen_chapter() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(true), 1.0, &engine, now).unwrap();
    let mut notes = Vec::new();
    player.control(Control::Toggle, 5.0, &engine, now, &mut notes);
    let later = now + Duration::from_secs(600);
    player.control(Control::Seek(40.0), 5.0, &engine, later, &mut notes);
    player.control(Control::Toggle, 5.0, &engine, later, &mut notes);
    assert_eq!(player.position, 40.0);
    assert!(!player.paused);
}

#[test]
fn following_another_device_keeps_the_long_pause_rewind() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(true), 1.0, &engine, now).unwrap();
    let mut notes = Vec::new();
    player.control(Control::Toggle, 5.0, &engine, now, &mut notes);
    player.follow_position(40.0, &engine);
    player.control(Control::Toggle, 5.0, &engine, now + Duration::from_secs(600), &mut notes);
    assert_eq!(player.position, 35.0);
}

#[test]
fn reports_count_wall_time_and_exclude_pause_and_buffering() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(true), 3.0, &engine, now).unwrap();
    let mut notes = Vec::new();
    engine.state.set(PlayState::Playing);
    player.tick(&engine, now, false, &mut notes);
    player.tick(&engine, now + Duration::from_secs(15), true, &mut notes);
    assert!(matches!(&notes[0], Note::Report { update, close: false } if update.listened == Duration::from_secs(15)));
    player.control(Control::Toggle, 0.0, &engine, now + Duration::from_secs(16), &mut notes);
    assert!(matches!(notes.last(), Some(Note::Report { update, .. }) if update.listened == Duration::from_secs(1)));
    engine.state.set(PlayState::Paused);
    player.tick(&engine, now + Duration::from_secs(600), true, &mut notes);
    let n = notes.len();
    player.control(Control::Toggle, 0.0, &engine, now + Duration::from_secs(600), &mut notes);
    engine.state.set(PlayState::Buffering);
    player.tick(&engine, now + Duration::from_secs(610), true, &mut notes);
    assert_eq!(notes.len(), n + 1);
    assert!(matches!(notes.last(), Some(Note::Report { update, .. }) if update.listened.is_zero()));
}

#[test]
fn a_failed_token_refresh_is_bounded_and_retries_at_the_book_position() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(false), 1.0, &engine, now).unwrap();
    let id = player.book.as_ref().unwrap().files[1].id.clone();
    let error = Event::Error { kind: audio::ErrorKind::Other, track_id: Some(id), message: "probe: io error: http 401 Unauthorized".into() };
    let mut notes = Vec::new();
    player.event(&error, &engine, now, &mut notes);
    assert!(matches!(notes[0], Note::Refresh));
    let mut tracks = player.book.as_ref().unwrap().session.tracks.clone();
    tracks[1].url = "https://example.com/file?token=rotated".into();
    player.refreshed(tracks, &engine);
    assert!(engine.sent.borrow().iter().any(|c| matches!(c, Command::PlayFrom(src, at) if src.url.ends_with("token=rotated") && at.as_secs_f64() == 15.0)));
    player.event(&error, &engine, now, &mut notes);
    assert!(!player.active);
    assert_eq!(notes.iter().filter(|n| matches!(n, Note::Refresh)).count(), 1);
}

#[test]
fn the_last_file_finishes_the_book_and_closes_the_session() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(false), 1.0, &engine, now).unwrap();
    let book = player.book.as_ref().unwrap();
    let ended = Event::Ended { track_id: book.files[1].id.clone(), token: book.files[1].token };
    let mut notes = Vec::new();
    player.event(&ended, &engine, now, &mut notes);
    assert!(!player.active);
    assert!(matches!(&notes[0], Note::Report { update, close: true } if update.finished && update.position.secs() == 100.0));
}

#[test]
fn a_media_key_after_the_book_finishes_neither_seeks_nor_unfinishes_it() {
    use shell::now_playing::Remote;
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(true), 1.0, &engine, now).unwrap();
    let file = &player.book.as_ref().unwrap().files[0];
    let ended = Event::Ended { track_id: file.id.clone(), token: file.token };
    let mut notes = Vec::new();
    player.event(&ended, &engine, now, &mut notes);
    assert!(matches!(&notes[..], [Note::Report { update, close: true }] if update.finished));
    let sent = engine.sent.borrow().len();
    for remote in [Remote::Previous, Remote::Next, Remote::SkipBy(-30.0), Remote::Seek(10.0)] {
        if let Some(control) = crate::now_playing::control(remote, &player, 15, 30) {
            player.control(control, 5.0, &engine, now, &mut notes);
        }
    }
    assert_eq!(notes.len(), 1, "nothing reports the book unfinished");
    assert_eq!(engine.sent.borrow().len(), sent, "nothing reaches the engine");
    assert_eq!((player.position, player.active), (100.0, false));
}

#[test]
fn stale_track_events_do_not_clear_a_new_seek_or_finish_a_new_book() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(false), 1.0, &engine, now).unwrap();
    let old = started(&player, 1, false);
    player.load(opened(false), 1.0, &engine, now).unwrap();
    let mut notes = Vec::new();
    player.event(&old, &engine, now, &mut notes);
    engine.position.set(0.0);
    player.tick(&engine, now, false, &mut notes);
    assert_eq!(player.position, 75.0);
    player.control(Control::Seek(85.0), 0.0, &engine, now, &mut notes);
    player.event(&landed(&player, 1.0), &engine, now, &mut notes);
    player.tick(&engine, now, false, &mut notes);
    assert_eq!(player.position, 85.0);
}

#[tokio::test]
async fn a_real_fetch_rejection_reaches_the_player_as_a_redacted_401() {
    use std::sync::Arc;
    struct NoOutput;
    impl audio::OutputBackend for NoOutput {
        fn name(&self) -> &str {
            "no output needed"
        }
        fn device_caps(&mut self) -> Option<audio::DeviceCaps> {
            None
        }
        fn open(&mut self, _: StreamFormat, _: audio::RingInput, _: Arc<audio::Status>) -> Result<(), audio::OutputError> {
            Err(audio::OutputError::NoDevice)
        }
        fn drained(&self) -> bool {
            true
        }
        fn close(&mut self) {}
    }
    let server = testkit::JsonFake::start(|_| testkit::Answer::new("401 Unauthorized", ""));
    let dir = tempfile::tempdir().unwrap();
    let cache = streamcache::StreamCache::new(streamcache::CacheConfig::new(dir.path()), tokio::runtime::Handle::current()).unwrap();
    let engine = audio::spawn(audio::EngineConfig::default(), Box::new(NoOutput), Some(cache));
    let mut input = opened(true);
    input.session.tracks[0].url = format!("{}file?token=PRIVATE", server.base());
    let mut player = Player::default();
    player.load(input, 1.0, &engine, Instant::now()).unwrap();
    let events = engine.events.clone();
    let event = tokio::task::spawn_blocking(move || {
        loop {
            let event = events.recv_timeout(testkit::slack(testkit::WAIT)).unwrap();
            if matches!(event, Event::Error { .. }) {
                return event;
            }
        }
    })
    .await
    .unwrap();
    engine.shutdown(Duration::from_secs(1));
    assert_eq!(server.count("/file"), 1);
    let Event::Error { message, .. } = &event else { unreachable!() };
    assert!(message.contains("http 401"), "the status survives decoding: {message}");
    assert!(!message.contains("PRIVATE"));
    let mut notes = Vec::new();
    player.event(&event, &engine, Instant::now(), &mut notes);
    player.tick(&engine, Instant::now(), false, &mut notes);
    assert!(matches!(notes.first(), Some(Note::Refresh)));
    assert_eq!(player.position, 75.0, "the stopped engine cannot erase the retry position");
}

#[test]
fn a_hidden_book_reports_and_advances_without_any_ui_passes() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    let mut open = opened(false);
    open.position = 0.0;
    player.load(open, 1.0, &engine, now).unwrap();
    let ctx = egui::Context::default();
    let mut input = egui::RawInput::default();
    input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().minimized = Some(true);
    let mut clock = ReportClock::new(now);
    let mut notes = Vec::new();
    engine.state.set(PlayState::Playing);
    let _ = ctx.run_logic(&input, |_| player.event(&started(&player, 0, false), &engine, now, &mut notes));
    for second in 0..=60 {
        let at = now + Duration::from_secs(second);
        engine.position.set(second as f64);
        if let Some(report) = clock.poll(engine.state(), at) {
            let _ = ctx.run_logic(&input, |_| player.tick(&engine, at, report, &mut notes));
        }
    }
    let reports: Vec<_> = notes
        .iter()
        .filter_map(|n| match n {
            Note::Report { update, .. } => Some((update.position.secs(), update.listened)),
            _ => None,
        })
        .collect();
    assert_eq!(reports, [15.0, 30.0, 45.0, 60.0].map(|at| (at, Duration::from_secs(15))));
    // The event forwarder wakes this same logic path at file boundaries.
    engine.position.set(0.0);
    let _ = ctx.run_logic(&input, |_| player.event(&started(&player, 1, true), &engine, now + Duration::from_secs(60), &mut notes));
    assert_eq!(player.position, 60.0);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetNext(None))));
    let file = &player.book.as_ref().unwrap().files[1];
    let ended = Event::Ended { track_id: file.id.clone(), token: file.token };
    engine.state.set(PlayState::Stopped);
    let _ = ctx.run_logic(&input, |_| player.event(&ended, &engine, now + Duration::from_secs(100), &mut notes));
    assert!(matches!(notes.last(), Some(Note::Report { update, close: true }) if update.finished && update.position.secs() == 100.0));
    assert!(!player.active);
    assert_eq!(ctx.cumulative_pass_nr(), 0);
}

#[test]
fn the_report_clock_sleeps_while_paused_and_stopped() {
    let now = Instant::now();
    let mut clock = ReportClock::new(now);
    for state in [PlayState::Paused, PlayState::Stopped] {
        clock.poll(state, now);
        for second in 1..=600 {
            assert!(clock.poll(state, now + Duration::from_secs(second)).is_none());
        }
    }
}

#[test]
fn buffering_and_loading_do_not_accrue_listening_across_recovery() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(true), 1.0, &engine, now).unwrap();
    let mut notes = Vec::new();
    for (second, state) in [
        (0, PlayState::Playing),
        (10, PlayState::Playing),
        (11, PlayState::Buffering),
        (40, PlayState::Buffering),
        (41, PlayState::Loading),
        (70, PlayState::Loading),
        (71, PlayState::Playing),
        (81, PlayState::Playing),
    ] {
        engine.state.set(state);
        player.tick(&engine, now + Duration::from_secs(second), true, &mut notes);
    }
    player.control(Control::Stop, 0.0, &engine, now + Duration::from_secs(81), &mut notes);
    let listened: Duration = notes
        .iter()
        .filter_map(|n| match n {
            Note::Report { update, .. } => Some(update.listened),
            _ => None,
        })
        .sum();
    assert_eq!(listened, Duration::from_secs(20));
}

#[tokio::test]
async fn refreshed_urls_reuse_the_account_qualified_cache_file_without_tokens() {
    let engine = Fake::default();
    let mut player = Player::default();
    let input = opened(true);
    let mut other = opened(true);
    other.key.account = AccountId::new();
    for fallback in [false, true] {
        let mut input = Opened { key: input.key.clone(), item: input.item.clone(), session: input.session.clone(), position: input.position };
        if fallback {
            input.item.tracks[0].content_id.clear();
        }
        let before = SessionSources.track(&input.key, &input.item, &input.session.tracks[0], 1);
        let other = SessionSources.track(&other.key, &input.item, &input.session.tracks[0], 1);
        let key = streamcache::CacheKey::original(before.id.clone(), before.suffix.clone());
        let other_key = streamcache::CacheKey::original(other.id, other.suffix);
        player.load(input, 1.0, &engine, Instant::now()).unwrap();
        let mut refreshed = player.book.as_ref().unwrap().session.tracks.clone();
        refreshed[0].url = "https://example.com/file?token=rotated-private-token".into();
        player.refreshed(refreshed, &engine);
        let sent = engine.sent.borrow();
        let after = sent
            .iter()
            .rev()
            .find_map(|cmd| match cmd {
                Command::PlayFrom(source, _) => Some(source),
                _ => None,
            })
            .unwrap();
        let after_key = streamcache::CacheKey::original(after.id.clone(), after.suffix.clone());
        assert_eq!(key, after_key);
        assert_eq!(key.file_name(), after_key.file_name());
        assert_ne!(key.file_name(), other_key.file_name());
        assert!(!key.file_name().contains("secret"));
        assert!(!after_key.file_name().contains("rotated-private-token"));
        assert_ne!(before.url, after.url);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(key.file_name()), b"cached book audio").unwrap();
        let cache = streamcache::StreamCache::new(streamcache::CacheConfig::new(dir.path()), tokio::runtime::Handle::current()).unwrap();
        for url in [&before.url, &after.url] {
            let mut cached = cache.open(&after_key, url, std::sync::Arc::new(|| true)).unwrap();
            assert!(matches!(cached, streamcache::CachedSource::File { .. }));
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut cached, &mut bytes).unwrap();
            assert_eq!(bytes, b"cached book audio");
        }
    }
}

#[test]
fn a_hidden_file_end_starts_the_next_file_when_gapless_playback_was_unavailable() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    let mut open = opened(false);
    open.position = 0.0;
    player.load(open, 1.0, &engine, now).unwrap();
    let file = &player.book.as_ref().unwrap().files[0];
    let ended = Event::Ended { track_id: file.id.clone(), token: file.token };
    let ctx = egui::Context::default();
    let mut notes = Vec::new();
    let _ = ctx.run_logic(&egui::RawInput::default(), |_| player.event(&ended, &engine, now, &mut notes));
    assert!(engine.sent.borrow().iter().any(|cmd| matches!(cmd,
        Command::PlayFrom(src, at) if src.id.ends_with("file-2") && at.is_zero()
    )));
    assert!(player.active);
    assert!(notes.is_empty());
    assert_eq!(ctx.cumulative_pass_nr(), 0);
}

#[test]
fn repeated_buffer_holds_do_not_postpone_the_reporting_deadline() {
    let now = Instant::now();
    let mut clock = ReportClock::new(now);
    assert_eq!(clock.poll(PlayState::Playing, now), Some(false));
    let mut reports = Vec::new();
    for second in 1..=45 {
        let state = if second % 2 == 0 { PlayState::Playing } else { PlayState::Buffering };
        if clock.poll(state, now + Duration::from_secs(second)) == Some(true) {
            reports.push(second);
        }
    }
    assert_eq!(reports, vec![15, 30, 45]);
}

fn sleeping(single: bool, speed: f32, at: f64) -> (Player, Fake, Instant, Vec<Note>) {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    let mut open = opened(single);
    open.position = at;
    player.load(open, speed, &engine, now).unwrap();
    let mut notes = Vec::new();
    let file = player.book.as_ref().unwrap().file;
    engine.position.set(at - if file == 1 { 60.0 } else { 0.0 });
    engine.state.set(PlayState::Playing);
    player.event(&started(&player, file, false), &engine, now, &mut notes);
    (player, engine, now, notes)
}

#[test]
fn a_fade_scales_from_the_listeners_level_and_returns_to_it() {
    let (mut player, engine, now, mut notes) = sleeping(true, 1.0, 20.0);
    player.set_volume(0.5, &engine);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(0.5))), "the level reaches the engine on its own");
    player.control(Control::Sleep(Some(crate::sleep::Choice::Minutes(5))), 0.0, &engine, now, &mut notes);
    let mut clock = ReportClock::new(now);
    for tenth in 0..=3000 {
        let at = now + Duration::from_millis(tenth * 100);
        engine.position.set(20.0 + tenth as f64 / 100.0);
        if let Some(report) = clock.poll_for(engine.state(), at, Watch::of(player.sleep_remaining(at))) {
            player.tick(&engine, at, report, &mut notes);
        }
        // Five seconds left: half of the fade, on half the level.
        if tenth == 2950 {
            assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(gain)) if (*gain - 0.25).abs() < 0.001));
        }
    }
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(gain)) if (*gain - 0.5).abs() < 0.001), "the fade ends back at the level");
}

#[test]
fn cancelling_a_fade_returns_to_the_listeners_level() {
    let (mut player, engine, now, mut notes) = sleeping(true, 1.5, 32.5);
    player.set_volume(0.8, &engine);
    player.control(Control::Sleep(Some(crate::sleep::Choice::Chapter)), 0.0, &engine, now, &mut notes);
    player.tick(&engine, now, false, &mut notes);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(gain)) if (*gain - 0.4).abs() < 0.001));
    player.control(Control::Sleep(None), 0.0, &engine, now, &mut notes);
    assert!(player.sleep.is_none());
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(gain)) if (*gain - 0.8).abs() < 0.001));
}

#[test]
fn a_hidden_timer_fades_for_ten_seconds_and_saves_before_the_half_heard_tail() {
    let (mut player, engine, now, mut notes) = sleeping(true, 1.0, 20.0);
    player.control(Control::Sleep(Some(crate::sleep::Choice::Minutes(5))), 0.0, &engine, now, &mut notes);
    let mut clock = ReportClock::new(now);
    for tenth in 0..=3000 {
        let at = now + Duration::from_millis(tenth * 100);
        engine.position.set(20.0 + tenth as f64 / 100.0);
        if let Some(report) = clock.poll_for(engine.state(), at, Watch::of(player.sleep_remaining(at))) {
            player.tick(&engine, at, report, &mut notes);
        }
        if tenth == 2950 {
            assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(gain)) if (*gain - 0.5).abs() < 0.001));
        }
    }
    assert!(player.paused);
    assert!(player.sleep.is_none());
    assert_eq!(player.position, 40.0);
    assert!(matches!(notes.last(), Some(Note::Report { update, close: false }) if update.position.secs() == 40.0 && !update.finished));
    let sent = engine.sent.borrow();
    let pause = sent.iter().rposition(|c| matches!(c, Command::Pause)).unwrap();
    assert!(matches!(sent[pause + 1], Command::Seek(at) if at.as_secs_f64() == 40.0));
    assert!(matches!(sent.last(), Some(Command::SetVolume(1.0))));
}

#[test]
fn a_chapter_timer_follows_speed_across_file_boundaries() {
    let (mut player, engine, now, mut notes) = sleeping(false, 1.5, 50.0);
    player.control(Control::Sleep(Some(crate::sleep::Choice::Chapter)), 0.0, &engine, now, &mut notes);
    assert!((player.sleep_remaining(now).unwrap() - 50.0 / 1.5).abs() < 0.001);
    engine.position.set(0.0);
    player.event(&started(&player, 1, true), &engine, now + Duration::from_secs(7), &mut notes);
    engine.position.set(32.5);
    player.tick(&engine, now + Duration::from_secs(28), false, &mut notes);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(gain)) if (*gain - 0.5).abs() < 0.001));
    player.control(Control::Speed(0.75), 0.0, &engine, now + Duration::from_secs(28), &mut notes);
    assert_eq!(player.sleep_remaining(now).unwrap(), 10.0);
    engine.position.set(40.0);
    player.tick(&engine, now + Duration::from_secs(38), false, &mut notes);
    assert!(player.paused);
    assert_eq!(player.position, 90.0);
    assert!(matches!(notes.last(), Some(Note::Report { update, .. }) if update.position.secs() == 90.0));
}

#[test]
fn extending_a_fading_chapter_restores_volume_and_adds_ten_minutes() {
    let (mut player, engine, now, mut notes) = sleeping(true, 1.5, 32.5);
    player.control(Control::Sleep(Some(crate::sleep::Choice::Chapter)), 0.0, &engine, now, &mut notes);
    player.tick(&engine, now, false, &mut notes);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(0.5))));
    player.control(Control::ExtendSleep, 0.0, &engine, now, &mut notes);
    assert_eq!(player.sleep_remaining(now), Some(605.0));
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(1.0))));
    player.tick(&engine, now + Duration::from_secs(5), false, &mut notes);
    assert!(!player.paused);
    player.control(Control::Sleep(None), 0.0, &engine, now, &mut notes);
    assert!(player.sleep.is_none());
}

#[test]
fn one_more_chapter_waits_for_the_next_chapters_end_and_restores_a_fading_volume() {
    // Chapters end at 40 and 100: 7.5 s of the first left at 1.5×, fading.
    let (mut player, engine, now, mut notes) = sleeping(true, 1.5, 28.75);
    player.control(Control::Sleep(Some(crate::sleep::Choice::Chapter)), 0.0, &engine, now, &mut notes);
    player.tick(&engine, now, false, &mut notes);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(gain)) if *gain < 1.0));
    assert_eq!(player.next_chapter_end(), Some(100.0));
    player.control(Control::OneMoreChapter, 0.0, &engine, now, &mut notes);
    assert!(player.sleep.as_ref().unwrap().at_chapter_end(), "it still waits for a chapter, not a clock");
    assert!((player.sleep_remaining(now).unwrap() - (100.0 - 28.75) / 1.5).abs() < 0.001);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::SetVolume(1.0))));
    assert_eq!(player.next_chapter_end(), None, "the last chapter has no next one");
    player.control(Control::OneMoreChapter, 0.0, &engine, now, &mut notes);
    assert!((player.sleep_remaining(now).unwrap() - (100.0 - 28.75) / 1.5).abs() < 0.001, "and asking again changes nothing");
    player.control(Control::Sleep(Some(crate::sleep::Choice::Minutes(5))), 0.0, &engine, now, &mut notes);
    assert_eq!(player.next_chapter_end(), None, "a timer on the clock has no chapter to add");
}

#[test]
fn a_paused_timer_wakes_without_frames_and_goes_idle_after_cancelling() {
    let now = Instant::now();
    let mut clock = ReportClock::new(now);
    clock.poll_for(PlayState::Paused, now, Watch::Waiting);
    assert_eq!(clock.poll_for(PlayState::Paused, now + Duration::from_millis(500), Watch::Waiting), Some(false));
    assert_eq!(clock.poll_for(PlayState::Paused, now + Duration::from_secs(60), Watch::Off), None);
}

#[test]
fn steady_playback_wakes_twice_a_second_and_a_stall_or_a_fade_ten_times() {
    let pulses = |state, watch| {
        let now = Instant::now();
        let mut clock = ReportClock::new(now);
        clock.poll_for(state, now, watch);
        (1..=100).filter(|tenth| clock.poll_for(state, now + Duration::from_millis(tenth * 100), watch).is_some()).count()
    };
    assert_eq!(pulses(PlayState::Playing, Watch::Off), 20);
    assert_eq!(pulses(PlayState::Playing, Watch::Waiting), 20);
    assert_eq!(pulses(PlayState::Playing, Watch::Fading), 100);
    assert_eq!(pulses(PlayState::Buffering, Watch::Off), 100);
}

pub fn load_for_metadata(player: &mut Player) {
    player.load(opened(true), 1.5, &Fake::default(), Instant::now()).unwrap();
}

#[test]
fn sleeping_at_the_books_end_reopens_the_rewound_file_paused() {
    let (mut player, engine, now, mut notes) = sleeping(false, 1.5, 95.0);
    player.control(Control::Sleep(Some(crate::sleep::Choice::Chapter)), 0.0, &engine, now, &mut notes);
    engine.state.set(PlayState::Stopped);
    let file = &player.book.as_ref().unwrap().files[1];
    let ended = Event::Ended { track_id: file.id.clone(), token: file.token };
    player.event(&ended, &engine, now + Duration::from_secs(4), &mut notes);
    assert!(player.active && player.paused);
    assert_eq!(player.position, 90.0);
    assert!(matches!(notes.last(), Some(Note::Report { update, close: false }) if !update.finished && update.position.secs() == 90.0));
    let sent = engine.sent.borrow();
    assert!(sent.iter().any(|c| matches!(c, Command::PlayFrom(_, offset) if offset.as_secs_f64() == 30.0)));
    assert!(sent.iter().rposition(|c| matches!(c, Command::Pause)).unwrap() > sent.iter().rposition(|c| matches!(c, Command::PlayFrom(..))).unwrap());
}

#[test]
fn persisted_speech_switches_are_sent_through_the_transport() {
    let engine = Fake::default();
    apply_speech(crate::settings::PlaybackSettings { voice_boost: true, skip_silence: true, ..Default::default() }, &engine);
    apply_speech(crate::settings::PlaybackSettings::default(), &engine);
    let commands = engine.sent.borrow();
    assert!(matches!(
        commands.as_slice(),
        [Command::SetVoiceBoost(true), Command::SetSkipSilence(true), Command::SetVoiceBoost(false), Command::SetSkipSilence(false)]
    ));
}

#[test]
fn the_books_saved_time_survives_play_from_and_starts_over_for_another_book() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    let mut notes = Vec::new();
    player.load(opened(false), 1.0, &engine, now).unwrap();
    engine.saved.set(4.5);
    player.tick(&engine, now, false, &mut notes);
    assert_eq!(player.silence_saved, 4.5);
    // A skip within the file keeps the engine's session, and its counter.
    player.control(Control::Skip(5.0), 0.0, &engine, now, &mut notes);
    engine.saved.set(6.0);
    player.tick(&engine, now, false, &mut notes);
    assert_eq!(player.silence_saved, 6.0);
    // Crossing into the other file issues PlayFrom, which starts the engine's
    // counter over: the book keeps what it had saved.
    player.control(Control::Seek(10.0), 0.0, &engine, now, &mut notes);
    engine.saved.set(0.0);
    player.tick(&engine, now, false, &mut notes);
    assert_eq!(player.silence_saved, 6.0);
    engine.saved.set(1.5);
    player.tick(&engine, now, false, &mut notes);
    assert_eq!(player.silence_saved, 7.5);

    // Another book starts its own total, and the engine's old counter isn't it.
    let mut other = opened(true);
    other.key = ItemKey::new(AccountId::new(), "another-book");
    engine.saved.set(2.0);
    player.load(other, 1.0, &engine, now).unwrap();
    player.tick(&engine, now, false, &mut notes);
    assert_eq!(player.silence_saved, 0.0);
    engine.saved.set(0.0);
    player.tick(&engine, now, false, &mut notes);
    engine.saved.set(0.5);
    player.tick(&engine, now, false, &mut notes);
    assert_eq!(player.silence_saved, 0.5);
}

#[test]
fn an_output_failure_pauses_the_book_where_it_is_and_play_tries_the_output_again() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(true), 1.0, &engine, now).unwrap();
    engine.state.set(PlayState::Playing);
    engine.position.set(80.0);
    let file = &player.book.as_ref().unwrap().files[0];
    let (id, token) = (file.id.clone(), file.token);
    let format = audio::StreamFormat { sample_rate: 44_100, channels: 2, bits_per_sample: Some(16) };
    player.event(&Event::TrackStarted { track_id: id.clone(), token, format, gapless: false, restart: false }, &engine, now, &mut Vec::new());
    let lost = Event::Error { kind: audio::ErrorKind::Output, track_id: Some(id), message: "audio device: connection refused".into() };
    engine.state.set(PlayState::Paused);
    let sent = engine.sent.borrow().len();
    let mut notes = Vec::new();
    player.event(&lost, &engine, now, &mut notes);
    assert!(player.active && player.paused, "the book stays open, paused");
    assert_eq!(player.position, 80.0);
    assert_eq!(engine.sent.borrow().len(), sent, "nothing stopped");
    assert!(notes.iter().any(|n| matches!(n, Note::Error(text) if text.contains("audio output"))));
    assert!(notes.iter().any(|n| matches!(n, Note::Report { update, .. } if update.position.secs() == 80.0)));

    // The engine kept the book: play asks it to try the output again.
    player.control(Control::Toggle, 0.0, &engine, now, &mut notes);
    assert!(matches!(engine.sent.borrow().last(), Some(Command::Resume)));
    // It had nothing to keep: play starts the book again where it was, not at the top.
    player.event(&lost, &engine, now, &mut notes);
    engine.state.set(PlayState::Stopped);
    player.control(Control::Toggle, 0.0, &engine, now, &mut notes);
    assert!(engine.sent.borrow().iter().any(|c| matches!(c, Command::PlayFrom(_, at) if at.as_secs_f64() == 80.0)), "{:?}", engine.sent.borrow());
}

#[test]
fn a_sound_server_out_of_reach_asks_for_a_reopen_and_keeps_the_place() {
    let engine = Fake::default();
    let mut player = Player::default();
    let now = Instant::now();
    player.load(opened(true), 1.0, &engine, now).unwrap();
    let id = player.book.as_ref().unwrap().files[0].id.clone();
    let gone = Event::Error { kind: audio::ErrorKind::OutputOutOfReach, track_id: Some(id), message: "the sound server restarted".into() };
    let mut notes = Vec::new();
    player.event(&gone, &engine, now, &mut notes);
    assert!(player.active && player.paused);
    assert!(notes.iter().any(|n| matches!(n, Note::Error(text) if text.contains("reopen Rede"))));
    assert!(notes.iter().any(|n| matches!(n, Note::Report { close: false, .. })), "the place is saved for the next start");
}
