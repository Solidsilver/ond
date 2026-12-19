//! ⌘K (or ⌘F, or / outside a text field): find a book and open or play it
//! without leaving the keyboard. The sheet is the kit's, Ond's palette;
//! this says what the rows are (`search` finds them) and what the keys do.
//!
//! ⏎ opens a book's page and ⌘⏎ plays or resumes it, as its page's button
//! would. ⏎ on a series opens its page; an author or narrator has no page
//! yet, so choosing one puts its name in the field, which lists its books.
//!
//! With more than one library, what's typed also finds "Show library: Kids"
//! and "Show all libraries" (listed last, under Libraries), and a search
//! narrowed to one library says under its results how many more books match
//! in the others; clicking that shows all of them, keeping the query.
//!
//! In the compact layout ([`super::phone`]) the palette is the whole window,
//! the kit's touch layout: no keys shown, and a close button for Escape.
//! It covers the page entirely, so the page needn't be drawn under it
//! ([`RedeApp::palette_covers_page`]).

use super::nav::Route;
use super::search::{BookIndex, Hit, Results};
use super::view_ctx::ViewCtx;
use super::{Action, RedeApp, library};
use egui::Rect;
use shell::icons::Icon;
use shell::kit::{self, PaletteRow, PaletteState};
use shell::search::{Hay, Matcher, Query, scored};
use sources::ItemSummary;
use std::sync::Arc;

#[derive(Default)]
pub struct Palette {
    /// What's typed, and the row selected.
    pub state: PaletteState,
    results: Results,
    matcher: Matcher,
    /// The index the results came from. Held, so a new listing (a new
    /// index) is told apart from this one and searched again.
    index: Option<Arc<BookIndex>>,
    /// A name was chosen: once its books are listed, the first is selected,
    /// so ⏎ again opens it.
    to_book: bool,
    /// The library commands what's typed finds, after the results.
    commands: Vec<Command>,
}

/// A library command: what it reads, and the library it shows (`None` for
/// all of them).
#[derive(Debug, Clone, PartialEq)]
struct Command {
    title: String,
    detail: String,
    library: Option<sources::LibraryId>,
}

/// The library commands there are while the account has a choice to make:
/// every library but the one shown, and all of them while narrowed.
fn commands(choice: Option<&super::sidebar::LibraryChoice>) -> Vec<Command> {
    let Some(choice) = choice else { return Vec::new() };
    let books = |n: usize| if n == 1 { "1 book".to_owned() } else { format!("{n} books") };
    let mut out: Vec<Command> = choice
        .libraries
        .iter()
        .filter(|(id, ..)| choice.shown.as_ref() != Some(id))
        .map(|(id, name, n)| Command { title: format!("Show library: {name}"), detail: format!("Library · {}", books(*n)), library: Some(id.clone()) })
        .collect();
    if choice.shown.is_some() {
        let total = choice.libraries.iter().map(|(.., n)| n).sum();
        out.push(Command { title: "Show all libraries".into(), detail: format!("{} libraries · {}", choice.libraries.len(), books(total)), library: None });
    }
    out
}

impl Palette {
    /// Puts a name in the field; its books are listed next frame.
    pub fn show_name(&mut self, name: String) {
        self.state.replace_query(name);
        self.index = None;
        self.to_book = true;
    }

    /// `query` in the field as if typed: searched next frame, the first row
    /// selected.
    #[cfg(test)]
    pub fn typed(&mut self, query: &str) {
        self.state.replace_query(query.into());
        self.index = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verb {
    Open,
    Play,
}

const BOOK_KEYS: &str = "⏎ open    ⌘⏎ play";
const NAME_KEYS: &str = "⏎ show books";
const SERIES_KEYS: &str = "⏎ open";
const LIBRARY_KEYS: &str = "⏎ show";

const TEXT: kit::PaletteText = kit::PaletteText {
    placeholder: "Search books, authors, narrators and series",
    footer: "⏎ open    ⌘⏎ play or resume    ⏎ on a person lists their books",
    no_matches: "No books match",
};

/// The compact layout's: a placeholder that fits a phone, and no keys.
const TOUCH_TEXT: kit::PaletteText = kit::PaletteText { placeholder: "Search books, people and series", footer: "", no_matches: "No books match" };

/// How the palette is laid out in a full window `size` big: the whole
/// window wherever the compact layout is drawn.
fn layout(size: egui::Vec2) -> kit::PaletteLayout {
    if super::phone::compact(size) { kit::PaletteLayout::Full } else { kit::PaletteLayout::Sheet }
}

impl RedeApp {
    /// The palette is up and fills the window, so nothing under it shows:
    /// the compact layout can skip drawing its page (and the page's covers,
    /// as the on-screen keyboard resizes the window) while it's open.
    pub(super) fn palette_covers_page(&self) -> bool {
        self.ui.palette.is_some() && self.mode == crate::window::Mode::Full && self.phone.compact
    }
}

impl ViewCtx<'_> {
    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        if self.palette.is_none() {
            return;
        }
        let choice = self.library_choice();
        let Some(palette) = self.palette.as_mut() else { return };
        let mut verb = palette_keys(ctx);
        let index = self.books.index(self.effective_library);
        let books = Arc::clone(self.books.all());
        let Palette { state, results, matcher, index: searched, to_book, commands: found } = palette;
        let mut rows = Rows {
            commands: commands(choice.as_ref()),
            found,
            narrowed: self.effective_library.is_some(),
            index: &index,
            books: &books,
            positions: self.positions,
            player: self.player,
            speed: self.playback.speed,
            art: &mut *self.art,
            results,
            matcher,
        };
        // Opened, a name chosen, or a new listing: search what's typed.
        if !searched.as_ref().is_some_and(|i| Arc::ptr_eq(i, &index)) {
            *searched = Some(Arc::clone(&index));
            kit::PaletteRows::search(&mut rows, &state.query);
            let total: usize = kit::PaletteRows::groups(&rows).iter().map(|(_, n)| n).sum();
            state.selected = state.selected.min(total.saturating_sub(1));
            if std::mem::take(to_book) {
                let first = (0..rows.results.len()).find(|&n| matches!(rows.results.hit(n), Some(Hit::Book(_))));
                state.selected = first.unwrap_or(0);
            }
        }
        let layout = layout(ctx.content_rect().size());
        let text = if layout == kit::PaletteLayout::Full { &TOUCH_TEXT } else { &TEXT };
        let out = kit::palette_in(ctx, "rede-palette", text, state, &mut rows, layout);
        if let Some((_, play)) = out.clicked {
            verb = Some(if play { Verb::Play } else { Verb::Open });
        }
        if let Some(choice) = &choice {
            // Every library, with the query kept: the new index searches it again.
            if out.more {
                self.actions.push(choice.action(None));
                return;
            }
            if let Some(command) = verb.and_then(|_| state.selected.checked_sub(rows.results.len())).and_then(|n| rows.found.get(n)) {
                self.actions.push(Action::ClosePalette);
                self.actions.push(choice.action(command.library.clone()));
                return;
            }
        }
        match (verb, rows.results.hit(state.selected)) {
            (Some(verb), Some(Hit::Book(i))) => {
                let id = books[i].id.clone();
                self.actions.push(Action::ClosePalette);
                self.actions.push(if verb == Verb::Play { Action::PlayBook(id) } else { Action::Go(Route::Book(id)) });
            }
            (Some(_), Some(Hit::Name(super::search::Kind::Series, i))) => {
                if let Some(name) = index.name(super::search::Kind::Series, i) {
                    self.actions.push(Action::ClosePalette);
                    self.actions.push(Action::Go(Route::Series(name.name.clone())));
                }
            }
            (Some(_), Some(Hit::Name(kind, i))) => {
                if let Some(name) = index.name(kind, i) {
                    self.actions.push(Action::PaletteName(name.name.clone()));
                }
            }
            _ if out.close => self.actions.push(Action::ClosePalette),
            _ => {}
        }
    }
}

/// The palette's keys this frame, consumed: ⏎, or ⌘⏎. ↑ and ↓ are the
/// kit's.
fn palette_keys(ctx: &egui::Context) -> Option<Verb> {
    use egui::{Key, Modifiers};
    let (play, open) = ctx.input_mut(|i| (i.consume_key(Modifiers::COMMAND, Key::Enter), i.consume_key(Modifiers::NONE, Key::Enter)));
    if play {
        Some(Verb::Play)
    } else if open {
        Some(Verb::Open)
    } else {
        None
    }
}

/// What the rows draw from: the listing and its index, where each book is,
/// and the covers.
struct Rows<'r> {
    /// The library commands there are, and those what's typed found.
    commands: Vec<Command>,
    found: &'r mut Vec<Command>,
    /// The search is narrowed to one library.
    narrowed: bool,
    index: &'r BookIndex,
    books: &'r [ItemSummary],
    positions: &'r super::progress::Positions,
    player: &'r crate::player::Player,
    speed: f32,
    art: &'r mut crate::art::Art,
    results: &'r mut Results,
    matcher: &'r mut Matcher,
}

impl Rows<'_> {
    /// How far into a book the listener is: "4h 57m left" at the speed
    /// they listen at, "Finished", or nothing for a book not started.
    fn progress(&self, book: &ItemSummary) -> Option<String> {
        let position = if self.player.book.as_ref().is_some_and(|b| b.key.item == book.id) {
            self.player.position
        } else {
            let p = self.positions.get(&book.id)?;
            if p.finished {
                return Some("Finished".into());
            }
            p.position.secs()
        };
        let duration = book.duration.filter(|_| position > 0.0)?;
        let speed = f64::from(crate::timeline::normalize_speed(self.speed));
        Some(crate::timeline::span_left((duration - position).max(0.0) / speed))
    }
}

impl kit::PaletteRows for Rows<'_> {
    fn search(&mut self, query: &str) {
        *self.results = self.index.search(query, self.matcher, self.books, self.positions);
        // Commands are found by what's typed, never listed for an empty
        // field, and only by words as typed, not scattered letters.
        self.found.clear();
        if let Some(q) = Query::new(query) {
            let hay: Vec<Hay> = self.commands.iter().map(|c| Hay::new(&c.title)).collect();
            let hits = scored(&q, &hay, self.matcher, |_| 0);
            self.found.extend(hits.iter().filter(|h| h.rank.literal()).map(|h| self.commands[h.index].clone()));
        }
    }

    fn groups(&self) -> Vec<(&'static str, usize)> {
        let mut groups = self.results.groups().to_vec();
        groups.push(("Libraries", self.found.len()));
        groups
    }

    fn more(&self) -> Option<String> {
        let n = self.results.other_libraries;
        (self.narrowed && n > 0).then(|| format!("{n} more in other libraries"))
    }

    /// A book: its cover, its title over its author and how far in it is.
    /// A name: a quiet circle, the name over what it is and how many books.
    fn row(&mut self, ui: &mut egui::Ui, tile: Rect, n: usize) -> PaletteRow {
        if let Some(command) = n.checked_sub(self.results.len()).and_then(|n| self.found.get(n)) {
            kit::palette_icon_tile(ui, tile, Icon::Grid);
            return PaletteRow { title: command.title.clone(), detail: command.detail.clone(), keys: LIBRARY_KEYS, dots: Vec::new() };
        }
        match self.results.hit(n) {
            Some(Hit::Book(i)) => {
                let book = &self.books[i];
                self.art.paint(ui, tile, book.cover.as_deref(), 4.0, &library::stand_in(book));
                let author = library::author_of(book);
                let author = if author.trim().is_empty() { "Unknown author" } else { author };
                let detail = match self.progress(book) {
                    Some(progress) => format!("{author} · {progress}"),
                    None => author.to_owned(),
                };
                PaletteRow { title: book.title.clone(), detail, keys: BOOK_KEYS, dots: Vec::new() }
            }
            Some(Hit::Name(kind, i)) => {
                let series = kind == super::search::Kind::Series;
                kit::palette_icon_tile(ui, tile, if series { Icon::List } else { Icon::Person });
                let keys = if series { SERIES_KEYS } else { NAME_KEYS };
                let Some(name) = self.index.name(kind, i) else { return PaletteRow { title: String::new(), detail: String::new(), keys, dots: Vec::new() } };
                let books = if name.books == 1 { "1 book".to_owned() } else { format!("{} books", name.books) };
                PaletteRow { title: name.name.clone(), detail: format!("{} · {books}", kind.label()), keys, dots: Vec::new() }
            }
            None => PaletteRow { title: String::new(), detail: String::new(), keys: BOOK_KEYS, dots: Vec::new() },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::*;
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::path::Path;

    /// A phone-sized window, as small as Rede opens.
    const PHONE: [f32; 2] = [360.0, 720.0];

    /// A window `size` big with the fixture library in it.
    fn window(dir: &Path, size: [f32; 2]) -> Harness<'static, Option<RedeApp>> {
        let mut h = Harness::builder().with_size(egui::vec2(size[0], size[1])).with_os(egui::os::OperatingSystem::Mac).build_ui_state(
            |ui, app: &mut Option<RedeApp>| {
                if let Some(app) = app {
                    whole_window(ui, |ui| app.main_ui(ui));
                }
            },
            None,
        );
        let ctx = h.ctx.clone();
        *h.state_mut() = Some(app(&ctx, dir, BOOKS.len()));
        h.run_steps(3);
        h
    }

    fn app_mut<'a>(h: &'a mut Harness<'static, Option<RedeApp>>) -> &'a mut RedeApp {
        h.state_mut().as_mut().expect("the fixture app")
    }

    fn open(h: &mut Harness<'static, Option<RedeApp>>) {
        app_mut(h).apply(Action::OpenPalette);
        h.run_steps(3);
    }

    fn type_in(h: &mut Harness<'static, Option<RedeApp>>, text: &str) {
        h.event(egui::Event::Text(text.into()));
        h.run_steps(3);
        assert_eq!(app_mut(h).ui.palette.as_ref().map(|p| p.state.query.as_str()), Some(text));
    }

    #[test]
    fn the_palette_fills_a_phone_window_and_only_there() {
        let min = egui::Vec2::from(crate::MIN_SIZE);
        assert_eq!(layout(egui::Vec2::from(PHONE)), kit::PaletteLayout::Full);
        assert_eq!(layout(min - egui::vec2(1.0, 0.0)), kit::PaletteLayout::Full);
        assert_eq!(layout(egui::vec2(720.0, 330.0)), kit::PaletteLayout::Full, "a phone on its side");
        assert_eq!(layout(min), kit::PaletteLayout::Sheet);
        assert_eq!(layout(egui::Vec2::from(FULL)), kit::PaletteLayout::Sheet);
    }

    #[test]
    fn a_phone_palette_has_a_close_button_a_thumb_can_hit_and_no_key_hints() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE);
        open(&mut h);
        assert!(app_mut(&mut h).palette_covers_page());
        assert!(h.query_by_label("Close (esc)").is_none(), "no esc hint without a keyboard");
        let close = h.get_by_role_and_label(Role::Button, "Close search").rect();
        assert!(close.width() >= 44.0 && close.height() >= 44.0, "{close:?}");
        assert!(close.right() <= PHONE[0] && close.top() >= 0.0, "{close:?}");
        h.get_by_role_and_label(Role::Button, "Close search").click();
        h.run_steps(3);
        assert!(app_mut(&mut h).ui.palette.is_none(), "the close button closes it");
        assert!(!app_mut(&mut h).palette_covers_page());
    }

    #[test]
    fn a_phone_palettes_results_span_the_window_and_a_tap_opens_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE);
        open(&mut h);
        type_in(&mut h, "piranesi");
        let row = h.get_by_role_and_label(Role::ListBoxOption, "Piranesi").rect();
        assert!(row.height() >= 56.0, "rows are a thumb's height: {row:?}");
        assert!(row.width() >= PHONE[0] - 1.0, "rows span the window: {row:?}");
        h.get_by_role_and_label(Role::ListBoxOption, "Piranesi").click();
        h.run_steps(3);
        assert!(app_mut(&mut h).ui.palette.is_none());
        assert_eq!(app_mut(&mut h).ui.nav.current(), &book_route(2));
    }

    #[test]
    fn a_phone_palette_shows_on_its_first_frame_and_follows_the_keyboard_resizing_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE);
        // The frame after it's asked for draws it, with nothing measured
        // invisibly first.
        app_mut(&mut h).apply(Action::OpenPalette);
        h.step();
        assert!(h.query_by_role_and_label(Role::Button, "Close search").is_some_and(|b| !b.rect().is_negative()));
        type_in(&mut h, "le guin");
        // The on-screen keyboard takes the bottom half: the field stays put,
        // and the results end at the window's new foot, ready to scroll.
        let top = h.get_by_role_and_label(Role::Button, "Close search").rect().top();
        h.set_size(egui::vec2(PHONE[0], 360.0));
        h.step();
        assert_eq!(h.get_by_role_and_label(Role::Button, "Close search").rect().top(), top);
        let rows: Vec<egui::Rect> = h.query_all_by_role(Role::ListBoxOption).map(|n| n.rect()).collect();
        assert!(!rows.is_empty());
        let clip = h.ctx.content_rect();
        assert!(rows.iter().all(|r| r.width() >= PHONE[0] - 1.0), "{rows:?}");
        assert_eq!(clip.height(), 360.0);
        // And back when it goes.
        h.set_size(egui::vec2(PHONE[0], PHONE[1]));
        h.step();
        assert_eq!(h.get_by_role_and_label(Role::Button, "Close search").rect().top(), top);
        assert!(app_mut(&mut h).ui.palette.is_some());
    }

    #[test]
    fn the_on_screen_keyboard_slides_in_under_a_phone_palette_without_being_restarted() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE);
        open(&mut h);
        // The keyboard resizes the window a little every frame as it comes.
        // Each frame keeps text input on without interrupting it: an
        // interruption turns it off and on, and the keyboard starts over.
        for height in (380..=720).rev().step_by(20) {
            h.set_size(egui::vec2(PHONE[0], height as f32));
            h.step();
            let ime = h.output().platform_output.ime.as_ref();
            assert!(ime.is_some_and(|ime| !ime.should_interrupt_composition), "at {height}: {ime:?}");
        }
        assert!(app_mut(&mut h).palette_covers_page());
    }

    #[test]
    fn escape_still_closes_a_phone_palette() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), PHONE);
        open(&mut h);
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(app_mut(&mut h).ui.palette.is_none());
    }

    #[test]
    fn a_desktop_window_keeps_the_sheet_with_its_esc_hint() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(dir.path(), FULL);
        open(&mut h);
        assert!(!app_mut(&mut h).palette_covers_page());
        assert!(h.query_by_label("Close search").is_none());
        h.get_by_label("Close (esc)").click();
        h.run_steps(3);
        assert!(app_mut(&mut h).ui.palette.is_none());
    }
}
