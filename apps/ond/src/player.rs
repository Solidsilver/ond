//! Playback control: the queue and what the engine is told about it. No UI
//! here. The app supplies the engine ([`Transport`]) and a way to turn a track
//! into something playable ([`Sources`]); what the app should do in return
//! (show a notice, analyse a track, check the connection) comes back as
//! [`Note`]s.

use crate::queue::{Item, OnPlay, Queue, Source};
use accounts::AccountId;
use audio::{Command, EngineHandle, PlayState, TrackSource};
use library::Track;
use std::time::Duration;

/// What a queue action does with a set of tracks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueueAction {
    /// Play now, starting at this track.
    Play {
        start: usize,
    },
    Shuffle,
    PlayNext,
    Add,
}

/// The engine, as the player sees it.
pub trait Transport {
    fn send(&self, cmd: Command);
    fn state(&self) -> PlayState;
    fn position_secs(&self) -> f64;
    fn duration_secs(&self) -> Option<f64>;
}

impl Transport for EngineHandle {
    fn send(&self, cmd: Command) {
        EngineHandle::send(self, cmd);
    }
    fn state(&self) -> PlayState {
        self.status.state()
    }
    fn position_secs(&self) -> f64 {
        self.status.position_secs()
    }
    fn duration_secs(&self) -> Option<f64> {
        self.status.duration_secs()
    }
}

/// Where tracks play from, and who hears about them in advance.
pub trait Sources {
    /// What the engine needs to play `item` (`None`: it can't play now, e.g.
    /// offline and not downloaded). The item's uid is echoed back by the
    /// engine; `prev` / `next` are its queue neighbours on the same account.
    fn source(&self, item: &Item, prev: Option<&Track>, next: Option<&Track>) -> Option<TrackSource>;
    /// Reachable copies of the same song, in preference order. Empty for an
    /// ordinary song; keys and rows remain the source's real identities.
    fn copies(&self, _key: &crate::source::TrackKey) -> Vec<(crate::source::TrackKey, Track)> {
        Vec::new()
    }
    /// `item` is about to play (Now Playing learns its details early).
    fn announce(&self, item: &Item);
    /// The server isn't answering yet but should be soon (it's connecting):
    /// a track that needs it waits instead of being skipped.
    fn waiting(&self) -> bool {
        false
    }
    fn waiting_for(&self, _item: &Item) -> bool {
        self.waiting()
    }
}

/// Something for the app to act on.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    Notice(String),
    Error(String),
    /// Clear took this many items, and can be undone.
    Cleared(usize),
    /// Playback failed: the server may have gone away.
    Probe,
    /// A copy failed before another source was tried.
    ProbeSource(AccountId),
    /// A queue item started playing (`restart`: the engine restarted it, e.g.
    /// after a device change; it isn't a new play).
    Started {
        key: crate::source::TrackKey,
        track: Box<Track>,
        restart: bool,
    },
}

/// The engine, the sources and where notes go, for one call.
pub struct Ctx<'a> {
    pub engine: &'a dyn Transport,
    pub sources: &'a dyn Sources,
    pub notes: &'a mut Vec<Note>,
}

#[derive(Default)]
pub struct Player {
    pub queue: Queue,
    /// The queue item last sent as `SetNext`, so the engine isn't told twice.
    sent_next: Option<u64>,
    /// A seek that's been sent but not confirmed yet; shown instead of the engine position.
    pub pending_seek: Option<f64>,
    /// The queue item the engine last reported starting.
    started: Option<u64>,
    /// The current item was started because the one before it failed to
    /// open. If it fails too, playback stops instead of skipping again (the
    /// server may be gone, and every track would fail).
    skipped_failure: bool,
    /// The current item needs the server, which is still connecting: it
    /// starts once the server answers (see [`resume_held`](Self::resume_held)).
    pub held: bool,
    /// Offline, a track that can't play stops playback (with a notice)
    /// instead of being skipped.
    pub stop_on_unplayable: bool,
    /// What the engine was told to play for the current item, and for the
    /// one named next: where it plays from (a file, or the server's stream).
    pub playing_from: Option<TrackSource>,
    next_from: Option<TrackSource>,
    /// Runtime only: a new start gets a fresh attempt, never a persisted key.
    tried_copies: Vec<crate::source::TrackKey>,
    /// A gapless prefetch can fail while the current song is still playing.
    failed_next: Option<(u64, crate::source::TrackKey)>,
    /// What the last Clear took, for its Undo.
    cleared: Option<crate::queue::Cleared>,
}

impl Player {
    /// Where playback is, counting a seek not yet confirmed.
    pub fn position_secs(&self, engine: &dyn Transport) -> f64 {
        self.pending_seek.unwrap_or_else(|| engine.position_secs())
    }

    pub fn duration_secs(&self, engine: &dyn Transport) -> Option<f64> {
        engine.duration_secs().or_else(|| self.queue.current.as_ref().and_then(|c| c.track.duration_secs).map(f64::from))
    }

    /// The queue item last named to the engine as next (tests).
    #[cfg(test)]
    pub fn sent_next(&self) -> Option<u64> {
        self.sent_next
    }

    /// Forgets what the engine was told (it stopped, or the server came back
    /// and what was lined up offline can be lined up again).
    pub fn forget_next(&mut self) {
        self.sent_next = None;
    }

    /// A source signed out: stop its current track without touching another
    /// account's playback or discarding entries that can be used offline.
    pub fn suspend_account(&mut self, account: AccountId, cx: &mut Ctx<'_>) {
        if self.queue.current.as_ref().is_some_and(|i| i.key.account == account) {
            cx.engine.send(Command::Stop);
            self.playing_from = None;
            self.pending_seek = None;
            self.started = None;
            self.held = false;
        }
        self.sent_next = None;
        self.next_from = None;
        self.sync_next(cx);
    }

    pub fn remove_account(&mut self, account: AccountId, cx: &mut Ctx<'_>) {
        self.cleared = None;
        if self.queue.remove_account(account) {
            cx.engine.send(Command::Stop);
            self.playing_from = None;
            self.pending_seek = None;
            self.started = None;
            self.held = false;
            if self.queue.advance().is_some() {
                self.start_current(cx);
            }
        }
        self.sent_next = None;
        self.next_from = None;
        self.sync_next(cx);
    }

    /// Stops and empties the queue (signing out).
    pub fn reset(&mut self, cx: &mut Ctx<'_>) {
        cx.engine.send(Command::Stop);
        self.queue.clear();
        self.queue.current = None;
        self.sent_next = None;
        self.pending_seek = None;
        self.started = None;
        self.skipped_failure = false;
        self.held = false;
        self.playing_from = None;
        self.next_from = None;
        self.tried_copies.clear();
        self.failed_next = None;
    }

    /// The server answered, or is known to be away: a held item starts now
    /// (or, with the server away, is skipped or stops as when offline).
    pub fn resume_held(&mut self, cx: &mut Ctx<'_>) {
        if self.held {
            self.start_current(cx);
        }
    }

    /// The queue entry the engine just started: the current one, or the next (gapless).
    fn playing_item(&self, token: u64) -> Option<&Item> {
        [self.queue.current.as_ref(), self.queue.peek_next()].into_iter().flatten().find(|i| i.uid == token)
    }

    pub fn handle_engine(&mut self, ev: &audio::Event, cx: &mut Ctx<'_>) {
        match ev {
            audio::Event::TrackStarted { token, gapless, restart, .. } => {
                // Whatever was being sought, the engine's position is what counts now.
                self.pending_seek = None;
                self.started = Some(*token);
                self.skipped_failure = false;
                if self.next_from.as_ref().is_some_and(|s| s.token == *token) {
                    self.playing_from = self.next_from.take();
                }
                if let Some(item) = self.playing_item(*token) {
                    cx.notes.push(Note::Started { key: item.key.clone(), track: Box::new(item.track.clone()), restart: *restart });
                }
                // Matched by queue item (the token), so the same song twice in a row
                // still moves the queue along. With "repeat queue" over a single
                // item, the next item *is* the current one: a gapless start of it
                // is the next pass.
                let is_next = self.queue.peek_next().is_some_and(|n| n.uid == *token);
                let is_current = self.queue.current.as_ref().is_some_and(|c| c.uid == *token);
                if is_next && (*gapless || !is_current) {
                    // The engine moved on gaplessly; line up the track after this one.
                    self.queue.advance();
                    self.sent_next = None;
                    self.sync_next(cx);
                }
            }
            audio::Event::Seeked { .. } => self.pending_seek = None,
            // The engine ran out of queued tracks. If the queue has more (the next one
            // was named too late to play gaplessly), carry on from there. Only
            // for the current item: the user may have started another in the
            // moment between the engine draining the old one and this arriving.
            audio::Event::Ended { token, .. } => {
                if self.queue.current.as_ref().is_none_or(|c| c.uid != *token) {
                    return;
                }
                if self.queue.advance().is_some() {
                    self.start_current(cx);
                } else {
                    self.sent_next = None;
                }
            }
            // The sound output failed, not the song: the engine holds it paused
            // where it was, and play tries the output again. No other copy, no
            // skip and no server check would help.
            audio::Event::Error { kind: audio::ErrorKind::Output, track_id, message } => {
                self.pending_seek = None;
                let retry = if track_id.is_some() { " Press play to try again." } else { "" };
                cx.notes.push(Note::Error(format!("Couldn't play through the sound output ({message}).{retry}")));
            }
            // Only a new start of the app reaches the restarted sound server.
            audio::Event::Error { kind: audio::ErrorKind::OutputOutOfReach, .. } => {
                self.pending_seek = None;
                cx.notes.push(Note::Error("The sound server restarted. Quit and reopen Ond to hear it again.".into()));
            }
            audio::Event::Error { track_id, message, kind } => {
                let current = self.queue.current.as_ref().filter(|c| track_id.as_deref() == Some(crate::source::stream_name(&c.key).as_ref()));
                if *kind == audio::ErrorKind::Unavailable {
                    if let Some(account) = current.filter(|c| self.started != Some(c.uid)).map(|c| c.key.account) {
                        if self.retry_copy(cx) {
                            cx.notes.push(Note::ProbeSource(account));
                            return;
                        }
                    } else if let Some(next) = self.queue.peek_next().filter(|i| track_id.as_deref() == Some(crate::source::stream_name(&i.key).as_ref()))
                        && !cx.sources.copies(&next.key).is_empty()
                    {
                        self.failed_next = Some((next.uid, next.key.clone()));
                    }
                }
                self.pending_seek = None;
                // The current track couldn't be opened (e.g. deleted on the
                // server): carry on with the next rather than leave the queue
                // parked on it. A track that failed partway, an error not about
                // a track (the device) or a second failure in a row stops as before.
                let current = self.queue.current.as_ref().filter(|c| track_id.as_deref() == Some(crate::source::stream_name(&c.key).as_ref()));
                let skip =
                    current.filter(|c| self.started != Some(c.uid) && !self.skipped_failure && self.queue.peek_next().is_some()).map(|c| c.track.title.clone());
                let text = skip.as_ref().map_or_else(|| message.clone(), |title| format!("Skipped “{title}”: {message}"));
                cx.notes.push(Note::Error(text));
                cx.notes.push(Note::Probe);
                if skip.is_some() {
                    self.queue.advance();
                    self.start_current(cx);
                    self.skipped_failure = true;
                }
            }
            audio::Event::SignalPath(_)
            | audio::Event::Devices { .. }
            | audio::Event::ModeChanged { .. }
            | audio::Event::DeviceLost { .. }
            | audio::Event::DeviceReturned { .. }
            | audio::Event::DeviceVolume(_)
            | audio::Event::PlayingOn(_) => {}
        }
    }

    /// Starts the queue's current item from the top (or stops when there is
    /// none). Tracks that can't play (offline, not downloaded) are skipped.
    pub fn start_current(&mut self, cx: &mut Ctx<'_>) {
        self.pending_seek = None;
        self.sent_next = None;
        self.started = None;
        self.skipped_failure = false;
        self.held = false;
        self.playing_from = None;
        self.tried_copies.clear();
        if let Some((_, key)) = self.failed_next.take().filter(|(uid, _)| self.queue.current.as_ref().is_some_and(|i| i.uid == *uid)) {
            self.tried_copies.push(key);
        }
        let mut skipped = 0;
        // With "repeat queue" the queue never runs out, so give up after one
        // full pass in which nothing could play.
        let limit = self.queue.pass_len().max(1);
        loop {
            let Some(item) = &self.queue.current else {
                cx.engine.send(Command::Stop);
                break;
            };
            if skipped >= limit {
                cx.engine.send(Command::Stop);
                cx.notes.push(Note::Notice("Nothing in the queue is downloaded".to_owned()));
                return;
            }
            let prev = self.queue.history.last().filter(|i| i.key.account == item.key.account).map(|i| &i.track);
            let next = self.queue.peek_next().filter(|i| i.key.account == item.key.account).map(|i| &i.track);
            let already_failed = self.tried_copies.contains(&item.key);
            if !already_failed && let Some(src) = cx.sources.source(item, prev, next) {
                cx.sources.announce(item);
                self.playing_from = Some(src.clone());
                cx.engine.send(Command::Play(src));
                self.sync_next(cx);
                break;
            }
            if self.retry_copy(cx) {
                break;
            }
            let item = self.queue.current.as_ref().expect("current item retained");
            if cx.sources.waiting_for(item) {
                cx.engine.send(Command::Stop);
                self.held = true;
                break;
            }
            if self.stop_on_unplayable {
                cx.engine.send(Command::Stop);
                cx.notes.push(Note::Notice(format!("Paused: “{}” isn't downloaded", item.track.title)));
                break;
            }
            skipped += 1;
            self.tried_copies.clear();
            if self.queue.advance().is_none() {
                cx.engine.send(Command::Stop);
                break;
            }
        }
        if skipped > 0 {
            let text = if skipped == 1 { "Skipped 1 song that isn't downloaded".to_owned() } else { format!("Skipped {skipped} songs that aren't downloaded") };
            cx.notes.push(Note::Notice(text));
        }
    }

    /// Tries another real member of this song without advancing its queue slot.
    fn retry_copy(&mut self, cx: &mut Ctx<'_>) -> bool {
        let Some(current) = self.queue.current.as_ref() else { return false };
        if !self.tried_copies.contains(&current.key) {
            self.tried_copies.push(current.key.clone());
        }
        let mut item = current.clone();
        for (key, track) in cx.sources.copies(&current.key) {
            if self.tried_copies.contains(&key) {
                continue;
            }
            self.tried_copies.push(key.clone());
            item.key = key;
            item.track = track;
            let prev = self.queue.history.last().filter(|i| i.key.account == item.key.account).map(|i| &i.track);
            let next = self.queue.peek_next().filter(|i| i.key.account == item.key.account).map(|i| &i.track);
            if let Some(src) = cx.sources.source(&item, prev, next) {
                cx.sources.announce(&item);
                self.queue.current = Some(item);
                self.pending_seek = None;
                self.held = false;
                self.playing_from = Some(src.clone());
                self.sent_next = None;
                self.next_from = None;
                cx.engine.send(Command::Play(src));
                self.sync_next(cx);
                return true;
            }
        }
        false
    }

    /// Tells the engine what follows the current track (prefetch + gapless), if
    /// that changed. A next track that can't play isn't named; when the current
    /// one ends, `start_current` skips past it.
    pub fn sync_next(&mut self, cx: &mut Ctx<'_>) {
        if self.queue.current.is_none() {
            return;
        }
        let next = self.queue.peek_next();
        let account = next.map(|i| i.key.account);
        let current = self.queue.current.as_ref().filter(|i| Some(i.key.account) == account).map(|i| &i.track);
        let after = self.queue.upcoming.get(1).filter(|i| Some(i.key.account) == account).map(|i| &i.track);
        let source = next
            .filter(|i| self.failed_next.as_ref().is_none_or(|(uid, key)| *uid != i.uid || *key != i.key))
            .and_then(|i| cx.sources.source(i, current, after));
        // By queue item, not track: the same song queued twice is two items.
        let sent = source.as_ref().map(|s| s.token);
        if sent != self.sent_next {
            if let Some(item) = next.filter(|_| source.is_some()) {
                cx.sources.announce(item);
            }
            self.next_from = source.clone();
            cx.engine.send(Command::SetNext(source));
            self.sent_next = sent;
        }
    }

    pub fn play_pause(&mut self, cx: &mut Ctx<'_>) {
        match cx.engine.state() {
            PlayState::Playing | PlayState::Buffering | PlayState::Loading => cx.engine.send(Command::Pause),
            PlayState::Paused => cx.engine.send(Command::Resume),
            PlayState::Stopped => {
                if self.queue.current.is_some() || self.queue.advance().is_some() {
                    self.start_current(cx);
                }
            }
        }
    }

    pub fn next(&mut self, cx: &mut Ctx<'_>) {
        if self.queue.advance().is_some() {
            self.start_current(cx);
        } else {
            cx.engine.send(Command::Stop);
            self.sent_next = None;
        }
    }

    /// Restarts the track when it's past the first few seconds, else goes back one.
    pub fn previous(&mut self, cx: &mut Ctx<'_>) {
        if self.position_secs(cx.engine) > 3.0 || self.queue.history.is_empty() {
            self.seek(0.0, cx);
        } else if self.queue.back().is_some() {
            self.start_current(cx);
        }
    }

    pub fn seek(&mut self, to: f64, cx: &mut Ctx<'_>) {
        if self.queue.current.is_none() {
            return;
        }
        // A stopped engine has nothing to seek in and never confirms, so don't
        // show a position it won't reach. (The command still goes: a `Play`
        // sent just before may not have reached the engine yet.)
        if cx.engine.state() != PlayState::Stopped {
            self.pending_seek = Some(to);
        }
        cx.engine.send(Command::Seek(Duration::from_secs_f64(to)));
    }

    /// A media key, Control Center or headphone command.
    pub fn remote(&mut self, r: crate::now_playing::Remote, cx: &mut Ctx<'_>) {
        use crate::now_playing::Remote;
        let state = cx.engine.state();
        match r {
            Remote::Play if state == PlayState::Paused => cx.engine.send(Command::Resume),
            Remote::Play if state == PlayState::Stopped => self.play_pause(cx),
            Remote::Pause if !matches!(state, PlayState::Paused | PlayState::Stopped) => cx.engine.send(Command::Pause),
            Remote::Play | Remote::Pause => {}
            Remote::Toggle => self.play_pause(cx),
            Remote::Next => self.next(cx),
            Remote::Previous => self.previous(cx),
            Remote::Seek(to) => self.seek(to.max(0.0), cx),
            Remote::SkipBy(by) => {
                let end = self.duration_secs(cx.engine).unwrap_or(f64::MAX);
                let to = (self.position_secs(cx.engine) + by).clamp(0.0, end);
                self.seek(to, cx);
            }
            Remote::Raise => {}
        }
    }

    /// Applies a queue action once the tracks are known.
    pub fn queue_tracks(&mut self, account: AccountId, tracks: Vec<Track>, source: Source, action: QueueAction, cx: &mut Ctx<'_>) {
        self.enqueue(account, tracks, source, action, None, cx);
    }

    /// [`queue_tracks`](Self::queue_tracks), with what playing now does to
    /// the tracks the user added given for this once (the answer when the
    /// queue asks).
    pub fn queue_tracks_with(&mut self, account: AccountId, tracks: Vec<Track>, source: Source, action: QueueAction, on_play: OnPlay, cx: &mut Ctx<'_>) {
        self.enqueue(account, tracks, source, action, Some(on_play), cx);
    }

    /// `on_play`: `None` plays now as the queue's preference says.
    fn enqueue(&mut self, account: AccountId, tracks: Vec<Track>, source: Source, action: QueueAction, on_play: Option<OnPlay>, cx: &mut Ctx<'_>) {
        if tracks.is_empty() {
            return;
        }
        let tracks = tracks
            .into_iter()
            .map(|track| {
                let key = crate::source::identity::key(account, &track.id);
                cx.sources.copies(&key).into_iter().next().map_or(track, |(_, copy)| copy)
            })
            .collect();
        let play_now = |q: &mut Queue, tracks: Vec<Track>, start: usize, source: Source| match on_play {
            Some(on_play) => q.play_now_with(account, tracks, start, source, on_play),
            None => q.play_now(account, tracks, start, source),
        };
        match action {
            QueueAction::Play { start } => {
                play_now(&mut self.queue, tracks, start, source);
                self.start_current(cx);
            }
            QueueAction::Shuffle => {
                let mut tracks = tracks;
                shuffle(&mut tracks);
                play_now(&mut self.queue, tracks, 0, source);
                self.start_current(cx);
            }
            QueueAction::PlayNext => {
                self.queue.play_next(account, tracks);
                self.sync_next(cx);
            }
            QueueAction::Add => {
                self.queue.add(account, tracks);
                self.sync_next(cx);
            }
        }
    }
}

/// A change to the queue itself, from the queue column or its keys.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueueEdit {
    JumpTo(u64),
    Replay(u64),
    Remove(u64),
    Move(u64, usize),
    /// One step earlier (-1) or later (+1).
    MoveBy(u64, isize),
    Clear,
    /// Put back what the last Clear took, if the queue hasn't moved on.
    UndoClear,
    SetEnd(crate::queue::EndAction),
    /// Brings what the user added, split into groups, together.
    GatherAdded,
}

impl Player {
    /// Applies `edit` and tells the engine what changed. `selected` is the
    /// queue column's selection: when the selected item is removed it moves to
    /// a neighbour, so ⌫ can be pressed again.
    pub fn edit(&mut self, edit: QueueEdit, selected: &mut Option<u64>, cx: &mut Ctx<'_>) {
        let q = &mut self.queue;
        match edit {
            QueueEdit::JumpTo(uid) => {
                if q.jump_to(uid) {
                    self.start_current(cx);
                }
                return;
            }
            QueueEdit::Replay(uid) => {
                if q.replay(uid) {
                    self.start_current(cx);
                }
                return;
            }
            QueueEdit::Remove(uid) if *selected == Some(uid) => {
                let at = q.position(uid).unwrap_or(0);
                q.remove(uid);
                *selected = q.upcoming.get(at).or(q.upcoming.last()).map(|i| i.uid);
            }
            QueueEdit::Remove(uid) => {
                q.remove(uid);
            }
            QueueEdit::Move(uid, to) => {
                q.move_to(uid, to);
            }
            QueueEdit::MoveBy(uid, delta) => {
                q.move_by(uid, delta);
            }
            QueueEdit::Clear => {
                self.cleared = q.clear();
                if let Some(c) = &self.cleared {
                    cx.notes.push(Note::Cleared(c.removed));
                }
            }
            QueueEdit::UndoClear => {
                if !self.cleared.take().is_some_and(|c| q.undo_clear(c)) {
                    cx.notes.push(Note::Notice("The queue has changed since, so Clear can't be undone".into()));
                }
            }
            QueueEdit::SetEnd(end) => q.end = end,
            QueueEdit::GatherAdded => q.gather_added(),
        }
        self.sync_next(cx);
    }
}

/// Fisher–Yates with a clock-seeded xorshift (no need for a crypto RNG here).
pub fn shuffle<T>(v: &mut [T]) {
    let mut s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0x9E37_79B9, |d| d.as_nanos() as u64) | 1;
    for i in (1..v.len()).rev() {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        v.swap(i, (s % (i as u64 + 1)) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashSet;

    /// Records what the engine was told; its state is whatever the test sets.
    #[derive(Default)]
    struct FakeEngine {
        sent: RefCell<Vec<Command>>,
        state: std::cell::Cell<Option<PlayState>>,
        position: std::cell::Cell<f64>,
    }

    impl Transport for FakeEngine {
        fn send(&self, cmd: Command) {
            self.sent.borrow_mut().push(cmd);
        }
        fn state(&self) -> PlayState {
            self.state.get().unwrap_or(PlayState::Stopped)
        }
        fn position_secs(&self) -> f64 {
            self.position.get()
        }
        fn duration_secs(&self) -> Option<f64> {
            None
        }
    }

    impl FakeEngine {
        /// The track ids of every `Play` sent, in order.
        fn played(&self) -> Vec<String> {
            self.sent.borrow().iter().filter_map(|c| if let Command::Play(s) = c { Some(s.id.clone()) } else { None }).collect()
        }
        fn last_next(&self) -> Option<Option<String>> {
            self.sent.borrow().iter().rev().find_map(|c| if let Command::SetNext(s) = c { Some(s.as_ref().map(|s| s.id.clone())) } else { None })
        }
        fn stopped(&self) -> bool {
            matches!(self.sent.borrow().last(), Some(Command::Stop))
        }
    }

    /// Every track plays except those listed (as if offline, not downloaded).
    #[derive(Default)]
    struct FakeSources {
        unplayable: HashSet<String>,
        copies: std::collections::HashMap<String, Vec<Track>>,
        /// As if connecting: the server should answer soon.
        waiting: bool,
    }

    impl Sources for FakeSources {
        fn source(&self, item: &Item, _: Option<&Track>, _: Option<&Track>) -> Option<TrackSource> {
            let track = &item.track;
            let token = item.uid;
            (!self.unplayable.contains(&track.id)).then(|| TrackSource {
                id: track.id.clone(),
                url: format!("test://{}", track.id),
                suffix: None,
                replay_gain: Default::default(),
                album_context: false,
                transcode: None,
                token,
            })
        }
        fn copies(&self, key: &crate::source::TrackKey) -> Vec<(crate::source::TrackKey, Track)> {
            self.copies.get(&key.item).into_iter().flatten().map(|track| (crate::source::identity::key(key.account, &track.id), track.clone())).collect()
        }
        fn announce(&self, _: &Item) {}
        fn waiting(&self) -> bool {
            self.waiting
        }
    }

    fn track(id: &str) -> Track {
        Track { duration_secs: Some(200), suffix: Some("flac".into()), ..crate::test_tracks::track(id, "al", id) }
    }

    fn tracks(ids: &[&str]) -> Vec<Track> {
        ids.iter().map(|i| track(i)).collect()
    }

    fn source() -> Source {
        Source::Album { id: "al".into(), name: "Album".into() }
    }

    struct Rig {
        player: Player,
        engine: FakeEngine,
        sources: FakeSources,
        notes: Vec<Note>,
    }

    impl Rig {
        fn new() -> Self {
            Self { player: Player::default(), engine: FakeEngine::default(), sources: FakeSources::default(), notes: Vec::new() }
        }
        fn run<R>(&mut self, f: impl FnOnce(&mut Player, &mut Ctx<'_>) -> R) -> R {
            let mut cx = Ctx { engine: &self.engine, sources: &self.sources, notes: &mut self.notes };
            f(&mut self.player, &mut cx)
        }
        fn started(&mut self, token: u64, gapless: bool) {
            let format = audio::StreamFormat { sample_rate: 44_100, channels: 2, bits_per_sample: Some(16) };
            let ev = audio::Event::TrackStarted { track_id: String::new(), token, format, gapless, restart: false };
            self.run(|p, cx| p.handle_engine(&ev, cx));
        }
        fn uid_of(&self, id: &str) -> u64 {
            let q = &self.player.queue;
            q.current.iter().chain(q.upcoming.iter()).find(|i| i.track.id == id).map(|i| i.uid).unwrap()
        }
        /// The engine's word that `id`, a current or upcoming item, played out.
        fn ended(&self, id: &str) -> audio::Event {
            audio::Event::Ended { track_id: id.into(), token: self.uid_of(id) }
        }
    }

    #[test]
    fn play_now_starts_the_first_and_lines_up_the_second() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b", "c"]), source(), QueueAction::Play { start: 0 }, cx));
        assert_eq!(r.engine.played(), ["a"]);
        assert_eq!(r.engine.last_next(), Some(Some("b".into())));
    }

    #[test]
    fn a_gapless_start_advances_the_queue_and_lines_up_the_next() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b", "c"]), source(), QueueAction::Play { start: 0 }, cx));
        let b = r.uid_of("b");
        r.started(b, true);
        assert_eq!(r.player.queue.current.as_ref().unwrap().track.id, "b");
        assert_eq!(r.engine.last_next(), Some(Some("c".into())));
        assert!(matches!(r.notes.last(), Some(Note::Started { track, restart: false, .. }) if track.id == "b"));
    }

    #[test]
    fn the_same_song_twice_still_moves_along() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        let second = r.player.queue.upcoming[0].uid;
        r.started(second, true);
        assert_eq!(r.player.queue.current.as_ref().unwrap().uid, second);
        assert_eq!(r.engine.last_next(), Some(Some("b".into())));
    }

    #[test]
    fn songs_that_cannot_play_are_skipped_with_a_notice() {
        let mut r = Rig::new();
        r.sources.unplayable = ["a".to_owned(), "b".to_owned()].into();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b", "c"]), source(), QueueAction::Play { start: 0 }, cx));
        assert_eq!(r.engine.played(), ["c"]);
        assert_eq!(r.notes, [Note::Notice("Skipped 2 songs that aren't downloaded".into())]);
    }

    #[test]
    fn a_next_that_cannot_play_is_not_named() {
        let mut r = Rig::new();
        r.sources.unplayable = ["b".to_owned()].into();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        assert!(matches!(r.engine.last_next(), None | Some(None)), "the engine never hears of b");
        assert_eq!(r.player.sent_next(), None);
    }

    #[test]
    fn repeat_with_nothing_playable_stops_after_one_pass() {
        let mut r = Rig::new();
        r.player.queue.end = crate::queue::EndAction::RepeatQueue;
        r.sources.unplayable = ["a".to_owned(), "b".to_owned()].into();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        assert!(r.engine.played().is_empty());
        assert!(r.engine.stopped());
        assert!(r.notes.contains(&Note::Notice("Nothing in the queue is downloaded".into())));
    }

    #[test]
    fn a_track_needing_the_server_waits_while_it_connects() {
        let mut r = Rig::new();
        r.sources.unplayable = ["a".to_owned()].into();
        r.sources.waiting = true;
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        assert!(r.engine.played().is_empty() && r.player.held);
        assert!(r.notes.is_empty(), "nothing said yet");
        // The server answered: it plays.
        r.sources = FakeSources::default();
        r.run(|p, cx| p.resume_held(cx));
        assert_eq!(r.engine.played(), ["a"]);
        assert!(!r.player.held);
        // Nothing held: nothing starts again.
        r.run(|p, cx| p.resume_held(cx));
        assert_eq!(r.engine.played(), ["a"]);
    }

    #[test]
    fn a_held_track_is_skipped_when_the_server_is_away() {
        let mut r = Rig::new();
        r.sources.unplayable = ["a".to_owned()].into();
        r.sources.waiting = true;
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        r.sources.waiting = false;
        r.run(|p, cx| p.resume_held(cx));
        assert_eq!(r.engine.played(), ["b"]);
        assert!(r.notes.contains(&Note::Notice("Skipped 1 song that isn't downloaded".into())));
    }

    #[test]
    fn offline_it_can_stop_on_a_track_instead_of_skipping() {
        let mut r = Rig::new();
        r.player.stop_on_unplayable = true;
        r.sources.unplayable = ["b".to_owned()].into();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b", "c"]), source(), QueueAction::Play { start: 0 }, cx));
        let ended = r.ended("a");
        r.run(|p, cx| p.handle_engine(&ended, cx));
        assert_eq!(r.engine.played(), ["a"]);
        assert!(r.engine.stopped());
        assert_eq!(r.player.queue.current.as_ref().map(|c| c.track.id.as_str()), Some("b"), "stays on it");
        assert!(r.notes.contains(&Note::Notice("Paused: “b” isn't downloaded".into())));
    }

    #[test]
    fn it_knows_where_the_playing_track_comes_from_also_after_a_gapless_move() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        assert_eq!(r.player.playing_from.as_ref().map(|s| s.url.as_str()), Some("test://a"));
        let b = r.uid_of("b");
        r.started(b, true);
        assert_eq!(r.player.playing_from.as_ref().map(|s| s.url.as_str()), Some("test://b"));
    }

    #[test]
    fn ended_carries_on_with_the_queue_or_stops() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        let ended = r.ended("a");
        r.run(|p, cx| p.handle_engine(&ended, cx));
        assert_eq!(r.engine.played(), ["a", "b"]);
        let ended = r.ended("b");
        r.run(|p, cx| p.handle_engine(&ended, cx));
        assert_eq!(r.engine.played(), ["a", "b"], "nothing after the last");
        assert!(r.player.queue.current.is_none());
    }

    #[test]
    fn an_end_of_a_track_no_longer_playing_does_not_move_the_queue() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        let stale = r.ended("a");
        // The user picks something else before the engine's word on `a` is read.
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["x", "y"]), source(), QueueAction::Play { start: 0 }, cx));
        r.run(|p, cx| p.handle_engine(&stale, cx));
        assert_eq!(r.engine.played(), ["a", "x"]);
        assert_eq!(r.player.queue.current.as_ref().map(|c| c.track.id.as_str()), Some("x"), "still on what was picked");
        assert_eq!(r.player.sent_next(), Some(r.uid_of("y")), "and y is still lined up");
        // The new track's own end still carries on.
        let ended = r.ended("x");
        r.run(|p, cx| p.handle_engine(&ended, cx));
        assert_eq!(r.engine.played(), ["a", "x", "y"]);
    }

    #[test]
    fn previous_restarts_after_three_seconds_else_goes_back() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        r.run(|p, cx| p.next(cx));
        r.engine.state.set(Some(PlayState::Playing));
        r.engine.position.set(10.0);
        r.run(|p, cx| p.previous(cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Seek(d)) if d.is_zero()));
        assert_eq!(r.player.pending_seek, Some(0.0));
        r.engine.position.set(1.0);
        r.player.pending_seek = None;
        r.run(|p, cx| p.previous(cx));
        assert_eq!(r.engine.played(), ["a", "b", "a"]);
    }

    #[test]
    fn previous_on_the_first_track_restarts_it_even_early_on() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        r.engine.state.set(Some(PlayState::Playing));
        r.engine.position.set(1.0);
        r.run(|p, cx| p.previous(cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Seek(d)) if d.is_zero()));
        assert_eq!(r.engine.played(), ["a"], "nothing to go back to");
        assert_eq!(r.player.queue.current.as_ref().map(|c| c.track.id.as_str()), Some("a"));
    }

    #[test]
    fn reset_stops_and_forgets_everything() {
        let mut r = Rig::new();
        r.sources.unplayable = ["a".to_owned()].into();
        r.sources.waiting = true;
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        assert!(r.player.held);
        r.player.pending_seek = Some(5.0);
        r.run(|p, cx| p.reset(cx));
        assert!(r.engine.stopped());
        assert!(r.player.queue.current.is_none() && r.player.queue.upcoming.is_empty());
        assert!(!r.player.held && r.player.pending_seek.is_none() && r.player.playing_from.is_none());
        assert_eq!(r.player.sent_next(), None);
        // Nothing held comes back when the server answers.
        r.sources = FakeSources::default();
        r.run(|p, cx| p.resume_held(cx));
        assert!(r.engine.played().is_empty());
    }

    #[test]
    fn with_nothing_playing_queue_edits_tell_the_engine_nothing() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Add, cx));
        let mut sel = None;
        r.run(|p, cx| p.edit(QueueEdit::Clear, &mut sel, cx));
        assert!(r.player.queue.current.is_none());
        assert!(r.engine.sent.borrow().is_empty(), "no next named with no current track");
        assert_eq!(r.player.sent_next(), None);
    }

    #[test]
    fn play_pause_follows_the_engine_state() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a"]), source(), QueueAction::Add, cx));
        r.run(|p, cx| p.play_pause(cx));
        assert_eq!(r.engine.played(), ["a"], "stopped with a queue: starts it");
        r.engine.state.set(Some(PlayState::Playing));
        r.run(|p, cx| p.play_pause(cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Pause)));
        r.engine.state.set(Some(PlayState::Paused));
        r.run(|p, cx| p.play_pause(cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Resume)));
    }

    #[test]
    fn engine_errors_become_an_error_and_a_probe() {
        let mut r = Rig::new();
        r.player.pending_seek = Some(3.0);
        let ev = audio::Event::Error { kind: audio::ErrorKind::Other, track_id: None, message: "boom".into() };
        r.run(|p, cx| p.handle_engine(&ev, cx));
        assert_eq!(r.notes, [Note::Error("boom".into()), Note::Probe]);
        assert_eq!(r.player.pending_seek, None);
    }

    #[test]
    fn a_seek_while_stopped_holds_no_position() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Add, cx));
        r.player.queue.advance();
        assert!(r.player.queue.current.is_some(), "a current item, but nothing playing (offline, or after an error)");
        r.run(|p, cx| p.seek(30.0, cx));
        assert_eq!(r.player.pending_seek, None, "the engine won't confirm it, so it would show for good");
        assert_eq!(r.player.position_secs(&r.engine), 0.0);
        r.run(|p, cx| p.remote(crate::now_playing::Remote::SkipBy(15.0), cx));
        assert_eq!(r.player.pending_seek, None);
    }

    #[test]
    fn a_seek_shows_until_the_engine_confirms_it_or_starts_a_track() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        r.engine.state.set(Some(PlayState::Playing));
        r.run(|p, cx| p.seek(42.0, cx));
        assert_eq!(r.player.pending_seek, Some(42.0));
        assert_eq!(r.player.position_secs(&r.engine), 42.0);
        let seeked = audio::Event::Seeked { track_id: "a".into(), position_secs: 42.0 };
        r.run(|p, cx| p.handle_engine(&seeked, cx));
        assert_eq!(r.player.pending_seek, None);
        // The engine started the track over instead (a seek it couldn't serve in place).
        r.run(|p, cx| p.seek(50.0, cx));
        let a = r.uid_of("a");
        let ev = audio::Event::TrackStarted {
            track_id: "a".into(),
            token: a,
            format: audio::StreamFormat { sample_rate: 44_100, channels: 2, bits_per_sample: Some(16) },
            gapless: false,
            restart: true,
        };
        r.run(|p, cx| p.handle_engine(&ev, cx));
        assert_eq!(r.player.pending_seek, None);
    }

    #[test]
    fn queue_edits_keep_the_engine_s_next_up_to_date() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b", "c", "d"]), source(), QueueAction::Play { start: 0 }, cx));
        let (b, c, d) = (r.uid_of("b"), r.uid_of("c"), r.uid_of("d"));
        let mut sel = None;
        r.run(|p, cx| p.edit(QueueEdit::Remove(b), &mut sel, cx));
        assert_eq!(r.engine.last_next(), Some(Some("c".into())));
        assert_eq!(r.player.sent_next(), Some(c));
        r.run(|p, cx| p.edit(QueueEdit::Move(d, 0), &mut sel, cx));
        assert_eq!(r.engine.last_next(), Some(Some("d".into())));
        r.run(|p, cx| p.edit(QueueEdit::MoveBy(d, 1), &mut sel, cx));
        assert_eq!(r.engine.last_next(), Some(Some("c".into())));
        assert_eq!(r.player.sent_next(), Some(c));
        // Repeat with one item left: the next after the last is the first again.
        r.run(|p, cx| p.edit(QueueEdit::Clear, &mut sel, cx));
        assert_eq!(r.engine.last_next(), Some(None));
        assert_eq!(r.player.sent_next(), None);
        r.run(|p, cx| p.edit(QueueEdit::SetEnd(crate::queue::EndAction::RepeatQueue), &mut sel, cx));
        assert_eq!(r.engine.last_next(), Some(Some("a".into())));
        assert!(r.player.sent_next().is_some());
    }

    #[test]
    fn jump_and_replay_start_over_and_line_up_afresh() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b", "c", "d"]), source(), QueueAction::Play { start: 0 }, cx));
        let (a, c, d) = (r.uid_of("a"), r.uid_of("c"), r.uid_of("d"));
        let nexts = |r: &Rig| r.engine.sent.borrow().iter().filter(|c| matches!(c, Command::SetNext(Some(s)) if s.id == "d")).count();
        let mut sel = None;
        r.run(|p, cx| p.edit(QueueEdit::JumpTo(c), &mut sel, cx));
        assert_eq!(r.engine.played(), ["a", "c"]);
        assert_eq!(r.player.sent_next(), Some(d));
        assert_eq!(nexts(&r), 1);
        // A new Play: the engine is told d again, though it was the last next.
        r.run(|p, cx| p.edit(QueueEdit::Replay(a), &mut sel, cx));
        assert_eq!(r.engine.played(), ["a", "c", "a"]);
        assert_eq!(r.player.sent_next(), Some(d));
        assert_eq!(nexts(&r), 2);
    }

    #[test]
    fn remote_commands_map_onto_the_player() {
        use crate::now_playing::Remote;
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Add, cx));
        r.run(|p, cx| p.remote(Remote::Pause, cx));
        assert!(r.engine.sent.borrow().iter().all(|c| !matches!(c, Command::Pause)), "stopped: nothing to pause");
        r.run(|p, cx| p.remote(Remote::Play, cx));
        assert_eq!(r.engine.played(), ["a"], "stopped: Play starts the queue");
        r.engine.state.set(Some(PlayState::Playing));
        r.run(|p, cx| p.remote(Remote::Play, cx));
        assert_eq!(r.engine.played(), ["a"], "already playing");
        r.run(|p, cx| p.remote(Remote::Pause, cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Pause)));
        r.engine.state.set(Some(PlayState::Paused));
        r.run(|p, cx| p.remote(Remote::Play, cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Resume)));
        r.run(|p, cx| p.remote(Remote::Toggle, cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Resume)));
        r.engine.state.set(Some(PlayState::Playing));
        r.engine.position.set(100.0);
        r.run(|p, cx| p.remote(Remote::SkipBy(-150.0), cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Seek(d)) if d.is_zero()), "clamped at the start");
        r.player.pending_seek = None;
        r.run(|p, cx| p.remote(Remote::SkipBy(500.0), cx));
        assert_eq!(r.player.pending_seek, Some(200.0), "clamped at the track's length");
        r.run(|p, cx| p.remote(Remote::Seek(-5.0), cx));
        assert_eq!(r.player.pending_seek, Some(0.0));
        r.run(|p, cx| p.remote(Remote::Next, cx));
        assert_eq!(r.engine.played(), ["a", "b"]);
        r.engine.position.set(1.0);
        r.player.pending_seek = None;
        r.run(|p, cx| p.remote(Remote::Previous, cx));
        assert_eq!(r.engine.played(), ["a", "b", "a"]);
    }

    fn error(id: Option<&str>) -> audio::Event {
        audio::Event::Error { kind: audio::ErrorKind::Unavailable, track_id: id.map(|id| crate::test_tracks::key(id).to_string()), message: "not found".into() }
    }

    #[test]
    fn a_track_that_cannot_be_opened_is_skipped() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b", "c"]), source(), QueueAction::Play { start: 0 }, cx));
        r.run(|p, cx| p.handle_engine(&error(Some("a")), cx));
        assert_eq!(r.engine.played(), ["a", "b"]);
        assert_eq!(r.player.queue.current.as_ref().unwrap().track.id, "b");
        assert_eq!(r.notes, [Note::Error("Skipped “a”: not found".into()), Note::Probe]);
        // b starts and ends; then c, the last, fails to open: nothing to skip to, so it stays current.
        let b = r.uid_of("b");
        r.started(b, false);
        let ended = r.ended("b");
        r.run(|p, cx| p.handle_engine(&ended, cx));
        r.run(|p, cx| p.handle_engine(&error(Some("c")), cx));
        assert_eq!(r.engine.played(), ["a", "b", "c"]);
        assert_eq!(r.player.queue.current.as_ref().unwrap().track.id, "c", "the last one stays current");
    }

    #[test]
    fn a_second_failure_in_a_row_stops() {
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b", "c"]), source(), QueueAction::Play { start: 0 }, cx));
        r.run(|p, cx| p.handle_engine(&error(Some("a")), cx));
        r.run(|p, cx| p.handle_engine(&error(Some("b")), cx));
        assert_eq!(r.engine.played(), ["a", "b"], "the server may be gone: no run through the whole queue");
        assert_eq!(r.player.queue.current.as_ref().unwrap().track.id, "b");
        assert!(r.notes.ends_with(&[Note::Error("not found".into()), Note::Probe]));
    }

    #[test]
    fn errors_that_are_not_a_track_failing_to_open_stop_as_before() {
        // Not about a track (the device).
        let mut r = Rig::new();
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        r.run(|p, cx| p.handle_engine(&error(None), cx));
        assert_eq!(r.engine.played(), ["a"]);
        // Partway through a track that had started (e.g. the connection dropped).
        let a = r.uid_of("a");
        r.started(a, false);
        r.run(|p, cx| p.handle_engine(&error(Some("a")), cx));
        assert_eq!(r.engine.played(), ["a"]);
        // About a later track: the current one plays out.
        r.run(|p, cx| p.handle_engine(&error(Some("b")), cx));
        assert_eq!(r.engine.played(), ["a"]);
        assert_eq!(r.player.queue.current.as_ref().unwrap().track.id, "a");
    }
    fn match_copies(r: &mut Rig, ids: &[&str]) {
        for id in ids {
            r.sources.copies.insert((*id).to_owned(), tracks(ids));
        }
    }

    #[test]
    fn a_failed_copy_retries_the_song_in_the_same_slot_before_skipping() {
        let mut r = Rig::new();
        match_copies(&mut r, &["a", "copy"]);
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "next"]), source(), QueueAction::Play { start: 0 }, cx));
        let uid = r.uid_of("a");
        r.run(|p, cx| p.handle_engine(&error(Some("a")), cx));
        assert_eq!(r.engine.played(), ["a", "copy"]);
        assert_eq!(r.player.queue.current.as_ref().unwrap().uid, uid);
        assert!(r.player.queue.history.is_empty());
        r.run(|p, cx| p.handle_engine(&error(Some("copy")), cx));
        assert_eq!(r.engine.played(), ["a", "copy", "next"]);
        assert_eq!(r.player.queue.history.len(), 1);
    }

    #[test]
    fn exhausting_copies_does_not_loop_and_a_new_attempt_gets_its_own_budget() {
        let mut r = Rig::new();
        match_copies(&mut r, &["a", "copy"]);
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a"]), source(), QueueAction::Play { start: 0 }, cx));
        for id in ["a", "copy", "copy"] {
            r.run(|p, cx| p.handle_engine(&error(Some(id)), cx));
        }
        assert_eq!(r.engine.played(), ["a", "copy"]);
        r.run(|p, cx| p.start_current(cx));
        r.run(|p, cx| p.handle_engine(&error(Some("copy")), cx));
        r.run(|p, cx| p.handle_engine(&error(Some("a")), cx));
        assert_eq!(r.engine.played(), ["a", "copy", "copy", "a"]);
    }

    #[test]
    fn an_output_failure_keeps_the_song_without_a_skip_another_copy_or_a_server_check() {
        let mut r = Rig::new();
        match_copies(&mut r, &["a", "copy"]);
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a", "b"]), source(), QueueAction::Play { start: 0 }, cx));
        let lost = audio::Event::Error {
            kind: audio::ErrorKind::Output,
            track_id: Some(crate::test_tracks::key("a").to_string()),
            message: "audio device: connection refused".into(),
        };
        r.run(|p, cx| p.handle_engine(&lost, cx));
        assert_eq!(r.engine.played(), ["a"], "not skipped, and no other copy");
        assert_eq!(r.player.queue.current.as_ref().map(|i| i.track.id.as_str()), Some("a"));
        assert!(matches!(r.notes.as_slice(), [Note::Error(text)] if text.contains("sound output") && text.contains("play")), "{:?}", r.notes);
        // The engine holds it paused: play asks it to try the output again.
        r.engine.state.set(Some(PlayState::Paused));
        r.run(|p, cx| p.play_pause(cx));
        assert!(matches!(r.engine.sent.borrow().last(), Some(Command::Resume)));
    }

    #[test]
    fn decode_errors_and_failures_after_start_do_not_switch_copies() {
        let mut r = Rig::new();
        match_copies(&mut r, &["a", "copy"]);
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a"]), source(), QueueAction::Play { start: 0 }, cx));
        let decode =
            audio::Event::Error { kind: audio::ErrorKind::Other, track_id: Some(crate::test_tracks::key("a").to_string()), message: "bad file".into() };
        r.run(|p, cx| p.handle_engine(&decode, cx));
        assert_eq!(r.engine.played(), ["a"]);
        r.started(r.uid_of("a"), false);
        r.run(|p, cx| p.handle_engine(&error(Some("a")), cx));
        assert_eq!(r.engine.played(), ["a"]);
    }

    #[test]
    fn a_copy_that_goes_offline_while_queued_is_replaced_when_it_starts() {
        let mut r = Rig::new();
        match_copies(&mut r, &["a", "copy"]);
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["a"]), source(), QueueAction::Add, cx));
        r.sources.unplayable.insert("a".into());
        r.run(|p, cx| p.play_pause(cx));
        assert_eq!(r.engine.played(), ["copy"]);
        assert!(r.player.queue.history.is_empty());
    }

    #[test]
    fn a_failed_gapless_prefetch_is_not_retried_when_the_song_becomes_current() {
        let mut r = Rig::new();
        match_copies(&mut r, &["a", "copy"]);
        r.run(|p, cx| p.queue_tracks(crate::test_tracks::account(), tracks(&["before", "a"]), source(), QueueAction::Play { start: 0 }, cx));
        r.started(r.uid_of("before"), false);
        r.run(|p, cx| p.handle_engine(&error(Some("a")), cx));
        // An unrelated queue edit must not prepare the failed stream again.
        r.run(|p, cx| p.sync_next(cx));
        assert_eq!(r.engine.last_next(), Some(None));
        let ended = r.ended("before");
        r.run(|p, cx| p.handle_engine(&ended, cx));
        assert_eq!(r.engine.played(), ["before", "copy"]);
    }
}
