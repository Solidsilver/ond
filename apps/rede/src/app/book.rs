//! A book's page, in Ond's album-page idiom: the cover with the title,
//! authors, a line of facts (narrators, series and number, length; a series
//! links to its page) and Play
//! with the download's button set on its bottom edge; under them the
//! description and the chapters, side by side in reading-width columns when
//! the window is wide, one above the other when it isn't. The details are
//! fetched when the page opens.

use super::downloads_page::{BookDownload, download_text};
use super::library::{BOOK_MENU_W, COVER_RADIUS, authors_line};
use super::progress::Listened;
use super::view_ctx::ViewCtx;
use super::{Action, Details};
use crate::fmt;
use crate::widgets::elide;
use egui::{FontId, RichText, Sense, Ui, pos2, vec2};
use shell::icons::{self, Icon};
use shell::theme::{Tokens, semibold};
use sources::ItemSummary;

/// Below this width the cover sits above the text instead of beside it.
/// Wide enough that the Play/Resume + Download + … row never overflows beside
/// the cover in a minimum-width window.
const HEADER_STACK_BELOW: f32 = 560.0;
/// The cover's side beside the text: 30% of the width, within these. A little
/// larger than Ond's album art, since the page is about this one book.
const COVER_MIN: f32 = 176.0;
const COVER_MAX: f32 = 260.0;
/// Narrower than any desktop window's page: a phone. The title is set a
/// little smaller, and the stacked cover gives up height to a short screen
/// so Play stays near the top.
const PHONE_BELOW: f32 = 420.0;
/// On a phone the stacked cover takes at most this share of the page's
/// height.
const PHONE_COVER_SHARE: f32 = 0.45;
/// How far along the book is: the gap under Play, and the bar's widest.
const PROGRESS_GAP: f32 = 14.0;
const PROGRESS_W: f32 = 320.0;
/// The … beside Play: as tall as the button it sits by.
const MORE_SIDE: f32 = 32.0;
/// On a phone, Play spans the header's column at a thumb's height, with the
/// download's button and the … sharing a row under it, as tall.
const PHONE_PLAY_H: f32 = super::phone::TOUCH;
const PHONE_ROW_H: f32 = super::phone::TOUCH;
const PHONE_ROW_GAP: f32 = 8.0;
/// The header text's height before it's first measured.
const HEADER_TEXT_H_GUESS: f32 = 140.0;
/// From this width the description and the chapters sit side by side.
const SPLIT_FROM: f32 = 760.0;
const COLUMN_GAP: f32 = 48.0;
/// The widest a column gets: prose stays readable, and a chapter's length
/// stays near its title instead of drifting to the far edge of the window.
const READING_W: f32 = 600.0;
pub(super) const CHAPTER_ROW_H: f32 = 32.0;
/// A chapter's number ends here (right-aligned, as Ond numbers tracks), and
/// its title starts at `CHAPTER_TITLE_X`.
pub(super) const CHAPTER_NUMBER_RIGHT: f32 = 18.0;
pub(super) const CHAPTER_TITLE_X: f32 = 34.0;
/// The lengths' column, whose numbers end at the row's right edge; the
/// starts' column ends left of it. A row narrower than `CHAPTER_STARTS_FROM`
/// shows the start only under the pointer.
const CHAPTER_LENGTH_W: f32 = 56.0;
const CHAPTER_STARTS_FROM: f32 = 340.0;

impl ViewCtx<'_> {
    pub(super) fn book_page(&mut self, ui: &mut Ui, id: &str) {
        let t = Tokens::of(ui);
        let Some(book) = self.books.by_id(id).cloned() else {
            shell::kit::empty_state(ui, Icon::Headphones, "This book isn't here", "It may have been removed from the server. Sync again to see.");
            return;
        };
        let unplayable = self.unplayable(id);
        let page_w = ui.available_width();
        let out = egui::ScrollArea::vertical().id_salt(("book", id)).auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(page_w);
            self.book_header(ui, &t, &book, page_w);
            ui.add_space(32.0);
            self.details(ui, id, &t);
            if let Some(Details::Loaded(item)) = self.books.details.get(id).cloned() {
                let at = if self.player.book.as_ref().is_some_and(|b| b.key.item == id) {
                    Some(self.player.position)
                } else {
                    // A finished book has every chapter behind it.
                    self.positions.get(id).map(|p| if p.finished { f64::INFINITY } else { p.position.secs() })
                };
                let description = item.description.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(|text| self.books.description(id, text));
                let actions = &mut *self.actions;
                let opening = self.opening;
                // A thumb's row on a phone, where a tap starts the book.
                let row_h = if self.phone.compact { super::panel::TOUCH_ROW_H } else { CHAPTER_ROW_H };
                let chapters = Chapters { list: &item.chapters, at, book_id: id, disabled: unplayable || opening, row_h };
                book_body(ui, &t, page_w, description.as_ref().map(|blocks| blocks.as_slice()), &chapters, actions);
            }
            ui.add_space(24.0);
        });
        shell::kit::note_scroll(ui.ctx(), out.state.clamped_offset().y);
    }

    /// The cover beside the title, authors, facts, Play and how far along
    /// the book is, or above them when there's no room. The cover keeps its
    /// own shape within a square of `side`: a tall one is narrower, a wide
    /// one shorter, and the text sits on its bottom edge either way.
    fn book_header(&mut self, ui: &mut Ui, t: &Tokens, book: &ItemSummary, avail: f32) {
        let centered = self.phone.compact;
        let stacked = centered || avail < HEADER_STACK_BELOW;
        let phone = avail < PHONE_BELOW;
        let side = if phone {
            avail.min(COVER_MAX).min((ui.ctx().content_rect().height() * PHONE_COVER_SHARE).max(COVER_MIN * 0.75))
        } else if stacked {
            avail.min(COVER_MAX)
        } else {
            (avail * 0.3).clamp(COVER_MIN, COVER_MAX)
        };
        let shape = self.art.fitted(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(side, side)), book.cover.as_deref(), egui::Align2::LEFT_BOTTOM).size();
        // The text's height (it wraps) is known only once drawn, so this uses
        // last frame's and redoes the frame when it changed.
        let measured = ui.scope_id().with(("book-header-h", &book.id));
        let last_h = ui.data(|d| d.get_temp::<f32>(measured)).unwrap_or(HEADER_TEXT_H_GUESS);
        let layout = if centered {
            egui::Layout::top_down(egui::Align::Center)
        } else if stacked {
            egui::Layout::top_down(egui::Align::Min)
        } else {
            egui::Layout::left_to_right(egui::Align::Min)
        };
        ui.with_layout(layout, |ui| {
            // Beside the text, the row is as tall as the taller of the two,
            // and both sit on its foot.
            let row_h = if stacked { shape.y } else { shape.y.max(last_h) };
            let (slot, _) = ui.allocate_exact_size(vec2(shape.x, row_h), Sense::hover());
            let cover = egui::Align2::LEFT_BOTTOM.align_size_within_rect(shape, slot);
            self.art.paint(ui, cover, book.cover.as_deref(), COVER_RADIUS, &super::library::stand_in(book));
            ui.add_space(if stacked { 16.0 } else { 24.0 });
            let block = ui.vertical(|ui| {
                if !stacked {
                    ui.add_space((row_h - last_h).max(0.0));
                }
                let top = ui.cursor().top();
                if centered {
                    ui.vertical_centered(|ui| {
                        header_text(ui, t, book, phone, true, self.actions);
                        self.phone_play_rows(ui, book);
                        self.book_progress(ui, t, book);
                    });
                } else {
                    header_text(ui, t, book, phone, false, self.actions);
                    self.play_row(ui, book);
                    self.book_progress(ui, t, book);
                }
                ui.min_rect().bottom() - top
            });
            let h = block.inner.round();
            if (h - last_h).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(measured, h));
                ui.ctx().request_discard("book header height changed");
            }
        });
    }

    /// Play, Resume or Pause, the download's button, and the …. A row of
    /// its own, so the book's other commands can sit beside Play. Offline, a
    /// book that isn't all here says "Not downloaded" where Play would be,
    /// and a download that failed says why under the row.
    fn play_row(&mut self, ui: &mut Ui, book: &ItemSummary) {
        ui.horizontal_wrapped(|ui| {
            self.play_button(ui, book, None);
            self.download_button(ui, &book.id, None);
            self.more_menu(ui, book, MORE_SIDE);
        });
        self.download_failure(ui, &book.id);
    }

    /// The compact layout's [`play_row`](Self::play_row), centred: Play
    /// across the header's column, where a thumb can't miss it, and the
    /// download's button and the … on a row of their own under it.
    fn phone_play_rows(&mut self, ui: &mut Ui, book: &ItemSummary) {
        let column = ui.available_width().min(PROGRESS_W);
        self.play_button(ui, book, Some(vec2(column, PHONE_PLAY_H)));
        ui.add_space((PHONE_ROW_GAP - ui.spacing().item_spacing.y).max(0.0));
        let gap = ui.spacing().item_spacing.x;
        let download = self.download_shown(&book.id);
        let row_w = if download { column } else { PHONE_ROW_H };
        ui.allocate_ui_with_layout(vec2(row_w, PHONE_ROW_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            if download {
                self.download_button(ui, &book.id, Some(vec2(column - PHONE_ROW_H - gap, PHONE_ROW_H)));
            }
            self.more_menu(ui, book, PHONE_ROW_H);
        });
        self.download_failure(ui, &book.id);
    }

    /// Play, Resume or Pause, or why the book can't play: as wide as its
    /// words, or `size` on a phone.
    fn play_button(&mut self, ui: &mut Ui, book: &ItemSummary, size: Option<egui::Vec2>) {
        let loaded = self.player.book.as_ref().is_some_and(|b| b.key.item == book.id);
        let position = if loaded { self.player.position } else { self.positions.get(&book.id).filter(|p| !p.finished).map_or(0.0, |p| p.position.secs()) };
        let left = crate::timeline::left(
            (book.duration.unwrap_or(0.0) - position).max(0.0) / f64::from(crate::timeline::normalize_speed(self.playback.speed)),
            self.playback.speed,
        );
        // While this book is the one sounding, the button pauses it, as the
        // title bar's play/pause would.
        let sounding = self.player.active && !self.player.paused && loaded;
        let (icon, label) = if sounding {
            (Icon::Pause, format!("Pause · {left}"))
        } else if position > 0.0 {
            (Icon::Play, format!("Resume · {left}"))
        } else {
            (Icon::Play, "Play".into())
        };
        let unplayable = self.unplayable(&book.id);
        let unavailable = |ui: &mut Ui, icon, text| match size {
            Some(size) => shell::kit::primary_unavailable_sized(ui, icon, text, size),
            None => shell::kit::primary_unavailable(ui, icon, text),
        };
        if self.opening {
            unavailable(ui, None, "Opening…");
        } else if unplayable {
            unavailable(ui, Some(Icon::Offline), "Not downloaded").on_disabled_hover_text("Can't reach the server. Downloaded books play without it.");
        } else {
            let play = match size {
                Some(size) => shell::kit::primary_sized(ui, Some(icon), &label, size),
                None => shell::kit::primary(ui, Some(icon), &label),
            };
            if play.clicked() {
                self.actions.push(if sounding { Action::Playback(crate::player::Control::Toggle) } else { Action::PlayBook(book.id.clone()) });
            }
        }
    }

    /// Why the book's download failed, under its buttons.
    fn download_failure(&mut self, ui: &mut Ui, id: &str) {
        if let Some(BookDownload::Failed { error }) = self.download(id) {
            let t = Tokens::of(ui);
            let why = error.map_or_else(|| "Some of its files couldn't be downloaded.".to_owned(), |e| format!("Couldn't download it. {e}"));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(why).size(12.0).color(t.warn)).wrap());
        }
    }

    /// The download's button beside Play: Download; while it comes, how far
    /// along, with pause and remove in its menu; once here, Downloaded, with
    /// its size and Remove download; after a failure, Retry download.
    /// Offline, a book not asked for has no button: it can't be fetched.
    /// `size` sets it on a phone.
    fn download_button(&mut self, ui: &mut Ui, id: &str, size: Option<egui::Vec2>) {
        if !self.download_shown(id) {
            return;
        }
        let Some(key) = self.item_key(id) else { return };
        let download = self.download(id);
        let paused = self.downloads.snapshot.paused;
        let text = match &download {
            Some(BookDownload::Failed { .. }) => "Retry download".to_owned(),
            d => download_text(d.as_ref(), paused, self.sync.offline),
        };
        let mark = download.as_ref().map(BookDownload::mark);
        let resp = match size {
            Some(size) => shell::kit::download_button_sized(ui, mark, &text, size),
            None => shell::kit::download_button(ui, mark, &text),
        };
        match &download {
            None => {
                if resp.clicked() {
                    self.actions.push(Action::DownloadBook(key));
                }
            }
            Some(BookDownload::Failed { .. }) => {
                if resp.clicked() && !self.sync.offline {
                    self.actions.push(self.retry(key));
                }
            }
            Some(d) => {
                let t = Tokens::of(ui);
                let chosen = shell::kit::popover_at(&resp, BOOK_MENU_W, egui::RectAlign::BOTTOM_START, |ui| {
                    let mut chosen = None;
                    if let BookDownload::Done { bytes } = d {
                        shell::kit::info_row(ui, "Size", &fmt::bytes(*bytes), t.text);
                        shell::kit::popover_rule(ui, 4.0);
                    } else {
                        let (label, pause) = if paused { ("Resume downloads", false) } else { ("Pause downloads", true) };
                        if shell::kit::menu_row(ui, label) {
                            chosen = Some(Action::PauseDownloads(pause));
                        }
                    }
                    if shell::kit::menu_row(ui, "Remove download") {
                        chosen = Some(Action::RemoveDownload(key.clone()));
                    }
                    chosen
                });
                if let Some(action) = chosen.flatten() {
                    self.actions.push(action);
                }
            }
        }
    }

    /// Whether the book has a download's button: not offline for a book
    /// that was never asked for.
    fn download_shown(&mut self, id: &str) -> bool {
        self.item_key(id).is_some() && (self.download(id).is_some() || !self.sync.offline)
    }

    /// The book's other commands, behind a … beside Play, `side` square.
    fn more_menu(&mut self, ui: &mut Ui, book: &ItemSummary, side: f32) {
        let t = Tokens::of(ui);
        let more = icons::sized_button(ui, Icon::More, &format!("More for {}", book.title), vec2(side, side), 14.0, Some(t.muted));
        let chosen = shell::kit::popover(&more, BOOK_MENU_W, |ui| self.book_commands(ui, &book.id));
        if let Some(action) = chosen.flatten() {
            self.actions.push(action);
        }
    }

    /// A book's commands, behind its page's … and on a right-click on its
    /// cover or card: settling where the book stands by hand, then its
    /// download. Only what applies is offered: a finished book can't be
    /// finished again, one not begun has nothing to start over, and offline
    /// nothing new can be downloaded.
    pub(super) fn book_commands(&mut self, ui: &mut Ui, id: &str) -> Option<Action> {
        let book = self.books.by_id(id)?.clone();
        let listened = self.listened(&book);
        let mut chosen = None;
        if matches!(listened, Listened::Finished) {
            if shell::kit::menu_row(ui, "Mark as unfinished") {
                chosen = Some(Action::MarkUnfinished(id.to_owned()));
            }
        } else if shell::kit::menu_row(ui, "Mark as finished") {
            chosen = Some(Action::MarkFinished(id.to_owned()));
        }
        if !matches!(listened, Listened::NotStarted) && shell::kit::menu_row(ui, "Start over") {
            chosen = Some(Action::StartOver(id.to_owned()));
        }
        if self.item_key(id).is_some() && (!self.sync.offline || self.download(id).is_some()) {
            shell::kit::popover_rule(ui, 4.0);
            if let Some(action) = self.download_commands(ui, id) {
                chosen = Some(action);
            }
        }
        chosen
    }

    /// How far along the whole book is, under Play: a bar and "6h 25m of
    /// 11h 24m · 56%", or "Finished". Nothing for a book not started.
    fn book_progress(&mut self, ui: &mut Ui, t: &Tokens, book: &ItemSummary) {
        let listened = self.listened(book);
        let (fraction, line) = match listened {
            Listened::NotStarted => return,
            Listened::Finished => (1.0, "Finished".to_owned()),
            Listened::InProgress { fraction: Some(fraction), .. } => {
                let duration = book.duration.unwrap_or(0.0);
                let playing_at = self.player.book.as_ref().filter(|b| b.key.item == book.id).map(|_| self.player.position);
                let at = playing_at.or_else(|| self.positions.get(&book.id).map(|p| p.position.secs())).unwrap_or(0.0);
                (fraction, format!("{} · {}%", fmt::of_span(at, duration), (fraction * 100.0).floor() as u32))
            }
            Listened::InProgress { fraction: None, .. } => return,
        };
        ui.add_space(PROGRESS_GAP);
        let w = ui.available_width().min(PROGRESS_W);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 4.0), Sense::hover());
        shell::kit::progress_bar(ui.painter(), rect, fraction, t);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, &line));
        ui.add_space(6.0);
        ui.label(RichText::new(line).size(12.0).color(t.muted));
    }

    /// What the page says while the details are on their way, or when they
    /// couldn't be had.
    fn details(&self, ui: &mut Ui, id: &str, t: &Tokens) {
        match self.books.details.get(id) {
            None | Some(Details::Loading) => {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                    shell::icons::paint(ui.painter(), rect, Icon::Spinner, t.muted);
                    ui.label(RichText::new("Loading the chapters…").size(12.0).color(t.muted));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                });
            }
            Some(Details::Failed(why)) => {
                ui.label(RichText::new(why).size(12.0).color(t.danger));
            }
            Some(Details::Loaded(_)) => {}
        }
    }
}

/// The title, any subtitle, the authors and the facts, whose series open
/// their pages. A phone sets the title smaller; `centered`, the facts are
/// centred too.
fn header_text(ui: &mut Ui, t: &Tokens, book: &ItemSummary, phone: bool, centered: bool, actions: &mut Vec<Action>) {
    let title = if phone { 22.0 } else { 26.0 };
    ui.add(egui::Label::new(RichText::new(&book.title).font(FontId::new(title, semibold())).color(t.text)).wrap());
    if let Some(subtitle) = book.subtitle.as_deref().filter(|s| !s.is_empty()) {
        ui.add(egui::Label::new(RichText::new(subtitle).size(15.0).color(t.muted)).wrap());
    }
    ui.add_space(2.0);
    ui.add(egui::Label::new(RichText::new(authors_line(book)).size(17.0).color(t.text)).wrap());
    let facts = facts(book);
    if !facts.is_empty() {
        ui.add_space(2.0);
        if centered {
            centered_facts(ui, t, &facts, actions);
        } else {
            ui.horizontal_wrapped(|ui| fact_run(ui, t, &facts, actions));
        }
    }
    ui.add_space(12.0);
}

/// The facts with " · " between them, along `ui`.
fn fact_run(ui: &mut Ui, t: &Tokens, facts: &[Fact], actions: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.x = 0.0;
    for (n, fact) in facts.iter().enumerate() {
        if n > 0 {
            ui.label(RichText::new(" · ").size(12.0).color(t.muted));
        }
        match fact {
            Fact::Text(text) => {
                ui.label(RichText::new(text).size(12.0).color(t.muted));
            }
            Fact::Series { name, label } => {
                if shell::kit::link(ui, label, FontId::proportional(12.0), t.muted).on_hover_text("Show the series").clicked() {
                    actions.push(Action::Go(super::nav::Route::Series(name.clone())));
                }
            }
        }
    }
}

/// The facts in centred lines: as many to a line as fit, a line wrapping
/// only between them, so a series link is never split. A fact too long for
/// a line (a crowd of narrators) has one of its own, wrapped.
fn centered_facts(ui: &mut Ui, t: &Tokens, facts: &[Fact], actions: &mut Vec<Action>) {
    let width = ui.available_width();
    let measure = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(12.0), t.muted).size().x;
    let dot = measure(" · ");
    let mut lines: Vec<(std::ops::Range<usize>, f32)> = Vec::new();
    for (n, fact) in facts.iter().enumerate() {
        let w = measure(fact.text());
        match lines.last_mut() {
            Some((range, line_w)) if *line_w + dot + w <= width => {
                range.end = n + 1;
                *line_w += dot + w;
            }
            _ => lines.push((n..n + 1, w)),
        }
    }
    for (range, line_w) in lines {
        if line_w > width
            && let Fact::Text(text) = &facts[range.start]
        {
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(t.muted)).wrap());
            continue;
        }
        let size = vec2(line_w.min(width), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| fact_run(ui, t, &facts[range], actions));
    }
}

/// The chapter list as the page draws it.
struct Chapters<'a> {
    list: &'a [sources::Chapter],
    /// Where the book is, if it's been started.
    at: Option<f64>,
    book_id: &'a str,
    /// Offline and not here, or opening: the rows can't be chosen.
    disabled: bool,
    row_h: f32,
}

/// The description and the chapters: two columns from [`SPLIT_FROM`], else
/// one above the other, each no wider than [`READING_W`].
fn book_body(ui: &mut Ui, t: &Tokens, avail: f32, description: Option<&[shell::rich::Block]>, chapters: &Chapters, actions: &mut Vec<Action>) {
    let column = |ui: &mut Ui, w: f32, draw: &mut dyn FnMut(&mut Ui)| {
        ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(w);
            draw(ui);
        });
    };
    if avail >= SPLIT_FROM && description.is_some() && !chapters.list.is_empty() {
        let w = ((avail - COLUMN_GAP) / 2.0).min(READING_W);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            column(ui, w, &mut |ui| about(ui, t, description));
            ui.add_space(COLUMN_GAP);
            column(ui, w, &mut |ui| chapter_list(ui, t, chapters, actions));
        });
    } else {
        let w = avail.min(READING_W);
        if description.is_some() {
            column(ui, w, &mut |ui| about(ui, t, description));
            ui.add_space(24.0);
        }
        column(ui, w, &mut |ui| chapter_list(ui, t, chapters, actions));
    }
}

/// A section's name, with a quiet count or note beside it when there is one.
fn section_heading(ui: &mut Ui, t: &Tokens, title: &str, note: Option<String>) {
    ui.horizontal(|ui| {
        // Its own spacing: the columns it sits in set theirs to nothing.
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(title).font(FontId::new(15.0, semibold())).color(t.text));
        if let Some(note) = note {
            ui.label(RichText::new(note).size(12.0).color(t.muted));
        }
    });
    ui.add_space(6.0);
}

/// "About this book" and the description, set for reading.
fn about(ui: &mut Ui, t: &Tokens, description: Option<&[shell::rich::Block]>) {
    let Some(description) = description else { return };
    section_heading(ui, t, "About this book", None);
    shell::rich::draw(ui, description, &shell::rich::Style::reading(ui));
}

/// One of the facts under the authors.
#[derive(Debug, Clone, PartialEq)]
pub enum Fact {
    Text(String),
    /// A series the book is in, with its number: a link to the series.
    Series {
        name: String,
        label: String,
    },
}

impl Fact {
    fn text(&self) -> &str {
        match self {
            Fact::Text(text) | Fact::Series { label: text, .. } => text,
        }
    }
}

/// The facts under the authors: narrators, series and number, and how long
/// the book is, each only when the server said.
pub fn facts(book: &ItemSummary) -> Vec<Fact> {
    let mut facts = Vec::new();
    if !book.narrators.is_empty() {
        facts.push(Fact::Text(format!("Read by {}", book.narrators.join(", "))));
    }
    for series in &book.series {
        facts.push(Fact::Series { name: series.name.clone(), label: series_label(series) });
    }
    if let Some(duration) = book.duration {
        facts.push(Fact::Text(fmt::span(duration)));
    }
    facts
}

/// The facts as one line, as the page reads them.
#[cfg(test)]
fn facts_line(book: &ItemSummary) -> String {
    facts(book).iter().map(Fact::text).collect::<Vec<_>>().join(" · ")
}

/// A series and the book's number in it: "Hainish #2", or the name alone.
pub fn series_label(series: &sources::Series) -> String {
    match &series.sequence {
        Some(n) => format!("{} #{n}", series.name),
        None => series.name.clone(),
    }
}

/// The chapter list: each chapter's number, title, where it starts in the
/// book and how long it runs. Clicking a chapter starts or seeks to it.
fn chapter_list(ui: &mut Ui, t: &Tokens, chapters: &Chapters, actions: &mut Vec<Action>) {
    let Chapters { list: chapters, at, book_id, disabled, row_h } = *chapters;
    if chapters.is_empty() {
        return;
    }
    let count = if chapters.len() == 1 { "1 chapter".to_owned() } else { format!("{} chapters", chapters.len()) };
    section_heading(ui, t, "Chapters", Some(count));
    ui.spacing_mut().item_spacing.y = 0.0;
    // A book rarely has more than a few hundred chapters, and this list is
    // drawn only while the book's page is open.
    for (n, chapter) in chapters.iter().enumerate() {
        let sense = if disabled { Sense::hover() } else { Sense::click() };
        let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), sense);
        let length = fmt::clock((chapter.end - chapter.start).max(0.0));
        let start = fmt::clock(chapter.start);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                if disabled { egui::Role::Label } else { egui::Role::Button },
                !disabled,
                format!("{} · starts at {start} · {length}", chapter.title),
            )
        });
        if ui.is_rect_visible(row) {
            if !disabled && resp.hovered() {
                ui.painter().rect_filled(row, 4.0, t.hover);
            }
            shell::kit::focus_ring(ui, &resp, row, 4.0);
            chapter_row(ui, t, row, n, chapter, at);
        }
        if !disabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            actions.push(Action::PlayBookAt { id: book_id.to_owned(), time: chapter.start, chapter: chapter.title.clone() });
        }
    }
}

/// One chapter's row in `row`: its number, title, start and length, as the
/// page and the chapters column both draw it. Where the row is narrow (the
/// column) the start shows only under the pointer, so the title keeps its
/// room. `at` is where the book is, if it's
/// been started: the chapter there is tinted, with how far into it along
/// the row's foot, and the ones before it are dimmed.
pub(super) fn chapter_row(ui: &Ui, t: &Tokens, row: egui::Rect, n: usize, chapter: &sources::Chapter, at: Option<f64>) {
    let length = fmt::clock((chapter.end - chapter.start).max(0.0));
    let current = at.is_some_and(|at| at >= chapter.start && at < chapter.end);
    let finished = at.is_some_and(|at| at >= chapter.end);
    let ink = if current {
        t.accent
    } else if finished {
        t.muted
    } else {
        t.text
    };
    if current && let Some(at) = at {
        // The chapter playing: tinted, with how far into it along the
        // foot of the row, as the title bar's scrubber shows it.
        ui.painter().rect_filled(row, 4.0, t.accent.gamma_multiply(0.1));
        let fraction = ((at - chapter.start) / (chapter.end - chapter.start).max(1.0)).clamp(0.0, 1.0) as f32;
        let foot = egui::Rect::from_min_max(pos2(row.left() + 4.0, row.bottom() - 2.0), pos2(row.right() - 4.0, row.bottom()));
        ui.painter().rect_filled(egui::Rect::from_min_max(foot.min, pos2(foot.left() + foot.width() * fraction, foot.bottom())), 1.0, t.accent);
    }
    let cy = row.center().y;
    if current {
        let icon = egui::Rect::from_center_size(pos2(row.left() + CHAPTER_NUMBER_RIGHT - 5.0, cy), vec2(10.0, 10.0));
        shell::icons::paint(ui.painter(), icon, Icon::Play, t.accent);
    } else {
        ui.painter().text(pos2(row.left() + CHAPTER_NUMBER_RIGHT, cy), egui::Align2::RIGHT_CENTER, format!("{}", n + 1), FontId::proportional(12.0), t.muted);
    }
    let time = elide(ui, &length, FontId::proportional(12.0), t.muted, 72.0);
    let time_w = time.size().x;
    ui.painter().galley(pos2(row.right() - time_w, cy - time.size().y / 2.0), time, t.muted);
    // The start, quieter, right-aligned in a column of its own left of the
    // lengths, so both columns of numbers line up down the list.
    let mut text_right = row.right() - time_w;
    if row.width() >= CHAPTER_STARTS_FROM || ui.rect_contains_pointer(row) {
        let quiet = t.muted.gamma_multiply(0.75);
        let start = elide(ui, &fmt::clock(chapter.start), FontId::proportional(12.0), quiet, CHAPTER_LENGTH_W);
        let right = row.right() - CHAPTER_LENGTH_W - 12.0;
        text_right = right - start.size().x;
        ui.painter().galley(pos2(text_right, cy - start.size().y / 2.0), start, quiet);
    }
    let font = if current { FontId::new(13.0, semibold()) } else { FontId::proportional(13.0) };
    let title = elide(ui, &chapter.title, font, ink, text_right - row.left() - CHAPTER_TITLE_X - 16.0);
    ui.painter().galley(pos2(row.left() + CHAPTER_TITLE_X, cy - title.size().y / 2.0), title, ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sources::Series;

    fn book() -> ItemSummary {
        ItemSummary { id: "b".into(), title: "The Left Hand of Darkness".into(), authors: vec!["Ursula K. Le Guin".into()], ..ItemSummary::default() }
    }

    #[test]
    fn a_phone_sized_book_page_keeps_its_cover_short_and_its_controls_on_screen() {
        use egui_kittest::kittest::Queryable;
        let dir = tempfile::tempdir().unwrap();
        let mut h = egui_kittest::Harness::builder().with_size(vec2(360.0, 560.0)).build_ui_state(
            |ui, app: &mut Option<super::super::RedeApp>| {
                let Some(app) = app else { return };
                super::super::fixture::whole_window(ui, |ui| {
                    let page = ui.max_rect().shrink2(vec2(16.0, 12.0));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(page), |ui| app.view().book_page(ui, "book-0"));
                });
            },
            None,
        );
        let ctx = h.ctx.clone();
        *h.state_mut() = Some(super::super::fixture::app(&ctx, dir.path(), 3));
        h.run_steps(4);
        // The row wraps where it must, but every control stays on the page,
        // and the cover leaves the …, the row's last, in the window.
        let more = h.query_by_label_contains("More for").expect("the … beside Play").rect();
        assert!(more.left() >= 16.0 && more.right() <= 344.0, "inside the page: {more:?}");
        assert!(more.bottom() <= 560.0, "on screen under a short cover: {more:?}");
    }

    /// The book page of `id` and the toasts, at a phone's size, with the
    /// fixture's first book loaded and paused at 14,200 s (Chapter 5). The
    /// actions are left for the test to look at and apply.
    fn phone_page(dir: &std::path::Path, id: &'static str) -> egui_kittest::Harness<'static, Option<super::super::RedeApp>> {
        let mut h = egui_kittest::Harness::builder().with_size(vec2(360.0, 1600.0)).build_ui_state(
            move |ui, app: &mut Option<super::super::RedeApp>| {
                let Some(app) = app else { return };
                app.phone.compact = true;
                let page = ui.ctx().content_rect().shrink2(vec2(16.0, 12.0));
                super::super::fixture::whole_window(ui, |ui| {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(page), |ui| app.view().book_page(ui, id));
                });
                let ctx = ui.ctx().clone();
                app.ui.toasts.ui(&ctx, page, &mut app.actions);
            },
            None,
        );
        let ctx = h.ctx.clone();
        let mut app = super::super::fixture::app(&ctx, dir, super::super::fixture::BOOKS.len());
        super::super::fixture::playing(&mut app, true);
        *h.state_mut() = Some(app);
        h.run_steps(3);
        h
    }

    fn take_actions(h: &mut egui_kittest::Harness<'static, Option<super::super::RedeApp>>) -> Vec<Action> {
        std::mem::take(&mut h.state_mut().as_mut().expect("the fixture app").actions)
    }

    #[test]
    fn a_chapter_tap_far_from_the_place_offers_undo_back_to_it() {
        use egui_kittest::kittest::Queryable;
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_page(dir.path(), "book-0");
        let row = h.get_by_label_contains("Chapter 9 · starts at");
        assert!(row.rect().height() >= super::super::panel::TOUCH_ROW_H - 0.5, "a thumb's row on a phone: {:?}", row.rect());
        row.click();
        h.run_steps(2);
        let mut actions = take_actions(&mut h);
        assert!(matches!(actions.as_slice(), [Action::PlayBookAt { id, time, chapter }] if id == "book-0" && *time == 27_200.0 && chapter == "Chapter 9"));
        if let Some(app) = h.state_mut() {
            app.apply(actions.remove(0));
            assert_eq!(app.ui.toasts.button("Jumped to Chapter 9"), Some("Undo"));
        }
        h.run_steps(2);
        h.get_by_label("Undo").click();
        h.run_steps(2);
        let undo = take_actions(&mut h);
        let back = accounts::ItemKey::new(super::super::fixture::account().id, "book-0");
        assert!(matches!(undo.as_slice(), [Action::JumpToBookmark { item, time }] if *item == back && *time == 14_200.0), "{} actions", undo.len());
    }

    #[test]
    fn a_chapter_tap_near_the_place_or_one_that_opens_nothing_offers_no_undo() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_page(dir.path(), "book-0");
        if let Some(app) = h.state_mut() {
            // Chapter 5's start, 10 s back from where the book is: a nudge.
            app.apply(Action::SeekChapter { time: 14_190.0, chapter: "Chapter 5".into() });
            assert!(app.ui.toasts.texts().is_empty(), "{:?}", app.ui.toasts.texts());
            // Another book, with no server to open it from: nothing moved.
            app.apply(Action::PlayBookAt { id: "book-1".into(), time: 0.0, chapter: "Chapter 1".into() });
            assert!(app.ui.toasts.button("Jumped to Chapter 1").is_none(), "{:?}", app.ui.toasts.texts());
            // The Player's list, far off: Undo, as on the page.
            app.apply(Action::SeekChapter { time: 3_400.0, chapter: "Chapter 2".into() });
            assert_eq!(app.ui.toasts.button("Jumped to Chapter 2"), Some("Undo"));
        }
    }

    #[test]
    fn the_facts_line_says_only_what_the_server_said() {
        assert_eq!(facts_line(&book()), "", "no narrator, series or length: nothing to say");
        let mut b = book();
        b.narrators = vec!["George Guidall".into()];
        b.duration = Some(41_000.0);
        assert_eq!(facts_line(&b), "Read by George Guidall · 11 hr 24 min");
        b.series = vec![Series { name: "Hainish".into(), sequence: Some("2".into()) }];
        assert_eq!(facts_line(&b), "Read by George Guidall · Hainish #2 · 11 hr 24 min");
        assert_eq!(facts(&b)[1], Fact::Series { name: "Hainish".into(), label: "Hainish #2".into() }, "and the series links to its page");
        b.series[0].sequence = None;
        assert!(facts_line(&b).contains("Hainish ·"), "a book with no number in its series says so plainly");
    }
}
