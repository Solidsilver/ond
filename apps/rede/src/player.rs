//! Playback policy, independent of egui and the network. The transport reads
//! source time; sources build account-qualified files; notes ask the app to
//! persist and report listening. Fakes exercise the same control path.

use crate::timeline::{Timeline, normalize_speed};
use accounts::ItemKey;
use audio::{Command, EngineHandle, ErrorKind, Event, PlayState, TrackSource};
use sources::{Item, PlaySession, Position, ProgressUpdate, SessionTrack};
use std::time::{Duration, Instant, SystemTime};

pub trait Transport {
    fn send(&self, cmd: Command);
    fn state(&self) -> PlayState;
    fn position(&self) -> f64;
    /// Seconds of silence the engine has removed in its current play session
    /// (see [`audio::Status::silence_saved_secs`]).
    fn silence_saved(&self) -> f64;
}
impl Transport for EngineHandle {
    fn send(&self, cmd: Command) {
        self.send(cmd);
    }
    fn state(&self) -> PlayState {
        self.status.state()
    }
    fn position(&self) -> f64 {
        self.status.source_position_secs()
    }
    fn silence_saved(&self) -> f64 {
        self.status.silence_saved_secs()
    }
}

/// Apply the same persisted switches at engine creation and after a preference
/// change; playback policy and the views never need their own settings copy.
pub fn apply_speech(settings: crate::settings::PlaybackSettings, engine: &dyn Transport) {
    engine.send(Command::SetVoiceBoost(settings.voice_boost));
    engine.send(Command::SetSkipSilence(settings.skip_silence));
}

pub trait Sources {
    fn track(&self, key: &ItemKey, item: &Item, track: &SessionTrack, token: u64) -> TrackSource;
}

pub struct SessionSources;
impl Sources for SessionSources {
    fn track(&self, key: &ItemKey, item: &Item, track: &SessionTrack, token: u64) -> TrackSource {
        let file = item.tracks.iter().find(|f| f.index == track.index);
        TrackSource {
            id: crate::downloads::track_id(key, file, track.index),
            url: track.url.clone(),
            suffix: file.and_then(|f| f.suffix.clone()),
            token,
            ..Default::default()
        }
    }
}

pub enum Note {
    Report { update: ProgressUpdate, close: bool },
    Refresh,
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Toggle,
    Seek(f64),
    Skip(f64),
    PreviousChapter,
    NextChapter,
    Speed(f32),
    Stop,
    Sleep(Option<crate::sleep::Choice>),
    ExtendSleep,
    /// A timer waiting for this chapter's end waits for the next one's.
    OneMoreChapter,
}

pub struct Opened {
    pub key: ItemKey,
    pub item: Item,
    pub session: PlaySession,
    pub position: f64,
}

pub struct Book {
    pub key: ItemKey,
    pub item: Item,
    pub session: PlaySession,
    pub timeline: Timeline,
    files: Vec<TrackSource>,
    file: usize,
}

pub struct Player {
    pub book: Option<Book>,
    pub position: f64,
    /// Removed source seconds over this book, across engine sessions.
    pub silence_saved: f64,
    pub speed: f32,
    pub paused: bool,
    pub active: bool,
    pub sleep: Option<crate::sleep::Timer>,
    pub sleep_rewind: f64,
    /// The listener's own level, 0..=1, which the sleep fade scales.
    volume: f32,
    /// The fade's factor: 1 until the timer's last ten seconds, then down to
    /// silence. The engine's volume is `volume * fade`.
    fade: f32,
    /// The level last sent to the engine, so a fade doesn't repeat itself.
    gain: f32,
    pending: bool,
    refreshed: bool,
    serial: u64,
    /// When it was paused, and how long the system had slept by then.
    paused_at: Option<(Instant, Duration)>,
    /// [`shell::clock::asleep`], or a test's own.
    asleep: fn() -> Duration,
    last_tick: Instant,
    listened: Duration,
    audible: bool,
    /// Saved seconds from engine sessions of this book that have ended, the
    /// engine's own counter at that fold, and the book they belong to.
    folded: f64,
    fold_at: f64,
    fold_key: Option<ItemKey>,
}
impl Default for Player {
    fn default() -> Self {
        Self {
            book: None,
            position: 0.0,
            silence_saved: 0.0,
            speed: 1.0,
            paused: false,
            active: false,
            sleep: None,
            sleep_rewind: 10.0,
            volume: 1.0,
            fade: 1.0,
            gain: 1.0,
            pending: false,
            refreshed: false,
            serial: 0,
            paused_at: None,
            asleep: shell::clock::asleep,
            last_tick: Instant::now(),
            listened: Duration::ZERO,
            audible: false,
            folded: 0.0,
            fold_at: 0.0,
            fold_key: None,
        }
    }
}

impl Player {
    pub fn load(&mut self, opened: Opened, speed: f32, engine: &dyn Transport, now: Instant) -> Result<(), &'static str> {
        self.cancel_sleep(engine);
        let Opened { key, item, session, position: at } = opened;
        let timeline = Timeline::new(
            &session.tracks.iter().map(|t| (t.start_offset, t.duration)).collect::<Vec<_>>(),
            item.chapters.clone(),
            session.duration.or(item.summary.duration),
        );
        let (file, _) = timeline.locate(at).ok_or("This book has no audio files.")?;
        let files = session
            .tracks
            .iter()
            .map(|t| {
                self.serial += 1;
                SessionSources.track(&key, &item, t, self.serial)
            })
            .collect();
        self.book = Some(Book { key, item, session, timeline, files, file });
        self.position = at;
        self.speed = normalize_speed(speed);
        self.active = true;
        self.paused = false;
        self.refreshed = false;
        self.paused_at = None;
        self.listened = Duration::ZERO;
        self.audible = false;
        self.last_tick = now;
        engine.send(Command::SetSpeed(self.speed));
        self.play_from(at, engine);
        Ok(())
    }

    fn next(&self, engine: &dyn Transport) {
        if let Some(book) = &self.book {
            engine.send(Command::SetNext(book.files.get(book.file + 1).cloned()));
        }
    }

    fn play_from(&mut self, at: f64, engine: &dyn Transport) {
        let Some(book) = &mut self.book else { return };
        let Some((file, offset)) = book.timeline.locate(at) else { return };
        // `PlayFrom` starts a new engine session, and the engine counts removed
        // silence per session: hold on to what this book has saved so far. The
        // engine's counter still reads the old total until its new session
        // starts, so discount that much until it has restarted.
        let live = engine.silence_saved();
        // A PlayFrom that follows another with no tick between (an `Ended`
        // recovery, a token refresh) may find the engine already restarted.
        if live < self.fold_at {
            self.fold_at = 0.0;
        }
        if self.fold_key.as_ref() == Some(&book.key) {
            self.folded += live - self.fold_at;
        } else {
            self.folded = 0.0;
            self.fold_key = Some(book.key.clone());
        }
        self.fold_at = live;
        self.silence_saved = self.folded;
        book.file = file;
        self.position = book.timeline.clamp(at);
        self.pending = true;
        engine.send(Command::PlayFrom(book.files[file].clone(), Duration::from_secs_f64(offset)));
        self.next(engine);
        if self.paused {
            engine.send(Command::Pause);
        }
    }

    /// Following another device on resume keeps the pause rewind and
    /// doesn't report a new local seek back to the server.
    pub fn follow_position(&mut self, at: f64, engine: &dyn Transport) {
        self.seek(at, engine);
    }

    fn seek(&mut self, at: f64, engine: &dyn Transport) {
        let Some(book) = &self.book else { return };
        let Some((file, offset)) = book.timeline.locate(at) else { return };
        if file == book.file && self.active && engine.state() != PlayState::Stopped {
            self.position = book.timeline.clamp(at);
            self.pending = true;
            engine.send(Command::Seek(Duration::from_secs_f64(offset)));
        } else {
            self.play_from(at, engine);
        }
    }

    fn account_time(&mut self, engine: &dyn Transport, now: Instant) {
        let state = engine.state();
        if self.active && !self.paused && self.audible && state == PlayState::Playing {
            self.listened += now.saturating_duration_since(self.last_tick);
        }
        self.audible = self.active && !self.paused && state == PlayState::Playing;
        self.last_tick = now;
        let live = engine.silence_saved();
        if live < self.fold_at {
            // The engine's new session has begun: nothing left to discount.
            self.fold_at = 0.0;
        }
        if self.book.as_ref().is_some_and(|book| self.fold_key.as_ref() == Some(&book.key)) {
            self.silence_saved = self.folded + live - self.fold_at;
        }
        if self.active
            && state != PlayState::Stopped
            && !self.pending
            && let Some(book) = &self.book
        {
            self.position = book.timeline.book_position(book.file, engine.position());
        }
    }

    fn report(&mut self, close: bool, finished: bool, notes: &mut Vec<Note>) {
        let Some(book) = &self.book else { return };
        notes.push(Note::Report {
            update: ProgressUpdate {
                item: book.key.clone(),
                position: Position::from_secs(self.position),
                finished,
                at: SystemTime::now(),
                listened: std::mem::take(&mut self.listened),
            },
            close,
        });
    }

    pub fn tick(&mut self, engine: &dyn Transport, now: Instant, report: bool, notes: &mut Vec<Note>) {
        self.account_time(engine, now);
        self.sleep_tick(engine, now, notes);
        if report && self.active && !self.paused {
            self.report(false, false, notes);
        }
    }

    pub fn control(&mut self, control: Control, rewind: f64, engine: &dyn Transport, now: Instant, notes: &mut Vec<Note>) {
        self.account_time(engine, now);
        if self.book.is_none() {
            return;
        }
        match control {
            Control::Toggle if self.paused || !self.active => {
                let rewind = if self.paused_for(now) > Duration::from_secs(300) { rewind } else { 0.0 };
                if !self.active {
                    self.position = 0.0;
                    self.play_from(0.0, engine);
                } else if engine.state() == PlayState::Stopped {
                    // Paused by an output that wouldn't play it, with nothing kept.
                    self.play_from(self.position - rewind, engine);
                } else if rewind > 0.0 {
                    self.seek(self.position - rewind, engine);
                    self.report(false, false, notes);
                }
                self.paused = false;
                self.active = true;
                self.last_tick = now;
                engine.send(Command::Resume);
            }
            Control::Toggle => {
                self.paused = true;
                self.paused_at = Some((now, (self.asleep)()));
                engine.send(Command::Pause);
                self.report(false, false, notes);
            }
            Control::Sleep(choice) => {
                self.cancel_sleep(engine);
                self.sleep = choice.map(|choice| crate::sleep::Timer::new(choice, self.book.as_ref().unwrap().timeline.chapter_range(self.position).1, now));
            }
            Control::ExtendSleep => {
                if let Some(timer) = &mut self.sleep {
                    timer.extend(self.position, self.speed, now);
                }
                self.set_fade(1.0, engine);
            }
            Control::OneMoreChapter => {
                if let Some(end) = self.next_chapter_end()
                    && let Some(timer) = &mut self.sleep
                {
                    timer.wait_for_chapter(end);
                    self.set_fade(1.0, engine);
                }
            }
            Control::Stop => {
                self.cancel_sleep(engine);
                if self.active {
                    self.report(true, false, notes);
                }
                self.active = false;
                self.paused = true;
                engine.send(Command::Stop);
            }
            Control::Speed(speed) => {
                self.speed = normalize_speed(speed);
                engine.send(Command::SetSpeed(self.speed));
            }
            other => {
                let timeline = &self.book.as_ref().unwrap().timeline;
                let at = match other {
                    Control::Seek(at) => at,
                    Control::Skip(by) => self.position + by,
                    Control::PreviousChapter => timeline.previous_chapter(self.position),
                    Control::NextChapter => timeline.next_chapter(self.position),
                    _ => unreachable!(),
                };
                // An explicit seek during a long pause chooses the exact
                // place to resume. Rewinding could cross a chapter boundary.
                self.paused_at = None;
                self.seek(at, engine);
                self.report(false, false, notes);
            }
        }
    }

    /// How long it has been paused. A phone sleeps through most of a long
    /// pause, and `Instant` with it, so that time is added back.
    fn paused_for(&self, now: Instant) -> Duration {
        self.paused_at.map_or(Duration::ZERO, |(at, slept)| now.saturating_duration_since(at) + (self.asleep)().saturating_sub(slept))
    }

    pub fn sleep_remaining(&self, now: Instant) -> Option<f64> {
        self.sleep.as_ref().map(|timer| timer.remaining(self.position, self.speed, now))
    }

    /// Where a timer waiting for this chapter's end would wait for with one
    /// more chapter: the next chapter's end. `None` for a timer on the clock,
    /// or in the book's last chapter.
    pub fn next_chapter_end(&self) -> Option<f64> {
        let end = self.sleep.as_ref()?.chapter_end()?;
        let next = self.book.as_ref()?.timeline.chapter_range(end).1;
        (next > end).then_some(next)
    }

    /// The listener's level, as the settings hold it. The fade goes on top, so
    /// changing the level during one keeps it relative to the new level.
    pub fn set_volume(&mut self, level: f32, engine: &dyn Transport) {
        let level = level.clamp(0.0, 1.0);
        if (self.volume - level).abs() > 0.0001 {
            self.volume = level;
            self.send_gain(engine);
        }
    }

    fn set_fade(&mut self, fade: f32, engine: &dyn Transport) {
        self.fade = fade;
        self.send_gain(engine);
    }

    fn send_gain(&mut self, engine: &dyn Transport) {
        let gain = self.volume * self.fade;
        if (self.gain - gain).abs() > 0.0001 {
            self.gain = gain;
            engine.send(Command::SetVolume(gain));
        }
    }

    fn cancel_sleep(&mut self, engine: &dyn Transport) {
        self.sleep = None;
        self.set_fade(1.0, engine);
    }

    fn sleep_tick(&mut self, engine: &dyn Transport, now: Instant, notes: &mut Vec<Note>) {
        let Some(left) = self.sleep_remaining(now) else { return };
        if left > 0.0 {
            self.set_fade((left / 10.0).min(1.0) as f32, engine);
            return;
        }
        // Pause before restoring gain, and seek before reporting so the journal
        // and the next resume agree about the half-heard tail.
        engine.send(Command::Pause);
        self.paused = true;
        self.paused_at = Some((now, (self.asleep)()));
        self.seek(self.position - self.sleep_rewind, engine);
        self.report(false, false, notes);
        self.cancel_sleep(engine);
    }

    pub fn event(&mut self, event: &Event, engine: &dyn Transport, now: Instant, notes: &mut Vec<Note>) {
        if !self.active {
            return;
        }
        let Some(book) = &mut self.book else { return };
        match event {
            Event::TrackStarted { token, .. } => {
                if *token == book.files[book.file].token {
                    self.pending = false;
                    self.refreshed = false;
                    self.last_tick = now;
                } else if book.files.get(book.file + 1).is_some_and(|f| f.token == *token) {
                    book.file += 1;
                    self.position = book.timeline.book_position(book.file, engine.position());
                    self.pending = false;
                    self.next(engine);
                }
            }
            Event::Seeked { track_id, position_secs } if *track_id == book.files[book.file].id => {
                let landed = book.timeline.book_position(book.file, *position_secs);
                if (landed - self.position).abs() < 0.5 {
                    self.pending = false;
                }
            }
            Event::Ended { token, .. } if *token == book.files[book.file].token => {
                if book.file + 1 < book.files.len() {
                    let at = book.session.tracks[book.file + 1].start_offset;
                    self.play_from(at, engine);
                } else {
                    self.account_time(engine, now);
                    self.position = self.book.as_ref().unwrap().timeline.duration;
                    if self.sleep_remaining(now).is_some_and(|left| left <= 0.0) {
                        self.sleep_tick(engine, now, notes);
                        return;
                    }
                    self.cancel_sleep(engine);
                    self.report(true, true, notes);
                    self.active = false;
                    self.paused = true;
                }
            }
            // The output, not the book: the engine holds the book paused where it
            // was (or has nothing, when the device can't take its format), and
            // play tries again. Nothing about the book or its download changes.
            Event::Error { kind: kind @ (ErrorKind::Output | ErrorKind::OutputOutOfReach), message, .. } => {
                tracing::warn!("audio output: {message}");
                self.account_time(engine, now);
                if !self.paused {
                    self.paused = true;
                    self.paused_at = Some((now, (self.asleep)()));
                    self.report(false, false, notes);
                }
                // Out of reach, only a new start of Rede reaches the restarted
                // sound server; the position is saved for it.
                notes.push(Note::Error(match kind {
                    ErrorKind::OutputOutOfReach => "The sound server restarted. Close and reopen Rede to hear it again.".into(),
                    _ => "Couldn't reach the audio output. Press play to try again.".into(),
                }));
            }
            Event::Error { track_id: Some(id), message, .. } if book.files.iter().any(|f| f.id == *id) => {
                // The toast stays short; the engine's reason goes to the log so a
                // failure on someone's device can be told apart afterwards.
                tracing::warn!("playback of {id}: {message}");
                if message.contains("http 401") && !self.refreshed {
                    self.refreshed = true;
                    notes.push(Note::Refresh);
                } else {
                    self.control(Control::Stop, 0.0, engine, now, notes);
                    notes.push(Note::Error("Couldn't play this book. Try again.".into()));
                }
            }
            Event::Error { track_id: None, message, .. } => {
                tracing::warn!("audio output: {message}");
                self.control(Control::Stop, 0.0, engine, now, notes);
                notes.push(Note::Error("Couldn't open the audio output.".into()));
            }
            _ => {}
        }
    }

    pub fn refreshed(&mut self, tracks: Vec<SessionTrack>, engine: &dyn Transport) {
        let Some(book) = &mut self.book else { return };
        if tracks.len() != book.files.len() {
            return;
        }
        for (file, track) in book.files.iter_mut().zip(&tracks) {
            file.url.clone_from(&track.url);
        }
        book.session.tracks = tracks;
        self.play_from(self.position, engine);
    }
}

/// What a sleep timer needs of the clock below.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Watch {
    /// No timer is set.
    #[default]
    Off,
    Waiting,
    /// Close enough to its end to fade the volume.
    Fading,
}
impl Watch {
    /// For a timer with `left` seconds to go. It says fading a little before
    /// the ten seconds the fade takes, so a slow pulse can't miss its start.
    pub fn of(left: Option<f64>) -> Self {
        match left {
            None => Self::Off,
            Some(left) if left <= 12.0 => Self::Fading,
            Some(_) => Self::Waiting,
        }
    }
}

/// The engine event forwarder owns this clock so reporting does not depend
/// on painted frames. State changes also wake accounting across buffer holds.
pub struct ReportClock {
    state: PlayState,
    last: Instant,
    pulse: Instant,
}
impl ReportClock {
    pub fn new(now: Instant) -> Self {
        Self { state: PlayState::Stopped, last: now, pulse: now }
    }

    /// How often to look. Steady playback changes nothing that the engine
    /// doesn't send an event for, and each look wakes a phone whose screen is
    /// off; a stall and a fade need a closer eye.
    pub fn pace(state: PlayState, timer: Watch) -> Duration {
        let close = matches!(state, PlayState::Loading | PlayState::Buffering) || timer == Watch::Fading;
        Duration::from_millis(if close { 100 } else { 500 })
    }

    pub fn poll_for(&mut self, state: PlayState, now: Instant, timer: Watch) -> Option<bool> {
        let report = self.poll(state, now);
        let running = matches!(state, PlayState::Playing | PlayState::Buffering);
        if report.is_some() || ((running || timer != Watch::Off) && now.saturating_duration_since(self.pulse) >= Self::pace(state, timer)) {
            self.pulse = now;
            Some(report.unwrap_or(false))
        } else {
            None
        }
    }

    pub fn poll(&mut self, state: PlayState, now: Instant) -> Option<bool> {
        let changed = state != self.state;
        let running = matches!(state, PlayState::Playing | PlayState::Buffering);
        let was_running = matches!(self.state, PlayState::Playing | PlayState::Buffering);
        if running && !was_running {
            self.last = now;
        }
        // An intermittent stream still needs reports while it alternates
        // between audible output and buffer holds.
        let due = running && now.saturating_duration_since(self.last) >= Duration::from_secs(15);
        self.state = state;
        if due {
            self.last = now;
        }
        (changed || due).then_some(due)
    }
}

/// Repaints only while source time can move. Paused and stopped players have
/// no timer; engine and bridge events wake the app themselves.
pub struct Live(pub bool);
impl Live {
    pub fn request(&self, ctx: &egui::Context) {
        if self.0 {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
