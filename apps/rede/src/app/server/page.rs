//! The Server place's frame: the server's name with the section picker
//! beside it, what's in the way (no connection, an error the
//! server gave), and the section shown under them.
//!
//! The page only draws. Opening and closing its live work belong to
//! navigation (`RedeApp::travel`), so leaving by any route closes it.
//!
//! Offline, the page keeps what it last saw, dimmed and out of reach, under
//! "Needs a connection": nothing here is queued for later, since a change
//! made from stale data overwrites someone else's.

use super::Section;
use crate::app::Action;
use crate::app::nav::Route;
use crate::app::view_ctx::ViewCtx;
use egui::{RichText, Ui};
use shell::icons::{self, Icon};
use shell::kit;
use shell::theme::Tokens;

impl ViewCtx<'_> {
    pub(in crate::app) fn server_page(&mut self, ui: &mut Ui, section: Section) {
        let t = Tokens::of(ui);
        let server = self.server;
        ui.horizontal(|ui| {
            if !self.phone.compact {
                kit::page_heading(ui, server.label(), None);
            }
            if Section::ALL.len() > 1 {
                // The pill is one piece, so a right-to-left layout keeps its
                // segments in reading order.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut picked = section;
                    if kit::choice(ui, &Section::ALL, &mut picked, None, |s| s.label().into()) {
                        self.actions.push(Action::Go(Route::Server(picked)));
                    }
                });
            }
        });
        let Some(admin) = server.admin.clone() else {
            kit::empty_state(
                ui,
                Icon::Server,
                "Can't manage this server",
                "This account isn't an admin on the server. Sign in as an admin to run the server from here.",
            );
            return;
        };
        let offline = self.sync.offline;
        let data = &server.data;
        if offline {
            let line = match data.last_refresh {
                Some(at) => format!("Needs a connection. This is what the server said {}.", crate::fmt::ago(at)),
                None => "Needs a connection.".to_owned(),
            };
            ui.horizontal_wrapped(|ui| {
                icons::inline(ui, Icon::Offline, t.muted);
                ui.label(RichText::new(line).size(12.5).color(t.muted));
            });
            ui.add_space(10.0);
        }
        if let Some(error) = &data.last_error {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(error.failure.message()).size(12.5).color(t.danger));
                if !offline && kit::link(ui, "Try again", egui::FontId::proportional(12.5), t.accent).clicked() {
                    self.actions.push(Action::Server(super::ServerAction::Refresh));
                }
            });
            ui.add_space(10.0);
        }
        if data.overview.is_none() && data.last_refresh.is_none() {
            if offline {
                kit::empty_state(ui, Icon::Offline, "Needs a connection", "What the server is doing shows here once Rede can reach it.");
            } else if data.last_error.is_none() {
                ui.label(RichText::new("Asking the server…").size(13.0).color(t.muted));
            }
            return;
        }
        egui::ScrollArea::vertical().id_salt("server").auto_shrink(false).show(ui, |ui| {
            if offline {
                ui.disable();
            }
            match section {
                Section::Overview => self.server_overview(ui, &admin.can()),
            }
            ui.add_space(24.0);
        });
    }
}
