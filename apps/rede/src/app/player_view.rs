//! The Player and Mini window modes, in the title bar player's language at
//! other sizes.
//!
//! The Player is for reading across the room: the cover as large as the
//! window allows, the book and chapter under it, the chapter scrubber over
//! the whole-book hairline with the chapter's times at its ends and the
//! book's time left at the speed under them, the transport, and a last row
//! of three pills: a bookmark, the sleep timer and the speed (whose popover
//! has voice boost and skip silence). Everything under the cover has a fixed height, so
//! the cover takes what's left and nothing moves as the readouts change.
//!
//! Both keep the mode buttons in a corner, with a "…" menu holding the
//! keyboard shortcuts and Stop playback.
//!
//! Mini is Ond's Mini: the cover fills the square window, the mode buttons
//! sit on a dark capsule in its top corner and the chapter and transport on a
//! scrim along its foot, in light colours that read on any cover. Unlike
//! Ond's they don't wait for the pointer: they are all of Mini's controls.

use super::controls::{self, Pill};
use super::{Action, RedeApp, view_ctx::ViewCtx};
use crate::player::Control;
use egui::{Align, Color32, FontId, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use shell::{
    icons::{self, Icon},
    over_art::{self, OnArt},
    theme::{Tokens, semibold},
};

/// The Player window's margins and the gaps down its column.
const PLAYER_MARGIN_X: i8 = 28;
const PLAYER_MARGIN_TOP: i8 = 14;
const PLAYER_MARGIN_BOTTOM: i8 = 20;
const COVER_GAP: f32 = 22.0;
const TITLE_SIZE: f32 = 24.0;
const CHAPTER_SIZE: f32 = 17.0;
const TITLE_GAP: f32 = 4.0;
const SCRUB_GAP: f32 = 20.0;
/// The chapter's times under the scrubber, large enough to read from a chair.
const TIMES_SIZE: f32 = 15.0;
const TIMES_GAP: f32 = 4.0;
const TIMES_H: f32 = 20.0;
/// The book's time left at the speed, a quiet line under the chapter's times.
const BOOK_LEFT_SIZE: f32 = 13.0;
const BOOK_LEFT_H: f32 = 18.0;
const TRANSPORT_GAP: f32 = 16.0;
const TRANSPORT_H: f32 = 64.0;
const CONTROLS_GAP: f32 = 18.0;
const NOTICE_GAP: f32 = 14.0;
/// The scrubber's and the book line's strips, as `controls` draws them.
const SCRUB_H: f32 = 16.0 + 8.0;
const COVER_MIN: f32 = 120.0;
/// The compact Player with its chapters open: the small cover with the book
/// and chapter beside it that stands in for the large one, and the least the
/// list under it gets (its switch, the end time and three rows) before the
/// column scrolls.
const INLINE_HEADER_H: f32 = 48.0;
const INLINE_GAP: f32 = 12.0;
const INLINE_LIST_MIN: f32 = shell::kit::SEGMENTED_TOUCH_H + 6.0 + 16.0 + 8.0 + 3.0 * super::panel::TOUCH_ROW_H;
/// The gaps down the controls, from the scrubber to the pills, and the
/// pills they end with.
#[derive(Clone, Copy)]
struct Gaps {
    scrub: f32,
    transport: f32,
    controls: f32,
    pills: Pill,
}

impl Gaps {
    /// Everything from the scrubber down, without a sleep notice: the same
    /// whatever is drawn above it.
    const fn height(self) -> f32 {
        let pills = if self.pills.target > self.pills.height { self.pills.target } else { self.pills.height };
        self.scrub + SCRUB_H + TIMES_GAP + TIMES_H + BOOK_LEFT_H + self.transport + TRANSPORT_H + self.controls + pills
    }
}

const TALL: Gaps = Gaps { scrub: SCRUB_GAP, transport: TRANSPORT_GAP, controls: CONTROLS_GAP, pills: Pill::ROOM };
/// How far a pill's target reaches past it, above and below, in the compact
/// layout. The gap above the pills and the margin under them give it up, so
/// the pills are drawn where they were.
pub(super) const PILL_PAD: f32 = (Pill::ROOM_TOUCH.target - Pill::ROOM_TOUCH.height) / 2.0;
/// The compact layout's [`TALL`]: the pills a thumb's targets.
const TALL_TOUCH: Gaps = Gaps { controls: CONTROLS_GAP - PILL_PAD, pills: Pill::ROOM_TOUCH, ..TALL };
/// A phone on its side: the cover beside a column of the book, its chapter
/// and the controls, tightened so a phone's height (about 300 points
/// under the bar) holds it all without scrolling. The column keeps to a
/// width the transport and pills need, and no wider.
const WIDE: Gaps = Gaps { scrub: 8.0, transport: 10.0, controls: 10.0 - PILL_PAD, pills: Pill::ROOM_TOUCH };
const WIDE_TITLE_SIZE: f32 = 20.0;
const WIDE_CHAPTER_SIZE: f32 = 15.0;
const WIDE_COLUMN_MIN: f32 = 320.0;
const WIDE_COLUMN_MAX: f32 = 420.0;
const WIDE_GAP: f32 = 28.0;
/// The least height the wide Player fits in before it scrolls.
pub(super) const WIDE_MIN_H: f32 = WIDE_TITLE_SIZE * 1.25 + TITLE_GAP + WIDE_CHAPTER_SIZE * 1.25 + WIDE.height();
/// The least the cover's place gets: the smallest cover with the title and
/// chapter at their usual one line each, or the chapters in its stead.
const COVER_BLOCK_MIN: f32 = COVER_MIN + COVER_GAP + TITLE_SIZE * 1.25 + TITLE_GAP + CHAPTER_SIZE * 1.25;
const TOP_MIN: f32 =
    if COVER_BLOCK_MIN > INLINE_HEADER_H + INLINE_GAP + INLINE_LIST_MIN { COVER_BLOCK_MIN } else { INLINE_HEADER_H + INLINE_GAP + INLINE_LIST_MIN };
/// The least height the compact layout's Player column fits in: below it,
/// the column scrolls, since the window can't grow.
pub(super) const LARGE_MIN_H: f32 = TOP_MIN + TALL_TOUCH.height();

/// The Player's transport: as Ond's Player sets its own, a round play/pause
/// with the skips beside it and the chapter buttons, smaller, outside them.
const PLAY_D: f32 = 64.0;
const SKIP: f32 = 52.0;
const SKIP_GLYPH: f32 = 36.0;
const CHAPTER: f32 = 40.0;
const CHAPTER_GLYPH: f32 = 15.0;
const PLAYER_TRANSPORT_GAP: f32 = 16.0;

/// Mini's scrim along the foot of the cover, its padding, and the transport
/// on it; the capsule of mode buttons in the corner.
pub(super) const MINI_PANEL_H: f32 = 112.0;
const MINI_PAD_X: f32 = 14.0;
const MINI_PAD_Y: f32 = 10.0;
const MINI_PLAY_D: f32 = 40.0;
const MINI_SKIP: f32 = 36.0;
const MINI_SKIP_GLYPH: f32 = 25.0;
const MINI_TRANSPORT_GAP: f32 = 14.0;
const MINI_CORNER: f32 = 8.0;
const MINI_BUTTON: f32 = 26.0;

/// Text and icons over the cover, on the scrim, whatever the theme: Ond's.
const ON_ART: Color32 = over_art::LIGHT;
const ON_ART_MUTED: Color32 = Color32::from_rgb(0xC9, 0xCC, 0xD2);
/// Beside a cover that isn't square: dark, as the window around a picture.
const MINI_BACKDROP: Color32 = Color32::from_gray(22);

fn scrim() -> Color32 {
    Color32::from_rgba_unmultiplied(12, 13, 15, 204)
}

impl RedeApp {
    pub(super) fn player_window(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let margin = egui::Margin { left: PLAYER_MARGIN_X, right: PLAYER_MARGIN_X, top: PLAYER_MARGIN_TOP, bottom: PLAYER_MARGIN_BOTTOM };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(t.bg).inner_margin(margin)).show(ui, |ui| self.view().large_player(ui));
    }
    pub(super) fn mini_window(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ui, |ui| self.view().mini_player(ui));
    }
}

impl ViewCtx<'_> {
    pub(super) fn large_player(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        // A copy of the reference, so the book can be read while the
        // chapters column, drawn in the cover's place, borrows the rest.
        let player = self.player;
        let Some(book) = &player.book else {
            ui.centered_and_justified(|ui| ui.label(egui::RichText::new("Choose a book from the library.").size(14.0).color(t.muted)));
            return;
        };
        let full = ui.available_rect_before_wrap();
        let chapter_name = book.timeline.chapter(self.player.position).map(|i| book.timeline.chapters[i].title.as_str()).unwrap_or("Audiobook");
        if self.phone.compact && self.phone.wide {
            self.wide_player(ui, &t, full, chapter_name);
            return;
        }
        let notice = self.sleep_notice_height(ui, full.width()).map_or(0.0, |h| h + NOTICE_GAP);
        let gaps = if self.phone.compact { TALL_TOUCH } else { TALL };
        let rest = gaps.height() + notice;
        ui.spacing_mut().item_spacing.y = 0.0;
        if self.phone.compact {
            // At a phone's size the controls stay put at the foot, whatever
            // is in the cover's place: the place above them is allocated
            // whole, so the cover, the chapters, the bookmarks and the info
            // all leave the scrubber and transport where the thumb last found them.
            let top = (full.height() - rest).max(TOP_MIN).floor();
            let (place, _) = ui.allocate_exact_size(vec2(full.width(), top), Sense::hover());
            // A pull down from the cover (or, with the chapters open, the
            // book's line over them) puts the Player away; the list keeps
            // its own drag.
            let grab = if self.chapters_inline() { Rect::from_min_size(place.min, vec2(place.width(), INLINE_HEADER_H)) } else { place };
            super::phone::set_grab(ui.ctx(), grab);
            let mut above = ui.new_child(UiBuilder::new().id_salt("player-cover-place").max_rect(place).layout(Layout::top_down(Align::Min)));
            above.spacing_mut().item_spacing.y = 0.0;
            if self.chapters_inline() {
                self.chapters_in_cover(&mut above, &t, place, chapter_name);
            } else {
                self.cover_block(&mut above, &t, place.height(), chapter_name);
            }
        } else {
            self.cover_block(ui, &t, full.height() - rest, chapter_name);
        }
        self.player_controls(ui, &t, gaps, chapter_name);
        if notice > 0.0 {
            // The compact column reaches lower by the pills' reach.
            let foot = if self.phone.compact { PILL_PAD } else { 0.0 };
            let within = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() + f32::from(PLAYER_MARGIN_BOTTOM) - 2.0 - foot));
            self.sleep_notice(ui, within);
        }
    }

    /// The compact Player on its side: the cover (or, open, the chapters)
    /// at the left, and beside it a column with the book and chapter over
    /// the controls, centred down the window. Without the chapters the two
    /// sit together in the middle of a wide window. The sleep timer's last
    /// minute shows over the foot of the cover's side.
    fn wide_player(&mut self, ui: &mut Ui, t: &Tokens, full: Rect, chapter_name: &str) {
        let player = self.player;
        let Some(book) = &player.book else { return };
        ui.allocate_exact_size(full.size(), Sense::hover());
        let col_w = (full.width() / 2.0).clamp(WIDE_COLUMN_MIN, WIDE_COLUMN_MAX).min(full.width()).floor();
        let room = (full.width() - col_w - WIDE_GAP).max(0.0);
        let chapters = self.chapters_inline();
        // Only the pills' targets reach into the margin under the column;
        // the cover's side keeps it.
        let beside = Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - PILL_PAD));
        let (left, column) = if chapters {
            let left = Rect::from_min_size(full.min, vec2(room, beside.height()));
            (left, Rect::from_min_max(pos2(full.right() - col_w, full.top()), full.max))
        } else {
            let side = room.min(beside.height()).floor();
            let x = full.left() + ((full.width() - side - WIDE_GAP - col_w) / 2.0).max(0.0).floor();
            let cover = Rect::from_min_size(pos2(x, beside.center().y - side / 2.0), vec2(side, side));
            (cover, Rect::from_min_size(pos2(cover.right() + WIDE_GAP, full.top()), vec2(col_w, full.height())))
        };
        if chapters {
            // Esc puts the chapters away before it puts the Player away.
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.actions.push(Action::Panel(super::panel::PanelAction::CloseSheet));
            }
            let mut list = ui.new_child(UiBuilder::new().id_salt("inline-chapters").max_rect(left).layout(Layout::top_down(Align::Min)));
            list.set_clip_rect(left.intersect(ui.clip_rect()));
            self.panel(&mut list);
        } else if left.width() >= COVER_MIN {
            self.paint_cover(ui, left, egui::Align2::CENTER_CENTER);
            super::phone::set_grab(ui.ctx(), left);
        }

        let mut col = ui.new_child(UiBuilder::new().id_salt("wide-column").max_rect(column).layout(Layout::top_down(Align::Min)));
        col.spacing_mut().item_spacing.y = 0.0;
        let title = crate::widgets::elide(&col, &book.item.summary.title, FontId::new(WIDE_TITLE_SIZE, semibold()), t.text, col_w);
        let chapter = crate::widgets::elide(&col, chapter_name, FontId::proportional(WIDE_CHAPTER_SIZE), t.muted, col_w);
        let height = title.size().y + TITLE_GAP + chapter.size().y + WIDE.height();
        col.add_space(((column.height() - height) / 2.0).max(0.0).floor());
        col.vertical_centered(|ui| {
            ui.add(egui::Label::new(title).selectable(false));
            ui.add_space(TITLE_GAP);
            ui.add(egui::Label::new(chapter).selectable(false));
        });
        // A font with taller lines than most takes it from the gap under them.
        let over = (height - column.height()).max(0.0);
        self.player_controls(&mut col, t, Gaps { scrub: (WIDE.scrub - over).max(0.0), ..WIDE }, chapter_name);
        // The column has no height to spare for the last-minute notice: it
        // floats over the foot of the cover's side instead.
        self.sleep_notice(ui, Rect::from_x_y_ranges(left.x_range(), beside.y_range()));
    }

    /// The scrubber over the book's line, the times, the transport and the
    /// pills, down the width of `ui`, with `gaps` between them.
    fn player_controls(&mut self, ui: &mut Ui, t: &Tokens, gaps: Gaps, chapter_name: &str) {
        let player = self.player;
        let Some(book) = &player.book else { return };
        let width = ui.available_width();
        ui.add_space(gaps.scrub);

        let at = self.player.position;
        let (start, end) = book.timeline.chapter_range(at);
        let (shown, seek) = controls::scrubber(ui, at, start, end, t);
        if let Some(at) = seek {
            self.actions.push(Action::Playback(Control::Seek(at)));
        }
        controls::book_line(ui, &book.timeline, shown, t);
        ui.add_space(TIMES_GAP);

        // The chapter's times at the scrubber's ends, in the capsule's words;
        // under them, quieter, the book's time left at the speed it depends on.
        let (chapter_left, book_left) = book.timeline.remaining(shown, self.player.speed);
        let elapsed = crate::fmt::clock((shown - start).max(0.0));
        let left = format!("{} left", crate::fmt::clock(chapter_left));
        let (row, resp) = ui.allocate_exact_size(vec2(width, TIMES_H), Sense::hover());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{chapter_name}, {elapsed} in, {left}")));
        let font = FontId::proportional(TIMES_SIZE);
        ui.painter().text(row.left_center(), egui::Align2::LEFT_CENTER, elapsed, font.clone(), t.muted);
        ui.painter().text(row.right_center(), egui::Align2::RIGHT_CENTER, left, font, t.muted);
        let book_text = book_left_line(book_left, self.player.speed);
        let (row, resp) = ui.allocate_exact_size(vec2(width, BOOK_LEFT_H), Sense::hover());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &book_text));
        ui.painter().text(row.center(), egui::Align2::CENTER_CENTER, &book_text, FontId::proportional(BOOK_LEFT_SIZE), t.muted.gamma_multiply(0.85));

        ui.add_space(gaps.transport);
        self.large_transport(ui, t);
        ui.add_space(gaps.controls);
        self.room_controls(ui, t, gaps.pills);
    }

    /// The cover as large as `height` allows over the book and chapter,
    /// with whatever it can't use shared above and below, so a wide window
    /// keeps it centred rather than piling space at the foot.
    fn cover_block(&mut self, ui: &mut Ui, t: &Tokens, height: f32, chapter_name: &str) {
        let player = self.player;
        let Some(book) = &player.book else { return };
        let width = ui.available_width();
        let title = crate::widgets::elide(ui, &book.item.summary.title, FontId::new(TITLE_SIZE, semibold()), t.text, width);
        let chapter = crate::widgets::elide(ui, chapter_name, FontId::proportional(CHAPTER_SIZE), t.muted, width);
        let text = COVER_GAP + title.size().y + TITLE_GAP + chapter.size().y;
        let side = width.min(height - text).max(COVER_MIN).floor();
        let spare = (height - text - side).max(0.0);
        ui.add_space(spare / 2.0);

        ui.vertical_centered(|ui| {
            let (bounds, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            // On the square's foot so it stays by the title.
            self.paint_cover(ui, bounds, egui::Align2::CENTER_BOTTOM);
            ui.add_space(COVER_GAP);
            ui.add(egui::Label::new(title).selectable(false));
            ui.add_space(TITLE_GAP);
            ui.add(egui::Label::new(chapter).selectable(false));
        });
    }

    /// The cover at its own shape within the square `bounds`, placed by
    /// `align`, with its shadow: no backdrop around a cover that isn't square.
    fn paint_cover(&mut self, ui: &Ui, bounds: Rect, align: egui::Align2) {
        let player = self.player;
        let Some(book) = &player.book else { return };
        let side = bounds.width();
        let cover = self.art.fitted(bounds, book.item.summary.cover.as_deref(), align);
        let shadow = egui::Shadow {
            offset: [0, (side / 40.0) as i8],
            blur: (side / 14.0).min(28.0) as u8,
            spread: 0,
            color: Color32::from_black_alpha(if ui.visuals().dark_mode { 110 } else { 46 }),
        };
        ui.painter().add(shadow.as_shape(cover, 8));
        self.art.paint(ui, cover, book.item.summary.cover.as_deref(), 8, &super::library::stand_in(&book.item.summary));
    }

    /// The compact layout's Player with its chapters open: the cover gives
    /// way to the chapters column, with the book and chapter beside a small
    /// cover over it, so the list is long enough to pick from and the
    /// transport stays under the thumb. The list takes the rest of `place`,
    /// on the Player's own background rather than a card of its own.
    fn chapters_in_cover(&mut self, ui: &mut Ui, t: &Tokens, place: Rect, chapter_name: &str) {
        let player = self.player;
        let Some(book) = &player.book else { return };
        // Esc puts the chapters away before it puts the Player away.
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.actions.push(Action::Panel(super::panel::PanelAction::CloseSheet));
        }
        let summary = &book.item.summary;
        let (header, resp) = ui.allocate_exact_size(vec2(place.width(), INLINE_HEADER_H), Sense::hover());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}, {chapter_name}", summary.title)));
        let cover = Rect::from_min_size(header.min, vec2(INLINE_HEADER_H, INLINE_HEADER_H));
        self.art.paint(ui, cover, summary.cover.as_deref(), 4, &super::library::stand_in(summary));
        let text_left = cover.right() + 12.0;
        let room = (header.right() - text_left).max(0.0);
        let title = crate::widgets::elide(ui, &summary.title, FontId::new(15.0, semibold()), t.text, room);
        let chapter = crate::widgets::elide(ui, chapter_name, FontId::proportional(13.0), t.muted, room);
        let top = header.center().y - (title.size().y + 2.0 + chapter.size().y) / 2.0;
        let title_h = title.size().y;
        ui.painter().galley(pos2(text_left, top), title, t.text);
        ui.painter().galley(pos2(text_left, top + title_h + 2.0), chapter, t.muted);
        ui.add_space(INLINE_GAP);

        let inner = Rect::from_min_max(pos2(place.left(), ui.cursor().top()), place.max);
        let mut column = ui.new_child(UiBuilder::new().id_salt("inline-chapters").max_rect(inner).layout(Layout::top_down(Align::Min)));
        column.set_clip_rect(inner.intersect(ui.clip_rect()));
        self.panel(&mut column);
    }

    /// The bookmark, sleep and speed pills, each a control of its own,
    /// centred as one group under the transport.
    fn room_controls(&mut self, ui: &mut Ui, t: &Tokens, size: Pill) {
        let speed = self.player.speed;
        let sleep_w = controls::pill_width(ui, size, Some(Icon::Moon), self.sleep_text().as_deref());
        let speed_w = controls::pill_width(ui, size, None, Some(&crate::timeline::speed_label(speed)));
        let gap = 10.0;
        // The bookmark's target reaches past it on both sides; the group is
        // centred and spaced by what's drawn.
        let reach = (size.target - size.height).max(0.0) / 2.0;
        let total = size.height + gap + sleep_w + gap + speed_w;
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.height + 2.0 * reach), Sense::hover());
        let start = row.left() + ((row.width() - total) / 2.0).max(0.0) - reach;
        let mut line = ui.new_child(
            UiBuilder::new()
                .id_salt("room-controls")
                .max_rect(Rect::from_min_max(pos2(start, row.top()), row.max))
                .layout(Layout::left_to_right(Align::Center)),
        );
        line.spacing_mut().item_spacing.x = gap;
        if controls::pill_button(&mut line, t, size, Icon::Bookmark, "Add bookmark (⌘B)").clicked()
            && let Some(add) = super::bookmarks::at_current_position(self.player)
        {
            self.actions.push(add);
        }
        if reach > 0.0 {
            line.add_space(-reach);
        }
        self.sleep_control(&mut line, size);
        let pill = controls::speed_pill(&mut line, t, speed, size);
        self.playback_menu(&pill);
    }

    fn large_transport(&mut self, ui: &mut Ui, t: &Tokens) {
        let width = 2.0 * CHAPTER + 2.0 * SKIP + PLAY_D + 4.0 * PLAYER_TRANSPORT_GAP;
        let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), TRANSPORT_H), Sense::hover());
        let rect = Rect::from_center_size(slot.center(), vec2(width, TRANSPORT_H));
        ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = PLAYER_TRANSPORT_GAP;
            if icons::sized_button(ui, Icon::Previous, "Previous chapter (⇧←)", vec2(CHAPTER, CHAPTER), CHAPTER_GLYPH, Some(t.muted)).clicked() {
                self.actions.push(Action::Playback(Control::PreviousChapter));
            }
            self.skips_and_play(ui, t.text, t.bg, PLAY_D, SKIP, SKIP_GLYPH);
            if icons::sized_button(ui, Icon::Next, "Next chapter (⇧→)", vec2(CHAPTER, CHAPTER), CHAPTER_GLYPH, Some(t.muted)).clicked() {
                self.actions.push(Action::Playback(Control::NextChapter));
            }
        });
    }

    /// Skip back, the round play/pause in `fg` with its glyph knocked out in
    /// `knock`, and skip forward.
    fn skips_and_play(&mut self, ui: &mut Ui, fg: Color32, knock: Color32, play: f32, skip: f32, glyph: f32) {
        let back = self.playback.skip_back;
        if icons::sized_button(ui, Icon::SkipBack(back), &format!("Back {back} seconds"), vec2(skip, skip), glyph, Some(fg)).clicked() {
            self.actions.push(Action::Playback(Control::Skip(-f64::from(back))));
        }
        if controls::round_play(ui, play, fg, knock, self.player.paused || !self.player.active).clicked() {
            self.actions.push(Action::Playback(Control::Toggle));
        }
        let forward = self.playback.skip_forward;
        if icons::sized_button(ui, Icon::SkipForward(forward), &format!("Forward {forward} seconds"), vec2(skip, skip), glyph, Some(fg)).clicked() {
            self.actions.push(Action::Playback(Control::Skip(f64::from(forward))));
        }
    }

    fn mini_player(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let book = self.player.book.as_ref();
        match book {
            Some(b) => self.art.paint_on(ui, full, b.item.summary.cover.as_deref(), 0, MINI_BACKDROP, &super::library::stand_in(&b.item.summary)),
            None => {
                ui.painter().rect_filled(full, 0, MINI_BACKDROP);
            }
        }
        // No title bar: the cover moves the window, and a double-click goes
        // back. The controls drawn after it take the pointer where they are.
        let drag = ui.interact(full, ui.scope_id().with("mini-drag"), Sense::click_and_drag());
        drag.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Move Mini player; double-click to return"));
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            self.actions.push(Action::ToggleMini);
        }

        let mut ui = ui.new_child(UiBuilder::new().max_rect(full));
        OnArt::plain(ON_ART).apply(&mut ui);
        let panel = Rect::from_min_max(pos2(full.left(), full.bottom() - MINI_PANEL_H), full.max);
        ui.painter().rect_filled(panel, 0.0, scrim());
        let inner = panel.shrink2(vec2(MINI_PAD_X, MINI_PAD_Y));

        // The chapter over the book, as Ond's Mini sets the title over the artist.
        let (title, subtitle, progress) = match book {
            Some(b) => {
                let at = self.player.position;
                let chapter = b.timeline.chapter(at).map(|i| b.timeline.chapters[i].title.as_str()).unwrap_or("Audiobook");
                let (start, end) = b.timeline.chapter_range(at);
                (chapter, b.item.summary.title.as_str(), Some(((at - start) / (end - start).max(1.0)).clamp(0.0, 1.0) as f32))
            }
            None => ("Choose a book", "", None),
        };
        let title = crate::widgets::elide(&ui, title, FontId::new(13.0, semibold()), ON_ART, inner.width());
        let subtitle = crate::widgets::elide(&ui, subtitle, FontId::proportional(11.5), ON_ART_MUTED, inner.width());
        let title_h = title.size().y;
        ui.painter().galley(inner.left_top(), title, ON_ART);
        ui.painter().galley(pos2(inner.left(), inner.top() + title_h + 1.0), subtitle, ON_ART_MUTED);
        // Where the chapter is, as a line Ond's Mini shows at rest; the
        // scrubber is the Player's.
        if let Some(fraction) = progress {
            let y = inner.top() + 46.0;
            let line = Rect::from_min_max(pos2(inner.left(), y - 1.0), pos2(inner.right(), y + 1.0));
            ui.painter().rect_filled(line, 1.0, ON_ART.gamma_multiply(0.22));
            ui.painter().rect_filled(Rect::from_min_max(line.min, pos2(line.left() + line.width() * fraction, line.bottom())), 1.0, ON_ART.gamma_multiply(0.9));
        }
        let width = 2.0 * MINI_SKIP + MINI_PLAY_D + 2.0 * MINI_TRANSPORT_GAP;
        let row = Rect::from_center_size(pos2(inner.center().x, inner.bottom() - MINI_PLAY_D / 2.0 + 2.0), vec2(width, MINI_PLAY_D));
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = MINI_TRANSPORT_GAP;
            self.skips_and_play(ui, ON_ART, scrim().to_opaque(), MINI_PLAY_D, MINI_SKIP, MINI_SKIP_GLYPH);
        });

        // The mode buttons on a capsule in the corner, clear of the window's edge.
        let count = 3.0;
        let capsule = Rect::from_min_size(
            pos2(full.right() - MINI_CORNER - count * MINI_BUTTON - 4.0, full.top() + MINI_CORNER),
            vec2(count * MINI_BUTTON + 4.0, MINI_BUTTON + 4.0),
        );
        ui.painter().rect_filled(capsule, capsule.height() / 2.0, scrim());
        ui.scope_builder(UiBuilder::new().max_rect(capsule.shrink(2.0)).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            self.mode_buttons_sized(ui, MINI_BUTTON, 11.0, Some(ON_ART));
        });

        self.sleep_notice(&ui, Rect::from_min_max(full.min, pos2(full.right(), panel.top() + 4.0)));
    }
}

/// "4h 57m left in the book at 1.5×" (omitting "at 1×" at normal speed): the
/// Player's quiet line under the chapter's times.
fn book_left_line(book_left: f64, speed: f32) -> String {
    let left = crate::timeline::span_left(book_left);
    if (crate::timeline::normalize_speed(speed) - 1.0).abs() < 1e-3 {
        format!("{left} in the book")
    } else {
        format!("{left} in the book at {}", crate::timeline::speed_label(speed))
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixture::*;
    use super::super::panel::TOUCH_ROW_H;
    use super::RedeApp;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    /// A phone's window with the fixture book playing and the compact
    /// Player up, `size` big.
    fn phone_player(dir: &std::path::Path, size: [f32; 2]) -> Harness<'static, Option<RedeApp>> {
        let mut h = Harness::builder().with_size(egui::vec2(size[0], size[1])).with_os(egui::os::OperatingSystem::Mac).build_ui_state(
            |ui, app: &mut Option<RedeApp>| {
                if let Some(app) = app {
                    whole_window(ui, |ui| app.main_ui(ui));
                }
            },
            None,
        );
        let mut app = app(&h.ctx.clone(), dir, BOOKS.len());
        playing(&mut app, true);
        app.phone.player_open = true;
        *h.state_mut() = Some(app);
        h.run_steps(3);
        h
    }

    fn state<'a>(h: &'a Harness<'static, Option<RedeApp>>) -> &'a RedeApp {
        h.state().as_ref().expect("the fixture app")
    }

    fn open_chapters(h: &mut Harness<'static, Option<RedeApp>>) {
        h.get_by_label("Show chapters").click();
        h.run_steps(4);
    }

    #[test]
    fn the_compact_players_chapters_take_the_covers_place_with_the_transport_under_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), [360.0, 730.0]);
        open_chapters(&mut h);
        let playing = h.get_by_label_contains(", playing").rect();
        assert!(playing.height() >= TOUCH_ROW_H - 0.5, "a thumb-sized row: {playing:?}");
        assert!(playing.width() >= 300.0, "the list has the column's width, not a sheet's: {playing:?}");
        // Everything you play with is still on screen without scrolling.
        for control in ["Play", "Back 15 seconds", &shell::keys::shown("Next chapter (⇧→)"), &shell::keys::shown("Add bookmark (⌘B)")] {
            let rect = h.get_by_label(control).rect();
            assert!(rect.bottom() <= 730.0 && rect.top() > playing.bottom(), "{control}: {rect:?}");
        }
        // The book stays named over the list.
        h.get_by_label_contains("The Left Hand of Darkness, ");
    }

    #[test]
    fn a_chapter_tapped_in_the_compact_player_seeks_there() {
        use super::super::Action;
        let dir = tempfile::tempdir().unwrap();
        // The Player alone, so what a tap asks for can be read before it's applied.
        let mut h = Harness::builder().with_size(egui::vec2(328.0, 640.0)).build_ui_state(
            |ui, app: &mut Option<RedeApp>| {
                if let Some(app) = app {
                    app.view().large_player(ui);
                }
            },
            None,
        );
        let mut app = app(&h.ctx.clone(), dir.path(), BOOKS.len());
        playing(&mut app, true);
        app.phone.compact = true;
        app.phone.player_open = true;
        app.ui.panel.narrow = true;
        app.ui.panel.sheet = true;
        *h.state_mut() = Some(app);
        h.run_steps(2);
        h.get_by_label("Chapter 2, 56:40").click();
        h.run_steps(2);
        let actions = std::mem::take(&mut h.state_mut().as_mut().expect("the fixture app").actions);
        assert!(
            matches!(actions.as_slice(), [Action::SeekChapter { time, chapter }] if *time == 3_400.0 && chapter == "Chapter 2"),
            "{} actions",
            actions.len()
        );
    }

    #[test]
    fn a_short_compact_player_scrolls_to_its_controls_with_the_chapters_open() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), crate::COMPACT_MIN);
        open_chapters(&mut h);
        assert!(h.get_by_label_contains(", playing").rect().height() >= TOUCH_ROW_H - 0.5);
        let bookmark = &shell::keys::shown("Add bookmark (⌘B)");
        h.get_by_label(bookmark).scroll_to_me();
        h.run_steps(6);
        let rect = h.get_by_label(bookmark).rect();
        assert!(rect.bottom() <= crate::COMPACT_MIN[1], "{rect:?}");
    }

    #[test]
    fn escape_closes_the_speed_menu_before_the_player_or_its_chapters() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), [360.0, 730.0]);
        for chapters in [false, true] {
            if chapters {
                open_chapters(&mut h);
            }
            h.get_by_label("Playback speed, 1.5×").click();
            h.run_steps(3);
            h.get_by_label("Slower");
            h.key_press(egui::Key::Escape);
            h.run_steps(3);
            assert!(h.query_by_label("Slower").is_none());
            assert!(state(&h).phone.player_open);
            assert_eq!(state(&h).ui.panel.sheet, chapters);
        }
    }

    #[test]
    fn escape_puts_the_chapters_away_before_the_player_and_closing_the_player_leaves_no_sheet() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), [360.0, 730.0]);
        open_chapters(&mut h);
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(state(&h).phone.player_open && !state(&h).ui.panel.sheet);
        open_chapters(&mut h);
        h.get_by_label("Close the Player").click();
        h.run_steps(3);
        assert!(!state(&h).phone.player_open && !state(&h).ui.panel.sheet, "no chapters sheet left over the page");
    }

    #[test]
    fn a_toast_in_the_compact_player_hangs_clear_of_its_controls() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), [360.0, 730.0]);
        if let Some(app) = h.state_mut() {
            app.ui.toasts.push("Bookmark added".into(), false);
        }
        h.run_steps(3);
        let toast = h.get_by_label("Dismiss").rect();
        let scrubber = h.get_by_label_contains(" in, ").rect();
        assert!(toast.bottom() < scrubber.top(), "toast {toast:?} over the controls from {scrubber:?}");
        assert!(toast.top() > 44.0, "under the bar: {toast:?}");
    }

    /// Where the controls under the cover's place are: the scrubber's
    /// times, play, and the bookmark pill.
    fn controls_at(h: &Harness<'static, Option<RedeApp>>) -> [egui::Rect; 3] {
        [h.get_by_label_contains(" in, ").rect(), h.get_by_label("Play").rect(), h.get_by_label(&shell::keys::shown("Add bookmark (⌘B)")).rect()]
    }

    fn assert_same_place(what: &str, a: [egui::Rect; 3], b: [egui::Rect; 3]) {
        for (a, b) in a.iter().zip(&b) {
            assert!((a.min - b.min).length() < 0.5 && (a.size() - b.size()).length() < 0.5, "{what}: {a:?} moved to {b:?}");
        }
    }

    #[test]
    fn the_compact_players_controls_stay_put_from_the_cover_to_each_tab() {
        for size in [[360.0, 733.0], [390.0, 844.0], crate::COMPACT_MIN] {
            let dir = tempfile::tempdir().unwrap();
            let mut h = phone_player(dir.path(), size);
            let cover = controls_at(&h);
            open_chapters(&mut h);
            assert_same_place(&format!("chapters at {size:?}"), cover, controls_at(&h));
            for tab in ["Bookmarks", "Info", "Chapters"] {
                h.get_by_label(tab).click();
                h.run_steps(3);
                assert_same_place(&format!("{tab} at {size:?}"), cover, controls_at(&h));
            }
            h.key_press(egui::Key::Escape);
            h.run_steps(3);
            assert_same_place(&format!("back to the cover at {size:?}"), cover, controls_at(&h));
        }
    }

    #[test]
    fn a_tall_compact_player_keeps_its_controls_at_the_foot() {
        let dir = tempfile::tempdir().unwrap();
        let h = phone_player(dir.path(), [360.0, 733.0]);
        let [_, _, bookmark] = controls_at(&h);
        // The phone body's bottom margin and the pills' own row, no more:
        // the spare height goes round the cover, not under the controls.
        assert!(733.0 - bookmark.bottom() < 24.0, "{bookmark:?}");
    }

    #[test]
    fn the_compact_players_switch_spans_the_column_at_a_thumbs_height() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), [360.0, 733.0]);
        open_chapters(&mut h);
        let tabs = ["Chapters", "Bookmarks", "Info"].map(|tab| h.get_by_label(tab).rect());
        let row = tabs[0].union(tabs[2]);
        let column = h.get_by_label_contains(" in, ").rect();
        assert!(row.width() >= column.width() - 8.0, "the switch {row:?} spans the column {column:?}");
        assert!((row.center().x - column.center().x).abs() < 1.0, "centred: {row:?} in {column:?}");
        for tab in tabs {
            assert!(tab.height() >= shell::kit::SEGMENTED_TOUCH_H - 4.5, "a thumb's height: {tab:?}");
            assert!((tab.width() - tabs[0].width()).abs() < 0.5, "equal segments: {tabs:?}");
        }
    }

    #[test]
    fn the_desktop_player_shares_its_spare_height_above_and_below() {
        let dir = tempfile::tempdir().unwrap();
        let height = 1000.0;
        let mut h = Harness::builder().with_size(egui::vec2(400.0, height)).build_ui_state(
            |ui, app: &mut Option<RedeApp>| {
                if let Some(app) = app {
                    app.view().large_player(ui);
                }
            },
            None,
        );
        let mut app = app(&h.ctx.clone(), dir.path(), BOOKS.len());
        playing(&mut app, true);
        *h.state_mut() = Some(app);
        h.run_steps(3);
        let [times, _, bookmark] = controls_at(&h);
        let title = h.get_by_label("The Left Hand of Darkness").rect();
        // The cover is as wide as the column here; over it and under the
        // pills, the same space (each with the window's margin).
        let above = title.top() - super::COVER_GAP - times.width().floor();
        let below = height - bookmark.bottom();
        assert!(below > 40.0, "a tall window's column isn't pinned to the foot: {bookmark:?}");
        assert!((above - below).abs() < 2.0, "above {above}, below {below}");
    }

    #[test]
    fn the_books_time_left_reads_as_one_sentence() {
        assert_eq!(super::book_left_line(17_820.0, 1.5), "4h 57m left in the book at 1.5×");
        assert_eq!(super::book_left_line(59.0, 1.0), "1m left in the book");
    }
    fn thumb_sized(what: &str, rect: egui::Rect) {
        let touch = super::super::phone::TOUCH;
        assert!(rect.width() >= touch - 0.5 && rect.height() >= touch - 0.5, "{what} is under a thumb's size: {rect:?}");
    }

    const PILLS: [&str; 3] = ["Add bookmark (⌘B)", "Sleep timer", "Playback speed, 1.5×"];

    #[test]
    fn the_compact_players_pills_are_a_thumbs_targets_upright_and_on_its_side() {
        for size in [[360.0, 720.0], [720.0, 330.0], [760.0, 300.0]] {
            let dir = tempfile::tempdir().unwrap();
            let h = phone_player(dir.path(), size);
            let pills: Vec<egui::Rect> = PILLS.iter().map(|p| h.get_by_label(&shell::keys::shown(p)).rect()).collect();
            for (name, rect) in PILLS.iter().zip(&pills) {
                thumb_sized(name, *rect);
                assert!(rect.bottom() <= size[1] && rect.right() <= size[0], "{name} at {size:?}: {rect:?}");
            }
            assert!(pills.windows(2).all(|w| w[0].right() <= w[1].left() + 0.5), "the targets don't overlap: {pills:?}");
        }
    }

    #[test]
    fn a_running_timers_menu_and_the_bookmarks_tab_have_a_thumbs_buttons() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), [360.0, 720.0]);
        if let Some(app) = h.state_mut() {
            let end = app.player.book.as_ref().map_or(0.0, |b| b.timeline.chapter_range(app.player.position).1);
            app.player.sleep = Some(crate::sleep::Timer::new(crate::sleep::Choice::Minutes(30), end, std::time::Instant::now()));
        }
        h.run_steps(2);
        h.get_by_label_contains("Sleep timer, ").click();
        h.run_steps(3);
        for button in ["Add 10 min", "Cancel timer"] {
            assert!(h.get_by_label(button).rect().height() >= super::super::phone::TOUCH - 0.5, "{button}");
        }
        egui::Popup::close_all(&h.ctx);
        h.run_steps(2);
        open_chapters(&mut h);
        h.get_by_label("Bookmarks").click();
        h.run_steps(3);
        assert!(h.get_by_label("Add bookmark").rect().height() >= super::super::phone::TOUCH - 0.5);
    }

    #[test]
    fn the_compact_players_sleep_and_speed_menus_have_a_thumbs_targets_and_no_keys() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), [360.0, 720.0]);
        h.get_by_label("Sleep timer").click();
        h.run_steps(3);
        for chip in ["5 min", "End of chapter", "Less custom timer", "More custom timer"] {
            assert!(h.get_by_label(chip).rect().height() >= super::super::phone::TOUCH - 0.5, "{chip}");
        }
        let dir = tempfile::tempdir().unwrap();
        let mut h = phone_player(dir.path(), [360.0, 720.0]);
        h.get_by_label("Playback speed, 1.5×").click();
        h.run_steps(3);
        let settings = h.get_by_label("Settings…").rect();
        assert!(settings.bottom() <= 720.0, "the entire menu fits upright: {settings:?}");
        thumb_sized("Slower", h.get_by_label("Slower").rect());
        thumb_sized("Faster", h.get_by_label("Faster").rect());
        thumb_sized("Mute", h.get_by_label("Mute").rect());
        for control in ["0.8×", "1×", "2×", "Speed", "Volume", "Settings…"] {
            assert!(h.get_by_label(control).rect().height() >= super::super::phone::TOUCH - 0.5, "{control}");
        }
        assert!(h.query_by_label("Step").is_none(), "no keys to step with on a phone");
        // The switch's row is a thumb's height: a tap 18 below the switch's
        // middle, beside its name, still flips it.
        let switch = h.get_by_label("Voice boost").rect();
        let at = egui::pos2(switch.left() - 100.0, switch.center().y + 18.0);
        h.event(egui::Event::PointerMoved(at));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
        }
        h.run_steps(3);
        assert!(h.state().as_ref().unwrap().prefs.get(|s| s.playback.voice_boost));
    }
}
