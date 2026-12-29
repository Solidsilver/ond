//! The sheets over the window, one at a time, as Ond's: the keyboard
//! shortcuts (⌘/), with its title and a × at the top; Settings (⌘,), the
//! kit's window with Rede's tabs (see `settings_page`); and the questions
//! before signing out, before removing an account, and before removing
//! every download. Esc or a click outside closes each. In the compact
//! layout Settings fills the window instead (see `settings_page`), and a
//! question asked from it shows over it.

use super::settings_page::Tab;
use super::view_ctx::ViewCtx;
use super::{Action, RedeApp};
use egui::Ui;
use shell::kit;

/// Which sheet is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sheet {
    Shortcuts,
    /// On the tab [`super::UiState`] keeps.
    Settings,
    /// Sign out? Asked from Settings, a No goes back there.
    SignOut {
        from_settings: bool,
    },
    /// Remove every download? Asked from Settings, where either answer goes
    /// back.
    RemoveDownloads,
    /// Sign out of an account that isn't in view? Asked from the Sources
    /// tab, where either answer goes back.
    SignOutOf(accounts::AccountId),
    /// Remove an account, and what this computer keeps of it? Asked from
    /// the Sources tab.
    RemoveSource(accounts::AccountId),
}

impl Sheet {
    /// A question asked from Settings, which goes back there.
    pub fn is_from_settings(self) -> bool {
        matches!(self, Sheet::SignOut { from_settings: true } | Sheet::RemoveDownloads | Sheet::SignOutOf(_) | Sheet::RemoveSource(_))
    }
}

/// A group of shortcuts: its name, and each row's description and keys.
type Group = (&'static str, &'static [(&'static str, &'static [&'static str])]);

/// The keyboard shortcuts, grouped, each with the keys that do it. The sheet
/// balances them into two columns: Playback and Chapters, then Window and
/// Navigation.
const SHORTCUTS: [Group; 4] = [
    (
        "Playback",
        &[
            ("Play / pause", &["Space"]),
            ("Skip back", &["←"]),
            ("Skip forward", &["→"]),
            ("Slower", &["["]),
            ("Faster", &["]"]),
            ("Volume up, volume down", &["⌘↑", "⌘↓"]),
            ("Mute / unmute", &["M"]),
        ],
    ),
    ("Chapters", &[("Previous chapter", &["⇧←"]), ("Next chapter", &["⇧→"]), ("Show / hide chapters", &["⌥⌘U"]), ("Add bookmark", &["⌘B"])]),
    (
        "Window",
        &[
            ("Player, and back", &["⇧⌘N"]),
            ("Mini, and back", &["⇧⌘M"]),
            ("Full, Player, Mini", &["⌥⌘1", "⌥⌘2", "⌥⌘3"]),
            ("Zoom in, zoom out", &[shell::zoom::KEYS_IN, shell::zoom::KEYS_OUT]),
            ("Actual size", &[shell::zoom::KEYS_RESET]),
        ],
    ),
    (
        "Navigation",
        &[
            ("Back, forward", &["⌘[", "⌘]"]),
            ("Places (Home – Stats)", &["⌘1", "⌘5"]),
            ("Search", &["⌘K", "⌘F", "/"]),
            ("Collapse / expand sidebar", &["⌥⌘S"]),
            ("Settings", &["⌘,"]),
            ("Keyboard shortcuts", &["⌘/", "?"]),
            ("Close a sheet or menu", &["esc"]),
        ],
    ),
];

impl RedeApp {
    /// The open sheet, if any, over everything else.
    pub(super) fn sheet_ui(&mut self, ctx: &egui::Context) {
        let Some(sheet) = self.sheet else { return };
        if sheet == Sheet::Settings {
            return self.settings_window(ctx);
        }
        if self.phone.compact && sheet.is_from_settings() {
            self.phone_settings(ctx, false);
        }
        let modal = egui::Modal::new(egui::Id::unique("sheet").with(sheet)).frame(kit::sheet_frame(ctx)).show(ctx, |ui| {
            let mut view = self.view();
            let close = match sheet {
                Sheet::Shortcuts => view.shortcuts_sheet(ui),
                Sheet::Settings => false,
                Sheet::SignOut { .. } => view.sign_out_sheet(ui),
                Sheet::RemoveDownloads => view.remove_downloads_sheet(ui),
                Sheet::SignOutOf(id) => view.sign_out_of_sheet(ui, id),
                Sheet::RemoveSource(id) => view.remove_source_sheet(ui, id),
            };
            if close {
                view.actions.push(Action::CloseSheet);
            }
        });
        if modal.should_close() {
            self.actions.push(Action::CloseSheet);
        }
    }
}

impl RedeApp {
    /// Settings in the kit's window, Ond's, on the tab last shown; in the
    /// compact layout, the whole window.
    fn settings_window(&mut self, ctx: &egui::Context) {
        if self.phone.compact {
            return self.phone_settings(ctx, true);
        }
        let labels = Tab::ALL.map(Tab::label);
        let at = Tab::ALL.iter().position(|tab| *tab == self.ui.settings).unwrap_or(0);
        let window = kit::settings_window(ctx, super::BAR_H, &labels, at, "rede-settings", |ui, i| self.view().settings_tab(ui, Tab::ALL[i]));
        if let Some(i) = window.clicked {
            self.ui.settings = Tab::ALL[i];
        }
        if window.close {
            self.actions.push(Action::CloseSheet);
        }
    }
}

impl ViewCtx<'_> {
    /// Sign out of the server? Its Cancel closes the sheet, as the
    /// caller's × would. False otherwise: the answer is an action.
    fn sign_out_sheet(&mut self, ui: &mut Ui) -> bool {
        let host = self.session.account.as_ref().map(|a| super::sidebar::host(&a.server).to_owned()).unwrap_or_default();
        let title = if host.is_empty() { "Sign out?".to_owned() } else { format!("Sign out of {host}?") };
        let body = "Playback stops and Rede forgets the sign-in. Your books and your place in each stay on this computer.";
        match kit::confirm_in(ui, kit::dialog_w(ui.ctx()), &title, body, "Sign out") {
            Some(true) => {
                self.actions.push(Action::SignOut);
                false
            }
            Some(false) => true,
            None => false,
        }
    }

    /// Sign out of an account that isn't in view? Its Cancel goes back to
    /// Settings.
    fn sign_out_of_sheet(&mut self, ui: &mut Ui, id: accounts::AccountId) -> bool {
        let Some(account) = self.accounts.iter().find(|a| a.id == id) else { return true };
        let title = format!("Sign out of {}?", super::sidebar::host(&account.server));
        let body = "Rede forgets the sign-in. Its books and your place in each stay on this computer.";
        match kit::confirm_in(ui, kit::dialog_w(ui.ctx()), &title, body, "Sign out") {
            Some(true) => {
                self.actions.push(super::manage::SourceAction::SignOut(id).into());
                false
            }
            Some(false) => true,
            None => false,
        }
    }

    /// Remove an account? Says what goes with it. Its Cancel goes back to
    /// Settings.
    fn remove_source_sheet(&mut self, ui: &mut Ui, id: accounts::AccountId) -> bool {
        let Some(account) = self.accounts.iter().find(|a| a.id == id) else { return true };
        let title = format!("Remove {}?", account.display_name());
        let body = "Its downloads and its library on this computer are deleted, and Rede forgets the sign-in. \
                    The server keeps your books and your place in each, apart from any listening this computer hasn't sent yet.";
        match kit::confirm_in(ui, kit::dialog_w(ui.ctx()), &title, body, "Remove") {
            Some(true) => {
                self.actions.push(super::manage::SourceAction::Remove(id).into());
                false
            }
            Some(false) => true,
            None => false,
        }
    }

    /// Remove every download? Its Cancel closes the sheet, back to Settings.
    fn remove_downloads_sheet(&mut self, ui: &mut Ui) -> bool {
        let n = self.downloads.snapshot.pins.len() + self.downloads.preparing.len();
        let title = if n == 1 { "Remove 1 download?".to_owned() } else { format!("Remove all {n} downloads?") };
        let body = "Their files are deleted from this computer. The books stay in your library, with your place in each.";
        match kit::confirm_in(ui, kit::dialog_w(ui.ctx()), &title, body, "Remove") {
            Some(true) => {
                self.actions.push(Action::RemoveAllDownloads);
                false
            }
            Some(false) => true,
            None => false,
        }
    }

    /// The keyboard shortcuts in the kit's sheet, Ond's: two columns, or one
    /// in a narrow window (the Player). True when its × was clicked.
    fn shortcuts_sheet(&mut self, ui: &mut Ui) -> bool {
        let groups: Vec<kit::ShortcutGroup<'_>> = SHORTCUTS.iter().map(|(name, rows)| kit::ShortcutGroup { name, rows: rows.to_vec() }).collect();
        kit::shortcuts_sheet(ui, &groups, 1..=2)
    }
}
