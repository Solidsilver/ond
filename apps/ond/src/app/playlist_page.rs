//! A playlist: its mosaic, name and length, Play / Shuffle / ⋯, then its
//! tracks in the shared track list. The user's own can be renamed, deleted,
//! reordered and trimmed.

use super::track_list::ListOpts;
use super::track_row::{TOUCH_SUB, TOUCH_TEXT_X, TOUCH_TITLE, TrackRow};
use super::view_ctx::ViewCtx;
use super::{Action, Keep, OfflineAction, Overlay};
use crate::icons::{self, Icon};
use crate::queue::Source;
use crate::theme::{Tokens, semibold};
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};
use library::Track;

impl ViewCtx<'_> {
    pub(super) fn playlists_page(&mut self, ui: &mut Ui) {
        self.heading(ui, "Playlists", None);
        self.scope_chips(ui);
        if shell::kit::touch(ui.ctx()) {
            return self.touch_playlists(ui);
        }
        if self.data.playlists.is_empty() {
            crate::widgets::empty_state(ui, Icon::List, "No playlists", "Make a playlist from any song's menu.");
            return;
        }
        let mut scroll = egui::ScrollArea::vertical().id_salt("playlists");
        if let Some(y) = super::alpha::take_jump(ui, "playlists") {
            scroll = scroll.vertical_scroll_offset(y);
        }
        scroll.show(ui, |ui| {
            for playlist in &self.data.playlists {
                let dots = self.playlist_dots(playlist);
                let clicked = if dots.is_empty() {
                    ui.button(&playlist.name).clicked()
                } else {
                    // The sources it holds songs from follow its name.
                    ui.horizontal(|ui| {
                        let clicked = ui.button(&playlist.name).clicked();
                        let w = shell::kit::source_dots_width(dots.len());
                        let (r, _) = ui.allocate_exact_size(vec2(w, ui.spacing().interact_size.y), Sense::hover());
                        shell::kit::source_dots(ui, r.center(), &dots, ui.visuals().panel_fill);
                        clicked
                    })
                    .inner
                };
                if clicked {
                    self.actions.push(Action::Go(crate::nav::Route::Playlist { id: playlist.id.clone(), name: playlist.name.clone() }));
                }
            }
        });
    }

    /// The playlists for touch, under a row that makes a new one: each with
    /// its covers, its name over what it holds, and the menu the sidebar has.
    fn touch_playlists(&mut self, ui: &mut Ui) {
        // Borrowed from the library, not from `self`, so rows can take `&mut self`.
        let data = self.data;
        let t = Tokens::of(ui);
        let rail = ui.available_rect_before_wrap();
        super::layout::into_gutter(ui, |ui| {
            let mut scroll = egui::ScrollArea::vertical().id_salt("playlists").auto_shrink(false).content_margin(super::layout::gutter(ui));
            if let Some(y) = super::alpha::take_jump(ui, "playlists") {
                scroll = scroll.vertical_scroll_offset(y);
            }
            let out = scroll.show(ui, |ui| {
                ui.set_max_width(rail.width());
                ui.spacing_mut().item_spacing.y = 0.0;
                if self.session.caps().playlists {
                    let row = TrackRow::touch(ui);
                    let tile = row.picture();
                    ui.painter().rect_filled(tile, 6.0, t.field);
                    icons::paint(ui.painter(), Rect::from_center_size(tile.center(), vec2(14.0, 14.0)), Icon::Plus, t.accent);
                    row.line(ui, row.rect.left() + TOUCH_TEXT_X, row.rect.width() - TOUCH_TEXT_X, "New playlist", FontId::proportional(TOUCH_TITLE), t.accent);
                    row.resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "New playlist"));
                    if row.resp.clicked() {
                        self.actions.push(Action::NewPlaylist);
                    }
                }
                for p in &data.playlists {
                    self.touch_playlist(ui, &t, p);
                }
                if data.playlists.is_empty() {
                    crate::widgets::empty_state(ui, Icon::List, "No playlists", "Make one here, or from any song's menu.");
                }
                ui.add_space(12.0);
            });
            shell::kit::note_scroll(ui.ctx(), out.state.clamped_offset().y);
        });
    }

    fn touch_playlist(&mut self, ui: &mut Ui, t: &Tokens, p: &crate::source::Playlist) {
        let row = TrackRow::touch(ui);
        let tracks = self.data.playlist_tracks.get(&p.id);
        let pin = offline::Pin::Playlist(p.id.clone());
        let caps = self.session.caps();
        if ui.is_rect_visible(row.rect) {
            match tracks.filter(|ts| !ts.is_empty()) {
                Some(ts) => self.mosaic(ui, row.picture(), ts),
                None if p.cover_art.is_some() => self.art.paint(ui, row.picture(), p.cover_art.as_deref(), 6.0),
                None => {
                    ui.painter().rect_filled(row.picture(), 6.0, t.field);
                    icons::paint(ui.painter(), Rect::from_center_size(row.picture().center(), vec2(16.0, 16.0)), Icon::List, t.muted);
                }
            }
            let mut end = row.touch_end();
            if let Some(m) = caps.downloads.then(|| super::offline_page::pin_mark(self.downloads.snap.pin(&pin))).flatten() {
                end -= 18.0;
                super::offline_page::mark(ui, pos2(end + 9.0, row.cy()), 11.0, m);
            }
            let sub = match p.song_count as usize {
                0 => "Empty".to_owned(),
                n => format!("{} · {}", crate::fmt::plural(n, "song"), crate::fmt::span(p.duration)),
            };
            let x = row.rect.left() + TOUCH_TEXT_X;
            let name = (p.name.as_str(), FontId::proportional(TOUCH_TITLE), t.text);
            row.two_lines_from(ui, x, end - x, name, (&sub, FontId::proportional(TOUCH_SUB), t.muted), &self.playlist_dots(p));
        }
        row.describe(false, || p.name.clone());
        let more = shell::kit::row_more(ui, row.rect, &p.id, &format!("More for {}", p.name));
        shell::kit::menu(&more, |ui| self.playlist_menu(ui, p));
        shell::kit::context_menu(&row.resp, |ui| self.playlist_menu(ui, p));
        if row.resp.clicked() {
            self.actions.push(Action::Go(crate::nav::Route::Playlist { id: p.id.clone(), name: p.name.clone() }));
        }
    }

    /// A playlist's menu where it's listed (the sidebar, the compact
    /// layout's Playlists): play, queue and keep it, and for the user's own,
    /// change it.
    pub(super) fn playlist_menu(&mut self, ui: &mut Ui, p: &crate::source::Playlist) {
        let kept = self.downloads.snap.pin(&offline::Pin::Playlist(p.id.clone())).is_some();
        let c = super::browse::Collection::Playlist(p.id.clone());
        super::browse::collection_menu(ui, &c, true, self.session.caps().downloads.then_some(kept), None, self.actions);
        if self.owns(p) {
            ui.separator();
            self.playlist_edit_items(ui, &p.id, &p.name);
        }
    }

    /// A playlist: a mosaic of its first albums' covers, name, length, Play /
    /// Shuffle / ⋯, then its tracks. The user's own playlists can be renamed,
    /// deleted, reordered by dragging (or ⌥↑/↓) and trimmed (⌫).
    pub(super) fn playlist_page(&mut self, ui: &mut Ui, id: &str, name: &str) {
        let t = Tokens::of(ui);
        // Borrowed from the library, not from `self`, so drawing can take `&mut self`.
        let data = self.data;
        let info = data.playlists.iter().find(|p| p.id == id);
        let tracks = data.playlist_tracks.get(id);
        let mine = info.is_some_and(|p| self.owns(p));
        let source = Source::Playlist { id: id.to_owned(), name: name.to_owned() };
        let pin = offline::Pin::Playlist(id.to_owned());
        let kept = self.downloads.snap.pin(&pin).is_some();
        if self.download_key(ui) {
            self.actions.push(Action::Offline(OfflineAction::Keep(Keep::Playlist(id.to_owned()), !kept)));
        }

        // The loaded songs are newer than the playlist list's counts
        // (an edit since the last refresh).
        let counts = match (tracks, info) {
            (Some(ts), _) => Some((ts.len(), ts.iter().filter_map(|t| t.duration_secs).sum::<u32>())),
            (None, Some(p)) => Some((p.song_count as usize, p.duration)),
            (None, None) => None,
        };
        let sub = match counts {
            Some((n, secs)) if n > 0 => format!("{} · {}", crate::fmt::plural(n, "song"), crate::fmt::span(secs)),
            Some(_) => "Empty".to_owned(),
            None => String::new(),
        };
        let touch = shell::kit::touch(ui.ctx());
        let wide = self.ui.phone.frame.wide;
        let art_side = if touch { if wide { 72.0 } else { 96.0 } } else { (ui.available_width() * 0.3).clamp(120.0, 180.0) };
        let has_tracks = tracks.is_some_and(|t| !t.is_empty());
        let buttons = |this: &mut Self, ui: &mut Ui| {
            ui.add_enabled_ui(has_tracks, |ui| {
                if let Some(a) = super::browse::play_shuffle(ui) {
                    this.actions.push(Action::Playlist(id.to_owned(), a));
                }
            });
            let size = super::browse::header_buttons(ui).1;
            let more = icons::sized_button(ui, Icon::More, "More", vec2(size.0, size.0), size.1, Some(t.accent));
            shell::kit::menu(&more, |ui| {
                let c = super::browse::Collection::Playlist(id.to_owned());
                super::browse::collection_menu(ui, &c, false, this.session.caps().downloads.then_some(kept), Some("⇧⌘D"), this.actions);
                if mine {
                    ui.separator();
                    this.playlist_edit_items(ui, id, name);
                }
            });
        };
        if touch {
            ui.horizontal(|ui| {
                let (art, _) = ui.allocate_exact_size(vec2(art_side, art_side), Sense::hover());
                self.mosaic(ui, art, tracks.map_or(&[][..], |ts| ts.as_slice()));
                ui.add_space(8.0);
                let room = ui.available_width() - if wide { super::browse::touch_buttons_w(false) } else { 0.0 };
                shell::kit::touch_heading(ui, name, Some(&sub), room, art_side);
                if wide {
                    buttons(self, ui);
                }
            });
            if !wide {
                ui.add_space(8.0);
                ui.horizontal(|ui| buttons(self, ui));
            }
        } else {
            ui.horizontal(|ui| {
                let (art, _) = ui.allocate_exact_size(vec2(art_side, art_side), Sense::hover());
                self.mosaic(ui, art, tracks.map_or(&[][..], |ts| ts.as_slice()));
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    ui.add_space((art_side - 118.0).max(0.0));
                    ui.label(egui::RichText::new("Playlist").font(FontId::new(11.0, semibold())).color(t.muted));
                    ui.add(egui::Label::new(egui::RichText::new(name).font(FontId::new(26.0, semibold())).color(t.text)).truncate());
                    ui.label(egui::RichText::new(sub).size(12.0).color(t.muted));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        buttons(self, ui);
                        ui.add_space(6.0);
                        self.pin_status(ui, &pin);
                    });
                });
            });
        }
        ui.add_space(if touch { 10.0 } else { 20.0 });
        let Some(tracks) = tracks else {
            crate::widgets::empty_state(ui, Icon::List, "Loading…", "");
            return;
        };
        if tracks.is_empty() {
            let hint = if mine && touch {
                "Use “Add to playlist” in any song's menu."
            } else if mine {
                "Drag songs onto this playlist in the sidebar, or use “Add to playlist” on any song."
            } else {
                "Its owner hasn’t added any songs."
            };
            crate::widgets::empty_state(ui, Icon::Note, "This playlist is empty", hint);
            return;
        }
        let scroll = egui::ScrollArea::vertical().id_salt(("playlist", id)).auto_shrink(false).content_margin(super::layout::gutter(ui));
        super::layout::into_gutter(ui, |ui| {
            self.track_list_rows(ui, scroll, tracks, &source, ListOpts { numbers: false, artist: true, playlist: mine.then(|| id.to_owned()) })
        });
    }

    /// Rename…, Export M3U… (when Ond owns it), and Delete… for one of the user's playlists.
    pub(super) fn playlist_edit_items(&mut self, ui: &mut Ui, id: &str, name: &str) {
        if ui.button("Rename…").clicked() {
            self.actions.push(Action::Overlay(Overlay::Rename { id: id.to_owned(), name: name.to_owned() }));
        }
        if (id.starts_with("ond:") || !self.session.for_item(id).source_caps().playlists) && ui.button("Export M3U…").clicked() {
            self.actions.push(Action::PlaylistEdit(super::PlaylistAction::ExportM3u { id: id.to_owned(), name: name.to_owned() }));
        }
        if ui.button("Delete…").clicked() {
            self.actions.push(Action::Overlay(Overlay::Delete { id: id.to_owned(), name: name.to_owned() }));
        }
    }

    /// Playlists the user can change (others' public ones are read-only).
    pub(super) fn owns(&self, p: &crate::source::Playlist) -> bool {
        super::sidebar::owns(self.session, p)
    }

    /// Up to four album covers in a 2×2 square (one fills it; none: a note glyph).
    pub(super) fn mosaic(&mut self, ui: &mut Ui, rect: Rect, tracks: &[Track]) {
        let t = Tokens::of(ui);
        let data = self.data;
        let mut covers: Vec<&str> = Vec::with_capacity(4);
        for tr in tracks {
            if let Some(c) = data.cover_for(tr)
                && !covers.contains(&c)
            {
                covers.push(c);
                if covers.len() == 4 {
                    break;
                }
            }
        }
        match covers.len() {
            0 => {
                ui.painter().rect_filled(rect, 6.0, t.field);
                icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(rect.width() * 0.28, rect.width() * 0.28)), Icon::Note, t.muted);
            }
            1..=3 => self.art.paint(ui, rect, Some(covers[0]), 6.0),
            _ => {
                let half = rect.width() / 2.0;
                for (i, c) in covers.iter().enumerate() {
                    let at = pos2(rect.left() + half * (i % 2) as f32, rect.top() + half * (i / 2) as f32);
                    // Only the mosaic's outer corners are rounded.
                    let r = 6;
                    let corners = match i {
                        0 => egui::CornerRadius { nw: r, ..Default::default() },
                        1 => egui::CornerRadius { ne: r, ..Default::default() },
                        2 => egui::CornerRadius { sw: r, ..Default::default() },
                        _ => egui::CornerRadius { se: r, ..Default::default() },
                    };
                    self.art.paint(ui, Rect::from_min_size(at, vec2(half, half)), Some(c), corners);
                }
            }
        }
    }
}
