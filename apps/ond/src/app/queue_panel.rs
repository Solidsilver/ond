//! The queue column. Quiet by default: groups are an icon and a name, long
//! groups fold to a count, and each item shows its duration, swapping in the
//! time it will start when hovered. What happens at the end sits at the bottom.
//! The same column can show the playing track's lyrics (in the full window)
//! or its details instead (Up Next · History · Lyrics · Info).

use super::QueueEdit;
use super::queue_drag::{Landing, Lift, ListView, land};
use super::track_row::{Lead, Tail, TrackRow, col, length};
use super::view_ctx::ViewCtx;
use super::{Action, Focus, QueueTab};
use crate::icons::{self, Icon};
use crate::queue::{EndAction, Group, Item, Source, clock_label, end_offset, start_offsets};
use crate::theme::{Tokens, semibold};
use crate::widgets::{choice, elide};
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};

/// Groups longer than this start folded (except the first).
const FOLD_OVER: usize = 8;
/// Rows drawn at most; the rest are summarised.
const MAX_ROWS: usize = 300;
const ROW_H: f32 = 44.0;
/// A group heading: its height; the icon's centre and the name's start, in
/// from the left; the chevron's centre and the count's right edge, in from
/// the right; and the width the name leaves for the icon, count and chevron.
const GROUP_H: f32 = 26.0;
const GROUP_ICON_X: f32 = 14.0;
const GROUP_NAME_X: f32 = 26.0;
const GROUP_CHEVRON_FROM_RIGHT: f32 = 12.0;
const GROUP_COUNT_FROM_RIGHT: f32 = 22.0;
const GROUP_NAME_CLEAR: f32 = 80.0;
/// The space after an open group's tracks.
const GROUP_GAP: f32 = 4.0;
/// "until 8:05 PM" in from the right, level with the chevrons and durations
/// below it rather than against the column's edge.
const UNTIL_INSET: f32 = 8.0;

/// A line of Up Next, as laid out: a group's heading (and whether it's
/// open), a track (its place in `upcoming`), the gap after a
/// group, or how many tracks past `MAX_ROWS` aren't shown.
pub(super) enum Line<'q> {
    Group(Group<'q>, bool),
    Track(usize),
    Gap,
    More(usize),
}

fn more_text(n: usize) -> String {
    format!("and {n} more")
}

fn group_icon(s: &Source) -> Icon {
    match s {
        Source::Added => Icon::Person,
        Source::Album { .. } => Icon::Disc,
        Source::Playlist { .. } => Icon::List,
        Source::Artist { shuffled: true, .. } => Icon::Shuffle,
        Source::Artist { shuffled: false, .. } => Icon::Grid,
    }
}

impl ViewCtx<'_> {
    /// The column: Up Next or History, plus a Lyrics tab when `lyrics_tab`
    /// (the full window; the Player has its lyrics drawer instead).
    pub(super) fn queue_panel(&mut self, ui: &mut Ui, lyrics_tab: bool) {
        let t = Tokens::of(ui);
        if !lyrics_tab && self.ui.queue_ui.tab == QueueTab::Lyrics {
            self.ui.queue_ui.tab = QueueTab::UpNext;
        }
        #[cfg(not(test))]
        let now = chrono::Local::now().time();
        #[cfg(test)]
        let now = super::fixture::queue_time();
        let remaining = match (self.player.queue.current.as_ref(), self.duration_secs()) {
            (Some(_), Some(d)) => d - self.position_secs(),
            _ => 0.0,
        };
        // Up Next · History · Lyrics · Info; the Player has its lyrics drawer
        // instead of a Lyrics tab.
        let mut tabs = vec![QueueTab::UpNext, QueueTab::History];
        if lyrics_tab {
            tabs.push(QueueTab::Lyrics);
        }
        tabs.push(QueueTab::Info);
        let until = (self.player.queue.current.is_some() && !self.player.queue.upcoming.is_empty() && self.ui.queue_ui.tab == QueueTab::UpNext)
            .then(|| format!("until {}", clock_label(now, end_offset(remaining, &self.player.queue.upcoming))));
        let mut until_below = false;
        let touch = shell::kit::touch(ui.ctx());
        if touch {
            shell::kit::choice_touch(ui, &tabs, &mut self.ui.queue_ui.tab, ui.available_width(), |t| t.label().into());
        }
        // On a phone the line at the foot says how long it runs.
        let until_foot = until.clone().filter(|_| touch);
        let until = until.filter(|_| !touch);
        ui.horizontal(|ui| {
            if touch {
                return;
            }
            choice(ui, &tabs, &mut self.ui.queue_ui.tab, None, |t| t.label().into());
            if let Some(until) = &until {
                // Beside the switch when there's room, else on its own line.
                let w = ui.painter().layout_no_wrap(until.clone(), FontId::proportional(11.0), t.muted).size().x;
                if ui.available_width() >= w + 8.0 + UNTIL_INSET {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(UNTIL_INSET);
                        ui.label(egui::RichText::new(until).size(11.0).color(t.muted)).on_hover_text("When the queue runs out");
                    });
                } else {
                    until_below = true;
                }
            }
        });
        if let Some(until) = until.filter(|_| until_below) {
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                ui.add_space(UNTIL_INSET);
                ui.label(egui::RichText::new(until).size(11.0).color(t.muted)).on_hover_text("When the queue runs out");
            });
        }
        ui.add_space(6.0);
        let history = match self.ui.queue_ui.tab {
            QueueTab::Lyrics => return self.sidebar_lyrics(ui),
            // The Player already shows the song large right above.
            QueueTab::Info => return self.sidebar_info(ui, lyrics_tab),
            QueueTab::UpNext => false,
            QueueTab::History => true,
        };

        let footer_h = if touch { shell::kit::TOUCH_TARGET + 16.0 } else { 40.0 };
        let list_h = (ui.available_height() - footer_h).max(60.0);
        // A row carried by its handle follows the finger, and scrolls the
        // list when it's held near an edge.
        self.ui.queue_ui.lift = self.ui.queue_ui.lift.take().filter(|_| touch && !history).and_then(|l| l.follow(ui.ctx(), &self.player.queue));
        let carried_to = self.ui.queue_ui.lift.as_mut().and_then(|l| l.scroll(ui.ctx()));
        let mut scroll = egui::ScrollArea::vertical().id_salt("queue").max_height(list_h).auto_shrink([false, false]);
        if let Some(offset) = carried_to {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let out = scroll.show_viewport(ui, |ui, viewport| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if history {
                self.history(ui, viewport);
            } else {
                self.up_next(ui, viewport, now, remaining);
            }
        });
        if let Some(lift) = &mut self.ui.queue_ui.lift {
            let max = (out.content_size.y - out.inner_rect.height()).max(0.0);
            lift.drawn_in(ListView { offset: out.state.clamped_offset().y, max, rect: out.inner_rect });
        }
        // A carried row is over the list, so the fade isn't over it.
        let under = if lyrics_tab { Some(t.panel) } else { (!self.ui.prefs.backdrop).then_some(t.bg) };
        if let Some(bg) = under.filter(|_| self.ui.queue_ui.lift.is_none()) {
            shell::kit::fade_below_into(ui, &out, bg);
        }
        self.queue_keys(ui);

        // Footer: what happens when the queue runs out.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if touch {
                // The row's height up front: laid out from the bottom, it can't grow down.
                ui.spacing_mut().interact_size.y = shell::kit::TOUCH_TARGET;
            }
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                let label = |e: EndAction| match e {
                    EndAction::Stop => "Stop",
                    EndAction::RepeatQueue => "Repeat queue",
                };
                let mut end = self.player.queue.end;
                let text = format!("Then: {}", label(end));
                let button = if touch {
                    shell::kit::menu_label_sized(ui, &text, t.text, shell::kit::TOUCH_TARGET)
                } else {
                    crate::widgets::menu_label(ui, &text, t.text)
                };
                let button = button.on_hover_text("What happens when the queue runs out");
                shell::kit::menu(&button, |ui| {
                    ui.selectable_value(&mut end, EndAction::Stop, label(EndAction::Stop));
                    ui.selectable_value(&mut end, EndAction::RepeatQueue, label(EndAction::RepeatQueue));
                });
                if end != self.player.queue.end {
                    self.actions.push(Action::Queue(QueueEdit::SetEnd(end)));
                }
                if let Some(until) = &until_foot {
                    ui.label(egui::RichText::new(until).size(12.0).color(t.muted));
                }
                if self.player.queue.can_clear() {
                    let hint = match self.player.queue.prefs.clear {
                        crate::queue::ClearWhat::Everything => "Remove everything up next",
                        crate::queue::ClearWhat::Added => "Remove the tracks you added",
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if touch {
                            if shell::kit::quiet_button_sized(ui, None, "Clear", vec2(0.0, shell::kit::TOUCH_TARGET)).clicked() {
                                self.actions.push(Action::Queue(QueueEdit::Clear));
                            }
                            return;
                        }
                        ui.add_space(8.0);
                        if crate::widgets::link(ui, "Clear", FontId::proportional(12.0), t.muted).on_hover_text(hint).clicked() {
                            self.actions.push(Action::Queue(QueueEdit::Clear));
                        }
                    });
                }
            });
            ui.add_space(2.0);
            ui.separator();
        });
    }

    /// Up Next, as the lines of `viewport` (the queue's scroll area shows
    /// it): only the group headings and tracks on screen are laid out.
    pub(super) fn up_next(&mut self, ui: &mut Ui, viewport: Rect, now: chrono::NaiveTime, remaining: f64) {
        let t = Tokens::of(ui);
        if self.player.queue.upcoming.is_empty() {
            let hint =
                if shell::kit::touch(ui.ctx()) { "Play next and Add to queue are in every song's menu." } else { "⌥⏎ play next · ⇧⏎ add to queue" };
            crate::widgets::empty_state(ui, Icon::Queue, "Nothing up next", hint);
            return;
        }
        // Borrowed from the player, not from `self`, so rows can take `&mut self`.
        let player = self.player;
        let queue = &player.queue;
        let starts = start_offsets(remaining, &queue.upcoming);
        let split = queue.added_is_split();
        let carried = self.ui.queue_ui.lift.and_then(|l| Some((l, queue.position(l.uid)?)));
        let lines = self.up_next_lines(queue, carried.map(|(_, from)| from));
        let more_h = |n: usize| ui.painter().layout_no_wrap(more_text(n), FontId::proportional(11.0), t.muted).size().y;
        let (group_h, row_h) = if shell::kit::touch(ui.ctx()) { (shell::kit::TOUCH_TARGET, shell::kit::TOUCH_ROW_H) } else { (GROUP_H, ROW_H) };
        let heights: Vec<f32> = lines
            .iter()
            .map(|line| match line {
                Line::Group(..) => group_h,
                Line::Track(_) => row_h,
                Line::Gap => GROUP_GAP,
                Line::More(n) => more_h(*n),
            })
            .collect();
        let landing = carried.and_then(|(lift, from)| {
            let home = lines.iter().position(|l| matches!(l, Line::Track(i) if *i == from))?;
            let top = lift.top() - ui.max_rect().top();
            Some((lift, from, land(&lines, &heights, home, from, &queue.upcoming[from].source, top)))
        });
        // Carried, its line is the gap it would land in, drawn empty until
        // it's let go.
        let place = |k: usize| landing.as_ref().map_or(k, |(.., l)| l.order[k]);
        let gap = landing.as_ref().filter(|(lift, ..)| !lift.dropped).map(|(.., l)| l.at);
        let heights: Vec<f32> = (0..lines.len()).map(|k| heights[place(k)]).collect();
        super::virtual_list::visible_lines(ui, viewport, &heights, |ui, k| match &lines[place(k)] {
            Line::Track(_) if gap == Some(k) => {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                ui.painter().rect_filled(rect.expand2(vec2(6.0, -2.0)), 8.0, t.hover);
            }
            // Each line in its own id scope: which lines are laid out changes
            // as the list scrolls, and a drag or a menu must keep its row.
            Line::Group(g, open) => {
                ui.push_id(("queue-group", queue.upcoming[g.start].uid), |ui| self.queue_group(ui, &t, g, *open, split));
            }
            Line::Track(i) => {
                let item = &queue.upcoming[*i];
                ui.push_id(item.uid, |ui| self.queue_row(ui, &t, item, Some(*i), Some((now, starts[*i]))));
            }
            Line::Gap => ui.add_space(GROUP_GAP),
            Line::More(n) => {
                ui.label(egui::RichText::new(more_text(*n)).size(11.0).color(t.muted));
            }
        });
        match landing {
            Some((lift, from, Landing { to, .. })) if lift.dropped => {
                if to != from {
                    self.actions.push(Action::Queue(QueueEdit::Move(lift.uid, to)));
                }
            }
            Some((lift, from, _)) => self.carried_row(ui, &lift, &queue.upcoming[from], from, row_h),
            // Past the rows drawn: there's nowhere to carry it.
            None if carried.is_some() => self.ui.queue_ui.lift = None,
            // Nothing's carried, or it was picked up just now.
            None => {}
        }
    }

    /// The row a finger is carrying, over the others.
    fn carried_row(&mut self, ui: &mut Ui, lift: &Lift, item: &Item, index: usize, row_h: f32) {
        let t = Tokens::of(ui);
        let list = ui.clip_rect();
        let x = ui.max_rect().x_range();
        let rect = Rect::from_min_size(pos2(x.min, lift.shown_top(list.y_range(), row_h)), vec2(x.span(), row_h));
        let card = rect.expand2(vec2(6.0, 0.0));
        let dark = ui.visuals().dark_mode;
        let shadow = egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: egui::Color32::from_black_alpha(if dark { 130 } else { 50 }) };
        ui.painter().add(shadow.as_shape(card, 10));
        ui.painter().rect(card, 10.0, if dark { t.field } else { t.bg }, egui::Stroke::new(1.0, t.hairline), egui::StrokeKind::Inside);
        let mut over = ui.new_child(egui::UiBuilder::new().id_salt("carried").max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
        self.touch_queue_row(&mut over, item, Some(index));
    }

    /// Up Next as lines: each group's heading, then its tracks when it's
    /// open and a gap; after `MAX_ROWS` tracks, how many more there are. The
    /// group the track at `carried` is in stays open while it's carried.
    fn up_next_lines<'q>(&self, queue: &'q crate::queue::Queue, carried: Option<usize>) -> Vec<Line<'q>> {
        let mut lines = Vec::new();
        let mut drawn = 0;
        for (gi, g) in queue.groups().enumerate() {
            let foldable = g.len > FOLD_OVER && gi > 0;
            let open = *self.ui.queue_ui.open.get(&g.source.key()).unwrap_or(&!foldable);
            let range = g.start..g.start + g.len;
            let open = open || carried.is_some_and(|i| range.contains(&i));
            lines.push(Line::Group(g, open));
            if !open {
                continue;
            }
            for i in range {
                if drawn == MAX_ROWS {
                    lines.push(Line::More(queue.upcoming.len() - i));
                    return lines;
                }
                lines.push(Line::Track(i));
                drawn += 1;
            }
            lines.push(Line::Gap);
        }
        lines
    }

    /// A group's heading: icon + name, and a count with a chevron when it
    /// folds. Click opens or folds it.
    fn queue_group(&mut self, ui: &mut Ui, t: &Tokens, g: &Group<'_>, open: bool, split: bool) {
        let (source, len) = (g.source, g.len);
        let key = source.key();
        let touch = shell::kit::touch(ui.ctx());
        // The menu's button takes the row's end, left of which the rest fits.
        let gather = split && *source == Source::Added;
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if touch { shell::kit::TOUCH_TARGET } else { GROUP_H }), Sense::click());
        let whole = rect;
        let rect = if touch { Rect::from_min_max(rect.min, pos2(rect.right() - if gather { 36.0 } else { 0.0 }, rect.bottom())) } else { rect };
        if ui.is_rect_visible(rect) {
            if resp.hovered() && !touch {
                ui.painter().rect_filled(rect, 5.0, t.hover);
            }
            icons::paint(
                ui.painter(),
                Rect::from_center_size(pos2(rect.left() + GROUP_ICON_X, rect.center().y), vec2(10.0, 10.0)),
                group_icon(source),
                t.muted,
            );
            let name = elide(ui, source.label(), FontId::new(if touch { 13.0 } else { 11.5 }, semibold()), t.muted, rect.width() - GROUP_NAME_CLEAR);
            ui.painter().galley(pos2(rect.left() + GROUP_NAME_X, rect.center().y - name.size().y / 2.0), name, t.muted);
            let chevron = if open { Icon::ChevronDown } else { Icon::ChevronRight };
            icons::paint(
                ui.painter(),
                Rect::from_center_size(pos2(rect.right() - GROUP_CHEVRON_FROM_RIGHT, rect.center().y), vec2(8.0, 8.0)),
                chevron,
                t.muted,
            );
            ui.painter().text(
                pos2(rect.right() - GROUP_COUNT_FROM_RIGHT, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                len.to_string(),
                FontId::proportional(if touch { 12.0 } else { 11.0 }),
                t.muted,
            );
        }
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::DisclosureTriangle,
                true,
                format!("{}, {len} tracks, {}", source.label(), if open { "expanded" } else { "collapsed" }),
            )
        });
        if resp.clicked() {
            self.ui.queue_ui.open.insert(key, !open);
        }
        if gather {
            let menu = |this: &mut Self, ui: &mut Ui| {
                if ui.button("Bring together").on_hover_text("Everything you added, in one group").clicked() {
                    this.actions.push(Action::Queue(QueueEdit::GatherAdded));
                }
            };
            if touch {
                let more = shell::kit::row_more(ui, whole, "group", "More for what you added");
                shell::kit::menu(&more, |ui| menu(self, ui));
            }
            shell::kit::context_menu(&resp, |ui| menu(self, ui));
        }
    }

    /// History, newest first, as the lines of `viewport`.
    pub(super) fn history(&mut self, ui: &mut Ui, viewport: Rect) {
        let t = Tokens::of(ui);
        if self.player.queue.history.is_empty() {
            crate::widgets::empty_state(ui, Icon::Clock, "Nothing played yet", "");
            return;
        }
        let player = self.player;
        let shown: Vec<&Item> = player.queue.history.iter().rev().take(MAX_ROWS).collect();
        super::virtual_list::visible_lines(
            ui,
            viewport,
            &vec![if shell::kit::touch(ui.ctx()) { shell::kit::TOUCH_ROW_H } else { ROW_H }; shown.len()],
            |ui, k| {
                ui.push_id(shown[k].uid, |ui| self.queue_row(ui, &t, shown[k], None, None));
            },
        );
    }

    /// One queue item, in the list's colors `t`. `index` is its place in
    /// `upcoming` (None in history); `starts` is (now, seconds until it
    /// starts), shown on hover. Drag to reorder; double-click plays;
    /// right-click has the actions.
    pub(super) fn queue_row(&mut self, ui: &mut Ui, t: &Tokens, item: &Item, index: Option<usize>, starts: Option<(chrono::NaiveTime, f64)>) {
        if shell::kit::touch(ui.ctx()) {
            return self.touch_queue_row(ui, item, index);
        }
        let sense = if index.is_some() { Sense::click_and_drag() } else { Sense::click() };
        let row = TrackRow::new(ui, ROW_H, sense);
        let (rect, resp) = (row.rect, &row.resp);
        let selected = self.ui.queue_ui.selected == Some(item.uid);
        if ui.is_rect_visible(rect) {
            // A selection the keyboard isn't on reads as a hover.
            let focused = selected && self.ui.focus == Focus::Queue;
            row.fill(ui, t, focused, resp.hovered() || selected);
            let art = Rect::from_min_size(pos2(rect.left() + col::ART_INSET, row.cy() - col::ART / 2.0), vec2(col::ART, col::ART));
            let data = self.data;
            self.art.paint_as(ui, art, data.cover_for(&item.track), col::ART_RADIUS, &data.stand_in(&item.track));
            // Offline, songs that aren't downloaded will be skipped: say so on hover, dim them otherwise.
            let available = self.playable(&item.track);
            let right = match (starts, resp.hovered()) {
                (_, true) if !available => "not downloaded".to_owned(),
                (Some((now, offset)), true) => format!("at {}", clock_label(now, offset)),
                _ => length(&item.track),
            };
            // The length (or start time) at the right end; the text takes the rest.
            let right_g = ui.painter().layout_no_wrap(right, FontId::proportional(11.0), t.muted);
            let x = art.right() + col::INSET;
            let text_w = rect.right() - col::INSET - right_g.size().x - col::RIGHT_GAP - x;
            ui.painter().galley(pos2(rect.right() - col::INSET - right_g.size().x, row.cy() - right_g.size().y / 2.0), right_g, t.muted);
            let color = crate::widgets::track_color(t, false, available);
            // Where it comes from follows the artist, while sources are mixed.
            row.two_lines_from(
                ui,
                x,
                text_w,
                (&item.track.title, FontId::proportional(12.5), color),
                (item.track.artist.as_deref().unwrap_or(""), FontId::proportional(11.0), t.muted),
                &self.queue_dots(item),
            );
        }
        row.describe(selected, || format!("{} by {}", item.track.title, item.track.artist.as_deref().unwrap_or("unknown artist")));

        if let Some(index) = index {
            // Reordering by drag and drop.
            if resp.drag_started() {
                resp.dnd_set_drag_payload(item.uid);
            }
            if let (Some(_), Some(p)) = (resp.dnd_hover_payload::<u64>(), ui.ctx().pointer_interact_pos()) {
                let below = p.y > rect.center().y;
                let y = if below { rect.bottom() } else { rect.top() };
                ui.painter().line_segment([pos2(rect.left() + 8.0, y), pos2(rect.right() - 8.0, y)], egui::Stroke::new(2.0, t.accent));
            }
            if let (Some(uid), Some(p)) = (resp.dnd_release_payload::<u64>(), ui.ctx().pointer_interact_pos()) {
                let below = p.y > rect.center().y;
                let from = self.player.queue.position(*uid).unwrap_or(usize::MAX);
                let mut to = index + usize::from(below);
                if from < to {
                    to -= 1;
                }
                self.actions.push(Action::Queue(QueueEdit::Move(*uid, to)));
            }
        }
        if resp.clicked() {
            self.ui.queue_ui.selected = Some(item.uid);
            self.ui.focus = Focus::Queue;
        }
        if resp.double_clicked() {
            self.actions.push(if index.is_some() { Action::Queue(QueueEdit::JumpTo(item.uid)) } else { Action::Queue(QueueEdit::Replay(item.uid)) });
        }
        shell::kit::context_menu(resp, |ui| self.queue_menu(ui, item, index));
    }

    /// One queue item for touch: a tap plays it, its More button has the
    /// menu, and one up next has a handle that picks it up. Title and artist
    /// keep the room: the handle takes the length's.
    fn touch_queue_row(&mut self, ui: &mut Ui, item: &Item, index: Option<usize>) {
        let dots = self.queue_dots(item);
        let movable = index.is_some() && self.player.queue.upcoming.len() > 1;
        let row = self.touch_song_to(ui, &item.track, Lead::Cover, if movable { Tail::Grip } else { Tail::Length }, false, &dots);
        let mut rest = row.rect;
        if movable {
            let id = egui::Id::unique(("queue-grip", item.uid));
            let grip = shell::kit::row_grip(ui, row.rect, id, &format!("Drag to move {}", item.track.title));
            rest.max.x -= shell::kit::TOUCH_TARGET;
            // Picked up by the press itself. A press elsewhere can reach the
            // handle after a cancelled touch, so it has to be on it.
            let press = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten());
            if self.ui.queue_ui.lift.is_none()
                && grip.is_pointer_button_down_on()
                && let Some(at) = press.filter(|p| grip.rect.contains(*p))
            {
                self.ui.queue_ui.lift = Some(Lift::new(ui.ctx(), item.uid, at.y, row.rect.top()));
                ui.ctx().request_repaint();
            }
        }
        let more = shell::kit::row_more(ui, rest, item.uid, &format!("More for {}", item.track.title));
        shell::kit::menu(&more, |ui| self.queue_menu(ui, item, index));
        shell::kit::context_menu(&row.resp, |ui| self.queue_menu(ui, item, index));
        if row.resp.clicked() {
            self.actions.push(Action::Queue(if index.is_some() { QueueEdit::JumpTo(item.uid) } else { QueueEdit::Replay(item.uid) }));
        }
    }

    fn queue_menu(&mut self, ui: &mut Ui, item: &Item, index: Option<usize>) {
        if let Some(at) = index {
            if ui.button("Play now").clicked() {
                self.actions.push(Action::Queue(QueueEdit::JumpTo(item.uid)));
            }
            // For whoever can't drag: the desktop has keys for these.
            if shell::kit::touch(ui.ctx()) {
                if at > 0 && ui.button("Move up").clicked() {
                    self.actions.push(Action::Queue(QueueEdit::MoveBy(item.uid, -1)));
                }
                if at + 1 < self.player.queue.upcoming.len() && ui.button("Move down").clicked() {
                    self.actions.push(Action::Queue(QueueEdit::MoveBy(item.uid, 1)));
                }
            }
            if ui.button("Move to top").clicked() {
                self.actions.push(Action::Queue(QueueEdit::Move(item.uid, 0)));
            }
            if ui.button("Remove").clicked() {
                self.actions.push(Action::Queue(QueueEdit::Remove(item.uid)));
            }
        } else if ui.button("Play again").clicked() {
            self.actions.push(Action::Queue(QueueEdit::Replay(item.uid)));
        }
        ui.separator();
        if ui.button("Go to album").clicked() {
            self.actions.push(Action::Go(crate::nav::Route::Album(item.track.album_id.clone())));
        }
    }

    /// With a queue item selected: ↑/↓ select, ⌥↑/⌥↓ move it, ⌫ remove, ⏎ play.
    pub(super) fn queue_keys(&mut self, ui: &Ui) {
        let Some(uid) = self.ui.queue_ui.selected else { return };
        let Some(at) = self.player.queue.position(uid) else { return };
        let Some(k) = self.list_keys(ui, Focus::Queue, true, true) else { return };
        if let Some(to) = k.step(Some(at), self.player.queue.upcoming.len()) {
            self.ui.queue_ui.selected = Some(self.player.queue.upcoming[to].uid);
        }
        if k.move_up {
            self.actions.push(Action::Queue(QueueEdit::MoveBy(uid, -1)));
        }
        if k.move_down {
            self.actions.push(Action::Queue(QueueEdit::MoveBy(uid, 1)));
        }
        if k.remove {
            self.actions.push(Action::Queue(QueueEdit::Remove(uid)));
        }
        if k.enter {
            self.actions.push(Action::Queue(QueueEdit::JumpTo(uid)));
        }
        if k.escape {
            self.ui.queue_ui.selected = None;
            self.ui.focus = Focus::Main;
        }
    }
}
