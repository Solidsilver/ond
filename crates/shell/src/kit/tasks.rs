//! A server's job as a row, [`task_row`]: what it is, how it stands, and
//! the one thing that can be done about it. Rede's Server page lists a
//! library scan and an encode this way; a Navidrome or Jellyfin server's
//! scans and scheduled tasks are the same shape.
//!
//! A job still running turns a spinner and, when the app says when its line
//! next changes ([`TaskRow::next_change`], an elapsed time ticking over),
//! asks for a frame then and no sooner. Both stop on their own: the spinner
//! turns for half a minute from when the row was first drawn running, then
//! holds still, so a job that never says it finished can't keep the window
//! drawing at twenty frames a second; and nothing is asked for while the row
//! is off screen. A job that reports how far along it is gets a ring and a
//! bar instead of the spinner.
//!
//! The kit doesn't know the server's words: the app gives the title, the
//! line under it and the action's label.

use super::covers::progress_bar;
use super::secondary;
use crate::icons::{self, Icon, Status};
use crate::theme::Tokens;
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};
use std::time::Duration;

/// How a job stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TaskState {
    /// Still going: with how far along, from 0 to 1, when the server says.
    Running {
        progress: Option<f32>,
    },
    Done,
    /// It went wrong; the row's line says why, in the warning colour.
    Failed,
    /// It ended without the app seeing how (the connection dropped while it
    /// ran).
    Ended,
}

/// The button at a row's right end.
#[derive(Debug, Clone, Copy)]
pub struct TaskAction<'a> {
    pub label: &'a str,
    /// Whether it can be used now; when not, `why_not` says so on hover.
    pub enabled: bool,
    pub why_not: Option<&'a str>,
}

/// One job.
#[derive(Debug, Clone, Copy)]
pub struct TaskRow<'a> {
    /// Stable for the job's life: the spinner's limit counts from when this
    /// id was first drawn running.
    pub id: &'a str,
    pub title: &'a str,
    /// The line under the title (what it's working on, an elapsed time, the
    /// server's error).
    pub detail: &'a str,
    pub state: TaskState,
    /// When `detail` next changes while the job runs (the elapsed time's
    /// next second), or `None` when it doesn't by itself.
    pub next_change: Option<Duration>,
    pub action: Option<TaskAction<'a>>,
}

/// The row's height: two lines and the padding a list row has.
pub const TASK_ROW_H: f32 = 48.0;
/// The status mark's column at the row's left.
const MARK_W: f32 = 28.0;
/// How long a spinner turns before it holds still.
const SPIN_SECS: f64 = 30.0;
const SPIN_FRAME: Duration = Duration::from_millis(50);

/// Draws one job, as wide as `ui` allows. True when its action was clicked.
pub fn task_row(ui: &mut Ui, row: &TaskRow<'_>) -> bool {
    let t = Tokens::of(ui);
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, TASK_ROW_H), Sense::hover());
    let visible = ui.is_rect_visible(rect);
    // The button first, so the text knows the room it leaves.
    let mut clicked = false;
    let mut button_w = 0.0;
    if let Some(action) = row.action {
        let strip = Rect::from_min_max(pos2(rect.left(), rect.top()), pos2(rect.right() - 4.0, rect.bottom()));
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(strip).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let button = right.add_enabled_ui(action.enabled, |ui| secondary(ui, action.label)).inner;
        button_w = right.min_rect().width() + 12.0;
        clicked = button.clicked();
        if let Some(why) = action.why_not {
            button.on_disabled_hover_text(why);
        }
    }
    let failed = row.state == TaskState::Failed;
    if visible {
        let mark = pos2(rect.left() + MARK_W / 2.0, rect.center().y);
        match row.state {
            TaskState::Running { progress: Some(f) } => icons::progress_ring(ui.painter(), mark, 6.0, f, t.accent, t.hairline),
            TaskState::Running { progress: None } => {
                icons::paint(ui.painter(), Rect::from_center_size(mark, vec2(14.0, 14.0)), Icon::Spinner, t.muted);
            }
            TaskState::Done => icons::status_mark(ui.painter(), mark, 5.0, Status::Good, None),
            TaskState::Failed => icons::status_mark(ui.painter(), mark, 6.0, Status::Failed, None),
            TaskState::Ended => icons::status_mark(ui.painter(), mark, 5.0, Status::Pending, None),
        }
        let x = rect.left() + MARK_W + 6.0;
        let room = (rect.right() - button_w - x).max(40.0);
        let title = super::elide(ui, row.title, FontId::proportional(13.0), t.text, room);
        let line_color = if failed { t.warn } else { t.muted };
        let line = super::elide(ui, row.detail, FontId::proportional(12.0), line_color, room);
        let bar = matches!(row.state, TaskState::Running { progress: Some(_) });
        let bar_h = if bar { 3.0 + 6.0 } else { 0.0 };
        let h = title.size().y + 3.0 + line.size().y + bar_h;
        let top = rect.center().y - h / 2.0;
        let title_h = title.size().y;
        let line_h = line.size().y;
        ui.painter().galley(pos2(x, top), title, t.text);
        ui.painter().galley(pos2(x, top + title_h + 3.0), line, line_color);
        if let TaskState::Running { progress: Some(f) } = row.state {
            let y = top + title_h + 3.0 + line_h + 6.0;
            progress_bar(ui.painter(), Rect::from_min_size(pos2(x, y), vec2(room.min(240.0), 3.0)), f, &t);
        }
    }
    if visible && let TaskState::Running { progress } = row.state {
        if progress.is_none() && spinning(ui, row.id) {
            ui.ctx().request_repaint_after(SPIN_FRAME);
        } else if let Some(next) = row.next_change {
            ui.ctx().request_repaint_after(next);
        }
    }
    let state = match row.state {
        TaskState::Running { progress: Some(f) } => format!("running, {}%", (f * 100.0).floor() as u32),
        TaskState::Running { progress: None } => "running".to_owned(),
        TaskState::Done => "done".to_owned(),
        TaskState::Failed => "failed".to_owned(),
        TaskState::Ended => "ended".to_owned(),
    };
    let name = format!("{}, {state}, {}", row.title, row.detail);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
    clicked
}

/// Whether `id`'s spinner still turns: for [`SPIN_SECS`] from the first
/// frame it was drawn running.
fn spinning(ui: &Ui, id: &str) -> bool {
    let now = ui.input(|i| i.time);
    let key = egui::Id::unique("kit-task-spinning-since").with(id);
    let since = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || now));
    now - since < SPIN_SECS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::themed;
    use egui_kittest::kittest::Queryable;

    fn running(id: &'static str, next_change: Option<Duration>) -> TaskRow<'static> {
        TaskRow { id, title: "Scanning Books", detail: "0:12", state: TaskState::Running { progress: None }, next_change, action: None }
    }

    #[test]
    fn a_running_job_spins_for_a_while_then_only_ticks_its_clock() {
        let mut h = themed((), |ui, _| {
            task_row(ui, &running("scan", None));
        });
        h.run_steps(2);
        assert!(h.ctx.has_requested_repaint(), "the spinner turns");
        h.get_by_label("Scanning Books, running, 0:12");
        // Past the spinner's half-minute, a job with no clock asks for nothing.
        h.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("kit-task-spinning-since").with("scan"), -SPIN_SECS - 1.0));
        for _ in 0..3 {
            h.step();
        }
        assert!(!h.ctx.has_requested_repaint(), "a spinner that has turned long enough holds still");
    }

    #[test]
    fn a_finished_job_asks_for_no_frames_and_its_action_can_be_clicked() {
        let mut h = themed(0, |ui, clicks: &mut u32| {
            let row = TaskRow {
                id: "done",
                title: "Scan of Books failed",
                detail: "Permission denied",
                state: TaskState::Failed,
                next_change: Some(Duration::from_secs(1)),
                action: Some(TaskAction { label: "Scan again", enabled: true, why_not: None }),
            };
            if task_row(ui, &row) {
                *clicks += 1;
            }
        });
        h.run_steps(3);
        assert!(!h.ctx.has_requested_repaint());
        h.get_by_label("Scan of Books failed, failed, Permission denied");
        h.get_by_label("Scan again").click();
        h.run_steps(2);
        assert_eq!(h.state().1, 1);
    }
}
