//! Library, in the compact layout: the places the sidebar lists and the tab
//! bar has no room for (Artists, Albums, Songs, Offline), as large rows.

use super::Action;
use super::sidebar::place_shown;
use super::view_ctx::ViewCtx;
use crate::icons::Icon;
use crate::nav::Route;
use egui::Ui;

const PLACES: [(&str, Route, Icon); 4] = [
    ("Artists", Route::Artists, Icon::Person),
    ("Albums", Route::Albums, Icon::Disc),
    ("Songs", Route::Songs, Icon::Note),
    ("Offline", Route::Offline, Icon::Download),
];

impl ViewCtx<'_> {
    pub(super) fn library_page(&mut self, ui: &mut Ui) {
        // The tab bar names the page; a window that grew has no bar.
        if !self.ui.phone.frame.compact {
            self.heading(ui, "Library", None);
        }
        self.scope_chips(ui);
        let caps = self.session.caps();
        let out = egui::ScrollArea::vertical().id_salt("library").auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, (label, route, icon)) in PLACES.into_iter().filter(|(_, r, _)| place_shown(r, caps)).enumerate() {
                let sub = self.place_count(&route);
                if shell::phone::place_row(ui, icon, label, &sub, i > 0).clicked() {
                    self.actions.push(Action::Go(route));
                }
            }
        });
        shell::kit::note_scroll(ui.ctx(), out.state.clamped_offset().y);
    }

    /// What a place holds, under its name: "412 albums". Nothing while the
    /// library is still coming in.
    fn place_count(&self, route: &Route) -> String {
        let count = |n: usize, one: &str| if n == 0 { String::new() } else { crate::fmt::plural(n, one) };
        match route {
            Route::Artists => count(self.search.index.as_ref().map_or(0, |i| i.artists.len()), "artist"),
            Route::Albums => count(self.data.albums.len(), "album"),
            Route::Songs => count(self.data.tracks.all.len(), "song"),
            _ => "Music kept on this device".into(),
        }
    }
}
