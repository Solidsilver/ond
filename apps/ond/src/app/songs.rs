//! Songs: every synced track as a sortable table. Only visible rows are laid
//! out; the sorted order is cached until the tracks or the sort change.
//!
//! Rows act like the album page's: double-click (or ⏎) plays the track's
//! album from that track, ⌥⏎ plays next, ⇧⏎ adds, right-click has the rest.

use super::table::{Head, Width};
use super::track_row::{Lead, TrackRow, col, length, title_font};
use super::view_ctx::ViewCtx;
use super::virtual_list::VirtualList;
use super::{Action, Focus, QueueAction};
use crate::favorites::StarKind;
use crate::icons::{self, Icon};
use crate::memo::Memo;
use crate::queue::Source;
use crate::theme::Tokens;
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};
use library::{Track, fold};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

const ROW_H: f32 = 32.0;
const HEART_W: f32 = 24.0;
const TIME_W: f32 = 56.0;
const FORMAT_W: f32 = 96.0;
/// The widest the table grows. Past it a short title sits a gulf away from
/// its artist; the table stops, and the rail (when shown) keeps the edge.
const TABLE_MAX_W: f32 = 1280.0;
/// Width of the inline filter field in the Songs header.
const FILTER_W: f32 = 180.0;

/// A Songs column, to sort by. Sorted by artist at first (not by title, the
/// first column): ties fall back to album order, so the list starts out as
/// each artist's albums, intact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Column {
    Title,
    #[default]
    Artist,
    Album,
    Time,
    Format,
}

impl Column {
    const ALL: [Column; 5] = [Column::Title, Column::Artist, Column::Album, Column::Time, Column::Format];

    fn label(self) -> &'static str {
        match self {
            Column::Title => "Title",
            Column::Artist => "Artist",
            Column::Album => "Album",
            Column::Time => "Time",
            Column::Format => "Format",
        }
    }
}

#[derive(Default)]
pub struct SongsView {
    pub sort: Column,
    pub descending: bool,
    /// Inline quick-filter text (matches folded title, artist, or album).
    pub filter: String,
    /// Folded sort keys, per (tracks, albums) version: built once, reused by
    /// every column.
    keys: Memo<(u64, u64), SortKeys>,
    /// Indices into `Data::tracks.all`, sorted and filtered; per versions, sort and query.
    order: Memo<(u64, u64, Column, bool, String), Vec<usize>>,
    /// Where each letter starts in that order, for the alphabet rail.
    marks: Memo<(u64, u64, Column, bool, String), super::alpha::Marks>,
    pub selected: Option<usize>,
    /// The keys just moved the selection: bring it into view, once (every
    /// frame would pin it there and fight the scroll wheel).
    scroll_to_selected: bool,
}

/// Each track's text folded for sorting (case and accents ignored), computed
/// once so changing the sort column only compares.
pub struct SortKeys {
    title: Vec<String>,
    artist: Vec<String>,
    album: Vec<String>,
}

impl SortKeys {
    pub fn new(tracks: &[Track], album_names: &dyn Fn(&str) -> String) -> Self {
        let mut names: HashMap<&str, String> = HashMap::new();
        let album = tracks.iter().map(|t| names.entry(t.album_id.as_str()).or_insert_with(|| fold(&album_names(&t.album_id))).clone()).collect();
        Self { title: tracks.iter().map(|t| fold(&t.title)).collect(), artist: tracks.iter().map(|t| fold(t.artist.as_deref().unwrap_or(""))).collect(), album }
    }
}

/// Sorted indices into `tracks` (folding the keys first).
#[cfg(test)]
pub fn sort_order(tracks: &[Track], album_names: &dyn Fn(&str) -> String, by: Column, descending: bool) -> Vec<usize> {
    sort_with(tracks, &SortKeys::new(tracks, album_names), by, descending)
}

/// Sorted indices into `tracks`. Ties fall back to album order (album, disc,
/// track), so sorting by artist lists each album intact.
pub fn sort_with(tracks: &[Track], keys: &SortKeys, by: Column, descending: bool) -> Vec<usize> {
    let album_order = |a: usize, b: usize| -> Ordering {
        let (x, y) = (&tracks[a], &tracks[b]);
        keys.album[a]
            .cmp(&keys.album[b])
            .then_with(|| x.album_id.cmp(&y.album_id))
            .then_with(|| x.disc.unwrap_or(1).cmp(&y.disc.unwrap_or(1)))
            .then_with(|| x.track.unwrap_or(0).cmp(&y.track.unwrap_or(0)))
    };
    let quality = |t: &Track| (t.bit_depth.unwrap_or(0), t.sample_rate.unwrap_or(0));
    let mut idx: Vec<usize> = (0..tracks.len()).collect();
    match by {
        Column::Title => idx.sort_by(|&a, &b| keys.title[a].cmp(&keys.title[b]).then_with(|| album_order(a, b))),
        Column::Artist => idx.sort_by(|&a, &b| keys.artist[a].cmp(&keys.artist[b]).then_with(|| album_order(a, b))),
        Column::Album => idx.sort_by(|&a, &b| album_order(a, b)),
        Column::Time => idx.sort_by(|&a, &b| tracks[a].duration_secs.unwrap_or(0).cmp(&tracks[b].duration_secs.unwrap_or(0)).then_with(|| album_order(a, b))),
        // Best quality first when descending: depth, then rate.
        Column::Format => idx.sort_by(|&a, &b| quality(&tracks[a]).cmp(&quality(&tracks[b])).then_with(|| album_order(a, b))),
    }
    if descending {
        idx.reverse();
    }
    idx
}

impl ViewCtx<'_> {
    fn sort_keys(&mut self) -> Arc<SortKeys> {
        let data = &self.data;
        self.ui.songs.keys.get((data.tracks_version, data.version), || {
            let names = |id: &str| data.album(id).map(|a| a.name.clone()).unwrap_or_default();
            SortKeys::new(&data.tracks.all, &names)
        })
    }

    pub(super) fn songs_order(&mut self) -> Arc<Vec<usize>> {
        let keys = self.sort_keys();
        let data = &self.data;
        let (sort, descending) = (self.ui.songs.sort, self.ui.songs.descending);
        let query = fold(self.ui.songs.filter.trim());
        self.ui.songs.order.get((data.tracks_version, data.version, sort, descending, query.clone()), || {
            let mut idx = sort_with(&data.tracks.all, &keys, sort, descending);
            if !query.is_empty() {
                idx.retain(|&i| keys.title[i].contains(&query) || keys.artist[i].contains(&query) || keys.album[i].contains(&query));
            }
            idx
        })
    }

    /// Where each letter starts in `order`, sorted by a name column; `None`
    /// sorted by time or format, or with the rail off.
    fn songs_marks(&mut self, order: &[usize]) -> Option<Arc<super::alpha::Marks>> {
        let (sort, descending) = (self.ui.songs.sort, self.ui.songs.descending);
        if !self.ui.prefs.alpha_rail || matches!(sort, Column::Time | Column::Format) {
            return None;
        }
        let keys = self.sort_keys();
        let column = match sort {
            Column::Title => &keys.title,
            Column::Album => &keys.album,
            _ => &keys.artist,
        };
        let query = fold(self.ui.songs.filter.trim());
        let key = (self.data.tracks_version, self.data.version, sort, descending, query);
        Some(self.ui.songs.marks.get(key, || super::alpha::Marks::new(order.iter().map(|&i| column[i].as_str()))))
    }

    pub(super) fn songs_page(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let n = self.data.tracks.all.len();
        if n == 0 {
            self.heading(ui, "Songs", None);
            self.scope_chips(ui);
            let (title, body) = if self.session.sync.tracks {
                ("Syncing your tracks…", "Songs appear here as the library comes in.")
            } else {
                ("No songs yet", "They appear once the library has synced with your server.")
            };
            crate::widgets::empty_state(ui, Icon::Note, title, body);
            return;
        }
        let order = self.songs_order();
        let filtering = !self.ui.songs.filter.trim().is_empty();
        let count = if filtering { format!("{} of {n}", order.len()) } else { n.to_string() };
        let mut play_action = None;
        let touch = shell::kit::touch(ui.ctx());
        let head_w = ui.available_width().min(TABLE_MAX_W);
        if touch {
            play_action = self.touch_songs_bar(ui, !order.is_empty());
        }
        if !touch {
            ui.allocate_ui_with_layout(vec2(head_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_max_width(head_w);
                ui.horizontal(|ui| {
                    shell::kit::page_heading(ui, "Songs", Some(count));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(!order.is_empty(), |ui| {
                            if crate::widgets::secondary(ui, "Shuffle").clicked() {
                                play_action = Some(QueueAction::Shuffle);
                            }
                            ui.add_space(4.0);
                            if crate::widgets::primary(ui, Some(Icon::Play), "Play").clicked() {
                                play_action = Some(QueueAction::Play { start: 0 });
                            }
                        });
                        ui.add_space(10.0);
                        if !self.ui.songs.filter.is_empty()
                            && icons::sized_button(ui, Icon::Close, "Clear filter", vec2(24.0, 24.0), 10.0, Some(t.muted)).clicked()
                        {
                            self.ui.songs.filter.clear();
                        }
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.ui.songs.filter)
                                .hint_text("Filter songs…")
                                .desired_width(FILTER_W)
                                .margin(vec2(8.0, 5.0))
                                .background_color(t.field),
                        );
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Filter songs"));
                    });
                });
            });
        }
        ui.add_space(4.0);
        if let Some(action) = play_action {
            let tracks: Vec<Track> = order.iter().map(|&i| self.data.tracks.all[i].clone()).collect();
            self.actions.push(Action::Tracks { tracks, source: Source::Playlist { id: "songs".into(), name: "Songs".into() }, action });
        }
        self.scope_chips(ui);
        if order.is_empty() {
            crate::widgets::empty_state(ui, Icon::Search, "No matching songs", "Try a different title, artist or album.");
            return;
        }
        let marks = self.songs_marks(&order);
        if touch {
            return self.touch_songs(ui, &order, marks.as_deref());
        }
        self.songs_keys(ui, &order);

        // Header, over the columns (clear of the alphabet rail).
        let mut head_rect = super::table::head_rect(ui, marks.is_some());
        head_rect.set_width(head_rect.width().min(TABLE_MAX_W));
        let sources = self.mixed_sources();
        let cols = columns(head_rect, sources);
        let head = |label, rect, right, col| Head { label, rect, right, sorts: Some(col) };
        // The title column starts after the playing marker's gutter, so the
        // header sits over the text.
        let title_head = Rect::from_min_max(cols.title.min + vec2(col::PLAYING_W, 0.0), cols.title.max);
        let mut heads = vec![
            head("Title", title_head, false, Column::Title),
            head("Artist", cols.artist, false, Column::Artist),
            head("Album", cols.album, false, Column::Album),
            head("Time", cols.time, true, Column::Time),
            head("Format", cols.format, false, Column::Format),
        ];
        if let Some(source) = cols.source {
            heads.insert(2, Head { label: "Source", rect: source, right: false, sorts: None });
        }
        super::table::header(ui, head_rect, "songs-col", &heads, &mut self.ui.songs.sort, &mut self.ui.songs.descending);

        // Borrowed from the library and player, not from `self`, so rows can
        // take `&mut self`.
        let (data, player) = (self.data, self.player);
        let tracks = &data.tracks.all;
        let current = player.queue.current.as_ref().map(|c| &c.key);
        VirtualList::table("songs", marks.as_deref(), ROW_H, order.len()).show(ui, |ui, range| {
            ui.set_max_width(ui.available_width().min(TABLE_MAX_W));
            // The keys moved the selection: bring its row into view, once. It
            // may be off screen (and not laid out), so place it by its index.
            if std::mem::take(&mut self.ui.songs.scroll_to_selected)
                && let Some(sel) = self.ui.songs.selected
            {
                let top = ui.cursor().top() + (sel as f32 - range.start as f32) * ROW_H;
                ui.scroll_to_rect(Rect::from_min_size(pos2(ui.cursor().left(), top), vec2(ui.available_width(), ROW_H)), None);
            }
            for i in range {
                self.songs_row(ui, &t, &tracks[order[i]], i, current, sources);
            }
        });
    }

    /// The `i`th row in the sorted order: a cell per column.
    fn songs_row(&mut self, ui: &mut Ui, t: &Tokens, tr: &Track, i: usize, current: Option<&crate::source::TrackKey>, sources: bool) {
        let row = TrackRow::new(ui, ROW_H, Sense::click());
        let selected = self.ui.focus == Focus::Main && self.ui.songs.selected == Some(i);
        let playing = current.is_some_and(|key| crate::source::matches_track(key, self.session.account(), &tr.id));
        let stars = self.session.caps().stars;
        if ui.is_rect_visible(row.rect) {
            row.fill(ui, t, selected, row.pointer_on());
            let c = columns(row.rect, sources);
            let color = crate::widgets::track_color(t, playing, self.playable(tr));
            row.mark(ui, c.time.left() + col::INSET, self.download_state(tr));
            // The marker has a gutter of its own, so titles line up whether or not one is playing.
            let mut title_x = c.title.left() + col::INSET;
            if playing {
                row.playing(ui, t, title_x);
            }
            title_x += col::PLAYING_W;
            // A cell's text, inset at both ends.
            let cell = |ui: &Ui, text: &str, x: f32, w: f32, font: FontId, color| {
                row.line(ui, x, w - 2.0 * col::INSET, text, font, color);
            };
            cell(ui, &tr.title, title_x, c.title.right() - title_x + col::INSET, title_font(13.0, playing), color);
            cell(ui, tr.artist.as_deref().unwrap_or(""), c.artist.left() + col::INSET, c.artist.width(), FontId::proportional(13.0), t.muted);
            if let Some(r) = c.source {
                let at = (r.left() + col::INSET, row.cy(), r.width() - 2.0 * col::INSET);
                super::source_look::source_cell(
                    ui,
                    at,
                    &self.track_sources(&tr.id),
                    TrackRow::ground(t, selected, row.pointer_on()),
                    FontId::proportional(13.0),
                    t.muted,
                );
            }
            let album = self.data.album(&tr.album_id).map_or("", |a| a.name.as_str());
            cell(ui, album, c.album.left() + col::INSET, c.album.width(), FontId::proportional(13.0), t.muted);
            if stars {
                let loved = self.favorites.is_on(StarKind::Song, &tr.id);
                let heart = Rect::from_center_size(pos2(c.heart.center().x, row.cy()), vec2(22.0, 22.0));
                let label = if loved { format!("Unlove {}", tr.title) } else { format!("Love {}", tr.title) };
                if crate::widgets::hover_heart(ui, heart, ui.scope_id().with(("song-heart", &tr.id)), loved, row.pointer_on(), 11.0, &label).clicked() {
                    self.actions.push(Action::ToggleStar { kind: StarKind::Song, id: tr.id.clone(), track: Some(Box::new(tr.clone())), name: None });
                }
            }
            row.right_text(ui, c.time.right() - col::INSET, length(tr), FontId::proportional(12.0), t.muted);
            cell(ui, &crate::fmt::quality(tr), c.format.left() + col::INSET, c.format.width(), FontId::proportional(11.0), t.muted);
        }
        row.describe(selected, || format!("{}, {}{}", tr.title, tr.artist.as_deref().unwrap_or(""), if playing { ", playing" } else { "" }));
        if row.resp.double_clicked() {
            self.play_from_album(tr, QueueAction::Play { start: 0 });
        } else if row.resp.clicked() {
            self.ui.songs.selected = Some(i);
            self.ui.focus = Focus::Main;
        }
        shell::kit::context_menu(&row.resp, |ui| self.songs_menu(ui, tr));
    }

    fn songs_menu(&mut self, ui: &mut Ui, tr: &Track) {
        let source = self.album_source(&tr.album_id);
        if ui.button("Play").clicked() {
            self.play_from_album(tr, QueueAction::Play { start: 0 });
        }
        self.track_menu(ui, tr, &source);
        if ui.button("Go to album").clicked() {
            self.actions.push(Action::Go(crate::nav::Route::Album(tr.album_id.clone())));
        }
    }

    /// The compact layout's controls over the list: the filter, then Play,
    /// Shuffle and what it's sorted by. Returns which of the two was pressed.
    fn touch_songs_bar(&mut self, ui: &mut Ui, any: bool) -> Option<QueueAction> {
        const H: f32 = shell::kit::TOUCH_TARGET;
        let t = Tokens::of(ui);
        let wide = self.ui.phone.frame.wide;
        let full = ui.available_width();
        let field_w = if wide { (full - 352.0).max(160.0) } else { full };
        let mut picked = None;
        let field = |this: &mut Self, ui: &mut Ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(field_w, H), Sense::hover());
            ui.painter().rect_filled(rect, 10.0, t.field);
            icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(14.0, 14.0)), Icon::Search, t.muted);
            let clear = !this.ui.songs.filter.is_empty();
            let inner = Rect::from_min_max(pos2(rect.left() + 34.0, rect.top()), pos2(rect.right() - if clear { H } else { 8.0 }, rect.bottom()));
            let edit = egui::TextEdit::singleline(&mut this.ui.songs.filter)
                .hint_text("Filter songs")
                .font(FontId::proportional(15.0))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER)
                .margin(vec2(0.0, 0.0));
            let resp = ui.put(inner, edit);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Filter songs"));
            if clear {
                let at = Rect::from_min_max(pos2(rect.right() - H, rect.top()), rect.max);
                let pressed = ui.scope_builder(egui::UiBuilder::new().id_salt("clear-filter").max_rect(at), |ui| {
                    icons::sized_button(ui, Icon::Close, "Clear filter", vec2(H, H), 11.0, Some(t.muted)).clicked()
                });
                if pressed.inner {
                    this.ui.songs.filter.clear();
                }
            }
        };
        let mut buttons = |this: &mut Self, ui: &mut Ui| {
            ui.add_enabled_ui(any, |ui| picked = super::browse::play_shuffle(ui));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                super::browse::sort_menu(ui, &Column::ALL, &mut this.ui.songs.sort, Column::label);
            });
        };
        ui.horizontal(|ui| {
            if wide {
                field(self, ui);
                ui.add_space(12.0);
                buttons(self, ui);
            } else {
                field(self, ui);
            }
        });
        if !wide {
            ui.add_space(4.0);
            ui.horizontal(|ui| buttons(self, ui));
        }
        picked
    }

    fn touch_songs(&mut self, ui: &mut Ui, order: &[usize], marks: Option<&super::alpha::Marks>) {
        let (data, player) = (self.data, self.player);
        let tracks = &data.tracks.all;
        let current = player.queue.current.as_ref().map(|c| &c.key);
        let mixed = self.mixed_sources();
        VirtualList::table("songs", marks, shell::kit::TOUCH_ROW_H, order.len()).show(ui, |ui, range| {
            for i in range {
                let tr = &tracks[order[i]];
                let playing = current.is_some_and(|key| crate::source::matches_track(key, self.session.account(), &tr.id));
                let dots = if mixed { self.track_sources(&tr.id).iter().map(|m| m.color).collect() } else { Vec::new() };
                let row = self.touch_song(ui, tr, Lead::Cover, playing, &dots);
                let more = shell::kit::row_more(ui, row.rect, &tr.id, &format!("More for {}", tr.title));
                shell::kit::menu(&more, |ui| self.songs_menu(ui, tr));
                shell::kit::context_menu(&row.resp, |ui| self.songs_menu(ui, tr));
                if row.resp.clicked() {
                    self.play_from_album(tr, QueueAction::Play { start: 0 });
                }
            }
        });
    }

    /// ↑/↓ select, ⏎ play, ⌥⏎ play next, ⇧⏎ add.
    pub(super) fn songs_keys(&mut self, ui: &Ui, order: &[usize]) {
        if order.is_empty() {
            return;
        }
        let Some(k) = self.list_keys(ui, Focus::Main, false, false) else { return };
        if k.up || k.down {
            self.ui.songs.selected = k.step(self.ui.songs.selected, order.len());
            self.ui.songs.scroll_to_selected = true;
        }
        if !(k.enter || k.play_next || k.add) {
            return;
        }
        let Some(sel) = self.ui.songs.selected.filter(|s| *s < order.len()) else { return };
        let data = self.data;
        let tr = &data.tracks.all[order[sel]];
        if k.enter {
            self.play_from_album(tr, QueueAction::Play { start: 0 });
        }
        if k.play_next {
            self.play_from_album(tr, QueueAction::PlayNext);
        }
        if k.add {
            self.play_from_album(tr, QueueAction::Add);
        }
    }
}

struct Columns {
    title: Rect,
    artist: Rect,
    /// While the list mixes sources and there's room for it.
    source: Option<Rect>,
    album: Rect,
    heart: Rect,
    time: Rect,
    format: Rect,
}

/// Title gets what's left after fixed heart/time/format and proportional artist/album.
/// The Source column (`sources`) comes after the artist, and is the first to
/// go when the shared columns would be left too little.
fn columns(row: Rect, sources: bool) -> Columns {
    use super::album_list::SOURCE_W;
    if sources && row.width() - HEART_W - TIME_W - FORMAT_W - SOURCE_W >= SOURCE_MIN_FLEX {
        let [title, artist, source, album, heart, time, format] = super::table::columns(
            row,
            [
                Width::Share(0.4),
                Width::Share(0.3),
                Width::Fixed(SOURCE_W),
                Width::Share(0.3),
                Width::Fixed(HEART_W),
                Width::Fixed(TIME_W),
                Width::Fixed(FORMAT_W),
            ],
        );
        return Columns { title, artist, source: Some(source), album, heart, time, format };
    }
    let [title, artist, album, heart, time, format] = super::table::columns(
        row,
        [Width::Share(0.4), Width::Share(0.3), Width::Share(0.3), Width::Fixed(HEART_W), Width::Fixed(TIME_W), Width::Fixed(FORMAT_W)],
    );
    Columns { title, artist, source: None, album, heart, time, format }
}

/// What title, artist and album keep before the Source column gives way.
const SOURCE_MIN_FLEX: f32 = 360.0;

impl ViewCtx<'_> {
    pub(super) fn album_source(&self, album_id: &str) -> Source {
        Source::Album { id: album_id.to_owned(), name: self.data.album(album_id).map(|a| a.name.clone()).unwrap_or_default() }
    }

    /// Plays `tr`'s album starting at `tr` (`Play`), or queues just `tr`.
    pub(super) fn play_from_album(&mut self, tr: &Track, action: QueueAction) {
        let source = self.album_source(&tr.album_id);
        match action {
            QueueAction::Play { .. } | QueueAction::Shuffle => {
                let album = self.data.tracks.album(&tr.album_id).map(|s| s.to_vec()).unwrap_or_else(|| vec![tr.clone()]);
                let start = album.iter().position(|t| t.id == tr.id).unwrap_or(0);
                self.actions.push(Action::Tracks { tracks: album, source, action: QueueAction::Play { start } });
            }
            QueueAction::PlayNext | QueueAction::Add => self.actions.push(Action::Tracks { tracks: vec![tr.clone()], source, action }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, album: &str, title: &str, artist: &str, n: u32, secs: u32, depth: u32) -> Track {
        Track {
            artist: Some(artist.into()),
            track: Some(n),
            disc: Some(1),
            duration_secs: Some(secs),
            suffix: Some("flac".into()),
            bit_depth: Some(depth),
            sample_rate: Some(44_100),
            channels: Some(2),
            ..crate::test_tracks::track(id, album, title)
        }
    }

    fn titles(tracks: &[Track], order: &[usize]) -> Vec<String> {
        order.iter().map(|&i| tracks[i].title.clone()).collect()
    }

    #[test]
    fn sorts_by_column_with_album_order_as_tiebreak() {
        let tracks = vec![
            track("1", "b", "Zebra", "Miles Davis", 2, 300, 24),
            track("2", "a", "apple", "Bill Evans", 1, 200, 16),
            track("3", "b", "Mango", "Miles Davis", 1, 100, 16),
            track("4", "a", "Éclair", "bill evans", 2, 400, 24),
        ];
        let names = |id: &str| if id == "a" { "Portrait in Jazz".to_owned() } else { "Kind of Blue".to_owned() };
        // Artist: case-insensitive, then album, then track number.
        assert_eq!(titles(&tracks, &sort_order(&tracks, &names, Column::Artist, false)), ["apple", "Éclair", "Mango", "Zebra"]);
        // Title folds accents: "Éclair" sorts with E.
        assert_eq!(titles(&tracks, &sort_order(&tracks, &names, Column::Title, false)), ["apple", "Éclair", "Mango", "Zebra"]);
        assert_eq!(titles(&tracks, &sort_order(&tracks, &names, Column::Album, false)), ["Mango", "Zebra", "apple", "Éclair"]);
        assert_eq!(titles(&tracks, &sort_order(&tracks, &names, Column::Time, true)), ["Éclair", "Zebra", "apple", "Mango"]);
        let mut best = titles(&tracks, &sort_order(&tracks, &names, Column::Format, true))[..2].to_vec();
        best.sort();
        assert_eq!(best, ["Zebra", "Éclair"]);
    }
}
