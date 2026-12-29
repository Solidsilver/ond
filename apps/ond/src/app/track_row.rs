//! One track's row in a list: the album page and playlists (with Favorites),
//! the Songs table and the queue. Each list lays its row out its own way;
//! the parts they share (the background, the playing mark, a title over its
//! artist, the length, the download mark, what a screen reader hears) are
//! drawn here, and where they sit is named in [`col`].

use super::offline_page::track_mark;
use crate::icons::{self, Icon};
use crate::theme::{Tokens, semibold};
use crate::widgets::{elide, row_fill};
use accounts::SourceColor;
use egui::{Align2, Color32, FontId, Rect, Response, Sense, Ui, pos2, vec2};
use library::Track;

/// Where a row's parts sit, in points.
pub(super) mod col {
    /// Text starts this far in from a row's (or a cell's) left edge, and the
    /// length ends this far in from its right edge.
    pub const INSET: f32 = 10.0;
    /// A row's corner radius.
    pub const RADIUS: f32 = 6.0;
    /// The playing triangle before a title (no number column): its size, and
    /// the room it takes.
    pub const PLAYING: f32 = 8.0;
    pub const PLAYING_W: f32 = 16.0;
    /// The download mark's size.
    pub const MARK: f32 = 10.0;
    /// Between a title and what follows it on the line (a hint, the composer).
    pub const GAP: f32 = 10.0;

    /// The album page's track number column: its width, the number's right
    /// edge in it, and the playing triangle (a little larger) in its place.
    pub const NUMBER_W: f32 = 34.0;
    pub const NUMBER_RIGHT: f32 = 18.0;
    pub const NUMBER_PLAYING: f32 = 9.0;
    pub const NUMBER_PLAYING_X: f32 = 12.0;

    /// A track list's right end, measured in from the row's right edge: the
    /// download mark's centre, the heart's centre (and its box), where the
    /// text stops, and the hover actions' room left of that.
    pub const MARK_FROM_RIGHT: f32 = 48.0;
    pub const HEART_FROM_RIGHT: f32 = 70.0;
    pub const HEART_BOX: f32 = 24.0;
    pub const TEXT_FROM_RIGHT: f32 = 86.0;
    pub const ACTIONS_W: f32 = 150.0;
    /// The hover actions end this much short of the text's end.
    pub const ACTIONS_END: f32 = 84.0;

    /// The queue: the cover's inset from the row's left edge and its size;
    /// the gap before the length (or start time) at the right.
    pub const ART_INSET: f32 = 8.0;
    pub const ART: f32 = 32.0;
    pub const ART_RADIUS: f32 = 3.0;
    pub const RIGHT_GAP: f32 = 8.0;
}

/// A touch list's picture (a cover, an artist's photo), the room it and an
/// album page's number take, and the fonts of a row's two lines.
pub(super) const TOUCH_ART: f32 = 40.0;
pub(super) const TOUCH_TEXT_X: f32 = TOUCH_ART + 12.0;
pub(super) const TOUCH_NUMBER_W: f32 = 32.0;
pub(super) const TOUCH_TITLE: f32 = 14.5;
pub(super) const TOUCH_SUB: f32 = 12.5;

/// A title's font in a list: semibold while it plays.
pub(super) fn title_font(size: f32, playing: bool) -> FontId {
    if playing { FontId::new(size, semibold()) } else { FontId::proportional(size) }
}

/// A song's length as the lists show it ("6:23"), empty when unknown.
pub(super) fn length(track: &Track) -> String {
    track.duration_secs.map(|d| crate::fmt::clock(f64::from(d))).unwrap_or_default()
}

/// One row: its place and response, and the shared parts drawn into it.
pub(super) struct TrackRow {
    pub rect: Rect,
    pub resp: Response,
}

impl TrackRow {
    /// A row `height` high across the room left.
    pub fn new(ui: &mut Ui, height: f32, sense: Sense) -> Self {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
        Self { rect, resp }
    }

    /// A row of a touch list. It senses a tap but no drag, which is the
    /// list's to scroll with; it lights up only while it's pressed.
    pub fn touch(ui: &mut Ui) -> Self {
        let row = Self::new(ui, shell::kit::TOUCH_ROW_H, Sense::click());
        if row.resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(row.rect.expand2(vec2(6.0, 0.0)), 8.0, Tokens::of(ui).hover);
        }
        crate::widgets::focus_ring(ui, &row.resp, row.rect.shrink(1.0), col::RADIUS);
        row
    }

    /// Where a touch row's picture goes.
    pub fn picture(&self) -> Rect {
        Rect::from_min_size(pos2(self.rect.left(), self.cy() - TOUCH_ART / 2.0), vec2(TOUCH_ART, TOUCH_ART))
    }

    /// The right edge of a touch row's text, clear of its More button.
    pub fn touch_end(&self) -> f32 {
        self.rect.right() - 30.0
    }

    /// The pointer is on the row, or on something drawn over it (its heart,
    /// its buttons), which takes the hover from the row itself.
    pub fn pointer_on(&self) -> bool {
        self.resp.hovered() || self.resp.contains_pointer()
    }

    pub fn cy(&self) -> f32 {
        self.rect.center().y
    }

    /// The background: the selection, else the hover tint, else none; and
    /// the focus ring when Tab is on the row.
    pub fn fill(&self, ui: &Ui, t: &Tokens, selected: bool, hovered: bool) {
        ui.painter().rect_filled(self.rect, col::RADIUS, row_fill(t, selected, hovered));
        crate::widgets::focus_ring(ui, &self.resp, self.rect.shrink(2.0), col::RADIUS - 2.0);
    }

    /// What the row's inside looks like under [`fill`](Self::fill): what
    /// stacked dots are cut out of.
    pub fn ground(t: &Tokens, selected: bool, hovered: bool) -> Color32 {
        match row_fill(t, selected, hovered) {
            Color32::TRANSPARENT => t.bg,
            fill => fill,
        }
    }

    /// The playing triangle at `x`; returns where the title starts after it.
    pub fn playing(&self, ui: &Ui, t: &Tokens, x: f32) -> f32 {
        icons::paint(ui.painter(), Rect::from_center_size(pos2(x + col::PLAYING / 2.0, self.cy()), vec2(col::PLAYING, col::PLAYING)), Icon::Play, t.accent);
        x + col::PLAYING_W
    }

    /// One line at `x`, cut to `width`, centred on the row. Returns its width.
    pub fn line(&self, ui: &Ui, x: f32, width: f32, text: &str, font: FontId, color: Color32) -> f32 {
        let g = elide(ui, text, font, color, width);
        let w = g.size().x;
        ui.painter().galley(pos2(x, self.cy() - g.size().y / 2.0), g, color);
        w
    }

    /// A title over a second line (the artist), both cut to `width`, meeting
    /// at the row's middle.
    pub fn two_lines(&self, ui: &Ui, x: f32, width: f32, title: (&str, FontId, Color32), sub: (&str, FontId, Color32)) {
        self.two_lines_from(ui, x, width, title, sub, &[]);
    }

    /// [`two_lines`](Self::two_lines), with the second followed by the dots
    /// of the sources the song comes from (one, or one per copy), when
    /// there are any to show.
    pub fn two_lines_from(&self, ui: &Ui, x: f32, width: f32, title: (&str, FontId, Color32), sub: (&str, FontId, Color32), dots: &[SourceColor]) {
        let cy = self.cy();
        let g = elide(ui, title.0, title.1, title.2, width);
        ui.painter().galley(pos2(x, cy - g.size().y), g, title.2);
        if dots.is_empty() {
            let g = elide(ui, sub.0, sub.1, sub.2, width);
            ui.painter().galley(pos2(x, cy + 1.0), g, sub.2);
        } else {
            shell::kit::text_then_dots(ui, pos2(x, cy + 1.0), sub, width, dots, ui.visuals().window_fill);
        }
    }

    /// Text ending at `right`, centred on the row (the length).
    pub fn right_text(&self, ui: &Ui, right: f32, text: String, font: FontId, color: Color32) {
        ui.painter().text(pos2(right, self.cy()), Align2::RIGHT_CENTER, text, font, color);
    }

    /// The download mark centred at `x`, when the song has one.
    pub fn mark(&self, ui: &Ui, x: f32, state: Option<&offline::TrackState>) {
        if let Some(m) = track_mark(state) {
            super::offline_page::mark(ui, pos2(x, self.cy()), col::MARK, m);
        }
    }

    /// Names the row for a screen reader: an option in a list box.
    pub fn describe(&self, selected: bool, label: impl Fn() -> String) {
        self.resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, label()));
    }
}

/// What leads a song's touch row: its number on an album's page, its cover
/// where the songs come from anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lead {
    Number,
    Cover,
}

/// What a song's touch row ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tail {
    /// Its length, then its More button.
    Length,
    /// Its More button, then the handle it's carried by, which leave no room
    /// for the length.
    Grip,
}

impl super::view_ctx::ViewCtx<'_> {
    /// A song in a touch list: the number or cover, the title over the
    /// artist, the download mark, a heart when it's loved, and the length.
    /// The caller plays it on a tap and gives it its More menu
    /// ([`shell::kit::row_more`]).
    pub(super) fn touch_song(&mut self, ui: &mut Ui, tr: &Track, lead: Lead, playing: bool, dots: &[SourceColor]) -> TrackRow {
        self.touch_song_to(ui, tr, lead, Tail::Length, playing, dots)
    }

    /// [`touch_song`](Self::touch_song) ending with `tail`.
    pub(super) fn touch_song_to(&mut self, ui: &mut Ui, tr: &Track, lead: Lead, tail: Tail, playing: bool, dots: &[SourceColor]) -> TrackRow {
        let row = TrackRow::touch(ui);
        let loved = self.favorites.is_on(crate::favorites::StarKind::Song, &tr.id);
        if ui.is_rect_visible(row.rect) {
            let t = Tokens::of(ui);
            let x = match lead {
                Lead::Number => {
                    let at = pos2(row.rect.left() + TOUCH_NUMBER_W / 2.0 - 4.0, row.cy());
                    if playing {
                        icons::paint(ui.painter(), Rect::from_center_size(at, vec2(11.0, 11.0)), Icon::Play, t.accent);
                    } else if let Some(n) = tr.track {
                        ui.painter().text(at, Align2::CENTER_CENTER, n, FontId::proportional(13.0), t.muted);
                    }
                    row.rect.left() + TOUCH_NUMBER_W
                }
                Lead::Cover => {
                    let data = self.data;
                    self.art.paint_as(ui, row.picture(), data.cover_for(tr), 4.0, &data.stand_in(tr));
                    row.rect.left() + TOUCH_TEXT_X
                }
            };
            let mut end = row.touch_end();
            match tail {
                Tail::Length => {
                    let time = ui.painter().layout_no_wrap(length(tr), FontId::proportional(12.0), t.muted);
                    end -= time.size().x;
                    ui.painter().galley(pos2(end, row.cy() - time.size().y / 2.0), time, t.muted);
                }
                Tail::Grip => end -= shell::kit::TOUCH_TARGET,
            }
            if loved {
                end -= 18.0;
                icons::paint(ui.painter(), Rect::from_center_size(pos2(end + 5.0, row.cy()), vec2(11.0, 11.0)), Icon::HeartFilled, t.accent);
            }
            let state = self.download_state(tr);
            if track_mark(state).is_some() {
                end -= 18.0;
                row.mark(ui, end + 5.0, state);
            }
            // What can't play now is dimmed, as it is on the desktop.
            let color = crate::widgets::track_color(&t, playing, self.playable(tr));
            let title = (tr.title.as_str(), title_font(TOUCH_TITLE, playing), color);
            let artist = (tr.artist.as_deref().unwrap_or(""), FontId::proportional(TOUCH_SUB), t.muted);
            row.two_lines_from(ui, x, end - 10.0 - x, title, artist, dots);
        }
        row.describe(false, || {
            format!(
                "{}, {}{}{}",
                tr.title,
                tr.artist.as_deref().unwrap_or("unknown artist"),
                if loved { ", loved" } else { "" },
                if playing { ", playing" } else { "" }
            )
        });
        row
    }
}
