//! Overview, the Server place's first section: whether anything needs
//! doing, at a glance. Top to bottom:
//!
//! - **The server**: its address and version, a warning on a version with
//!   the refresh-token hole (before 2.36, CVE-2026-73085), and what its
//!   libraries hold.
//! - **Running now**: the server's jobs through the kit's task rows. A scan
//!   has a spinner and its elapsed time, not a bar (Audiobookshelf reports
//!   no progress for one), and Cancel while the live connection is up;
//!   an encode has a bar. Finished jobs stay for the session, a failed one
//!   in the warning colour with the server's words.
//! - **Listening now**: who's listening, to what, on what, and where they
//!   are; then, on one line, who's online but not listening.
//! - **Needs attention**: what the overview says is wrong, each with the
//!   fix this stage has (a scan), or plainly where the fix is; one line
//!   when nothing is.
//! - **Libraries**: each with its size and Scan, and Rescan everything in
//!   its menu.
//!
//! Controls are drawn only for what the account's handle can do
//! (`AdminCaps`), and only usable while they'd work: writes need the
//! connection, Cancel the live one.

use super::{ServerAction, State};
use crate::app::Action;
use crate::app::library::COVER_RADIUS;
use crate::app::view_ctx::ViewCtx;
use crate::stats::grouped;
use crate::widgets::elide;
use egui::{FontId, Rect, RichText, Sense, Ui, pos2, vec2};
use shell::icons::{self, Icon, Status};
use shell::kit;
use shell::theme::Tokens;
use sources::LibraryKind;
use sources::admin::{AdminCaps, Counts, Listener, Task, TaskKind};
use std::time::Duration;

/// A listener's row, and the cover in it.
const LISTENER_H: f32 = 52.0;
const LISTENER_COVER: f32 = 36.0;
/// A library row's menu.
const MENU_W: f32 = 240.0;
/// Older than this, the server accepts a refresh token where an access
/// token belongs (CVE-2026-73085).
const FIXED_IN: abs::Version = abs::Version::REFRESH_FIX;

impl ViewCtx<'_> {
    pub(super) fn server_overview(&mut self, ui: &mut Ui, caps: &AdminCaps) {
        let server = self.server;
        let width = ui.available_width().min(kit::LIST_W);
        ui.allocate_ui_with_layout(vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(width);
            the_server(ui, server);
            ui.add_space(14.0);
            self.running_now(ui, server, caps);
            self.listening_now(ui, server);
            self.needs_attention(ui, server, caps);
            self.libraries(ui, server, caps);
        });
    }

    /// Whether a write can be sent now: the page's worker is running and
    /// the server can be reached.
    fn can_write(&self) -> bool {
        self.server.open && !self.sync.offline
    }

    fn running_now(&mut self, ui: &mut Ui, server: &State, caps: &AdminCaps) {
        let t = Tokens::of(ui);
        let data = &server.data;
        kit::group(ui, "Running now", |ui| {
            if data.tasks.is_empty() {
                ui.label(RichText::new("Nothing running.").size(12.5).color(t.muted));
                return;
            }
            // What's running first, then what finished, the latest first.
            let running = data.tasks.iter().filter(|t| !t.is_finished);
            let finished = data.tasks.iter().rev().filter(|t| t.is_finished);
            let now = now_ms();
            let ticking = self.can_write();
            for task in running.chain(finished) {
                let (detail, next) = task_detail(task, now);
                let state = task_state(task);
                let cancel = (caps.cancel_scan && !task.is_finished && task.kind == TaskKind::LibraryScan)
                    .then_some(task.library.as_ref())
                    .flatten()
                    .map(|library| (library, data.live && self.can_write()));
                let action = cancel.map(|(_, enabled)| kit::TaskAction {
                    label: "Cancel",
                    enabled,
                    why_not: Some("Cancelling a scan needs the live connection to the server."),
                });
                kit::divider(ui);
                let title = task_title(task);
                let row = kit::TaskRow { id: &task.id, title: &title, detail: &detail, state, next_change: next.filter(|_| ticking), action };
                if kit::task_row(ui, &row)
                    && let Some((library, _)) = cancel
                {
                    self.actions.push(Action::Server(ServerAction::CancelScan(library.clone())));
                }
            }
        });
    }

    fn listening_now(&mut self, ui: &mut Ui, server: &State) {
        let t = Tokens::of(ui);
        let data = &server.data;
        kit::group(ui, "Listening now", |ui| {
            if data.listeners.is_empty() {
                ui.label(RichText::new("Nobody's listening.").size(12.5).color(t.muted));
            }
            for listener in &data.listeners {
                kit::divider(ui);
                self.listener_row(ui, listener);
            }
            let listening: Vec<&str> = data.listeners.iter().filter_map(|l| l.user_id.as_deref()).collect();
            let idle: Vec<&str> =
                data.online_users.iter().filter(|u| !listening.contains(&u.id.as_str())).map(|u| u.name.as_deref().unwrap_or(u.id.as_str())).collect();
            if !idle.is_empty() {
                ui.add_space(6.0);
                let line = format!("Also online: {}", idle.join(", "));
                ui.add(egui::Label::new(RichText::new(line).size(12.5).color(t.muted)).wrap());
            }
        });
    }

    /// One listener: the book's cover, its title, and who, on what and
    /// where they are under it.
    fn listener_row(&mut self, ui: &mut Ui, l: &Listener) {
        let t = Tokens::of(ui);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), LISTENER_H), Sense::hover());
        let title = l.title.clone().unwrap_or_else(|| "Unknown book".into());
        let who = l.username.clone().unwrap_or_else(|| "Someone".into());
        let mut line = who;
        if let Some(device) = l.device.as_deref().or(l.client.as_deref()) {
            line.push_str(&format!(" · {device}"));
        }
        match (l.position, l.duration) {
            (Some(at), Some(of)) if of.secs() > 0.0 => line.push_str(&format!(" · {}", crate::fmt::of_span(at.secs(), of.secs()))),
            (Some(at), _) => line.push_str(&format!(" · at {}", crate::fmt::clock(at.secs()))),
            _ => {}
        }
        if ui.is_rect_visible(rect) {
            let cover = Rect::from_min_size(pos2(rect.left(), rect.center().y - LISTENER_COVER / 2.0), vec2(LISTENER_COVER, LISTENER_COVER));
            let seed = l.item.as_deref().unwrap_or(&l.id);
            let stand_in = kit::Generated { title: &title, byline: l.author.as_deref(), seed };
            self.art.paint(ui, cover, l.cover.as_deref(), COVER_RADIUS / 2.0, &stand_in);
            let x = cover.right() + 12.0;
            let room = (rect.right() - x).max(20.0);
            let title_g = elide(ui, &title, FontId::proportional(13.0), t.text, room);
            let line_g = elide(ui, &line, FontId::proportional(12.0), t.muted, room);
            let top = rect.center().y - (title_g.size().y + 3.0 + line_g.size().y) / 2.0;
            let title_h = title_g.size().y;
            ui.painter().galley(pos2(x, top), title_g, t.text);
            ui.painter().galley(pos2(x, top + title_h + 3.0), line_g, t.muted);
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{title}, {line}")));
    }

    fn needs_attention(&mut self, ui: &mut Ui, server: &State, caps: &AdminCaps) {
        let t = Tokens::of(ui);
        let data = &server.data;
        let overview = data.overview.as_ref();
        let scanning = |library: &str| data.tasks.iter().any(|t| !t.is_finished && t.kind == TaskKind::LibraryScan && t.library.as_deref() == Some(library));
        let can_scan = caps.scan && self.can_write();
        let mut any = false;
        kit::group(ui, "Needs attention", |ui| {
            for summary in data.libraries.iter().filter(|l| l.issues.unwrap_or(0) > 0) {
                any = true;
                let n = summary.issues.unwrap_or(0);
                let label = format!("{} has {} {} with issues", summary.library.name, grouped(n), if n == 1 { "item" } else { "items" });
                let hint = if caps.scan {
                    "Their files are missing or can't be read. A scan checks them again; removing them is in Audiobookshelf's web page for now."
                } else {
                    "Their files are missing or can't be read. Removing them is in Audiobookshelf's web page for now."
                };
                if self.attention(ui, &label, hint, caps.scan.then_some("Scan"), can_scan && !scanning(&summary.library.id)) {
                    self.scan(&summary.library.id, false);
                }
            }
            if overview.and_then(|o| o.watcher_enabled) == Some(false) {
                any = true;
                let hint = "New books show up after a scan rather than as they're added. It's turned on in Audiobookshelf's settings.";
                self.attention(ui, "The folder watcher is off", hint, None, false);
            }
            if overview.and_then(|o| o.automatic_backups) == Some(false) {
                any = true;
                self.attention(ui, "Automatic backups are off", "Turn them on in Audiobookshelf's web page, under Settings › Backups.", None, false);
            }
            for task in data.tasks.iter().rev().filter(|t| t.failed) {
                any = true;
                let hint = task.error.as_deref().unwrap_or("The server didn't say why.");
                let scan = (caps.scan && task.kind == TaskKind::LibraryScan).then_some(task.library.as_ref()).flatten();
                let enabled = can_scan && scan.is_some_and(|l| !scanning(l));
                if self.attention(ui, &task_title(task), hint, scan.map(|_| "Scan again"), enabled)
                    && let Some(library) = scan
                {
                    self.scan(library, false);
                }
            }
            if !any {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    icons::status_mark(ui.painter(), r.center(), 5.0, Status::Good, None);
                    ui.label(RichText::new("Nothing needs attention.").size(12.5).color(t.muted));
                });
            }
        });
    }

    /// One thing that's wrong, and the button that fixes it when there's
    /// one. True when it was clicked.
    fn attention(&mut self, ui: &mut Ui, label: &str, hint: &str, fix: Option<&str>, enabled: bool) -> bool {
        kit::row_with(ui, kit::Head { label, hint, ..Default::default() }, |ui| {
            fix.is_some_and(|fix| ui.add_enabled_ui(enabled, |ui| kit::secondary(ui, fix)).inner.clicked())
        })
    }

    fn libraries(&mut self, ui: &mut Ui, server: &State, caps: &AdminCaps) {
        let t = Tokens::of(ui);
        let data = &server.data;
        let can_scan = caps.scan && self.can_write();
        kit::group(ui, "Libraries", |ui| {
            if data.libraries.is_empty() {
                ui.label(RichText::new("No libraries yet.").size(12.5).color(t.muted));
                return;
            }
            for summary in &data.libraries {
                let library = &summary.library;
                let scanning = data.tasks.iter().any(|t| !t.is_finished && t.kind == TaskKind::LibraryScan && t.library.as_ref() == Some(&library.id));
                let hint = library_line(summary.items, summary.bytes, summary.duration.map(|d| d.secs()), library.kind);
                let head = kit::Head { label: &library.name, hint: &hint, ..Default::default() };
                let picked = kit::row_with(ui, head, |ui| {
                    if !caps.scan {
                        return None;
                    }
                    let mut picked = None;
                    ui.add_enabled_ui(can_scan && !scanning, |ui| {
                        let more = icons::sized_button(ui, Icon::More, &format!("More for {}", library.name), vec2(30.0, 30.0), 13.0, Some(t.muted));
                        kit::popover_at(&more, MENU_W, egui::RectAlign::BOTTOM_END, |ui| {
                            if kit::menu_row(ui, "Rescan everything") {
                                picked = Some(true);
                            }
                            kit::padded(ui, |ui| {
                                ui.add(egui::Label::new(RichText::new("Re-reads every file. Slow on a big library.").size(11.5).color(t.muted)).wrap());
                            });
                            ui.add_space(4.0);
                        });
                        if kit::secondary(ui, if scanning { "Scanning…" } else { "Scan" }).clicked() {
                            picked = Some(false);
                        }
                    });
                    picked
                });
                if let Some(full) = picked {
                    self.scan(&library.id, full);
                }
            }
        });
    }

    fn scan(&mut self, library: &str, full: bool) {
        self.actions.push(Action::Server(ServerAction::Scan { library: library.to_owned(), full }));
    }
}

/// The server's address and version, a warning when it's old enough to
/// have the refresh-token hole, and what its libraries hold.
fn the_server(ui: &mut Ui, server: &State) {
    let t = Tokens::of(ui);
    let Some(overview) = &server.data.overview else { return };
    kit::section(ui, "Server");
    ui.add_space(6.0);
    let address = if overview.server.address.is_empty() { server.name.as_str() } else { overview.server.address.as_str() };
    kit::kv_text(ui, "Address", address);
    let version = overview.server.version.as_deref();
    kit::kv_text(ui, "Version", version.unwrap_or("Not known"));
    if let Some(warning) = version.and_then(security_warning) {
        kit::kv_row(ui, "", |ui| {
            ui.add(egui::Label::new(RichText::new(warning).size(kit::KV_VALUE).color(t.warn)).wrap());
        });
    }
    for (label, counts, kind) in [("Books", &overview.books, LibraryKind::Books), ("Podcasts", &overview.podcasts, LibraryKind::Podcasts)] {
        if let Some(counts) = counts.as_ref().filter(|c| c.items.unwrap_or(0) > 0 || c.bytes.unwrap_or(0) > 0) {
            kit::kv_text(ui, label, &counts_line(counts, kind));
        }
    }
}

/// The warning for a version before the refresh-token fix, or `None`.
fn security_warning(version: &str) -> Option<String> {
    let v = abs::Version::parse(version)?;
    (v < FIXED_IN).then(|| {
        format!(
            "Audiobookshelf {v} has a known security issue (CVE-2026-73085: a refresh token is accepted where an access token belongs). Update the server to {}.{} or newer.",
            FIXED_IN.0, FIXED_IN.1
        )
    })
}

/// "1,204 books · 3,310 audio files · 1.3 TB".
fn counts_line(counts: &Counts, kind: LibraryKind) -> String {
    let mut parts = Vec::new();
    if let Some(n) = counts.items {
        parts.push(items(n, kind));
    }
    if let Some(n) = counts.audio_files {
        parts.push(format!("{} audio {}", grouped(n), if n == 1 { "file" } else { "files" }));
    }
    if let Some(bytes) = counts.bytes {
        parts.push(crate::fmt::bytes(bytes));
    }
    parts.join(" · ")
}

/// A library row's line: "120 books · 45 GB · 3,210 hr".
fn library_line(count: Option<u64>, bytes: Option<u64>, secs: Option<f64>, kind: LibraryKind) -> String {
    let mut parts = Vec::new();
    if let Some(n) = count {
        parts.push(items(n, kind));
    }
    if let Some(bytes) = bytes.filter(|b| *b > 0) {
        parts.push(crate::fmt::bytes(bytes));
    }
    if let Some(secs) = secs.filter(|s| *s > 0.0) {
        parts.push(crate::stats::amount(secs));
    }
    parts.join(" · ")
}

fn items(n: u64, kind: LibraryKind) -> String {
    let noun = match (kind, n == 1) {
        (LibraryKind::Books, true) => "book",
        (LibraryKind::Books, false) => "books",
        (LibraryKind::Podcasts, true) => "podcast",
        (LibraryKind::Podcasts, false) => "podcasts",
    };
    format!("{} {noun}", grouped(n))
}

fn task_state(task: &Task) -> kit::TaskState {
    if !task.is_finished {
        kit::TaskState::Running { progress: task.progress.map(|f| f as f32) }
    } else if task.failed {
        kit::TaskState::Failed
    } else if task.finished.is_none() {
        kit::TaskState::Ended
    } else {
        kit::TaskState::Done
    }
}

/// What a job is, in words that change as it goes: "Scanning Books",
/// "Scanned Books", "Scan of Books failed".
fn task_title(task: &Task) -> String {
    let library = task.library_name.as_deref().unwrap_or("a library");
    let state = task_state(task);
    if task.kind == TaskKind::LibraryScan {
        return match state {
            kit::TaskState::Running { .. } => format!("Scanning {library}"),
            kit::TaskState::Done => format!("Scanned {library}"),
            kit::TaskState::Failed => format!("Scan of {library} failed"),
            kit::TaskState::Ended => format!("Scan of {library} ended"),
        };
    }
    let name = task.title.clone().unwrap_or_else(|| match &task.kind {
        TaskKind::Encode => "Encoding to M4B".into(),
        TaskKind::EmbedMetadata => "Embedding metadata".into(),
        TaskKind::Other(kind) => kind.clone(),
        TaskKind::LibraryScan => unreachable!("scans are named above"),
    });
    match state {
        kit::TaskState::Failed => format!("{name} failed"),
        _ => name,
    }
}

/// The line under a job, and when it next changes while the job runs (its
/// elapsed time's next second, or next minute past an hour).
fn task_detail(task: &Task, now: i64) -> (String, Option<Duration>) {
    let mut parts: Vec<String> = task.description.iter().cloned().collect();
    let mut next = None;
    match task_state(task) {
        kit::TaskState::Running { progress } => {
            if let Some(f) = progress {
                parts.push(format!("{}%", (f * 100.0).floor() as u32));
            }
            if let Some(started) = task.started {
                let ms = (now - started.millis()).max(0);
                let secs = ms as f64 / 1000.0;
                if ms < 3_600_000 {
                    parts.push(crate::fmt::clock(secs));
                    next = Some(Duration::from_millis((1000 - ms % 1000) as u64));
                } else {
                    parts.push(crate::fmt::span(secs - secs % 60.0));
                    next = Some(Duration::from_millis((60_000 - ms % 60_000) as u64));
                }
            }
        }
        kit::TaskState::Failed => {
            parts = vec![task.error.clone().unwrap_or_else(|| "The server didn't say why.".into())];
        }
        kit::TaskState::Done => {
            if let (Some(started), Some(finished)) = (task.started, task.finished) {
                let secs = (finished.millis() - started.millis()).max(0) as f64 / 1000.0;
                parts.push(format!("Took {}", crate::fmt::clock(secs)));
            } else {
                parts.push("Done".into());
            }
        }
        kit::TaskState::Ended => parts.push("Ended while the connection was down; how it went wasn't seen.".into()),
    }
    (parts.join(" · "), next)
}

#[cfg(not(test))]
fn now_ms() -> i64 {
    sources::Stamp::from(std::time::SystemTime::now()).millis()
}
/// The fixture's clock, so an elapsed time reads the same in every run.
#[cfg(test)]
fn now_ms() -> i64 {
    crate::app::fixture::wall_clock().and_utc().timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(kind: TaskKind) -> Task {
        Task {
            id: "t".into(),
            kind,
            library: Some("lib".into()),
            library_name: Some("Books".into()),
            item: None,
            title: None,
            description: None,
            started: Some(sources::Stamp::from_millis(1_000)),
            finished: None,
            is_finished: false,
            failed: false,
            error: None,
            progress: None,
        }
    }

    #[test]
    fn a_running_scan_ticks_each_second_and_each_minute_past_an_hour() {
        let scan = task(TaskKind::LibraryScan);
        assert_eq!(task_title(&scan), "Scanning Books");
        assert_eq!(task_detail(&scan, 1_000 + 134_250), ("2:14".into(), Some(Duration::from_millis(750))));
        let (line, next) = task_detail(&scan, 1_000 + 3_700_000);
        assert_eq!(line, "1 hr 1 min");
        assert_eq!(next, Some(Duration::from_millis(20_000)));
    }

    #[test]
    fn a_finished_job_says_how_it_went_and_never_ticks() {
        let mut scan = task(TaskKind::LibraryScan);
        scan.is_finished = true;
        assert_eq!(task_title(&scan), "Scan of Books ended", "no finish was seen");
        scan.finished = Some(sources::Stamp::from_millis(193_000));
        assert_eq!(task_title(&scan), "Scanned Books");
        assert_eq!(task_detail(&scan, 0), ("Took 3:12".into(), None));
        scan.failed = true;
        scan.error = Some("Permission denied".into());
        assert_eq!(task_title(&scan), "Scan of Books failed");
        assert_eq!(task_detail(&scan, 0).0, "Permission denied");
        let mut encode = task(TaskKind::Encode);
        encode.progress = Some(0.42);
        encode.description = Some("The Left Hand of Darkness".into());
        assert_eq!(task_title(&encode), "Encoding to M4B");
        assert_eq!(task_detail(&encode, 1_000 + 5_000).0, "The Left Hand of Darkness · 42% · 0:05");
    }

    #[test]
    fn only_a_version_before_the_fix_is_warned_about() {
        assert!(security_warning("2.35.1").is_some_and(|w| w.contains("CVE-2026-73085") && w.contains("2.36 or newer")));
        assert_eq!(security_warning("2.36.0"), None);
        assert_eq!(security_warning("2.37.2"), None);
        assert_eq!(security_warning("not a version"), None);
    }
}
