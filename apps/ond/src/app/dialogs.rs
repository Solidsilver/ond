//! Sheets over the window: naming a playlist, confirming a delete or a sign-out, asking
//! whether to keep the tracks you added, offering an Ond copy of a server
//! playlist that can't hold another source's songs, the keyboard shortcut
//! list (⌘/) and settings (⌘,). One at a time; Esc or a click outside closes it.

use super::commands::PlaylistAction;
use super::{Action, OndApp};
use crate::keys::{BINDINGS, GROUPS};
use crate::theme::{Tokens, semibold};
use crate::widgets::{primary, secondary};
use egui::{FontId, Key, Modifiers, vec2};
use library::Track;
use shell::kit::{DIALOG_W, ShortcutGroup, ask_in, confirm_in, shortcuts_sheet};

pub enum Overlay {
    SignOutSource {
        account: accounts::AccountId,
    },
    MixedPlaylist,
    Shortcuts,
    Settings,
    /// Name a new playlist holding `tracks` (empty for File › New Playlist).
    NewPlaylist {
        name: String,
        tracks: Vec<Track>,
    },
    Rename {
        id: String,
        name: String,
    },
    Delete {
        id: String,
        name: String,
    },
    /// Sign out of `host` (its name, without the scheme)? Asked from
    /// Settings, a No goes back there.
    SignOut {
        host: String,
        from_settings: bool,
    },
    /// Remove the source `id` (called `name`)? Asked from Settings.
    RemoveSource {
        id: accounts::AccountId,
        name: String,
    },
    /// Playing something new while the user has added tracks: keep them or
    /// clear them? (Settings › Queue › Playing something new: Ask.)
    KeepAdded {
        tracks: Vec<Track>,
        source: crate::queue::Source,
        action: super::QueueAction,
        added: usize,
    },
}

impl Overlay {
    pub fn new_playlist(tracks: Vec<Track>) -> Self {
        Overlay::NewPlaylist { name: String::new(), tracks }
    }
}

/// Whether the open name dialog has focused its field yet. Cleared whenever
/// no name dialog is up, however it closed, so the next one focuses again.
fn name_focused_id() -> egui::Id {
    egui::Id::unique("overlay-name-focused")
}

impl OndApp {
    pub(super) fn overlay_ui(&mut self, ctx: &egui::Context) {
        if !matches!(self.ui.overlay, Some(Overlay::NewPlaylist { .. } | Overlay::Rename { .. })) {
            ctx.data_mut(|d| d.remove::<bool>(name_focused_id()));
        }
        if matches!(self.ui.overlay, Some(Overlay::Settings)) {
            self.settings_window(ctx);
            return;
        }
        // Experimental keys are listed only while their experiment is on.
        let visualizer = self.ui.prefs.experimental.visualizer;
        let mixed_body = if matches!(self.ui.overlay, Some(Overlay::MixedPlaylist)) { self.mixed_playlist_body() } else { String::new() };
        let Some(overlay) = self.ui.overlay.as_mut() else { return };
        let id = egui::Id::unique("overlay");
        let frame = shell::kit::sheet_frame(ctx);
        let mut done: Option<Option<Action>> = None;
        let modal = egui::Modal::new(id).frame(frame).show(ctx, |ui| {
            let t = Tokens::of(ui);
            let width = dialog_w(ctx);
            match overlay {
                Overlay::SignOutSource { account } => {
                    if let Some(yes) = confirm_in(
                        ui,
                        width,
                        "Sign out of this source?",
                        "Ond forgets its saved password. Its library and queue entries stay on this computer.",
                        "Sign out",
                    ) {
                        done = Some(yes.then(|| Action::ForSource(*account, Box::new(Action::SignOut))));
                    }
                }
                Overlay::MixedPlaylist => {
                    if let Some(yes) = ask_in(ui, width, "Make an Ond playlist instead?", &mixed_body, "Make Ond playlist") {
                        done = Some(Some(Action::PlaylistEdit(PlaylistAction::AcceptMixed(yes))));
                    }
                }
                Overlay::Shortcuts => {
                    if shortcuts_ui(ui, visualizer) {
                        done = Some(None);
                    }
                }
                // Drawn by `settings_window` above, which returns first.
                Overlay::Settings => {}
                Overlay::NewPlaylist { name, tracks } => {
                    let what = match tracks.len() {
                        0 => String::new(),
                        1 => format!("With “{}”", tracks[0].title),
                        n => format!("With {n} songs"),
                    };
                    if let Some(ok) = name_dialog(ui, "New playlist", &what, name, "Create") {
                        done = Some(ok.then(|| Action::PlaylistEdit(PlaylistAction::Create { name: name.clone(), tracks: std::mem::take(tracks) })));
                    }
                }
                Overlay::Rename { id, name } => {
                    if let Some(ok) = name_dialog(ui, "Rename playlist", "", name, "Rename") {
                        done = Some(ok.then(|| Action::PlaylistEdit(PlaylistAction::Rename { id: id.clone(), name: name.clone() })));
                    }
                }
                Overlay::KeepAdded { tracks, source, action, added } => {
                    ui.set_width(dialog_w(ui.ctx()));
                    let what = if *added == 1 { "the track you added".to_owned() } else { format!("the {added} tracks you added") };
                    ui.label(egui::RichText::new("Keep what you added?").font(FontId::new(15.0, semibold())).color(t.text));
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("Keep {what} to play after this, or clear them from the queue.")).size(12.0).color(t.muted),
                        )
                        .wrap(),
                    );
                    ui.add_space(18.0);
                    let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                    let mut answer = None;
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if answer_primary(ui, "Keep").clicked() || enter {
                                answer = Some(true);
                            }
                            ui.add_space(4.0);
                            if answer_secondary(ui, "Clear").clicked() {
                                answer = Some(false);
                            }
                        });
                    });
                    if let Some(keep) = answer {
                        done = Some(Some(Action::TracksAnswered { tracks: std::mem::take(tracks), source: source.clone(), action: *action, keep }));
                    }
                }
                Overlay::SignOut { host, .. } => {
                    let title = if host.is_empty() { "Sign out?".to_owned() } else { format!("Sign out of {host}?") };
                    let body = "Playback stops and the queue clears. Ond forgets the password. Downloads stay on this computer.";
                    if let Some(yes) = confirm_in(ui, width, &title, body, "Sign out") {
                        done = Some(yes.then_some(Action::SignOut));
                    }
                }
                Overlay::RemoveSource { id, name } => {
                    let body = "Ond forgets its library on this computer. Your music files are kept, untouched.";
                    if let Some(yes) = confirm_in(ui, width, &format!("Remove “{name}”?"), body, "Remove") {
                        done = Some(yes.then(|| super::SourceAction::Remove(*id).into()));
                    }
                }
                Overlay::Delete { id, name } => {
                    let body = if self.session.source_caps().playlists {
                        "This deletes the playlist on the server. The songs stay in your library."
                    } else {
                        "This deletes the playlist. The songs stay in your library."
                    };
                    if let Some(yes) = confirm_in(ui, width, &format!("Delete “{name}”?"), body, "Delete") {
                        done = Some(yes.then(|| Action::PlaylistEdit(PlaylistAction::Delete { id: id.clone() })));
                    }
                }
            }
        });
        if modal.should_close() {
            done = Some(None);
        }
        // Closed without an answer, the offer is declined, so it's not left waiting.
        if matches!(done, Some(None)) && matches!(self.ui.overlay, Some(Overlay::MixedPlaylist)) {
            done = Some(Some(Action::PlaylistEdit(PlaylistAction::AcceptMixed(false))));
        }
        if let Some(action) = done {
            ctx.data_mut(|d| d.remove::<bool>(name_focused_id()));
            let back_to_settings =
                action.is_none() && matches!(self.ui.overlay, Some(Overlay::SignOut { from_settings: true, .. } | Overlay::RemoveSource { .. }));
            self.ui.overlay = back_to_settings.then_some(Overlay::Settings);
            if let Some(a) = action {
                self.actions.push(a);
            }
        }
    }
}

/// A dialog's width: the kit's, or what a phone has room for.
fn dialog_w(ctx: &egui::Context) -> f32 {
    if shell::kit::touch(ctx) { DIALOG_W.min(ctx.content_rect().width() - 72.0) } else { DIALOG_W }
}

/// A dialog's filled answer, and the one beside it: a thumb's height on touch.
fn answer_primary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    if shell::kit::touch(ui.ctx()) { shell::kit::primary_sized(ui, None, label, vec2(0.0, shell::kit::TOUCH_TARGET)) } else { primary(ui, None, label) }
}

fn answer_secondary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    if shell::kit::touch(ui.ctx()) { shell::kit::secondary_sized(ui, label, vec2(0.0, shell::kit::TOUCH_TARGET)) } else { secondary(ui, label) }
}

/// Title, a name field (focused, ⏎ submits) and Cancel / `verb`.
/// `Some(true)` submits, `Some(false)` cancels.
fn name_dialog(ui: &mut egui::Ui, title: &str, sub: &str, name: &mut String, verb: &str) -> Option<bool> {
    let t = Tokens::of(ui);
    ui.set_width(dialog_w(ui.ctx()));
    ui.label(egui::RichText::new(title).font(FontId::new(15.0, semibold())).color(t.text));
    if !sub.is_empty() {
        ui.add_space(2.0);
        ui.label(egui::RichText::new(sub).size(12.0).color(t.muted));
    }
    ui.add_space(14.0);
    let field =
        ui.add(egui::TextEdit::singleline(name).hint_text("Playlist name").desired_width(dialog_w(ui.ctx())).margin(vec2(10.0, 7.0)).background_color(t.field));
    // Focus once; after that the user may tab away.
    if !ui.data(|d| d.get_temp::<bool>(name_focused_id()).unwrap_or(false)) {
        field.request_focus();
        ui.data_mut(|d| d.insert_temp(name_focused_id(), true));
    }
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    ui.add_space(18.0);
    let mut out = None;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if answer_primary(ui, verb).clicked() || enter {
                out = Some(true);
            }
            ui.add_space(4.0);
            if answer_secondary(ui, "Cancel").clicked() {
                out = Some(false);
            }
        });
    });
    out
}

/// The key map in the kit's shortcuts sheet, in two or three columns (three
/// when the window is wide). Rows with the same label merge their keys.
/// True when the sheet's close button was clicked.
fn shortcuts_ui(ui: &mut egui::Ui, visualizer: bool) -> bool {
    let groups: Vec<ShortcutGroup<'_>> = GROUPS
        .iter()
        .map(|g| ShortcutGroup {
            name: g,
            rows: group_rows(g).iter().filter(|(l, _)| visualizer || *l != "Visualizer").map(|(l, keys)| (*l, keys.as_slice())).collect(),
        })
        .collect();
    shortcuts_sheet(ui, &groups, 2..=3)
}

/// A group's rows, worked out once (the key map is fixed).
fn group_rows(group: &str) -> &'static [(&'static str, Vec<&'static str>)] {
    type Rows = Vec<(&'static str, Vec<&'static str>)>;
    static ALL: std::sync::OnceLock<Vec<(&'static str, Rows)>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| GROUPS.iter().map(|g| (*g, rows(g))).collect()).iter().find(|(g, _)| *g == group).map_or(&[], |(_, r)| r.as_slice())
}

/// One group's rows: (label, keys), keys merged for repeated labels.
fn rows(group: &str) -> Vec<(&'static str, Vec<&'static str>)> {
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for b in BINDINGS.iter().filter(|b| b.group == group) {
        match out.iter_mut().find(|(l, _)| *l == b.label) {
            Some((_, keys)) => keys.push(b.keys),
            None => out.push((b.label, vec![b.keys])),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_labels_merge_their_keys() {
        let go = rows("Go");
        let search = go.iter().find(|(l, _)| *l == "Search").unwrap();
        assert_eq!(search.1, ["⌘K", "⌘F", "/"]);
        // Every group has something to show.
        assert!(GROUPS.iter().all(|g| !rows(g).is_empty()));
    }
}
