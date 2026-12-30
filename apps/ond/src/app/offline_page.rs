//! The Offline place: what's on this computer, what's still on its way, and
//! how much room it takes. Also the one-line download status shown on album
//! and playlist pages.

use super::OfflineAction;
use super::browse::grid_metrics;
use super::view_ctx::ViewCtx;
use super::{Action, QueueAction};
use crate::icons::{self, Icon};
use crate::nav::Route;
use crate::theme::{Tokens, semibold};
use crate::widgets::{danger, elide, link, secondary};
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};
use offline::{Pin, PinSummary, SetAside, Snapshot};
pub use shell::kit::{DownloadMark as Mark, download_mark as mark};

/// Storage caps offered in the limit menu, in GB.
const LIMITS: [u64; 6] = [10, 25, 50, 100, 250, 500];

/// How much room downloads take on this `machine` ([`shell::kit::machine`]):
/// "4.2 GB on this computer · 180 GB free", or "Nothing downloaded yet · 180 GB free".
pub(super) fn storage_used(snap: &Snapshot, machine: &str) -> String {
    let mut text = if snap.used_bytes == 0 { "Nothing downloaded yet".to_owned() } else { format!("{} on this {machine}", crate::fmt::bytes(snap.used_bytes)) };
    if let Some(free) = snap.free_bytes {
        text.push_str(&format!(" · {} free", crate::fmt::bytes(free)));
    }
    text
}

/// The storage limit's choices in a menu: radio items, or on a touch screen
/// rows with a check.
pub(super) fn limit_choices(ui: &mut Ui, current: Option<u64>, actions: &mut Vec<Action>) {
    let touch = shell::kit::touch(ui.ctx());
    let choice = |ui: &mut Ui, on: bool, label: &str| if touch { shell::kit::check_row(ui, label, on) } else { ui.radio(on, label).clicked() };
    if choice(ui, current.is_none(), "No limit") {
        actions.push(Action::Offline(OfflineAction::SetLimit(None)));
    }
    for gb in LIMITS {
        let bytes = gb * 1_000_000_000;
        if choice(ui, current == Some(bytes), &format!("{gb} GB")) {
            actions.push(Action::Offline(OfflineAction::SetLimit(Some(bytes))));
        }
    }
}

/// "12 files (3.4 GB)".
fn files_and_bytes(a: &SetAside) -> String {
    format!("{} ({})", crate::fmt::plural(a.unknown, "file"), crate::fmt::bytes(a.unknown_bytes))
}

/// The notice's first lines: what happened and what's left in the folder.
pub(super) fn set_aside_text(a: &SetAside) -> (&'static str, String) {
    let title = "Ond couldn't read its list of downloads";
    let body = match a.unknown {
        0 => "None of the files it listed are left in the downloads folder.".to_owned(),
        1 => format!("{} it no longer knows is kept in the downloads folder.", files_and_bytes(a)),
        _ => format!("{} it no longer knows are kept in the downloads folder.", files_and_bytes(a)),
    };
    (title, body)
}

/// After the downloads list couldn't be read (see [`offline::SetAside`]): says
/// so, and offers to show the folder or remove the files it no longer knows,
/// after asking. `place` keeps each place's "are you sure" apart.
pub(super) fn set_aside_notice(ui: &mut Ui, snap: &Snapshot, actions: &mut Vec<Action>, place: &str) {
    let Some(a) = &snap.set_aside else { return };
    let t = Tokens::of(ui);
    let button = |ui: &mut Ui, text: &str, red: bool| match (shell::kit::touch(ui.ctx()), red) {
        (false, false) => secondary(ui, text),
        (false, true) => danger(ui, text),
        (true, false) => shell::kit::secondary_sized(ui, text, vec2(0.0, shell::kit::TOUCH_TARGET)),
        (true, true) => shell::kit::danger_sized(ui, text, vec2(0.0, shell::kit::TOUCH_TARGET)),
    };
    let confirm_id = egui::Id::unique("set-aside-confirm").with(place);
    let mut confirming = ui.data(|d| d.get_temp::<bool>(confirm_id).unwrap_or(false)) && !a.removing;
    // Outlined, not filled: the buttons inside are filled with `field`.
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.hairline)).corner_radius(8).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
        let width = ui.available_width().min(560.0);
        if shell::kit::touch(ui.ctx()) {
            ui.set_width(width);
        } else {
            ui.set_max_width(width);
        }
        let (title, body) = set_aside_text(a);
        ui.label(egui::RichText::new(title).font(FontId::new(13.0, semibold())).color(t.text));
        ui.add_space(2.0);
        ui.add(egui::Label::new(egui::RichText::new(body).size(12.0).color(t.muted)).wrap());
        ui.add_space(10.0);
        if a.removing {
            ui.label(egui::RichText::new("Removing…").size(12.0).color(t.muted));
        } else if confirming {
            let ask = format!("Delete {} from the downloads folder? This can't be undone.", files_and_bytes(a));
            ui.add(egui::Label::new(egui::RichText::new(ask).size(12.0).color(t.text)).wrap());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if button(ui, "Delete", true).clicked() {
                    actions.push(Action::Offline(OfflineAction::RemoveSetAside));
                    confirming = false;
                }
                ui.add_space(4.0);
                if button(ui, "Cancel", false).clicked() {
                    confirming = false;
                }
            });
        } else {
            // One under the other where a phone's font leaves no room.
            ui.horizontal_wrapped(|ui| {
                if a.unknown > 0 {
                    if button(ui, &format!("Show in {}", crate::folder::FILE_MANAGER), false).clicked() {
                        actions.push(Action::Offline(OfflineAction::RevealSetAside));
                    }
                    ui.add_space(4.0);
                    if button(ui, "Remove them…", false).clicked() {
                        confirming = true;
                    }
                } else if button(ui, "Dismiss", false).clicked() {
                    // Nothing to delete but the unreadable list itself.
                    actions.push(Action::Offline(OfflineAction::RemoveSetAside));
                }
            });
            ui.add_space(6.0);
            let why = if a.unknown > 0 { "Until then, Ond doesn't tidy up that folder." } else { "Until then, Ond doesn't tidy up the downloads folder." };
            ui.label(egui::RichText::new(why).size(12.0).color(t.muted));
        }
    });
    ui.data_mut(|d| d.insert_temp(confirm_id, confirming));
}

/// Why a pin isn't finished, in a few words.
pub fn pin_text(snap: &Snapshot, s: &PinSummary) -> String {
    let count = format!("{} of {}", s.done, s.total);
    if s.complete() {
        return format!("Downloaded · {}", crate::fmt::bytes(s.bytes_done));
    }
    if snap.paused {
        format!("Paused · {count}")
    } else if s.failed > 0 && !s.downloading && s.done + s.failed == s.total {
        format!("{} couldn't download · {count}", s.failed)
    } else if !snap.online && !s.downloading {
        format!("Waiting for the server · {count}")
    } else if snap.limit_reached && !s.downloading {
        format!("Storage limit reached · {count}")
    } else {
        format!("Downloading · {count}")
    }
}

impl ViewCtx<'_> {
    /// A mark and a few words next to the Play buttons, only when `pin` is kept.
    pub(super) fn pin_status(&self, ui: &mut Ui, pin: &Pin) {
        let Some(s) = self.downloads.snap.pin(pin) else { return };
        let Some(m) = pin_mark(Some(s)) else { return };
        let t = Tokens::of(ui);
        let (r, resp) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        mark(ui, r.center(), 12.0, m);
        resp.on_hover_text(m.hint());
        ui.label(egui::RichText::new(pin_text(&self.downloads.snap, s)).size(12.0).color(t.muted));
    }

    pub(super) fn offline_page(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let snap = self.downloads.snap.clone();
        let albums: Vec<(usize, &PinSummary)> = snap
            .pins
            .iter()
            .filter_map(|p| {
                if let Pin::Album(id) = &p.pin
                    && p.complete()
                {
                    self.data.by_id.get(id).map(|&i| (i, p))
                } else {
                    None
                }
            })
            .collect();
        let playlists: Vec<&PinSummary> = snap.pins.iter().filter(|p| matches!(p.pin, Pin::Playlist(_)) && p.complete()).collect();
        let songs: Vec<&PinSummary> = snap.pins.iter().filter(|p| matches!(p.pin, Pin::Track(_)) && p.complete()).collect();

        // Something still on its way is listed once, under "In progress", and
        // moves to its own group when it's done.
        let mut parts = Vec::new();
        for (n, word) in [(albums.len(), "album"), (playlists.len(), "playlist"), (songs.len(), "song")] {
            if n > 0 {
                parts.push(crate::fmt::plural(n, word));
            }
        }
        self.heading(ui, "Offline", (!parts.is_empty()).then(|| parts.join(" · ")));

        let notice = if self.session.work_offline {
            Some("Offline mode. Downloaded music still plays.")
        } else if !self.session.online && self.session.settings.is_some() {
            Some("Can't reach the server. Downloaded music still plays.")
        } else {
            None
        };
        if let Some(notice) = notice {
            ui.horizontal(|ui| {
                icons::inline(ui, Icon::Offline, t.muted);
                ui.label(egui::RichText::new(notice).size(12.5).color(t.muted));
            });
            ui.add_space(10.0);
        }

        self.storage_line(ui, &snap);
        ui.add_space(14.0);

        if snap.set_aside.is_some() {
            set_aside_notice(ui, &snap, self.actions, "page");
            ui.add_space(18.0);
        }

        if snap.pins.is_empty() {
            crate::widgets::empty_state(
                ui,
                Icon::Download,
                "Nothing downloaded yet",
                if shell::kit::touch(ui.ctx()) {
                    "Choose “Make available offline” from an album’s or playlist’s menu."
                } else {
                    "Choose “Make available offline” from an album’s or playlist’s menu, or press ⇧⌘D on its page."
                },
            );
            return;
        }

        super::layout::into_gutter(ui, |ui| {
            let out = egui::ScrollArea::vertical().id_salt("offline").auto_shrink(false).content_margin(super::layout::gutter(ui)).show(ui, |ui| {
                let in_progress: Vec<&PinSummary> = snap.pins.iter().filter(|p| !p.complete()).collect();
                if !in_progress.is_empty() {
                    self.in_progress(ui, &snap, &in_progress);
                    ui.add_space(22.0);
                }
                if !albums.is_empty() {
                    crate::widgets::section(ui, "Albums");
                    ui.add_space(8.0);
                    let (cols, tile) = grid_metrics(ui, ui.available_width());
                    let ids: Vec<usize> = albums.iter().map(|(i, _)| *i).collect();
                    for chunk in ids.chunks(cols) {
                        self.grid_row(ui, chunk, tile);
                    }
                }
                if !playlists.is_empty() {
                    ui.add_space(6.0);
                    crate::widgets::section(ui, "Playlists");
                    ui.add_space(6.0);
                    for p in &playlists {
                        self.pin_row(ui, &snap, p);
                    }
                    ui.add_space(16.0);
                }
                if !songs.is_empty() {
                    crate::widgets::section(ui, "Songs");
                    ui.add_space(6.0);
                    for p in &songs {
                        self.pin_row(ui, &snap, p);
                    }
                }
                ui.add_space(24.0);
            });
            shell::kit::note_scroll(ui.ctx(), out.state.clamped_offset().y);
        });
    }

    /// The storage summary, then the limit and Finder.
    pub(super) fn storage_line(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let t = Tokens::of(ui);
        let touch = shell::kit::touch(ui.ctx());
        if touch {
            ui.add(egui::Label::new(egui::RichText::new(storage_used(snap, shell::kit::machine(ui.ctx()))).size(13.0).color(t.muted)).wrap());
        }
        let button = |ui: &mut Ui, text: &str| {
            if touch { shell::kit::menu_label_sized(ui, text, t.text, shell::kit::TOUCH_TARGET) } else { link(ui, text, FontId::proportional(12.0), t.muted) }
        };
        let row = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Before the first download the empty state below already says
            // so; only the free space is worth a line then.
            let used = if snap.used_bytes == 0 {
                snap.free_bytes.map(|free| format!("{} free", crate::fmt::bytes(free)))
            } else {
                Some(storage_used(snap, shell::kit::machine(ui.ctx())))
            };
            if let Some(used) = used.filter(|_| !touch) {
                ui.label(egui::RichText::new(used).size(12.0).color(t.muted));
                ui.label(egui::RichText::new("  ·  ").size(12.0).color(t.muted));
            }
            let limit = match snap.limit {
                Some(b) => format!("Limit {}", crate::fmt::bytes(b)),
                None => "No limit".to_owned(),
            };
            let resp = button(ui, &limit);
            shell::kit::menu(&resp, |ui| {
                ui.label(egui::RichText::new("Storage limit").font(FontId::new(12.0, semibold())));
                limit_choices(ui, snap.limit, self.actions);
            });
            if touch {
                ui.add_space(16.0);
            } else {
                ui.label(egui::RichText::new("  ·  ").size(12.0).color(t.muted));
            }
            let resp = button(ui, "Location").on_hover_text(self.downloads.base.display().to_string());
            shell::kit::menu(&resp, |ui| {
                ui.label(egui::RichText::new(self.downloads.base.display().to_string()).size(11.0).color(t.muted));
                if ui.button(format!("Show in {}", crate::folder::FILE_MANAGER)).clicked() {
                    self.actions.push(Action::Offline(OfflineAction::Reveal));
                }
                if ui.button("Change…").clicked() {
                    self.actions.push(Action::Offline(OfflineAction::Move));
                }
            });
        };
        if touch {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), shell::kit::TOUCH_TARGET), Sense::hover());
            super::layout::hang(ui, "storage", rect.translate(vec2(-super::browse::MENU_INSET, 0.0)), row);
        } else {
            ui.horizontal(row);
        }
    }

    /// What's still downloading, with pause / resume and retry.
    pub(super) fn in_progress(&mut self, ui: &mut Ui, snap: &Snapshot, pins: &[&PinSummary]) {
        let t = Tokens::of(ui);
        ui.horizontal(|ui| {
            crate::widgets::section(ui, "In progress");
            ui.add_space(10.0);
            let (label, pause) = if snap.paused { ("Resume", false) } else { ("Pause", true) };
            let touch = shell::kit::touch(ui.ctx());
            let button = |ui: &mut Ui, text: &str| {
                if touch {
                    shell::kit::quiet_button_sized(ui, None, text, vec2(0.0, shell::kit::TOUCH_TARGET))
                } else {
                    link(ui, text, FontId::proportional(12.0), t.accent)
                }
            };
            if button(ui, label).clicked() {
                self.actions.push(Action::Offline(OfflineAction::Pause(pause)));
            }
            if snap.failed > 0 {
                ui.add_space(10.0);
                if button(ui, "Retry failed").clicked() {
                    self.actions.push(Action::Offline(OfflineAction::Retry));
                }
            }
        });
        ui.add_space(6.0);
        for p in pins {
            self.pin_row(ui, snap, p);
        }
    }

    /// One kept album / playlist / song: art, name, status, and a thin bar
    /// while it's on its way. Click opens it; right-click plays or removes.
    pub(super) fn pin_row(&mut self, ui: &mut Ui, snap: &Snapshot, p: &PinSummary) {
        let t = Tokens::of(ui);
        let touch = shell::kit::touch(ui.ctx());
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width().min(shell::kit::LIST_W), if touch { shell::kit::TOUCH_ROW_H } else { 48.0 }), Sense::click());
        // Off screen: keep the space, skip the rest (thousands of kept songs).
        if !ui.is_rect_visible(rect) {
            return;
        }
        let (cover, name, open) = match &p.pin {
            Pin::Book(_) => return,
            Pin::Album(id) => {
                let a = self.data.album(id);
                (a.and_then(|a| a.cover_art.clone()), a.map_or_else(|| p.label.clone(), |a| a.name.clone()), Some(Route::Album(id.clone())))
            }
            Pin::Playlist(id) => (None, p.label.clone(), Some(Route::Playlist { id: id.clone(), name: p.label.clone() })),
            Pin::Track(id) => {
                let key = self.downloads.tracks().key(id);
                let tr = key.as_ref().and_then(|k| self.data.track(&k.item));
                let cover = tr.and_then(|t| self.data.cover_for(t)).map(str::to_owned);
                (cover, p.label.clone(), tr.map(|t| Route::Album(t.album_id.clone())))
            }
        };
        if resp.hovered() {
            ui.painter().rect_filled(rect, 6.0, t.hover);
        }
        let art = if touch {
            Rect::from_min_size(pos2(rect.left(), rect.center().y - 20.0), vec2(40.0, 40.0))
        } else {
            Rect::from_min_size(pos2(rect.left() + 6.0, rect.top() + 6.0), vec2(36.0, 36.0))
        };
        match (&p.pin, cover) {
            (Pin::Playlist(_), _) => {
                ui.painter().rect_filled(art, 4.0, t.field);
                icons::paint(ui.painter(), art.shrink(11.0), Icon::List, t.muted);
            }
            (_, cover) => self.art.paint(ui, art, cover.as_deref(), 4.0),
        }
        let x = art.right() + 12.0;
        let right_w = 150.0;
        // For touch the mark keeps clear of the More button, and the bar runs
        // under the text.
        let w = rect.right() - x - if touch { 52.0 } else { right_w } - 10.0;
        let (name_size, sub_size) = if touch { (14.5, 12.5) } else { (13.0, 12.0) };
        let g = elide(ui, &name, FontId::proportional(name_size), t.text, w);
        ui.painter().galley(pos2(x, rect.center().y - g.size().y), g, t.text);
        let status = pin_text(snap, p);
        let g = elide(ui, &status, FontId::proportional(sub_size), t.muted, w);
        ui.painter().galley(pos2(x, rect.center().y + 1.0), g, t.muted);
        if !p.complete() {
            let bar = if touch {
                Rect::from_min_size(pos2(x, rect.bottom() - 6.0), vec2(w, 3.0))
            } else {
                Rect::from_min_size(pos2(rect.right() - right_w, rect.center().y - 1.5), vec2(right_w - 34.0, 3.0))
            };
            ui.painter().rect_filled(bar, 1.5, t.hairline);
            let mut fill = bar;
            fill.set_width(bar.width() * p.fraction());
            ui.painter().rect_filled(fill, 1.5, if snap.paused { t.muted } else { t.accent });
        }
        if let Some(m) = pin_mark(Some(p)) {
            mark(ui, pos2(rect.right() - if touch { 42.0 } else { 14.0 }, rect.center().y), 12.0, m);
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if resp.clicked()
            && let Some(route) = open
        {
            self.actions.push(Action::Go(route));
        }
        let menu = |this: &mut Self, ui: &mut Ui| {
            if ui.button("Play").clicked() {
                match &p.pin {
                    Pin::Book(_) => {}
                    Pin::Album(id) => this.actions.push(Action::Album(id.clone(), QueueAction::Play { start: 0 })),
                    Pin::Playlist(id) => this.actions.push(Action::Playlist(id.clone(), QueueAction::Play { start: 0 })),
                    Pin::Track(id) => {
                        if let Some(tr) = this.downloads.tracks().key(id).and_then(|k| this.data.track(&k.item)).cloned() {
                            this.play_from_album(&tr, QueueAction::Play { start: 0 });
                        }
                    }
                }
                ui.close();
            }
            if ui.button("Remove download").clicked() {
                this.actions.push(Action::Offline(OfflineAction::Unpin(p.pin.clone())));
            }
        };
        if touch {
            let more = shell::kit::row_more(ui, rect, &p.pin, &format!("More for {name}"));
            shell::kit::menu(&more, |ui| menu(self, ui));
        }
        shell::kit::context_menu(&resp, |ui| menu(self, ui));
    }
}

/// The mark a track gets, from its download's state.
pub fn track_mark(state: Option<&offline::TrackState>) -> Option<Mark> {
    Some(match state? {
        offline::TrackState::Done { .. } => Mark::Done,
        offline::TrackState::Queued => Mark::Progress(0.0),
        offline::TrackState::Downloading { done, total } => Mark::Progress(total.map_or(0.0, |t| *done as f32 / t.max(1) as f32)),
        offline::TrackState::Failed { .. } => Mark::Failed,
    })
}

/// The mark an album, playlist or song gets, from its pin.
pub fn pin_mark(sum: Option<&offline::PinSummary>) -> Option<Mark> {
    sum.map(|s| Mark::of_counts(s.done, s.failed, s.total, s.downloading, s.fraction()))
}
