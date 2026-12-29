//! The main view's router and the album-grid places: Recently Added, Albums,
//! Artists, an artist's page, and albums by genre / year / label.

use super::OfflineAction;
use super::offline_page::pin_mark;
use super::view_ctx::ViewCtx;
use super::virtual_list::VirtualList;
use super::{Action, AlbumSort, Data, Keep, OndApp, PrefsAction, QueueAction};
use crate::icons::{self, Icon};
use crate::nav::{FilterKind, Route};
use crate::settings::ViewMode;
use crate::source::identity;
use crate::theme::{Tokens, semibold};
use crate::widgets::{choice, elide, view_picker};
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};
use shell::kit::{NavClick, page_heading};
use std::sync::Arc;

const TILE_MIN: f32 = 160.0;
pub(super) const GAP_X: f32 = 20.0;
/// The same on a phone: two columns of an upright one.
const TILE_MIN_TOUCH: f32 = 136.0;
const GAP_X_TOUCH: f32 = 16.0;
pub(super) const GAP_Y: f32 = 24.0;
/// Title + artist lines under the art.
pub(super) const LABEL_H: f32 = 40.0;
/// The photo beside an artist page's name.
pub(super) const ARTIST_PHOTO: f32 = 96.0;
const ARTIST_PHOTO_TOUCH: f32 = 72.0;
/// The room Play, Shuffle, the heart and More take on a phone on its side.
pub(super) fn touch_buttons_w(heart: bool) -> f32 {
    if heart { 312.0 } else { 260.0 }
}

/// How far in a menu button's text starts.
pub(super) const MENU_INSET: f32 = 8.0;

/// Short name for a place, for breadcrumbs.
pub fn route_label(route: &Route, data: &Data) -> String {
    match route {
        Route::Recent => "Recently added".into(),
        Route::Library => "Library".into(),
        Route::Albums => "Albums".into(),
        Route::Artists => "Artists".into(),
        Route::Songs => "Songs".into(),
        Route::Playlists => "Playlists".into(),
        Route::Favorites => "Favorites".into(),
        Route::Offline => "Offline".into(),
        Route::Artist { name, .. } => name.clone(),
        Route::Album(id) => data.album(id).map_or_else(|| "Album".into(), |a| a.name.clone()),
        Route::Playlist { name, .. } => name.clone(),
        Route::Filter { value, .. } => value.clone(),
    }
}

/// Indices into `data.albums` for a grid place, in display order (Albums'
/// turned around when `descending`).
pub fn grid_ids(route: &Route, sort: AlbumSort, descending: bool, data: &Data) -> Vec<usize> {
    let albums = &data.albums;
    let mut ids: Vec<usize> = match route {
        Route::Recent => {
            let from_server: Vec<usize> = data.newest.iter().filter_map(|id| data.by_id.get(id).copied()).collect();
            if !from_server.is_empty() {
                return from_server;
            }
            // Before the server answers: newest by the stored creation date.
            let mut ids: Vec<usize> = (0..albums.len()).collect();
            ids.sort_by(|&a, &b| albums[b].created.cmp(&albums[a].created));
            ids.truncate(120);
            return ids;
        }
        Route::Albums => (0..albums.len()).collect(),
        Route::Artist { name, id } => (0..albums.len()).filter(|&i| data.artist_has_album(&albums[i], id.as_deref(), name)).collect(),
        Route::Filter { kind, value } => (0..albums.len())
            .filter(|&i| {
                let a = &albums[i];
                match kind {
                    FilterKind::Genre => a.all_genres().iter().any(|g| g.eq_ignore_ascii_case(value)),
                    FilterKind::Year => a.year.map(|y| y.to_string()).as_deref() == Some(value.as_str()),
                    FilterKind::Label => a.labels.iter().any(|l| l == value),
                }
            })
            .collect(),
        _ => Vec::new(),
    };
    let sort = match route {
        Route::Albums => sort,
        Route::Artist { .. } => AlbumSort::Year,
        _ => AlbumSort::Artist,
    };
    match sort {
        // The db already returns artist → year → title order.
        AlbumSort::Artist => {}
        AlbumSort::Title => ids.sort_by_cached_key(|&i| albums[i].name.to_lowercase()),
        AlbumSort::Year => ids.sort_by_key(|&i| (albums[i].year.unwrap_or(i32::MAX), albums[i].name.to_lowercase())),
        AlbumSort::Added => ids.sort_by(|&a, &b| albums[b].created.cmp(&albums[a].created)),
    }
    if descending && *route == Route::Albums {
        ids.reverse();
    }
    ids
}

impl OndApp {
    pub(super) fn main_view(&mut self, ui: &mut Ui) {
        // The compact layout has Back in its own bar.
        if !self.ui.phone.frame.compact {
            self.trail_bar(ui);
        }
        let route = self.ui.nav.current().clone();
        match &route {
            Route::Recent | Route::Albums | Route::Filter { .. } => self.albums_place(ui, &route),
            Route::Library => self.view().library_page(ui),
            Route::Artists => self.view().artists_page(ui),
            Route::Songs => self.view().songs_page(ui),
            Route::Playlists => self.view().playlists_page(ui),
            Route::Artist { name, .. } => self.artist_page(ui, &route, name),
            Route::Album(id) => self.view().album_page(ui, id),
            Route::Playlist { id, name } => self.view().playlist_page(ui, id, name),
            Route::Favorites => self.view().favorites_page(ui),
            Route::Offline => self.view().offline_page(ui),
        }
    }

    /// A page of albums (Albums, Recently added, a genre, year or label): its
    /// heading, the sort (Albums only) and the grid/list picker, then the
    /// albums as tiles or as a table.
    fn albums_place(&mut self, ui: &mut Ui, route: &Route) {
        let (title, sub) = match route {
            Route::Albums => ("Albums".to_owned(), Some(self.data.albums.len().to_string())),
            Route::Filter { kind, value } => {
                let what = match kind {
                    FilterKind::Genre => "Genre",
                    FilterKind::Year => "Year",
                    FilterKind::Label => "Label",
                };
                (value.clone(), Some(what.to_owned()))
            }
            _ => ("Recently added".to_owned(), Some(self.view().cached_grid(route).len().to_string())),
        };
        let mut view = self.ui.prefs.album_view;
        // Only Albums sorts; the other pages keep their order. The list's
        // column headers sort too, so the pill shows only over the grid.
        let touch = shell::kit::touch(ui.ctx());
        let sort = (*route == Route::Albums && (view == ViewMode::Grid || touch)).then_some((&AlbumSort::ALL[..], &mut self.ui.sort));
        // The compact layout changes the view on Albums, for all of them.
        let picker = (!touch || *route == Route::Albums).then_some(&mut view);
        if heading_bar(ui, &title, sub, picker, sort, |s| s.label().into()) {
            self.ui.sort_desc = false;
        }
        if matches!(route, Route::Albums | Route::Recent) {
            self.view().scope_chips(ui);
        }
        if view != self.ui.prefs.album_view {
            self.actions.push(Action::Prefs(PrefsAction::AlbumView(view)));
        }
        match view {
            ViewMode::Grid => self.view().grid_place(ui, route),
            ViewMode::List => self.view().album_list(ui, route),
        }
    }

    /// Back / forward and the breadcrumb trail of recent places.
    fn trail_bar(&mut self, ui: &mut Ui) {
        let labels: Vec<String> = self.ui.nav.trail().iter().map(|r| route_label(r, &self.data)).collect();
        match shell::kit::nav_row(ui, self.ui.nav.can_back(), self.ui.nav.can_forward(), &labels) {
            Some(NavClick::Back) => self.actions.push(Action::Back),
            Some(NavClick::Forward) => self.actions.push(Action::Forward),
            Some(NavClick::BackBy(steps)) => self.actions.push(Action::BackBy(steps)),
            None => {}
        }
    }

    /// An artist's albums, then the albums that credit them elsewhere (from
    /// tracks synced so far).
    fn artist_page(&mut self, ui: &mut Ui, route: &Route, name: &str) {
        let t = Tokens::of(ui);
        let own = self.view().cached_grid(route);
        let credited = credited_albums(&mut self.ui.memos.credited, route, name, &own, &self.data);
        let sub = match own.len() {
            0 => None,
            1 => Some("1 album".to_owned()),
            n => Some(format!("{n} albums")),
        };
        let id = match route {
            Route::Artist { id, .. } => id.as_deref(),
            _ => None,
        };
        // Their photo, else their albums' covers or initials, as in Artists.
        let (photos, albums) = match self.search.index.as_ref().filter(|_| self.ui.prefs.artist_photos) {
            Some(index) => {
                let (photos, albums) = super::artists::faces(index, &self.data, id, name);
                (photos.into_iter().map(str::to_owned).collect(), albums)
            }
            None => (Vec::new(), Vec::new()),
        };
        let touch = shell::kit::touch(ui.ctx());
        let photo = if touch { ARTIST_PHOTO_TOUCH } else { ARTIST_PHOTO };
        ui.horizontal(|ui| {
            if self.ui.prefs.artist_photos {
                let photos: Vec<&str> = photos.iter().map(String::as_str).collect();
                let (rect, _) = ui.allocate_exact_size(vec2(photo, photo), Sense::hover());
                super::artists::avatar(&mut self.art, ui, rect, &photos, name, &albums);
                ui.add_space(14.0);
            }
            if touch {
                let wide = self.ui.phone.frame.wide;
                let room = ui.available_width()
                    - if wide { touch_buttons_w(matches!(route, Route::Artist { id: Some(_), .. }) && self.session.caps().stars) } else { 0.0 };
                shell::kit::touch_heading(ui, name, sub.as_deref(), room, photo);
                if wide && !own.is_empty() {
                    self.artist_buttons(ui, route, name);
                }
            } else {
                ui.vertical(|ui| self.artist_header(ui, route, name, sub, !own.is_empty()));
            }
        });
        if touch && !self.ui.phone.frame.wide && !own.is_empty() {
            ui.add_space(8.0);
            ui.horizontal(|ui| self.artist_buttons(ui, route, name));
        }
        ui.add_space(14.0);
        if own.is_empty() && credited.is_empty() {
            let (title, body) =
                if self.session.sync.tracks { ("Nothing yet", "Credits fill in while tracks sync.") } else { ("No albums credit this name", "") };
            crate::widgets::empty_state(ui, Icon::Disc, title, body);
            return;
        }
        let (cols, tile) = grid_metrics(ui, ui.available_width());
        let row_h = tile + LABEL_H + GAP_Y;
        // Grids with headings between (each source's part of a merged
        // artist, then the albums crediting them): lines of two heights, so
        // the virtual list's variable-height layout rather than its grid.
        let mut lines = Vec::new();
        let groups = self.artist_groups(route, name, &own);
        for (mark, albums) in &groups {
            if let Some(mark) = mark {
                lines.push(ArtistLine::Source(mark.color, mark.name.clone()));
            }
            lines.extend(albums.chunks(cols).map(|row| ArtistLine::Albums(row.to_vec())));
        }
        if !credited.is_empty() {
            lines.push(ArtistLine::Credited);
            lines.extend(credited.chunks(cols).map(|row| ArtistLine::Albums(row.to_vec())));
        }
        let heights: Vec<f32> = lines.iter().map(|l| if matches!(l, ArtistLine::Albums(_)) { row_h } else { CREDITED_HEAD_H }).collect();
        super::layout::into_gutter(ui, |ui| {
            let out = egui::ScrollArea::vertical().id_salt(("artist", name)).auto_shrink(false).content_margin(super::layout::gutter(ui)).show_viewport(
                ui,
                |ui, viewport| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    super::virtual_list::visible_lines(ui, viewport, &heights, |ui, k| {
                        ui.push_id(k, |ui| match &lines[k] {
                            ArtistLine::Albums(row) => self.view().grid_row(ui, row, tile),
                            head => {
                                ui.allocate_ui_with_layout(vec2(ui.available_width(), CREDITED_HEAD_H), egui::Layout::top_down(egui::Align::Min), |ui| {
                                    ui.set_min_height(CREDITED_HEAD_H);
                                    ui.add_space(6.0);
                                    let font = FontId::new(15.0, semibold());
                                    match head {
                                        ArtistLine::Source(color, name) => {
                                            shell::kit::source_label(ui, *color, name, font, t.text);
                                        }
                                        _ => {
                                            ui.label(egui::RichText::new("Also credited on").font(font).color(t.text));
                                        }
                                    }
                                });
                            }
                        });
                    });
                },
            );
            shell::kit::note_scroll(ui.ctx(), out.state.clamped_offset().y);
        });
    }

    /// An artist's own albums, split by source under each source's dot and
    /// name when they're a merged artist with albums from more than one
    /// (so two artists merged wrongly by name show apart); else one group
    /// without a heading. Groups follow the sources' order.
    fn artist_groups(&self, route: &Route, name: &str, own: &[usize]) -> Vec<(Option<super::source_look::Mark>, Vec<usize>)> {
        let id = match route {
            Route::Artist { id, .. } => id.as_deref(),
            _ => None,
        };
        let spans = self.data.merged_artist(id, name).is_some_and(|m| m.albums.len() > 1);
        if !spans || !super::source_look::mixed(&self.session) {
            return vec![(None, own.to_vec())];
        }
        let marks = &self.ui.prefs.sources;
        let mut groups: Vec<(Option<super::source_look::Mark>, Vec<usize>)> = marks
            .iter()
            .map(|m| {
                let albums = own.iter().copied().filter(|&i| identity::account(&self.data.albums[i].id) == Some(m.id)).collect();
                (Some(m.clone()), albums)
            })
            .collect();
        groups.retain(|(_, albums): &(_, Vec<usize>)| !albums.is_empty());
        // Anything without a known source stays on the page, last.
        let placed: usize = groups.iter().map(|(_, a)| a.len()).sum();
        if placed < own.len() {
            let rest = own.iter().copied().filter(|&i| identity::account(&self.data.albums[i].id).is_none_or(|a| marks.get(a).is_none())).collect();
            groups.push((None, rest));
        }
        if groups.len() < 2 {
            return vec![(None, own.to_vec())];
        }
        groups
    }

    /// The artist's name and album count, and (when they have albums) the
    /// buttons to play them and love them.
    fn artist_header(&mut self, ui: &mut Ui, route: &Route, name: &str, sub: Option<String>, albums: bool) {
        self.view().heading(ui, name, sub);
        if albums {
            ui.horizontal(|ui| self.artist_buttons(ui, route, name));
        }
    }

    /// Play and Shuffle, the heart and the artist's menu.
    fn artist_buttons(&mut self, ui: &mut Ui, route: &Route, name: &str) {
        let id = match route {
            Route::Artist { id, .. } => id.clone(),
            _ => None,
        };
        let (heart, more) = header_buttons(ui);
        // Play takes their albums in the page's order; Shuffle mixes them.
        if let Some(a) = play_shuffle(ui) {
            self.actions.push(Action::Artist(name.to_owned(), id.clone(), a));
        }
        // Only artists the server knows by id can be loved.
        if let Route::Artist { id: Some(id), .. } = route
            && self.session.caps().stars
        {
            let loved = self.favorites.is_on(crate::favorites::StarKind::Artist, id);
            if crate::widgets::heart_button(ui, loved, heart.0, heart.1).clicked() {
                self.actions.push(Action::ToggleStar { kind: crate::favorites::StarKind::Artist, id: id.clone(), track: None, name: Some(name.to_owned()) });
            }
        }
        let more = icons::sized_button(ui, Icon::More, "More", vec2(more.0, more.0), more.1, Some(Tokens::of(ui).accent));
        shell::kit::menu(&more, |ui| collection_menu(ui, &Collection::Artist(name.to_owned(), id.clone()), false, None, None, &mut self.actions));
    }
}

/// A header's heart and More button: each its side and its glyph's.
pub(super) fn header_buttons(ui: &Ui) -> ((f32, f32), (f32, f32)) {
    if shell::kit::touch(ui.ctx()) { ((shell::kit::TOUCH_TARGET, 18.0), (shell::kit::TOUCH_TARGET, 16.0)) } else { ((30.0, 14.0), (30.0, 13.0)) }
}

/// A page's heading with its controls at the right: the grid/list picker
/// when the page has one (`view`), and just left of it a pill of `tabs` (a
/// sort, or which list to show). True when the pill changed.
pub(super) fn heading_bar<T: Copy + PartialEq>(
    ui: &mut Ui,
    title: &str,
    sub: Option<String>,
    view: Option<&mut ViewMode>,
    tabs: Option<(&[T], &mut T)>,
    label: impl Fn(T) -> String,
) -> bool {
    let mut changed = false;
    if shell::kit::touch(ui.ctx()) {
        // The compact bar has the title. A page's lists share the width; a
        // sort is a menu, with the other view at the right.
        match (view, tabs) {
            (None, None) => return false,
            (None, Some((all, current))) => changed = shell::kit::choice_touch(ui, all, current, ui.available_width(), label),
            (Some(view), tabs) => {
                let size = vec2(shell::kit::TOUCH_TARGET, shell::kit::TOUCH_TARGET);
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
                if let Some((all, current)) = tabs {
                    super::layout::hang(ui, "sort", row.translate(vec2(-MENU_INSET, 0.0)), |ui| changed = sort_menu(ui, all, current, label));
                }
                let at = Rect::from_min_size(pos2(row.right() - size.x + 13.0, row.top()), size);
                super::layout::hang(ui, "view", at, |ui| {
                    let (icon, to, name) = match view {
                        ViewMode::Grid => (Icon::List, ViewMode::List, "Show as a list"),
                        ViewMode::List => (Icon::Grid, ViewMode::Grid, "Show as a grid"),
                    };
                    if icons::sized_button(ui, icon, name, size, 18.0, Some(Tokens::of(ui).muted)).clicked() {
                        *view = to;
                    }
                });
            }
        }
        ui.add_space(8.0);
        return changed;
    }
    ui.horizontal(|ui| {
        page_heading(ui, title, sub);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let picker = view.is_some();
            if let Some(view) = view {
                view_picker(ui, view);
            }
            if let Some((all, current)) = tabs {
                if picker {
                    ui.add_space(8.0);
                }
                // Right-to-left layout: the pill itself still reads left to right.
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| changed = choice(ui, all, current, None, label));
            }
        });
    });
    changed
}

/// "Sort: Artist", opening a menu of the rest: a touch page's sort. True
/// when another was chosen.
pub(super) fn sort_menu<T: Copy + PartialEq, S: AsRef<str> + std::fmt::Display>(ui: &mut Ui, all: &[T], current: &mut T, label: impl Fn(T) -> S) -> bool {
    let t = Tokens::of(ui);
    let mut changed = false;
    let button = shell::kit::menu_label_sized(ui, &format!("Sort: {}", label(*current)), t.text, shell::kit::TOUCH_TARGET);
    shell::kit::popover(&button, 200.0, |ui| {
        for &s in all {
            if shell::kit::check_row(ui, label(s).as_ref(), s == *current) {
                changed = s != *current;
                *current = s;
                ui.close();
            }
        }
    });
    changed
}

/// The "Also credited on" line between an artist's own albums and the
/// rest, and a source's heading over its part of a merged artist's.
const CREDITED_HEAD_H: f32 = 34.0;

/// A line of an artist's page.
enum ArtistLine {
    /// One source's albums follow.
    Source(accounts::SourceColor, String),
    /// The albums crediting the artist follow.
    Credited,
    /// A row of tiles.
    Albums(Vec<usize>),
}

/// The artist page's memo key for the albums crediting them: the grid's own
/// route and library version, and a hash of the credited ids, which arrive
/// without bumping the version.
pub(super) type CreditedKey = (Route, u64, u64, u64);

/// The albums that credit `name` and aren't among their `own`, built once
/// per route, library version, artists version and credit list.
fn credited_albums(memo: &mut crate::memo::Memo<CreditedKey, Vec<usize>>, route: &Route, name: &str, own: &[usize], data: &Data) -> Arc<Vec<usize>> {
    let ids = data.credited.get(name);
    let hash = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        ids.hash(&mut h);
        h.finish()
    };
    let route_id = match route {
        Route::Artist { id, .. } => id.as_deref(),
        _ => None,
    };
    memo.get((route.clone(), data.version, data.artists_version, hash), || {
        let own_ids: std::collections::HashSet<&str> = own.iter().map(|&i| data.albums[i].id.as_str()).collect();
        ids.map(|ids| {
            ids.iter()
                .filter(|id| !own_ids.contains(id.as_str()) && !data.is_other_homonym_album(route_id, name, id))
                .filter_map(|id| data.by_id.get(id).copied())
                .collect()
        })
        .unwrap_or_default()
    })
}

/// Columns and tile width that fill `width`.
pub fn grid_metrics(ui: &Ui, width: f32) -> (usize, f32) {
    let (min, gap) = if shell::kit::touch(ui.ctx()) { (TILE_MIN_TOUCH, GAP_X_TOUCH) } else { (TILE_MIN, GAP_X) };
    columns_in(width, min, gap)
}

/// As many tiles at least `min` wide as fit in `width`, `gap` apart.
fn columns_in(width: f32, min: f32, gap: f32) -> (usize, f32) {
    let cols = (((width + gap) / (min + gap)).floor() as usize).max(1);
    let tile = ((width - gap * (cols - 1) as f32) / cols as f32).max(80.0);
    (cols, tile)
}

/// The room between a grid's columns.
pub(super) fn grid_gap(ui: &Ui) -> f32 {
    if shell::kit::touch(ui.ctx()) { GAP_X_TOUCH } else { GAP_X }
}

/// Something that plays as a whole: an album, a playlist, or all of an artist.
#[derive(Debug, Clone)]
pub enum Collection {
    Album(String),
    Playlist(String),
    Artist(String, Option<String>),
}

impl Collection {
    fn action(&self, a: QueueAction) -> Action {
        match self {
            Collection::Album(id) => Action::Album(id.clone(), a),
            Collection::Playlist(id) => Action::Playlist(id.clone(), a),
            Collection::Artist(name, id) => Action::Artist(name.clone(), id.clone(), a),
        }
    }

    /// What "Make available offline" keeps; an artist isn't downloaded whole.
    fn keep(&self) -> Option<Keep> {
        match self {
            Collection::Album(id) => Some(Keep::Album(id.clone())),
            Collection::Playlist(id) => Some(Keep::Playlist(id.clone())),
            Collection::Artist(..) => None,
        }
    }
}

/// The same queue and download items wherever a collection has a menu. With
/// `play` the menu leads with Play and Shuffle (context menus); header menus
/// skip them, having those buttons beside. `kept` says whether it's
/// downloaded, `None` for a source whose music doesn't download (no item);
/// `shortcut` labels the download item.
pub fn collection_menu(ui: &mut Ui, c: &Collection, play: bool, kept: Option<bool>, shortcut: Option<&str>, actions: &mut Vec<Action>) {
    let mut items = Vec::new();
    if play {
        match c {
            // An artist's menu offers the shuffle across their albums.
            Collection::Artist(..) => items.push(("Shuffle all", QueueAction::Shuffle)),
            _ => items.extend([("Play", QueueAction::Play { start: 0 }), ("Shuffle", QueueAction::Shuffle)]),
        }
    }
    items.extend([("Play next", QueueAction::PlayNext), ("Add to queue", QueueAction::Add)]);
    for (label, action) in items {
        if ui.button(label).clicked() {
            actions.push(c.action(action));
        }
    }
    if let (Some(keep), Some(kept)) = (c.keep(), kept) {
        ui.separator();
        offline_item(ui, kept, shortcut, || keep, actions);
    }
}

/// The Play and Shuffle buttons at the head of a list; which was clicked.
pub fn play_shuffle(ui: &mut Ui) -> Option<QueueAction> {
    let mut picked = None;
    if shell::kit::touch(ui.ctx()) {
        let h = shell::kit::TOUCH_TARGET;
        if shell::kit::primary_sized(ui, Some(Icon::Play), "Play", vec2(100.0, h)).clicked() {
            picked = Some(QueueAction::Play { start: 0 });
        }
        if shell::kit::secondary_sized(ui, "Shuffle", vec2(92.0, h)).clicked() {
            picked = Some(QueueAction::Shuffle);
        }
        return picked;
    }
    if crate::widgets::primary(ui, Some(Icon::Play), "Play").clicked() {
        picked = Some(QueueAction::Play { start: 0 });
    }
    ui.add_space(4.0);
    if crate::widgets::secondary(ui, "Shuffle").clicked() {
        picked = Some(QueueAction::Shuffle);
    }
    picked
}

/// The menu item that keeps something offline: "Make available offline" /
/// "Remove download" (`kept`), with the key that does it where there is one.
/// `what` names it as a [`Keep`], built only when clicked.
pub fn offline_item(ui: &mut Ui, kept: bool, shortcut: Option<&str>, what: impl FnOnce() -> Keep, actions: &mut Vec<Action>) {
    let label = if kept { "Remove download" } else { "Make available offline" };
    let mut button = egui::Button::new(label);
    if let Some(keys) = shortcut.filter(|_| !shell::kit::touch(ui.ctx())) {
        button = button.shortcut_text(crate::keys::shown(keys));
    }
    if ui.add(button).clicked() {
        actions.push(Action::Offline(OfflineAction::Keep(what(), !kept)));
    }
}

impl ViewCtx<'_> {
    /// A page's name over it; the compact layout's bar says it instead.
    pub(super) fn heading(&self, ui: &mut Ui, title: &str, sub: Option<String>) {
        if !shell::kit::touch(ui.ctx()) {
            page_heading(ui, title, sub);
        }
    }

    pub(super) fn cached_grid(&mut self, route: &Route) -> Arc<Vec<usize>> {
        let (sort, desc, data) = (self.ui.sort, self.ui.sort_desc, &self.data);
        let artists_version = if matches!(route, Route::Artist { .. }) { data.artists_version } else { 0 };
        self.ui.grid.get((route.clone(), sort, desc, data.version, artists_version), || grid_ids(route, sort, desc, data))
    }

    /// A full-height, virtualized grid: only visible rows are laid out, so only
    /// visible covers are requested.
    pub(super) fn grid_place(&mut self, ui: &mut Ui, route: &Route) {
        let ids = self.cached_grid(route);
        if ids.is_empty() {
            let title = if self.data.albums.is_empty() { "Loading your library…" } else { "No albums here." };
            crate::widgets::empty_state(ui, Icon::Disc, title, "");
            return;
        }
        let marks = self.grid_marks(route);
        self.album_grid(ui, ("grid", route), marks.as_deref(), &ids);
    }

    /// `ids` as a virtualized grid named `list`, the rail beside it when
    /// there are `marks`.
    pub(super) fn album_grid<L: std::hash::Hash + std::fmt::Debug + Copy>(&mut self, ui: &mut Ui, list: L, marks: Option<&super::alpha::Marks>, ids: &[usize]) {
        let margin = super::virtual_list::margin(ui, marks.is_some());
        let (cols, tile) = grid_metrics(ui, ui.available_width() - f32::from(margin.right) + super::layout::gutter_w(ui));
        let rows = ids.len().div_ceil(cols);
        let row_h = tile + LABEL_H + GAP_Y;
        VirtualList::grid(list, marks, row_h, rows, cols).show(ui, |ui, range| {
            let row_ids = |row: usize| &ids[row * cols..((row + 1) * cols).min(ids.len())];
            for row in range.clone() {
                self.grid_row(ui, row_ids(row), tile);
            }
            // The rows just above and below load next, after what's on screen.
            for row in super::virtual_list::near(&range, 1, rows) {
                for &i in row_ids(row) {
                    if let Some(cover) = self.data.albums[i].cover_art.as_deref() {
                        self.art.prefetch(cover, tile);
                    }
                }
            }
        });
    }

    /// Where each letter starts in a grid sorted by name (albums by artist or
    /// by title), for the alphabet rail; `None` for one sorted otherwise, or
    /// with the rail off.
    pub(super) fn grid_marks(&mut self, route: &Route) -> Option<Arc<super::alpha::Marks>> {
        if !self.ui.prefs.alpha_rail {
            return None;
        }
        let sort = match route {
            Route::Albums => self.ui.sort,
            Route::Filter { .. } => AlbumSort::Artist,
            _ => return None,
        };
        let by_title = match sort {
            AlbumSort::Artist => false,
            AlbumSort::Title => true,
            _ => return None,
        };
        let ids = self.cached_grid(route);
        let albums = &self.data.albums;
        Some(self.ui.grid_marks.get((route.clone(), sort, self.ui.sort_desc, self.data.version), || {
            super::alpha::Marks::new(ids.iter().map(|&i| if by_title { albums[i].name.as_str() } else { albums[i].artist.as_deref().unwrap_or("") }))
        }))
    }

    /// One grid row of tiles, followed by the row gap.
    pub(super) fn grid_row(&mut self, ui: &mut Ui, ids: &[usize], tile: f32) {
        let t = Tokens::of(ui);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = grid_gap(ui);
            for &i in ids {
                self.album_tile(ui, &t, i, tile);
            }
        });
        ui.add_space(GAP_Y - ui.spacing().item_spacing.y);
    }

    /// Cover, title and artist. Click opens; the hover play button plays; right-click has the queue actions.
    pub(super) fn album_tile(&mut self, ui: &mut Ui, t: &Tokens, idx: usize, tile: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(tile, tile + LABEL_H), Sense::click());
        // Borrowed from the library, not from `self`, so drawing can take `&mut self`.
        let data = self.data;
        let album = &data.albums[idx];
        let id = album.id.as_str();
        let pin = self.album_pin(id);
        let touch = shell::kit::touch(ui.ctx());
        if ui.is_rect_visible(rect) {
            let art = Rect::from_min_size(rect.min, vec2(tile, tile));
            self.art.paint_as(ui, art, album.cover_art.as_deref(), 6.0, &crate::art::album_cover(album));
            // Only albums kept offline carry a mark; nothing otherwise.
            let mark = pin_mark(pin);
            let mark_w = if mark.is_some() { 16.0 } else { 0.0 };
            let more_w = if touch { 26.0 } else { 0.0 };
            let title = elide(ui, &album.name, FontId::proportional(13.0), t.text, tile - more_w);
            ui.painter().galley(pos2(rect.left(), art.bottom() + 7.0), title, t.text);
            // Where it comes from follows the artist, while sources are
            // mixed, so the artist starts under the title: a dot for each
            // source with a copy.
            let artist = album.artist.as_deref().unwrap_or_default();
            let sub_top = art.bottom() + 24.0;
            let dots = self.album_dots(id);
            if dots.is_empty() {
                let sub = elide(ui, artist, FontId::proportional(12.0), t.muted, tile - mark_w - more_w);
                ui.painter().galley(pos2(rect.left(), sub_top), sub, t.muted);
            } else {
                let line = (artist, FontId::proportional(12.0), t.muted);
                shell::kit::text_then_dots(ui, pos2(rect.left(), sub_top), line, tile - mark_w - more_w, &dots, t.bg);
            }
            if let Some(m) = mark {
                super::offline_page::mark(ui, pos2(rect.right() - 6.0 - more_w, art.bottom() + 31.0), 11.0, m);
            }
            let play = Rect::from_center_size(pos2(art.left() + 24.0, art.bottom() - 24.0), vec2(32.0, 32.0));
            if !touch && crate::widgets::tile_button(ui, t, play, ui.scope_id().with(("tile-play", id)), resp.hovered(), Icon::Play, "Play album") {
                self.actions.push(Action::Album(id.to_owned(), QueueAction::Play { start: 0 }));
                return;
            }
        }
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} by {}", album.name, album.artist.as_deref().unwrap_or("Unknown artist")))
        });
        if resp.clicked() {
            self.actions.push(Action::Go(Route::Album(id.to_owned())));
        }
        let kept = pin.is_some();
        if touch && ui.is_rect_visible(rect) {
            let label = Rect::from_min_size(pos2(rect.left(), rect.top() + tile), vec2(tile, shell::kit::TOUCH_TARGET));
            let more = shell::kit::row_more(ui, label, id, &format!("More for {}", album.name));
            shell::kit::menu(&more, |ui| self.album_menu(ui, album, kept));
        }
        shell::kit::context_menu(&resp, |ui| self.album_menu(ui, album, kept));
    }

    /// An album's right-click menu, on its tile or its row.
    pub(super) fn album_menu(&mut self, ui: &mut Ui, album: &library::Album, kept: bool) {
        collection_menu(ui, &Collection::Album(album.id.clone()), true, self.session.caps().downloads.then_some(kept), None, self.actions);
        self.copies_items(ui, &album.id);
        if let Some(name) = &album.artist {
            ui.separator();
            if ui.button(format!("Go to {name}")).clicked() {
                self.actions.push(Action::Go(Route::Artist { name: name.clone(), id: album.artist_ref.clone() }));
            }
        }
    }

    /// An album's menu items for its copies, while they're combined and
    /// more than one source is in view: Keep apart on a combined album, and
    /// Combine again on one kept apart from a copy that's still in view.
    pub(super) fn copies_items(&mut self, ui: &mut Ui, id: &str) {
        if !self.ui.prefs.combine_copies || !super::source_look::mixed(self.session) {
            return;
        }
        let (data, session) = (self.data, self.session);
        let copies = data.copies_of_album(id);
        let in_view = |key: &accounts::ItemKey| session.accounts.contains_key(&key.account) && session.scope.includes(key.account);
        let apart: Vec<&accounts::ItemKey> =
            copies.iter().filter(|k| data.apart_pairs.iter().any(|(a, b)| (a == *k && in_view(b)) || (b == *k && in_view(a)))).collect();
        if copies.len() < 2 && apart.is_empty() {
            return;
        }
        ui.separator();
        if copies.len() > 1 && ui.button("Keep apart").on_hover_text("Show each source's copy as an album of its own").clicked() {
            self.actions.push(Action::KeepApart(data.album_lead(id).to_owned()));
        }
        if !apart.is_empty() && ui.button("Combine again").on_hover_text("Show this album as one with its copies on other sources").clicked() {
            self.actions.extend(apart.into_iter().map(|key| Action::CombineAgain(key.to_string())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use library::Album;

    fn album(id: &str, name: &str, artist: &str, year: i32, created: &str) -> Album {
        Album {
            id: id.into(),
            name: name.into(),
            sort: None,
            artist: Some(artist.into()),
            artist_ref: None,
            year: Some(year),
            genre: Some("Jazz".into()),
            song_count: 1,
            duration_secs: 1,
            cover_art: None,
            created: Some(created.into()),
            labels: vec!["Riverside".into()],
            genres: Vec::new(),
            artists: Vec::new(),
        }
    }

    fn data() -> Data {
        let mut d = Data::default();
        d.set_albums(vec![
            album("a", "Portrait in Jazz", "Bill Evans", 1960, "2024-01-03"),
            album("b", "Kind of Blue", "Miles Davis", 1959, "2024-01-01"),
            album("c", "Explorations", "Bill Evans", 1961, "2024-01-02"),
        ]);
        d
    }

    fn names(d: &Data, ids: &[usize]) -> Vec<String> {
        ids.iter().map(|&i| d.albums[i].name.clone()).collect()
    }

    #[test]
    fn recent_prefers_server_order_then_created() {
        let mut d = data();
        assert_eq!(names(&d, &grid_ids(&Route::Recent, AlbumSort::Artist, false, &d)), ["Portrait in Jazz", "Explorations", "Kind of Blue"]);
        d.newest = vec!["b".into(), "missing".into(), "a".into()];
        assert_eq!(names(&d, &grid_ids(&Route::Recent, AlbumSort::Artist, false, &d)), ["Kind of Blue", "Portrait in Jazz"]);
    }

    #[test]
    fn credits_that_arrive_later_show_on_an_open_artist_page() {
        let mut d = data();
        let mut memo = crate::memo::Memo::default();
        let artist = Route::Artist { name: "Bill Evans".into(), id: None };
        let own = grid_ids(&artist, AlbumSort::Title, false, &d);
        assert!(credited_albums(&mut memo, &artist, "Bill Evans", &own, &d).is_empty());
        // Credits come in on their own, without a new library version.
        d.credited.insert("Bill Evans".into(), vec!["a".into(), "b".into()]);
        let credited = credited_albums(&mut memo, &artist, "Bill Evans", &own, &d);
        assert_eq!(names(&d, &credited), ["Kind of Blue"], "their own albums aren't counted twice");
    }

    #[test]
    fn sorts_and_filters() {
        let d = data();
        assert_eq!(names(&d, &grid_ids(&Route::Albums, AlbumSort::Title, false, &d)), ["Explorations", "Kind of Blue", "Portrait in Jazz"]);
        assert_eq!(names(&d, &grid_ids(&Route::Albums, AlbumSort::Year, false, &d))[0], "Kind of Blue");
        let artist = Route::Artist { name: "Bill Evans".into(), id: None };
        assert_eq!(names(&d, &grid_ids(&artist, AlbumSort::Title, false, &d)), ["Portrait in Jazz", "Explorations"]);
        let year = Route::Filter { kind: FilterKind::Year, value: "1959".into() };
        assert_eq!(names(&d, &grid_ids(&year, AlbumSort::Artist, false, &d)), ["Kind of Blue"]);
        let genre = Route::Filter { kind: FilterKind::Genre, value: "jazz".into() };
        assert_eq!(grid_ids(&genre, AlbumSort::Artist, false, &d).len(), 3);
        let label = Route::Filter { kind: FilterKind::Label, value: "Blue Note".into() };
        assert!(grid_ids(&label, AlbumSort::Artist, false, &d).is_empty());
    }

    #[test]
    fn grid_fills_width() {
        assert_eq!(columns_in(100.0, TILE_MIN, GAP_X).0, 1);
        let (cols, tile) = columns_in(900.0, TILE_MIN, GAP_X);
        assert_eq!(cols, 5);
        assert!((tile * cols as f32 + GAP_X * (cols - 1) as f32 - 900.0).abs() < 0.01);
        // A 360 point phone, with and without the alphabet rail.
        for width in [328.0, 316.0] {
            assert_eq!(columns_in(width, TILE_MIN_TOUCH, GAP_X_TOUCH).0, 2);
        }
    }

    #[test]
    fn albums_and_playlists_download_but_artists_do_not() {
        assert!(matches!(Collection::Album("a".into()).keep(), Some(Keep::Album(id)) if id == "a"));
        assert!(matches!(Collection::Playlist("p".into()).keep(), Some(Keep::Playlist(id)) if id == "p"));
        assert!(Collection::Artist("Bill Evans".into(), None).keep().is_none());
        assert!(matches!(Collection::Playlist("p".into()).action(QueueAction::Add), Action::Playlist(id, QueueAction::Add) if id == "p"));
    }
}
