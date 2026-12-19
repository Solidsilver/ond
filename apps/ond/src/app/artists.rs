//! Artists: every artist, as round photos in a grid or as a table of their
//! genre, album count and years (Settings keep which), sorted by name, by
//! how many albums, or by when they started. The photos are the server's
//! (Settings › Appearance › Lists can turn them off).

use super::browse::{Collection, GAP_Y, LABEL_H, collection_menu, grid_gap, grid_metrics, heading_bar};
use super::table::{Head, Width};
use super::track_row::{TOUCH_SUB, TOUCH_TEXT_X, TOUCH_TITLE, TrackRow, col};
use super::view_ctx::ViewCtx;
use super::virtual_list::{VirtualList, near};
use super::{Action, ArtistSort, PrefsAction, QueueAction};
use crate::art::Art;
use crate::icons::Icon;
use crate::memo::Memo;
use crate::nav::Route;
use crate::search::ArtistEntry;
use crate::settings::ViewMode;
use crate::theme::Tokens;
use crate::widgets::elide;
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};
use std::sync::Arc;

/// A row of the table, and the photo in it.
const ROW_H: f32 = 40.0;
const AVATAR: f32 = 28.0;
const ALBUMS_W: f32 = 80.0;
const YEARS_W: f32 = 120.0;
/// Rows past either end of the table whose photos load ahead.
const PREFETCH_ROWS: usize = 8;

impl ViewCtx<'_> {
    pub(super) fn artists_page(&mut self, ui: &mut Ui) {
        let Some(index) = &self.search.index else {
            self.heading(ui, "Artists", None);
            self.scope_chips(ui);
            crate::widgets::empty_state(ui, Icon::Person, "Loading your library…", "");
            return;
        };
        // The server's artists (with ids) once synced, else album-artist names.
        let artists = Arc::clone(&index.artists);
        let mut view = self.ui.prefs.artist_view;
        // The list's column headers sort too, so the pill shows only over the grid.
        let touch = shell::kit::touch(ui.ctx());
        let sort = (view == ViewMode::Grid || touch).then_some((&ArtistSort::ALL[..], &mut self.ui.artist_sort));
        if heading_bar(ui, "Artists", Some(artists.len().to_string()), Some(&mut view), sort, |s| s.label().into()) {
            self.ui.artist_desc = false;
        }
        self.scope_chips(ui);
        if view != self.ui.prefs.artist_view {
            self.actions.push(Action::Prefs(PrefsAction::ArtistView(view)));
        }
        let order = self.artist_order(&artists);
        let marks = self.artist_marks(&artists, &order);
        match view {
            ViewMode::Grid => self.artist_grid(ui, &artists, &order, marks),
            ViewMode::List if touch => self.touch_artists(ui, &artists, &order, marks.as_deref()),
            ViewMode::List => self.artist_table(ui, &artists, &order, marks),
        }
    }

    fn artist_order(&mut self, artists: &Arc<Vec<ArtistEntry>>) -> Arc<Vec<usize>> {
        artist_order(&mut self.ui.artist_order, artists, self.ui.artist_sort, self.ui.artist_desc)
    }

    /// Where each letter starts, sorted by name; `None` sorted otherwise, or
    /// with the rail off.
    fn artist_marks(&mut self, artists: &Arc<Vec<ArtistEntry>>, order: &[usize]) -> Option<Arc<super::alpha::Marks>> {
        if !self.ui.prefs.alpha_rail || self.ui.artist_sort != ArtistSort::Name {
            return None;
        }
        let key = (SameList(Arc::clone(artists)), self.ui.artist_desc);
        Some(self.ui.artist_marks.get(key, || super::alpha::Marks::new(order.iter().map(|&i| artists[i].sort.as_str()))))
    }

    /// Round photos with the name and albums under each, a row of them at a
    /// time (only the rows on screen are laid out).
    fn artist_grid(&mut self, ui: &mut Ui, artists: &[ArtistEntry], order: &[usize], marks: Option<Arc<super::alpha::Marks>>) {
        let t = Tokens::of(ui);
        let photos = self.ui.prefs.artist_photos;
        let margin = super::virtual_list::margin(ui, marks.is_some());
        let (cols, tile) = grid_metrics(ui, ui.available_width() - f32::from(margin.right) + super::layout::gutter_w(ui));
        let rows = order.len().div_ceil(cols);
        let row_h = tile + LABEL_H + GAP_Y;
        VirtualList::grid("artists-grid", marks.as_deref(), row_h, rows, cols).show(ui, |ui, range| {
            let row_ids = |row: usize| &order[row * cols..((row + 1) * cols).min(order.len())];
            for row in range.clone() {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = grid_gap(ui);
                    for &i in row_ids(row) {
                        self.artist_tile(ui, &t, &artists[i], tile);
                    }
                });
                ui.add_space(GAP_Y - ui.spacing().item_spacing.y);
            }
            // The rows just above and below load next, after what's on screen.
            if photos {
                for row in near(&range, 1, rows) {
                    for cover in row_ids(row).iter().filter_map(|&i| artists[i].cover.as_deref()) {
                        self.art.prefetch(cover, tile);
                    }
                }
            }
        });
    }

    /// An artist's photo, name and albums. Click opens them; the hover button
    /// shuffles them; right-click has the rest.
    fn artist_tile(&mut self, ui: &mut Ui, t: &Tokens, a: &ArtistEntry, tile: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(tile, tile + LABEL_H), Sense::click());
        if ui.is_rect_visible(rect) {
            let photo = Rect::from_min_size(rect.min, vec2(tile, tile));
            // Photos off: no pictures at all, the initials alone.
            let (cover, albums) = if self.ui.prefs.artist_photos { (a.cover.as_deref(), a.album_covers.as_slice()) } else { (None, &[][..]) };
            avatar(self.art, ui, photo, cover.as_slice(), &a.name, albums);
            let name = elide(ui, &a.name, FontId::proportional(13.0), t.text, tile);
            ui.painter().galley(pos2(rect.center().x - name.size().x / 2.0, photo.bottom() + 7.0), name, t.text);
            let sub = elide(ui, &albums_and_years(a), FontId::proportional(12.0), t.muted, tile);
            ui.painter().galley(pos2(rect.center().x - sub.size().x / 2.0, photo.bottom() + 24.0), sub, t.muted);
            // On the circle's edge, low on the left, where the album tiles have theirs.
            let at = photo.center() + vec2(-1.0, 1.0) * (tile / 2.0 * std::f32::consts::FRAC_1_SQRT_2);
            let shuffle = Rect::from_center_size(at, vec2(32.0, 32.0));
            let id = ui.scope_id().with(("artist-shuffle", a.id.as_ref().unwrap_or(&a.name)));
            if !shell::kit::touch(ui.ctx()) && crate::widgets::tile_button(ui, t, shuffle, id, resp.hovered(), Icon::Shuffle, "Shuffle artist") {
                self.actions.push(Action::Artist(a.name.clone(), a.id.clone(), QueueAction::Shuffle));
                return;
            }
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &a.name));
        if resp.clicked() {
            self.open_artist(a);
        }
        shell::kit::context_menu(&resp, |ui| collection_menu(ui, &Collection::Artist(a.name.clone(), a.id.clone()), true, None, None, self.actions));
    }

    /// The table: name (with the photo), genre, albums and years.
    fn artist_table(&mut self, ui: &mut Ui, artists: &[ArtistEntry], order: &[usize], marks: Option<Arc<super::alpha::Marks>>) {
        let t = Tokens::of(ui);
        let photos = self.ui.prefs.artist_photos;
        let head = super::table::head_rect(ui, marks.is_some());
        let c = columns(head);
        let heads = [
            Head { label: "Name", rect: c.name, right: false, sorts: Some(ArtistSort::Name) },
            Head { label: "Genre", rect: c.genre, right: false, sorts: None },
            Head { label: "Albums", rect: c.albums, right: true, sorts: Some(ArtistSort::Albums) },
            Head { label: "Years", rect: c.years, right: false, sorts: Some(ArtistSort::Year) },
        ];
        super::table::header(ui, head, "artists-col", &heads, &mut self.ui.artist_sort, &mut self.ui.artist_desc);
        VirtualList::table("artists", marks.as_deref(), ROW_H, order.len()).show(ui, |ui, range| {
            if photos {
                // The photos just past either end, so scrolling finds them loaded.
                for cover in near(&range, PREFETCH_ROWS, order.len()).filter_map(|row| artists[order[row]].cover.as_deref()) {
                    self.art.prefetch(cover, AVATAR);
                }
            }
            for &i in &order[range] {
                self.artist_row(ui, &t, &artists[i], photos);
            }
        });
    }

    /// The list for touch: the photo, the name over the albums and years,
    /// and the menu.
    fn touch_artists(&mut self, ui: &mut Ui, artists: &[ArtistEntry], order: &[usize], marks: Option<&super::alpha::Marks>) {
        VirtualList::table("artists", marks, shell::kit::TOUCH_ROW_H, order.len()).show(ui, |ui, range| {
            for &i in &order[range] {
                let a = &artists[i];
                let sub = albums_and_years(a);
                let row = self.touch_artist(ui, &a.name, &sub, a.cover.as_deref(), &a.album_covers);
                let menu =
                    |ui: &mut Ui, actions: &mut Vec<Action>| collection_menu(ui, &Collection::Artist(a.name.clone(), a.id.clone()), true, None, None, actions);
                let more = shell::kit::row_more(ui, row.rect, i, &format!("More for {}", a.name));
                shell::kit::menu(&more, |ui| menu(ui, self.actions));
                shell::kit::context_menu(&row.resp, |ui| menu(ui, self.actions));
                if row.resp.clicked() {
                    self.open_artist(a);
                }
            }
        });
    }

    /// An artist in a touch list, with their photo when those are on.
    pub(super) fn touch_artist(&mut self, ui: &mut Ui, name: &str, sub: &str, cover: Option<&str>, albums: &[String]) -> TrackRow {
        let row = TrackRow::touch(ui);
        if ui.is_rect_visible(row.rect) {
            let t = Tokens::of(ui);
            let mut x = row.rect.left();
            if self.ui.prefs.artist_photos {
                avatar(self.art, ui, row.picture(), cover.as_slice(), name, albums);
                x += TOUCH_TEXT_X;
            }
            let w = row.touch_end() - x;
            if sub.is_empty() {
                row.line(ui, x, w, name, FontId::proportional(TOUCH_TITLE), t.text);
            } else {
                row.two_lines(ui, x, w, (name, FontId::proportional(TOUCH_TITLE), t.text), (sub, FontId::proportional(TOUCH_SUB), t.muted));
            }
        }
        row.describe(false, || name.to_owned());
        row
    }

    fn artist_row(&mut self, ui: &mut Ui, t: &Tokens, a: &ArtistEntry, photos: bool) {
        let row = TrackRow::new(ui, ROW_H, Sense::click());
        if ui.is_rect_visible(row.rect) {
            row.fill(ui, t, false, row.pointer_on());
            let c = columns(row.rect);
            let mut x = c.name.left() + col::INSET;
            if photos {
                let face = Rect::from_center_size(pos2(x + AVATAR / 2.0, row.cy()), vec2(AVATAR, AVATAR));
                avatar(self.art, ui, face, a.cover.as_deref().as_slice(), &a.name, &a.album_covers);
                x = face.right() + 10.0;
            }
            row.line(ui, x, c.name.right() - col::INSET - x, &a.name, FontId::proportional(13.0), t.text);
            let cell = |ui: &Ui, r: Rect, text: &str| {
                row.line(ui, r.left() + col::INSET, r.width() - 2.0 * col::INSET, text, FontId::proportional(13.0), t.muted);
            };
            cell(ui, c.genre, a.genre.as_deref().unwrap_or(""));
            row.right_text(ui, c.albums.right() - col::INSET, a.albums.to_string(), FontId::proportional(12.0), t.muted);
            cell(ui, c.years, &years(a).unwrap_or_default());
        }
        row.describe(false, || a.name.clone());
        if row.resp.clicked() {
            self.open_artist(a);
        }
        shell::kit::context_menu(&row.resp, |ui| collection_menu(ui, &Collection::Artist(a.name.clone(), a.id.clone()), true, None, None, self.actions));
    }

    /// Goes to the artist's page. One known only by name (no artists from
    /// the server yet) takes the id its albums give it.
    fn open_artist(&mut self, a: &ArtistEntry) {
        let id = a.id.clone().or_else(|| self.data.albums.iter().find(|al| al.artist.as_deref() == Some(a.name.as_str())).and_then(|al| al.artist_ref.clone()));
        self.actions.push(Action::Go(Route::Artist { name: a.name.clone(), id }));
    }
}

/// The artists' list as a memo key: equal only to the same list. It holds
/// the list, so while an order built from it is cached its address can't be
/// handed to the next index the library builds (a stale order would index a
/// different, maybe shorter, list).
pub(crate) struct SameList(Arc<Vec<ArtistEntry>>);

impl PartialEq for SameList {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Indices into `artists` in the order Artists is sorted by. By name it's
/// the list's own; ties keep that order too.
fn artist_order(memo: &mut Memo<(SameList, ArtistSort, bool), Vec<usize>>, artists: &Arc<Vec<ArtistEntry>>, by: ArtistSort, desc: bool) -> Arc<Vec<usize>> {
    memo.get((SameList(Arc::clone(artists)), by, desc), || {
        let mut order: Vec<usize> = (0..artists.len()).collect();
        match by {
            ArtistSort::Name => {}
            ArtistSort::Albums => order.sort_by_key(|&i| std::cmp::Reverse(artists[i].albums)),
            // Those without a year last.
            ArtistSort::Year => order.sort_by_key(|&i| artists[i].years.map_or(i32::MAX, |y| y.0)),
        }
        if desc {
            order.reverse();
        }
        order
    })
}

/// "1979–1990", or the one year; `None` without any.
fn years(a: &ArtistEntry) -> Option<String> {
    a.years.map(|(from, to)| if from == to { from.to_string() } else { format!("{from}–{to}") })
}

/// "3 albums · 1979–1990", under an artist's tile.
fn albums_and_years(a: &ArtistEntry) -> String {
    let albums = crate::fmt::plural(a.albums, "album");
    match years(a) {
        Some(y) => format!("{albums} · {y}"),
        None => albums,
    }
}

/// Every photo an artist could show, the one on `id`'s source first, and
/// their album covers. In All sources the same artist on another server is
/// another chance at a photo: a server without one sends only its stand-in,
/// which [`Art::portrait`] hides, so the page goes on to the next server's.
pub(super) fn faces<'a>(index: &'a crate::search::SearchIndex, data: &'a super::Data, id: Option<&str>, name: &str) -> (Vec<&'a str>, Vec<String>) {
    let group = data.merged_artist(id, name);
    // The index keeps one entry for a merged artist, under its first member.
    let entry = index.artist(id, name).or_else(|| group.and_then(|g| index.artist(Some(&g.members[0].key.to_string()), &g.members[0].name)));
    let mut photos: Vec<&str> = Vec::new();
    let members = group.map(|g| g.members.as_slice()).unwrap_or_default();
    let own = members.iter().filter(|m| id.is_some_and(|id| m.key.to_string() == id));
    let candidates = own.chain(members.iter()).filter_map(|m| m.photo.as_deref()).chain(entry.and_then(|a| a.cover.as_deref()));
    for photo in candidates {
        if !photos.contains(&photo) {
            photos.push(photo);
        }
    }
    (photos, entry.map(|a| a.album_covers.clone()).unwrap_or_default())
}

/// An artist's photo in a circle: the first of `photos` that's loaded and
/// isn't a server's stand-in. Without one (the server has none, or it's
/// still loading, or there's no photo to ask for), up to four of their
/// `albums`' covers that are already loaded share the circle; with none of
/// those either, it's a disc in a colour of their own with their initials.
/// Album covers are only ever drawn here, never asked for: the disc costs no
/// request of its own.
pub(super) fn avatar(art: &mut Art, ui: &Ui, rect: Rect, photos: &[&str], name: &str, albums: &[String]) {
    let radius = egui::CornerRadius::same((rect.width() / 2.0).min(255.0) as u8);
    if let Some(tex) = photos.iter().find_map(|c| art.portrait(c, rect.width())) {
        ui.painter().add(egui::epaint::RectShape::filled(rect, radius, egui::Color32::WHITE).with_texture(tex.id(), crate::art::crop_uv(1.0)));
        return;
    }
    let mut covers: [Option<egui::TextureHandle>; 4] = Default::default();
    let mut n = 0;
    for album in albums {
        if n == covers.len() {
            break;
        }
        if let Some(tex) = art.loaded(album) {
            covers[n] = Some(tex);
            n += 1;
        }
    }
    if n == 0 {
        shell::kit::generated_disc(ui, rect, name, name);
        return;
    }
    // Each cover fills its piece of the square (two halves, a half and two
    // quarters, or four quarters) and the whole disc is drawn through that
    // piece, so the circle's edge stays smooth.
    let (c, min, max) = (rect.center(), rect.min, rect.max);
    let halves = [Rect::from_min_max(min, pos2(c.x, max.y)), Rect::from_min_max(pos2(c.x, min.y), max)];
    let quarters = [
        Rect::from_min_max(min, c),
        Rect::from_min_max(pos2(c.x, min.y), pos2(max.x, c.y)),
        Rect::from_min_max(pos2(min.x, c.y), pos2(c.x, max.y)),
        Rect::from_min_max(c, max),
    ];
    let pieces: &[Rect] = match n {
        1 => &[rect],
        2 => &halves,
        3 => &[halves[0], quarters[1], quarters[3]],
        _ => &quarters,
    };
    for (piece, tex) in pieces.iter().zip(covers.iter().flatten()) {
        let crop = crate::art::crop_uv(piece.width() / piece.height());
        let scale = crop.size() / piece.size();
        let uv_min = crop.min - (piece.min - rect.min) * scale;
        let uv = Rect::from_min_size(uv_min, rect.size() * scale);
        ui.painter()
            .with_clip_rect(piece.intersect(ui.clip_rect()))
            .add(egui::epaint::RectShape::filled(rect, radius, egui::Color32::WHITE).with_texture(tex.id(), uv));
    }
}

struct Columns {
    name: Rect,
    genre: Rect,
    albums: Rect,
    years: Rect,
}

/// Name and genre share what's left after the albums and years.
fn columns(row: Rect) -> Columns {
    let [name, genre, albums, years] = super::table::columns(row, [Width::Share(0.55), Width::Share(0.45), Width::Fixed(ALBUMS_W), Width::Fixed(YEARS_W)]);
    Columns { name, genre, albums, years }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, albums: usize) -> ArtistEntry {
        ArtistEntry { id: None, name: name.into(), sort: name.into(), albums, cover: None, years: None, genre: None, album_covers: Vec::new() }
    }

    #[test]
    fn a_new_artist_list_never_reuses_the_old_order() {
        let mut memo = Memo::default();
        let first = Arc::new(vec![entry("A", 1), entry("B", 3), entry("C", 2)]);
        assert_eq!(*artist_order(&mut memo, &first, ArtistSort::Albums, false), [1, 2, 0]);
        // The index is rebuilt and the old list let go of. A same-sized
        // allocation is the allocator's first pick for the new one, so an
        // order keyed by address alone would come back for it.
        drop(first);
        let second = Arc::new(vec![entry("D", 1)]);
        assert_eq!(*artist_order(&mut memo, &second, ArtistSort::Albums, false), [0]);
    }
}
